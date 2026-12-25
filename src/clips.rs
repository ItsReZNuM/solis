//! Kopyalama geçmişi: yazılar, resimler ve dosyalar. Yalnızca bellekte durur,
//! internete hiç çıkmaz; Solis kapanınca silinir. Sabitlenenler kalır, onları
//! `pins` şifreleyip diske yazar. Win+V ile açılır, seçilen o an yazılan
//! pencereye yapıştırılır.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, Image, ModelRc, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::HWND;

use crate::lang::tr;
use crate::clipboard::{self, Copied};
use crate::matching::fold;
use crate::shot::Shot;
use crate::widgets::Kind;
use crate::{App, ClipRow, Clips, catalog, pins, popup, shelf, snippets, with_app};

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 580.0;
const GAP: f32 = 8.0;
const FADE: Duration = Duration::from_millis(210);
/// Bu kadar kopya hatırlanır.
const MOST: usize = 60;
/// Resimlerin toplamı, bayt. Dolunca en eskisi unutulur.
const ROOM: usize = 24 << 20;
/// En çok bu kadar kopya sabitlenir; resimleri ayrıca `ROOM` kadar yer tutabilir.
const MOST_PINS: usize = 50;
/// Satırların boyu ve arası. Resimler büyük görünür.
const LINE: f32 = 58.0;
const PICTURE: f32 = 128.0;
const BETWEEN: f32 = 6.0;

struct Entry {
    item: Copied,
    /// Sabitlendiyse dosyasının numarası.
    pin: Option<u64>,
}

/// Sabitlenenler başta, en son sabitlenen en önde; ardından en yeniden eskiye kopyalar.
#[derive(Default)]
struct History {
    items: Vec<Entry>,
}

impl History {
    /// Yeniden kopyalanan başa geçer, iki kez durmaz. `late`: ondan sonra
    /// kopyalanan daha önce geldi, onun arkasına girer.
    fn add(&mut self, new: Copied, late: bool) {
        if self.items.iter().any(|old| old.pin.is_some() && same(&old.item, &new)) {
            return;
        }
        self.items.retain(|old| !same(&old.item, &new));
        self.put(new, late as usize);
        self.items.truncate(self.pinned() + MOST);
        let mut room = ROOM;
        self.items.retain(|entry| {
            let left = room.checked_sub(if entry.pin.is_some() { 0 } else { weight(&entry.item) });
            room = left.unwrap_or(room);
            left.is_some()
        });
    }

    fn pinned(&self) -> usize {
        self.items.iter().filter(|entry| entry.pin.is_some()).count()
    }

    /// Sabitlenmemiş olarak, onların `place`. sırasına koyar.
    fn put(&mut self, item: Copied, place: usize) {
        let at = (self.pinned() + place).min(self.items.len());
        self.items.insert(at, Entry { item, pin: None });
    }

    fn can_pin(&self, item: &Copied) -> bool {
        let pins = self.items.iter().filter(|entry| entry.pin.is_some());
        self.pinned() < MOST_PINS && weight(item) + pins.map(|entry| weight(&entry.item)).sum::<usize>() <= ROOM
    }

    /// Diskten gelenleri ekler. Onlar okunurken kopyalanan ya da sabitlenen iki kez durmaz.
    fn restore(&mut self, pins: Vec<(u64, Copied)>) {
        for (id, item) in pins {
            if self.items.iter().any(|old| old.pin.is_some() && same(&old.item, &item)) {
                continue;
            }
            self.items.retain(|old| !same(&old.item, &item));
            self.items.insert(self.pinned(), Entry { item, pin: Some(id) });
        }
    }
}

/// Resmin bellekte tuttuğu yer. Ötekiler sayılmaz.
fn weight(item: &Copied) -> usize {
    if let Copied::Picture(shot) = item { shot.weight() } else { 0 }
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

/// Sabitlenenler diskten geldi mi?
#[derive(Clone, Copy, Default, PartialEq)]
enum Recall {
    #[default]
    Not,
    Reading,
    Done,
}

pub struct ClipsBox {
    pub ui: Clips,
    hwnd: HWND,
    history: RefCell<History>,
    /// Sabitlenenlerin klasörü.
    pins: PathBuf,
    recall: Cell<Recall>,
    /// Geçmişin kaçıncı kez unutulduğu; yarıda kalan bir okuma sonradan karışmasın.
    turn: Cell<u32>,
    /// Ekrandaki satırların geçmişteki sırası.
    shown: RefCell<Vec<usize>>,
    rows: Rc<VecModel<ClipRow>>,
    before: Cell<HWND>,
    timer: Timer,
    paste_timer: Timer,
}

impl ClipsBox {
    pub async fn new(dir: &Path) -> Result<Self, Box<dyn Error>> {
        let ui = Clips::new()?;
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        popup::on_leave(hwnd, || _ = with_app(|app| app.clips.close(false)));
        ui.on_edited(|_| _ = with_app(|app| app.clips.refresh(true)));
        ui.on_chosen(|row| crate::on_app(move |app| app.clips.chosen(app, row as usize)));
        ui.on_removed(|row| _ = with_app(|app| app.clips.remove(row as usize)));
        ui.on_pin(|row| with_app(|app| app.clips.pin(app, row as usize)).unwrap_or(row));
        ui.on_cleared(|| {
            with_app(|app| {
                app.clips.history.borrow_mut().items.retain(|entry| entry.pin.is_some());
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
            pins: dir.join("sabitler"),
            recall: Cell::default(),
            turn: Cell::default(),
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

    /// Sabitlenenleri diskten getirir. Resimleri açmak sürer, arayüz beklemesin.
    pub fn recall(&self) {
        if self.recall.get() != Recall::Not {
            return;
        }
        self.recall.set(Recall::Reading);
        let (dir, turn) = (self.pins.clone(), self.turn.get());
        catalog::worker(move || {
            let pins = pins::load(&dir);
            crate::on_app(move |app| {
                // O arada ayar kapatılmış olabilir.
                if app.clips.turn.get() != turn {
                    return;
                }
                app.clips.recall.set(Recall::Done);
                app.clips.history.borrow_mut().restore(pins);
                if app.clips.is_open() {
                    app.clips.refresh(true);
                }
            });
        });
    }

    /// Ayar kapatıldı: hatırlananlar bellekten silinir, sabitlenenler diskte bekler.
    pub fn forget(&self) {
        self.recall.set(Recall::Not);
        self.turn.set(self.turn.get() + 1);
        self.close(false);
        self.shown.take();
        self.history.borrow_mut().items.clear();
        self.rows.set_vec(Vec::new());
    }

    pub fn toggle(&self, app: &App) {
        if self.is_open() { self.close(true) } else { self.open(app) }
    }

    fn open(&self, app: &App) {
        self.timer.stop();
        app.close_popups();
        let center = app.board.center_of(Kind::Clipboard).or_else(|| app.board.center_of(Kind::Copied)).unwrap_or(app.bar_length() / 2.0);
        let spot = app.beside(center, fit!(app, self.ui, (WIDTH, HEIGHT), GAP), GAP);
        // Önceki arama kalmışsa yeni kopyalar süzülüp görünmezdi.
        self.ui.set_query("".into());
        self.refresh(true);
        self.ui.set_at_top(spot.from_top);
        popup::place(self.hwnd, spot.x, spot.y);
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
        for (i, Entry { item, pin }) in history.items.iter().enumerate() {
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
            rows.push(ClipRow { y, height, picture, glyph: glyph.into(), text: text.into(), detail: detail.into(), pinned: pin.is_some() });
            y += height + BETWEEN;
        }
        self.ui.set_full((y - BETWEEN).max(0.0));
        let last = rows.len().saturating_sub(1) as i32;
        self.ui.set_clearable(history.items.iter().any(|entry| entry.pin.is_none()));
        // Win+V ile Enter hep son kopyalananı yapıştırır, sabitlenenler önünde dursa da.
        let first = if query.is_empty() && history.pinned() < rows.len() { history.pinned() as i32 } else { 0 };
        self.ui.set_selected(if rewind { first } else { self.ui.get_selected() }.clamp(0, last));
        self.shown.replace(shown);
        self.rows.set_vec(rows);
    }

    fn remove(&self, row: usize) {
        let Some(at) = self.shown.borrow().get(row).copied() else { return };
        let Some(pin) = self.history.borrow().items.get(at).map(|entry| entry.pin) else { return };
        if pin.is_none_or(|id| self.unsave(id)) {
            self.history.borrow_mut().items.remove(at);
            self.refresh(false);
        }
    }

    /// Sabitlenenin dosyasını siler. Silinemezse satır da kalır, yoksa sonra geri gelirdi.
    fn unsave(&self, id: u64) -> bool {
        let gone = pins::remove(&self.pins, id);
        if let Err(e) = &gone {
            crate::log(&format!("sabitlenen kopya silinemedi: {e}"));
        }
        gone.is_ok()
    }

    /// Satırı sabitler ya da bırakır; yeni sırasını döndürür.
    fn pin(&self, app: &App, row: usize) -> i32 {
        let Some(at) = self.shown.borrow().get(row).copied() else { return row as i32 };
        let found = self.history.borrow().items.get(at).map(|entry| (entry.item.clone(), entry.pin));
        // Eskiler daha okunurken sabitlenen, onlarla çakışabilirdi.
        let Some((item, pin)) = found.filter(|_| self.recall.get() == Recall::Done) else { return row as i32 };
        let to = if let Some(id) = pin {
            if !self.unsave(id) {
                return row as i32;
            }
            let mut history = self.history.borrow_mut();
            history.items.remove(at);
            history.put(item, 0);
            history.pinned()
        } else {
            let refused = |why: String| {
                crate::cards::tell(app, tr("Sabitlenemedi"), why);
                row as i32
            };
            if matches!(&item, Copied::Text(text) if clipboard::looks_secret(text)) {
                return refused(tr("Parolaya benzeyen yazılar diske kaydedilmez").into());
            }
            if !self.history.borrow().can_pin(&item) {
                return refused(tr("Sabitlenenlere ayrılan yer doldu").into());
            }
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64);
            // Saat geri alınmış olsa da en son sabitlenen başta kalsın.
            let id = self.history.borrow().items.iter().filter_map(|entry| entry.pin).max().map_or(now, |last| now.max(last + 1));
            if let Err(e) = pins::save(&self.pins, id, &item) {
                return refused(e.to_string());
            }
            let mut history = self.history.borrow_mut();
            history.items.remove(at);
            history.items.insert(0, Entry { item, pin: Some(id) });
            0
        };
        self.refresh(false);
        self.shown.borrow().iter().position(|at| *at == to).unwrap_or(row) as i32
    }

    fn chosen(&self, app: &App, row: usize) {
        let Some(item) = self.shown.borrow().get(row).and_then(|at| self.history.borrow().items.get(*at).map(|entry| entry.item.clone())) else { return };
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
        assert!(same(&history.items[0].item, &picture(1, 5)) && same(&history.items[1].item, &text("a")));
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
        assert!(!history.items.iter().any(|i| same(&i.item, &picture(1, 0))));
    }

    #[test]
    fn pinned_copies_stay_on_top_and_are_never_pushed_out() {
        let mut history = History::default();
        history.add(text("eski"), false);
        history.add(text("b"), false);
        history.restore(vec![(9, picture(1, 0)), (4, text("eski"))]);
        let pins = |history: &History| history.items.iter().map(|entry| entry.pin).collect::<Vec<_>>();
        assert_eq!(pins(&history), [Some(9), Some(4), None]);
        // Sabitlenen yeniden kopyalanınca ikinci kez girmez.
        history.add(text("eski"), false);
        assert_eq!(pins(&history), [Some(9), Some(4), None]);
        (0..200).for_each(|i| history.add(text(&i.to_string()), false));
        history.add(picture(2, ROOM - 100), false);
        history.add(text("geç"), true);
        assert_eq!(pins(&history)[..3], [Some(9), Some(4), None]);
        assert!(same(&history.items[2].item, &picture(2, 0)) && same(&history.items[3].item, &text("geç")));
        assert_eq!(history.items.len(), 2 + MOST);
        assert!(history.can_pin(&text("c")) && !history.can_pin(&picture(3, ROOM)));
        history.restore((10..10 + MOST_PINS as u64).map(|i| (i, text(&format!("p{i}")))).collect());
        assert!(!history.can_pin(&text("c")));
    }

    #[test]
    fn rows_say_what_they_hold_but_hide_passwords() {
        assert_eq!(describe(&text(" bir\n iki\n")), ("bir iki".into(), "2 satır".into()));
        assert!(!describe(&text("Gizli!Kelime9")).0.contains("Gizli"));
        assert_eq!(describe(&Copied::Files(vec!["C:\\x\\a.txt".into(), "C:\\b".into()])), ("a.txt".into(), "2 dosya".into()));
        assert_eq!(describe(&picture(1, 1)).1, "2 × 2");
    }
}
