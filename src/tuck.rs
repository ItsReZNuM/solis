//! Pencere ekranı kaplayınca barın çekilmesi, fare ekranın kenarına
//! dokununca ya da bir uygulama dikkat isteyince geri gelmesi.
//!
//! Çekiliyken kenarda iki noktalık, gözle görülmeyen bir pencere durur; fare
//! ona değince Windows haber verir. Bar geri geldiğinde yalnızca görünür
//! kaldığı sürece ara sıra bakılır.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use slint::{Timer, TimerMode};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, MonitorFromWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::geometry::{self, Rect};
use crate::{App, apps, on_ui, with_app};

/// Fare bardan ayrılınca çekilmeden önceki bekleme.
const LINGER: Duration = Duration::from_millis(450);
/// Dikkat isteyen uygulama için barın görünür kaldığı süre.
const CALL: Duration = Duration::from_secs(4);
const FRAME: Duration = Duration::from_millis(15);
/// Kayarak gelip gitme bu kadar karede biter.
const STEPS: i32 = 9;
/// Kenardaki pencerenin kalınlığı, fiziksel piksel.
const THIN: i32 = 2;
const CLASS: PCWSTR = w!("SolisEdge");

#[derive(Default)]
pub struct Tuck {
    /// Çekilmesi gerekirken geçici olarak gösteriliyor.
    out: Cell<bool>,
    until: Cell<Option<Instant>>,
    timer: Timer,
    slide: Timer,
    /// Kayma: 0 yerinde, `STEPS` tamamen dışarıda.
    step: Cell<i32>,
    sensor: Cell<Option<HWND>>,
    hook: RefCell<Option<Hook>>,
}

/// Öndeki pencerenin büyümesi ve küçülmesi ayrıca haber verilmez; yalnızca o
/// pencerenin iş parçacığının hareketleri dinlenir.
struct Hook {
    handle: HWINEVENTHOOK,
    window: HWND,
    large: Cell<bool>,
}

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.handle) };
    }
}

impl Tuck {
    /// Pencereler, öndeki pencere ya da ayar değişti.
    pub fn sync(&self, app: &App) {
        let on = app.bar.config().hide_for_maximized;
        self.follow(on);
        let hide = on && app.apps.windows_here().iter().any(|hwnd| fills_the_screen(*hwnd));
        if !hide {
            self.timer.stop();
            self.out.set(false);
            self.until.set(None);
        }
        self.settle(app, hide);
    }

    /// Fare kenara değdi ya da Win tuşuna basıldı.
    pub fn reveal(&self, app: &App) {
        if !app.bar.is_tucked() {
            return;
        }
        self.out.set(true);
        self.watch();
        self.settle(app, true);
    }

    /// Bir uygulama dikkat istiyor.
    pub fn call(&self, app: &App) {
        self.until.set(Some(Instant::now() + CALL));
        self.reveal(app);
    }

    fn watch(&self) {
        self.timer.start(TimerMode::Repeated, LINGER, || {
            with_app(|app| {
                let tuck = &app.tuck;
                if tuck.until.get().is_some_and(|until| Instant::now() < until) || in_use(app) {
                    return;
                }
                tuck.timer.stop();
                tuck.out.set(false);
                tuck.until.set(None);
                tuck.sync(app);
            });
        });
    }

    /// Barı olması gereken yere kaydırır.
    fn settle(&self, app: &App, hide: bool) {
        if hide && !self.out.get() && !app.bar.is_tucked() && in_use(app) {
            // Kullanıcı şu an barı kullanıyor; işi bitince çekilir.
            self.out.set(true);
            self.watch();
        }
        let away = hide && !self.out.get();
        if away == app.bar.is_tucked() {
            return self.guard_edge(app);
        }
        app.bar.set_tucked(away);
        self.guard_edge(app);
        if !away {
            app.bar.set_gone(false);
            app.bar.slide(self.offset(app));
            app.shown_changed();
        } else {
            app.hide_tooltip();
        }
        self.slide.start(TimerMode::Repeated, FRAME, || {
            with_app(|app| app.tuck.frame(app));
        });
    }

    fn frame(&self, app: &App) {
        let goal = if app.bar.is_tucked() { STEPS } else { 0 };
        let step = self.step.get() + (goal - self.step.get()).signum();
        self.step.set(step);
        app.bar.slide(self.offset(app));
        if step == goal {
            self.slide.stop();
            if goal == STEPS {
                // Dışarıdaki bar çizilmesin, bellek de tutmasın.
                app.bar.set_gone(true);
                app.shown_changed();
            }
        }
    }

    fn offset(&self, app: &App) -> i32 {
        let rect = app.bar.rect();
        let edge = app.bar.config().edge;
        let thickness = if edge.is_upright() { rect.right - rect.left } else { rect.bottom - rect.top };
        let far = eased(self.step.get(), thickness);
        if edge.is_near() { -far } else { far }
    }

    fn guard_edge(&self, app: &App) {
        let on = app.bar.is_tucked() && !app.bar.is_fullscreen();
        if !on && self.sensor.get().is_none() {
            return;
        }
        let Some(sensor) = self.sensor.get().or_else(|| {
            let made = open_sensor().map_err(|e| crate::log(&format!("ekran kenarı izlenemiyor: {e}"))).ok();
            self.sensor.set(made);
            made
        }) else {
            return;
        };
        let Rect { left, top, right, bottom } = geometry::strip(app.bar.rect(), app.bar.config().edge, THIN);
        let flags = SWP_NOACTIVATE | if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        let _ = unsafe { SetWindowPos(sensor, Some(HWND_TOPMOST), left, top, right - left, bottom - top, flags) };
    }

    fn follow(&self, on: bool) {
        let front = apps::foreground();
        if !on {
            self.hook.take();
            return;
        }
        if self.hook.borrow().as_ref().is_some_and(|h| h.window == front) {
            return;
        }
        self.hook.take();
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        if thread == 0 || pid == std::process::id() {
            return;
        }
        let handle = unsafe { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_resized), pid, thread, WINEVENT_OUTOFCONTEXT) };
        if !handle.is_invalid() {
            self.hook.replace(Some(Hook { handle, window: front, large: Cell::new(fills_the_screen(front)) }));
        }
    }
}

/// `step` adımda alınan yol; sona doğru yavaşlar.
fn eased(step: i32, height: i32) -> i32 {
    let left = 1.0 - step as f32 / STEPS as f32;
    (height as f32 * (1.0 - left * left)).round() as i32
}

/// Fare barda, bir kutu açık ya da bar düzenleniyor.
fn in_use(app: &App) -> bool {
    let rect = app.bar.rect();
    let inside = app.bar.cursor().is_some_and(|(x, y)| (0..rect.right - rect.left).contains(&x) && (0..rect.bottom - rect.top).contains(&y));
    inside || app.has_open_box() || app.island.is_open() || app.preview.is_open() || app.apps.is_held() || app.bar.editing.get()
}

/// Barın durduğu ekranı kaplayan bir pencere mi?
fn fills_the_screen(hwnd: HWND) -> bool {
    unsafe {
        IsZoomed(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) == MonitorFromPoint(Default::default(), MONITOR_DEFAULTTOPRIMARY)
    }
}

unsafe extern "system" fn on_resized(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    with_app(|app| {
        let changed = app.tuck.hook.borrow().as_ref().is_some_and(|h| {
            let large = h.window == hwnd && fills_the_screen(hwnd);
            h.window == hwnd && h.large.replace(large) != large
        });
        if changed {
            app.tuck.sync(app);
        }
    });
}

fn open_sensor() -> windows::core::Result<HWND> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW { lpfnWndProc: Some(touched), hInstance: instance, lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(style, CLASS, PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
        // Tamamen saydam pencereye fare değmez.
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA)?;
        Ok(hwnd)
    }
}

unsafe extern "system" fn touched(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Tuş basılıyken kenara gelen fare bir şey sürüklüyordur.
        WM_MOUSEMOVE if wparam.0 == 0 => {
            on_ui(|| _ = with_app(|app| app.tuck.reveal(app)));
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slide_starts_in_place_and_ends_outside() {
        assert_eq!((eased(0, 44), eased(STEPS, 44)), (0, 44));
        assert!((0..STEPS).all(|s| eased(s, 44) < eased(s + 1, 44)));
    }
}
