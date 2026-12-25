//! Pencere düzenleri: açık pencerelerin yerini adıyla saklar, tek tıkla geri
//! getirir. Kapanmış programları da açıp yerine koyar.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use slint::{Timer, TimerMode};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::lang::tr;
use crate::cards::line;
use crate::store::{Store, drop_row};
use crate::widgets::{Card, Kind};
use crate::{App, CardState, Line, apps, popup, search, with_app};

const MOST: usize = 20;
/// Açılan programın penceresi en çok bu kadar beklenir.
const PATIENCE: Duration = Duration::from_secs(40);
/// Yeni pencere önce kendi hatırladığı yere gider; ondan sonra taşınır.
const SETTLE: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Normal,
    Maximized,
    Minimized,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Spot {
    program: String,
    title: String,
    state: State,
    /// Görev çubuğu alanı çıkarılmış ekran ölçüleri: sol, üst, sağ, alt.
    place: [i32; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Scene {
    name: String,
    /// En üstteki pencere önce.
    windows: Vec<Spot>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    scenes: Vec<Scene>,
}

pub struct Scenes {
    store: Store<Book>,
    /// Programı açılmakta olan yerler.
    waiting: RefCell<Vec<Spot>>,
    until: Cell<Option<Instant>>,
    /// Penceresi açılmış, taşınmayı bekleyenler.
    settling: RefCell<Vec<(HWND, Spot)>>,
    timer: Timer,
}

/// Her yere bir pencere: önce başlığı da aynı olan, sonra aynı programın kalanı.
fn assign(spots: &[Spot], open: &[(String, String)]) -> Vec<Option<usize>> {
    let mut found = vec![None; spots.len()];
    for by_title in [true, false] {
        for (i, spot) in spots.iter().enumerate() {
            if found[i].is_none() {
                let free = |at: &usize| !found.contains(&Some(*at));
                let fits = |at: &usize| apps::same(&open[*at].0, &spot.program) && (!by_title || open[*at].1 == spot.title);
                let at = (0..open.len()).filter(free).find(fits);
                found[i] = at;
            }
        }
    }
    found
}

/// `SetWindowPlacement`, ekranın tamamına değil çalışma alanına göre ölçer.
fn work_offset(rect: &RECT) -> POINT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    POINT { x: info.rcWork.left - info.rcMonitor.left, y: info.rcWork.top - info.rcMonitor.top }
}

fn spot(hwnd: HWND, program: String, title: String) -> Option<Spot> {
    let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe {
        GetWindowPlacement(hwnd, &mut placement).ok()?;
        let mut rect = placement.rcNormalPosition;
        let state = if IsIconic(hwnd).as_bool() {
            State::Minimized
        } else if IsZoomed(hwnd).as_bool() {
            State::Maximized
        } else {
            // Kenara yaslanmış pencerenin asıl yeri kayıtlı yerinden farklıdır.
            GetWindowRect(hwnd, &mut rect).ok()?;
            let by = work_offset(&rect);
            rect = RECT { left: rect.left - by.x, top: rect.top - by.y, right: rect.right - by.x, bottom: rect.bottom - by.y };
            State::Normal
        };
        Some(Spot { program, title, state, place: [rect.left, rect.top, rect.right, rect.bottom] })
    }
}

fn put(hwnd: HWND, spot: &Spot) {
    let [left, top, right, bottom] = spot.place;
    let set = |show: SHOW_WINDOW_CMD| {
        let placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            // Cevap vermeyen pencere bizi bekletmesin.
            flags: WPF_ASYNCWINDOWPLACEMENT,
            showCmd: show.0 as u32,
            rcNormalPosition: RECT { left, top, right, bottom },
            ..Default::default()
        };
        // Yönetici olarak açılmış pencere taşınamaz, yerinde kalır.
        let _ = unsafe { SetWindowPlacement(hwnd, &placement) };
    };
    match spot.state {
        State::Normal => set(SW_SHOWNOACTIVATE),
        // Tam ekran pencere önce doğru ekrana taşınır.
        State::Maximized => {
            set(SW_SHOWNOACTIVATE);
            set(SW_SHOWMAXIMIZED);
        }
        State::Minimized => set(SW_SHOWMINNOACTIVE),
    }
}

/// Pencereyi `screen` ekranına, `corner`ın boyuna göre verdiği köşeye taşır.
/// Başka ekrana taşınan tam boy pencere orada da tam boy kalır.
pub fn carry(hwnd: HWND, screen: &crate::monitors::Monitor, corner: impl Fn((i32, i32)) -> (i32, i32)) -> bool {
    let from = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let Some(mut spot) = spot(hwnd, String::new(), String::new()) else { return false };
    let to = unsafe { MonitorFromRect(&to_win(screen.area), MONITOR_DEFAULTTONEAREST) };
    if spot.state != State::Maximized || from == to {
        spot.state = State::Normal;
    }
    let [left, top, right, bottom] = spot.place;
    let (width, height) = (right - left, bottom - top);
    let (x, y) = corner((width, height));
    // Windows bu yeri ekranın boş alanına göre ister.
    let by = POINT { x: screen.work.left - screen.area.left, y: screen.work.top - screen.area.top };
    spot.place = [x - by.x, y - by.y, x - by.x + width, y - by.y + height];
    put(hwnd, &spot);
    true
}

fn to_win(r: crate::geometry::Rect) -> RECT {
    RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

impl Scenes {
    pub fn new(dir: &Path) -> Self {
        Self {
            store: Store::new(dir, "windows.toml", "pencere düzenleri"),
            waiting: RefCell::default(),
            until: Cell::default(),
            settling: RefCell::default(),
            timer: Timer::default(),
        }
    }

    pub fn reload(&self) -> bool {
        self.store.reload()
    }

    pub fn names(&self) -> Vec<(String, usize)> {
        self.store.get().scenes.iter().map(|s| (s.name.clone(), s.windows.len())).collect()
    }

    /// Aynı adla kaydedilen, eskisinin yerine geçer.
    pub fn save(&self, app: &App, name: &str) {
        let name = name.trim();
        let windows: Vec<Spot> = open(app).into_iter().filter_map(|(hwnd, program, title)| spot(hwnd, program, title)).collect();
        if name.is_empty() || windows.is_empty() {
            return;
        }
        let scene = Scene { name: name.into(), windows };
        let saved = self.store.change(|book| {
            match book.scenes.iter().position(|s| s.name == scene.name) {
                Some(at) => book.scenes[at] = scene,
                None if book.scenes.len() < MOST => book.scenes.push(scene),
                None => return false,
            }
            true
        });
        if !saved {
            crate::cards::tell(app, tr("Düzen kaydedilemedi"), trf!("En çok {} düzen olabilir", MOST));
        }
        app.cards.refresh_only(app, &[Card::Scenes]);
    }

    pub fn remove(&self, app: &App, row: usize) {
        self.store.change(|book| drop_row(&mut book.scenes, row));
        app.cards.refresh_only(app, &[Card::Scenes]);
    }

    pub fn apply(&self, app: &App, row: usize) {
        let Some(scene) = self.store.get().scenes.get(row).cloned() else { return };
        app.close_popups();
        // Yarım kalmış önceki düzen bunun pencerelerini oynatmasın.
        self.timer.stop();
        self.settling.take();
        let open = open(app);
        let known: Vec<(String, String)> = open.iter().map(|(_, program, title)| (program.clone(), title.clone())).collect();
        let found = assign(&scene.windows, &known);
        let mut missing: Vec<Spot> = Vec::new();
        // En üstteki en son öne gelir.
        for (spot, at) in scene.windows.iter().zip(&found).rev() {
            let Some(at) = at else {
                missing.push(spot.clone());
                continue;
            };
            let hwnd = open[*at].0;
            put(hwnd, spot);
            if spot.state != State::Minimized {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, flags) };
            }
        }
        if let Some(at) = scene.windows.iter().zip(&found).find_map(|(spot, at)| at.filter(|_| spot.state != State::Minimized)) {
            popup::focus(open[at].0);
        }
        // Aynı programın iki penceresi kapalıysa program bir kez açılır.
        let mut started: Vec<&str> = Vec::new();
        for spot in &missing {
            if !started.iter().any(|p| apps::same(p, &spot.program)) {
                started.push(&spot.program);
                search::open(&apps::newest(&spot.program), false);
            }
        }
        self.until.set((!missing.is_empty()).then(|| Instant::now() + PATIENCE));
        self.waiting.replace(missing);
        app.tiles.done(Kind::Scenes, if self.until.get().is_some() { tr("Açılıyor") } else { tr("Yerleşti") });
    }

    /// Beklenen programlardan birinin penceresi açılmış olabilir.
    pub fn opened(&self, app: &App, fresh: &[HWND]) {
        let Some(until) = self.until.get() else { return };
        if Instant::now() > until {
            self.until.set(None);
            self.waiting.take();
            return;
        }
        let mut waiting = self.waiting.borrow_mut();
        for hwnd in fresh {
            let Some(program) = app.apps.program_of(*hwnd) else { continue };
            let title = app.apps.title_of(*hwnd).unwrap_or_default();
            let fits = |spot: &Spot| apps::same(&spot.program, &program);
            let at = waiting.iter().position(|s| fits(s) && s.title == title.as_str()).or_else(|| waiting.iter().position(fits));
            if let Some(at) = at {
                self.settling.borrow_mut().push((*hwnd, waiting.remove(at)));
                self.timer.start(TimerMode::SingleShot, SETTLE, || {
                    with_app(|app| app.scenes.settling.take().iter().for_each(|(hwnd, spot)| put(*hwnd, spot)));
                });
            }
        }
        if waiting.is_empty() {
            self.until.set(None);
        }
    }

    pub fn card(&self) -> (CardState, Vec<Line>) {
        let lines = self.names().into_iter().map(|(name, count)| Line { detail: trf!("{} pencere", count).into(), ..line("\u{E90D}", name) }).collect();
        let state = CardState {
            ask: tr("Düzene ad ver, Enter'a bas").into(),
            note: tr("Pencerelerini yerleştir ve bir ad yaz. Tıklayınca hepsi aynı yere döner, kapalı olanlar açılır.").into(),
            value: -1.0,
            ..Default::default()
        };
        (state, lines)
    }
}

/// Açık pencereler, en üstteki önce.
fn open(app: &App) -> Vec<(HWND, String, String)> {
    apps::by_recency()
        .into_iter()
        .filter_map(|hwnd| {
            let program = app.apps.program_of(hwnd).filter(|p| !p.is_empty())?;
            Some((hwnd, program, app.apps.title_of(hwnd)?.into()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(program: &str, title: &str) -> Spot {
        Spot { program: program.into(), title: title.into(), state: State::Normal, place: [1, 2, 3, 4] }
    }

    #[test]
    fn windows_find_their_own_place_first() {
        let spots = [at("a.exe", "bir"), at("a.exe", "iki"), at("b.exe", "x"), at("a.exe", "üç")];
        let open = [("b.exe", "başka"), ("A.EXE", "iki"), ("a.exe", "yeni")].map(|(p, t)| (p.to_owned(), t.to_owned()));
        assert_eq!(assign(&spots, &open), [Some(2), Some(1), Some(0), None]);
        assert_eq!(assign(&spots, &[]), [None; 4]);
    }

    #[test]
    fn scenes_survive_the_file() {
        let book = Book { scenes: vec![Scene { name: "İş".into(), windows: vec![at("C:\\a.exe", "\"b\""), at("c", "")] }] };
        assert_eq!(toml::from_str::<Book>(&toml::to_string(&book).unwrap()).unwrap(), book);
    }
}
