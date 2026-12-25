//! Panoya yazı ve resim koyar, son kopyalananı okur.

use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::HDROP;
use windows::core::{PCWSTR, Result, w};

use crate::shot::{self, Shot};

/// Geçmişe alınan en uzun yazı, harf.
const LONGEST: usize = 200_000;
const HIDDEN: [PCWSTR; 2] = [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")];

pub fn set(text: &str) -> Result<()> {
    put(text, false)
}

/// Şifre: Win+V geçmişine ve buluta gitmesin.
pub fn set_secret(text: &str) -> Result<()> {
    put(text, true)
}

/// Parolaya benzeyen, Win+V geçmişine ve buluta gitmez.
pub fn set_as_is(text: &str) -> Result<()> {
    put(text, looks_secret(text))
}

fn put(text: &str, secret: bool) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(None)?;
        let result = (|| {
            EmptyClipboard()?;
            // Önce kurallar, en son yazı: kurallardan biri konamazsa yazı hiç konmaz.
            if secret {
                for rule in [
                    w!("ExcludeClipboardContentFromMonitorProcessing"),
                    w!("CanIncludeInClipboardHistory"),
                    w!("CanUploadToCloudClipboard"),
                ] {
                    // İçindeki sıfır "hayır" demek.
                    give(RegisterClipboardFormatW(rule), &[0u16, 0])?;
                }
            }
            give(CF_UNICODETEXT.0 as u32, &wide)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Pano açıkken bir biçimi doldurur.
unsafe fn give<T: Copy>(format: u32, data: &[T]) -> Result<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(data))?;
        let to = GlobalLock(memory).cast::<T>();
        let result = if to.is_null() {
            Err(windows::core::Error::from_thread())
        } else {
            std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(format, Some(HANDLE(memory.0))).map(|_| ())
        };
        // Başarılıysa bellek artık panonun.
        if result.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        result
    }
}

/// Kopyalanan yazının en çok `most` harfi. Parola yöneticilerinin "izlenmesin"
/// dediği içerik okunmaz.
pub fn text(most: usize) -> Option<String> {
    unsafe {
        if is_hidden() {
            return None;
        }
        OpenClipboard(None).ok()?;
        let text = read_text(most);
        let _ = CloseClipboard();
        text
    }
}

/// Parola yöneticisi "izlenmesin" demiş.
fn is_hidden() -> bool {
    HIDDEN.iter().any(|rule| unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(*rule)) }.is_ok())
}

/// Pano açıkken.
unsafe fn read_text(most: usize) -> Option<String> {
    unsafe {
        let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
        let from = GlobalLock(memory).cast::<u16>();
        if from.is_null() {
            return None;
        }
        let limit = (GlobalSize(memory) / 2).min(most);
        let wide = std::slice::from_raw_parts(from, limit);
        let text = String::from_utf16_lossy(&wide[..wide.iter().position(|c| *c == 0).unwrap_or(limit)]);
        let _ = GlobalUnlock(memory);
        Some(text)
    }
}

/// Panodan alınmış bir şey.
#[derive(Clone)]
pub enum Copied {
    Text(String),
    Picture(Arc<Shot>),
    Files(Vec<String>),
}

/// Panodakini ve onu koyan programı okur. Resim sıkıştırıldığı için ayrı bir iş
/// parçacığında çağrılır; sondaki sayı kopyaların sırasıdır. Sahibinin "geçmişe girmesin" dediği okunmaz.
pub fn read() -> Option<(Copied, String, u32)> {
    unsafe {
        if is_hidden() {
            return None;
        }
        // Kopyalayan program panoyu hâlâ tutuyor olabilir.
        let open = (0..8).any(|i| {
            std::thread::sleep(Duration::from_millis(i * 15));
            OpenClipboard(None).is_ok()
        });
        if !open {
            return None;
        }
        // Pano elimizdeyken değişemez: sahibi ve sırası okunanla aynı kopyanın.
        let (owner, turn) = (GetClipboardOwner(), GetClipboardSequenceNumber());
        let mut bitmap = None;
        let copied = if !allowed() {
            None
        } else if let Ok(files) = GetClipboardData(CF_HDROP.0 as u32) {
            let files = crate::shelf::paths(HDROP(files.0));
            (!files.is_empty()).then_some(Copied::Files(files))
        } else if let Some(text) = read_text(LONGEST + 1).filter(|t| !t.trim().is_empty()) {
            (text.chars().count() <= LONGEST).then_some(Copied::Text(text))
        } else {
            bitmap = GetClipboardData(CF_BITMAP.0 as u32).ok().and_then(|b| shot::pixels_of(HBITMAP(b.0)));
            None
        };
        let _ = CloseClipboard();
        let owner = owner.ok().and_then(|hwnd| crate::icon::process_path(crate::apps::process_of(hwnd))).unwrap_or_default();
        // Sıkıştırma sürerken pano kimseyi bekletmez.
        let picture = bitmap.and_then(|(bgra, width, height)| Shot::of(&bgra, width, height)).map(|shot| Copied::Picture(Arc::new(shot)));
        Some((copied.or(picture)?, owner, turn))
    }
}

/// Pano açıkken: içerik geçmişe girebilir mi?
unsafe fn allowed() -> bool {
    unsafe {
        let Ok(rule) = GetClipboardData(RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"))) else { return true };
        let memory = HGLOBAL(rule.0);
        let value = GlobalLock(memory).cast::<u32>();
        let no = !value.is_null() && GlobalSize(memory) >= 4 && value.read_unaligned() == 0;
        let _ = GlobalUnlock(memory);
        !no
    }
}

pub fn set_picture(shot: &Shot) -> Result<()> {
    let dib = shot.dib().ok_or_else(|| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "resim açılamadı"))?;
    unsafe {
        OpenClipboard(None)?;
        let result = (|| {
            EmptyClipboard()?;
            // Tarayıcılar ve sohbetler önce buna bakar.
            give(RegisterClipboardFormatW(w!("PNG")), &shot.png)?;
            give(CF_DIB.0 as u32, &dib)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Bilinen anahtar başlangıçları.
const KEYS: [&str; 8] = ["sk-", "sk_live_", "rk_live_", "ghp_", "github_pat_", "AKIA", "lin_api_", "Bearer "];

/// Uzun bir yazının içinde bile anahtar olduğu belli olanlar.
fn holds_key(text: &str) -> bool {
    let key = |start: &str| {
        text.match_indices(start).any(|(at, _)| {
            let after = text[at + start.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).count();
            after >= 8 && !text[..at].ends_with(|c: char| c.is_alphanumeric())
        })
    };
    // Adresin içine yazılmış parola: `https://ad:parola@sunucu`.
    let signed = text.split("://").skip(1).any(|rest| {
        let host = rest.split(|c: char| c.is_whitespace() || "/?#".contains(c)).next().unwrap_or_default();
        host.rsplit_once('@').is_some_and(|(who, _)| who.contains(':'))
    });
    signed || text.contains("PRIVATE KEY-----") || KEYS.into_iter().any(key)
}

fn is_mail(text: &str) -> bool {
    let plain = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || ".-_+".contains(c));
    text.split_once('@').is_some_and(|(name, host)| plain(name) && plain(host) && host.contains('.') && !host.ends_with('.'))
}

/// Parolaya ya da anahtara benziyor mu? Harfle rakamı veya işareti karıştıran
/// tek parça yazı ekranda gösterilmez, yapay zekâya önerilmez.
pub fn looks_secret(text: &str) -> bool {
    let text = text.trim();
    if holds_key(text) {
        return true;
    }
    if is_mail(text) {
        return false;
    }
    let link = text.contains("://") || text.starts_with("www.") || text.contains(['\\', '/']) && !text.contains(['+', '=']);
    let mixed = text.chars().any(char::is_alphabetic) && text.chars().any(|c| !c.is_alphabetic() && !"-'’.,?".contains(c));
    text.chars().count() >= 6 && !text.contains(char::is_whitespace) && !link && mixed
}

#[cfg(test)]
mod tests {
    use super::looks_secret;

    #[test]
    fn passwords_are_told_apart_from_ordinary_text() {
        for secret in ["ornek1234.!", "Gizli!Kelime", "sk-ant-api03-Ab12", "ghp_a1B2c3D4", "  parola99\n", "aB3/x9+Zk2==", "https://ad:gizli@sunucu.com/x", "API_KEY = sk-ornek123456 # deneme", "Authorization: Bearer abcdef123456", "-----BEGIN PRIVATE KEY-----\nabc"] {
            assert!(looks_secret(secret), "{secret}");
        }
        for plain in ["merhaba", "Yarın 14:30 toplantı", "https://a.b/c?x=1", "C:\\a1\\b.txt", "e-posta", "12345678", "kısa1", "", "ad.soyad@ornek.com", "task-force-alpha toplantısı", "https://a.b/@ad:1"] {
            assert!(!looks_secret(plain), "{plain}");
        }
    }
}
