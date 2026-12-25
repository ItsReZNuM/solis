//! Kopyalama geçmişi: yazılar, resimler ve dosyalar. Yalnızca bellekte durur,
//! diske ve internete hiç yazılmaz; Solis kapanınca silinir. Win+V ile açılır,
//! seçilen o an yazılan pencereye yapıştırılır.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, Image, ModelRc, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::HWND;

use crate::lang::tr;
use crate::clipboard::{self, Copied};
use crate::config::Edge;
use crate::matching::fold;
use crate::shot::Shot;
use crate::widgets::Kind;
use crate::{App, ClipRow, Clips, catalog, popup, shelf, snippets, with_app};

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 580.0;
const GAP: f32 = 8.0;
const FADE: Duration = Duration::from_millis(210);
/// Bu kadar kopya hatırlanır.
const MOST: usize = 60;
/// Resimlerin toplamı, bayt. Dolunca en eskisi unutulur.
const ROOM: usize = 24 << 20;
/// Satırların boyu ve arası. Resimler büyük görünür.
const LINE: f32 = 58.0;
const PICTURE: f32 = 128.0;
const BETWEEN: f32 = 6.0;

#[derive(Default)]
struct History {
    items: Vec<Copied>,
}

impl History {
    /// Yeniden kopyalanan başa geçer, iki kez durmaz. `late`: ondan sonra
    /// kopyalanan daha önce geldi, onun arkasına girer.
    fn add(&mut self, new: Copied, late: bool) {
        self.items.retain(|old| !same(old, &new));
        self.items.insert(self.items.len().min(late as usize), new);
        self.items.truncate(MOST);
        let mut room = ROOM;
        self.items.retain(|item| match item {
            Copied::Picture(shot) => {
                let left = room.checked_sub(shot.weight());
                room = left.unwrap_or(room);
                left.is_some()
            }
            _ => true,
        });
    }
}

fn same(a: &Copied, b: &Copied) -> bool {
    match (a, b) {
        (Copied::Text(a), Copied::Text(b)) => a == b,
        (Copied::Picture(a), Copied::Picture(b)) => a.print == b.print,
        (Copied::Files(a), Copied::Files(b)) => a == b,
        _ => false,
    }
}

/// Satırda görünen yazı ve altındaki açıklama. Parolaya benzeyen gizlenir.
fn describe(item: &Copied) -> (String, String) {
    match item {
        Copied::Text(text) if clipboard::looks_secret(text) => ("••••••••".into(), tr("Parola olabilir, gizlendi").into()),
        Copied::Text(text) => {
            let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
            let count = text.lines().filter(|l| !l.trim().is_empty()).count();
            let more = if count > 1 { trf!("{} satır", count) } else { String::new() };
            (line, more)
        }
        Copied::Picture(shot) => (String::new(), format!("{} × {}", shot.width, shot.height)),
        Copied::Files(files) => {
            let name = |path: &String| path.rsplit('\\').next().unwrap_or(path).to_owned();
            let first = files.first().map(name).unwrap_or_default();
            (first, if files.len() > 1 { trf!("{} dosya", files.len()) } else { tr("Dosya").into() })
        }
    }
}

pub struct ClipsBox {
    pub ui: Clips,
    hwnd: HWND,
    history: RefCell<History>,
    /// Ekrandaki satırların geçmişteki sırası.
    shown: RefCell<Vec<usize>>,
    rows: Rc<VecModel<ClipRow>>,
    before: Cell<HWND>,
    timer: Timer,
    paste_timer: Timer,
}

impl ClipsBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Clips::new()?;
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        popup::on_leave(hwnd, || _ = with_app(|app| app.clips.close(false)));
        ui.on_edited(|_| _ = with_app(|app| app.clips.refresh(true)));
        ui.on_chosen(|row| crate::on_app(move |app| app.clips.chosen(app, row as usize)));
        ui.on_removed(|row| _ = with_app(|app| app.clips.remove(row as usize)));
        ui.on_cleared(|| {
            with_app(|app| {
                app.clips.history.borrow_mut().items.clear();
                app.clips.refresh(true);
            });
        });
        ui.on_dismissed(|| _ = with_app(|app| app.clips.close(true)));
        let rows = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(rows.clone()));
        Ok(Self {
            ui,
            hwnd,
            history: RefCell::default(),
            shown: RefCell::default(),
            rows,
            before: Cell::default(),
            timer: Timer::default(),
            paste_timer: Timer::default(),
        })
    }

    pub fn is_open(&self) -> bool {
        self.ui.get_open()
    }

    pub fn add(&self, new: Copied, late: bool) {
        self.history.borrow_mut().add(new, late);
        if self.is_open() {
            self.refresh(false);
        }
    }

    /// Ayar kapatıldı: hatırlananlar da silinir.
    pub fn forget(&self) {
        self.history.borrow_mut().items.clear();
        self.rows.set_vec(Vec::new());
    }

    pub fn toggle(&self, app: &App) {
        if self.is_open() { self.close(true) } else { self.open(app) }
    }

    fn open(&self, app: &App) {
        self.timer.stop();
        app.close_popups();
        let center = app.board.center_of(Kind::Clipboard).or_else(|| app.board.center_of(Kind::Copied)).unwrap_or(app.bar_width() / 2.0);
        let left = app.keep_inside(center - WIDTH / 2.0, WIDTH, GAP);
        self.ui.set_at_top(app.here().config().edge == Edge::Top);
        self.refresh(true);
        popup::place(self.hwnd, app.here().rect().left + (left * app.scale()) as i32, app.beside_bar(HEIGHT, GAP));
        if let Err(e) = self.ui.show() {
            return crate::log(&format!("kopyalama geçmişi açılamadı: {e}"));
        }
        self.before.set(popup::take_keyboard(self.hwnd));
        self.ui.invoke_reset();
        self.ui.set_open(true);
    }

    pub fn close(&self, give_back: bool) {
        if !self.is_open() {
            return;
        }
        self.ui.set_open(false);
        if give_back {
            popup::return_keyboard(self.hwnd, self.before.get());
        }
        self.timer.start(TimerMode::SingleShot, FADE, || {
            with_app(|app| {
                let _ = app.clips.ui.hide();
                app.clips.rows.set_vec(Vec::new());
            });
        });
    }

    /// Aranan yazıya uyanları dizer. `rewind`: seçim başa döner.
    fn refresh(&self, rewind: bool) {
        let query = fold(self.ui.get_query().trim());
        let history = self.history.borrow();
        let (mut shown, mut rows, mut y) = (Vec::new(), Vec::new(), 0.0);
        for (i, item) in history.items.iter().enumerate() {
            let (text, detail) = describe(item);
            if !query.is_empty() && !fold(&text).contains(&query) {
                continue;
            }
            let (picture, height) = match item {
                Copied::Picture(shot) => (Image::from_rgba8(shot.thumb.clone()), PICTURE),
                _ => (Image::default(), LINE),
            };
            let glyph = match item {
                Copied::Text(_) => "\u{E8C8}",
                Copied::Picture(_) => "\u{E8B9}",
                Copied::Files(_) => "\u{E8A5}",
            };
            shown.push(i);
            rows.push(ClipRow { y, height, picture, glyph: glyph.into(), text: text.into(), detail: detail.into() });
            y += height + BETWEEN;
        }
        self.ui.set_full((y - BETWEEN).max(0.0));
        let last = rows.len().saturating_sub(1) as i32;
        self.ui.set_selected(if rewind { 0 } else { self.ui.get_selected().clamp(0, last) });
        self.shown.replace(shown);
        self.rows.set_vec(rows);
    }

    fn remove(&self, row: usize) {
        let at = self.shown.borrow().get(row).copied();
        if let Some(at) = at {
            self.history.borrow_mut().items.remove(at);
            self.refresh(false);
        }
    }

    fn chosen(&self, app: &App, row: usize) {
        let Some(item) = self.shown.borrow().get(row).and_then(|at| self.history.borrow().items.get(*at).cloned()) else { return };
        let target = self.before.get();
        self.close(true);
        let put = match &item {
            Copied::Text(text) => clipboard::set_as_is(text),
            Copied::Picture(shot) => return self.put_picture(shot.clone(), target),
            Copied::Files(files) => shelf::copy(files),
        };
        self.paste(app, put, target);
    }

    /// Büyük resmi açmak onda bir saniyeyi bulur, arayüz beklemesin.
    fn put_picture(&self, shot: Arc<Shot>, target: HWND) {
        let target = target.0 as isize;
        catalog::worker(move || {
            let put = clipboard::set_picture(&shot);
            crate::on_app(move |app| app.clips.paste(app, put, HWND(target as *mut _)));
        });
    }

    fn paste(&self, app: &App, put: windows::core::Result<()>, target: HWND) {
        match put {
            Ok(()) => snippets::paste_into(&self.paste_timer, target, Kind::Clipboard),
            Err(e) => crate::cards::tell(app, tr("Yapıştırılamadı"), e.message()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Copied {
        Copied::Text(text.into())
    }

    fn picture(seed: u8, size: usize) -> Copied {
        let shot = Shot::of(&[seed; 16], 2, 2).unwrap();
        Copied::Picture(Arc::new(Shot { png: vec![0; size], ..shot }))
    }

    #[test]
    fn copying_again_moves_it_to_the_top() {
        let mut history = History::default();
        for item in [text("a"), picture(1, 5), text("b"), text("a"), picture(1, 5)] {
            history.add(item, false);
        }
        assert_eq!(history.items.len(), 3);
        assert!(same(&history.items[0], &picture(1, 5)) && same(&history.items[1], &text("a")));
        (0..200).for_each(|i| history.add(text(&i.to_string()), false));
        assert_eq!(history.items.len(), MOST);
    }

    #[test]
    fn old_pictures_make_room_but_texts_stay() {
        let mut history = History::default();
        history.add(picture(1, ROOM / 2 - 100), false);
        history.add(text("yazı"), false);
        history.add(picture(2, ROOM / 2 - 100), false);
        history.add(picture(3, ROOM / 2 - 100), false);
        assert_eq!(history.items.len(), 3);
        assert!(!history.items.iter().any(|i| same(i, &picture(1, 0))));
    }

    #[test]
    fn rows_say_what_they_hold_but_hide_passwords() {
        assert_eq!(describe(&text(" bir\n iki\n")), ("bir iki".into(), "2 satır".into()));
        assert!(!describe(&text("Gizli!Kelime9")).0.contains("Gizli"));
        assert_eq!(describe(&Copied::Files(vec!["C:\\x\\a.txt".into(), "C:\\b".into()])), ("a.txt".into(), "2 dosya".into()));
        assert_eq!(describe(&picture(1, 1)).1, "2 × 2");
    }
}
