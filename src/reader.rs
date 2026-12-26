//! Ekran okuyucu desteği yalnızca gerekince çalışır. Pencerelerimizin içini
//! soran her programa (kimi araç bunu durmadan yapar) düğmelerin listesini
//! vermek, o listeyi her çizimde yeniden kurmak demektir. Liste ancak ekran
//! okuyucu, büyüteç ya da sesle denetim açıkken verilir.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Accessibility::UiaRootObjectId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

/// Kendini Windows'a ekran okuyucu diye bildirmeyen ama düğmeleri okuması gereken programlar.
/// Sırayla Windows'unkiler, NVDA, JAWS, ZoomText, Dragon ve Talon.
const HELPERS: [&str; 9] =
    ["narrator.exe", "voiceaccess.exe", "magnify.exe", "sapisvr.exe", "nvda.exe", "jfw.exe", "zt.exe", "natspeak.exe", "talon.exe"];

/// Süreç listesi en çok bu sıklıkla okunur (ms). Kısa tutulur ki yeni açılan
/// yardımcı program eski bir "yok" yüzünden boş yanıt almasın.
const AGAIN: u64 = 2_000;

thread_local! {
    /// Pencerelerin bizden önceki işlevi.
    static BEFORE: RefCell<HashMap<isize, isize>> = RefCell::default();
    /// Süreç listesine en son ne zaman bakıldı ve ne bulundu.
    static LAST: Cell<Option<(u64, bool)>> = const { Cell::new(None) };
}

/// Pencereyi, içini soranlara karşı korur. `SetWindowSubclass` burada işe
/// yaramaz: winit onu Slint'in dinleyicisinden önce kullandığı için sorular
/// Slint'e bizden önce ulaşır. Pencerenin asıl işlevi değişince ilk biz görürüz.
pub fn guard(hwnd: HWND) {
    let window = hwnd.0 as isize;
    if BEFORE.with_borrow(|before| before.contains_key(&window)) {
        return;
    }
    let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = answer;
    // Eski işlev, yenisi ilk çağrılmadan yazılmış olmalı.
    let before = unsafe { GetWindowLongPtrW(hwnd, GWLP_WNDPROC) };
    if before == 0 {
        crate::log("ekran okuyucu soruları izlenemiyor");
        return;
    }
    BEFORE.with_borrow_mut(|all| all.insert(window, before));
    if unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours as usize as isize) } == 0 {
        BEFORE.with_borrow_mut(|all| all.remove(&window));
        crate::log("ekran okuyucu soruları izlenemiyor");
    }
}

unsafe extern "system" fn answer(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let window = hwnd.0 as isize;
    let before = match msg {
        WM_NCDESTROY => BEFORE.with_borrow_mut(|all| all.remove(&window)),
        _ => BEFORE.with_borrow(|all| all.get(&window).copied()),
    };
    let held = msg == WM_GETOBJECT && asks_inside(lparam) && !needed();
    match before {
        // guard() içinde okunan işlev adresi.
        Some(before) if !held => unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(before), hwnd, msg, wparam, lparam) },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Soru pencerenin içi için mi? Başlık, imleç gibi parçaları Windows yanıtlar.
fn asks_inside(lparam: LPARAM) -> bool {
    // Kimi program numarayı 32, kimi 64 bit yollar; anlamlı olan alt yarısı.
    let id = lparam.0 as i32;
    id >= 0 || id == UiaRootObjectId || id == OBJID_CLIENT.0
}

fn needed() -> bool {
    announced() || narrator() || helper()
}

/// NVDA ve JAWS gibi okuyucular kendini Windows'a bildirir.
fn announced() -> bool {
    let mut on = BOOL::default();
    let read = unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    read.is_ok() && on.as_bool()
}

/// Windows'un Ekran Okuyucusu kendini bildirmez, çalışırken bu adı tutar.
fn narrator() -> bool {
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("NarratorRunning")) } {
        Ok(mutex) => {
            let _ = unsafe { CloseHandle(mutex) };
            true
        }
        // Var ama bize kapalı.
        Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
    }
}

fn helper() -> bool {
    let now = unsafe { GetTickCount64() };
    if let Some((at, found)) = LAST.get()
        && now - at < AGAIN
    {
        return found;
    }
    let found = crate::apps::processes().values().any(|(_, name)| is_helper(name));
    LAST.set(Some((now, found)));
    found
}

fn is_helper(name: &str) -> bool {
    HELPERS.iter().any(|helper| name.eq_ignore_ascii_case(helper))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_match_by_whole_name() {
        assert!(is_helper("Narrator.exe"));
        assert!(is_helper("VoiceAccess.exe"));
        assert!(!is_helper("explorer.exe"));
        assert!(!is_helper("mynarrator.exe"));
    }

    #[test]
    fn only_questions_about_the_content_are_held_back() {
        for id in [UiaRootObjectId as isize, UiaRootObjectId as u32 as isize, OBJID_CLIENT.0 as isize, 0] {
            assert!(asks_inside(LPARAM(id)));
        }
        for id in [OBJID_TITLEBAR, OBJID_CARET, OBJID_CURSOR] {
            assert!(!asks_inside(LPARAM(id.0 as isize)));
        }
    }

    #[test]
    #[ignore = "ölçüm"]
    fn process_list_cost() {
        let start = std::time::Instant::now();
        (0..50).for_each(|_| drop(crate::apps::processes()));
        println!("{:?}", start.elapsed() / 50);
    }
}
