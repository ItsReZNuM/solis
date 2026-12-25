//! Bardaki simgenin üstünde durunca pencerenin canlı görüntüsü.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};
use windows::Win32::Foundation::HWND;

use crate::switcher::{HEADER, Place, SIDE, Thumbnail, limit};
use crate::{App, Preview, apps, popup, with_app};

/// Fare simgeden karta geçerken aradaki boşlukta kart kapanmasın.
const LINGER: Duration = Duration::from_millis(220);
const PICTURE: f32 = 150.0;
const GAP: f32 = 6.0;

pub struct PreviewBox {
    pub ui: Preview,
    hwnd: HWND,
    source: Cell<Option<HWND>>,
    thumbnail: RefCell<Option<Thumbnail>>,
    leave_timer: Timer,
}

impl PreviewBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Preview::new()?;
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        ui.on_hovered(|on| {
            with_app(|app| if on { app.preview.leave_timer.stop() } else { app.preview.leave() });
        });
        // Kart kendi tıklamasının içindeyken gizlenmesin.
        ui.on_chosen(|| {
            crate::on_app(|app| {
                if let Some(hwnd) = app.preview.source.get() {
                    app.hide_tooltip();
                    app.make_way();
                    popup::focus(hwnd);
                }
            });
        });
        ui.on_closed(|| {
            crate::on_app(|app| {
                if app.preview.source.get().is_some_and(apps::close) {
                    app.hide_tooltip();
                }
            });
        });
        Ok(Self { ui, hwnd, source: Cell::default(), thumbnail: RefCell::default(), leave_timer: Timer::default() })
    }

    pub fn is_open(&self) -> bool {
        self.source.get().is_some()
    }

    /// Pencerenin görüntüsü alınamıyorsa yanlış döner ve kart açılmaz.
    pub fn show(&self, app: &App, source: HWND, center: f32) -> bool {
        self.leave_timer.stop();
        if self.source.get() == Some(source) {
            return true;
        }
        let scale = app.scale();
        let Some(thumbnail) = Thumbnail::of(self.hwnd, source, scale) else {
            self.close();
            return false;
        };
        let (width, height) = board(thumbnail.width, thumbnail.height);
        let (title, icon) = app.apps.describe(source);
        self.ui.set_name(title);
        self.ui.set_picture(icon);
        self.ui.set_board_width(width);
        self.ui.set_board_height(height);
        thumbnail.draw(Place { x: 0.0, y: 0.0, width, height }, scale);
        // Eskisi bırakılınca Windows onu hemen siler.
        self.thumbnail.replace(Some(thumbnail));
        self.source.set(Some(source));

        self.ui.window().set_size(slint::LogicalSize::new(width, height));
        let left = app.keep_inside(center - width / 2.0, width, GAP);
        let place = || popup::place(self.hwnd, app.bar.rect().left + (left * scale) as i32, app.beside_bar(height, GAP));
        place();
        popup::show_quietly(self.hwnd);
        if let Err(e) = self.ui.show() {
            crate::log(&format!("önizleme açılamadı: {e}"));
        }
        // İlk açılışta winit pencereyi kendi bildiği yere koyabilir.
        place();
        true
    }

    /// Fare simgeden ayrıldı; karta geçmediyse birazdan kapanır.
    pub fn leave(&self) {
        if self.is_open() {
            self.leave_timer.start(TimerMode::SingleShot, LINGER, || {
                // Barın "fare ayrıldı" haberi, kartın "fare geldi" haberinden sonra gelebilir.
                with_app(|app| if !app.preview.ui.get_has_hover() { app.preview.close() });
            });
        }
    }

    pub fn close(&self) {
        self.leave_timer.stop();
        if self.source.take().is_some() {
            self.thumbnail.take();
            let _ = self.ui.hide();
        }
    }

    /// Penceresi kapanmış ya da adı değişmişse kart da ona uyar.
    pub fn windows_changed(&self, app: &App) {
        let Some(source) = self.source.get() else { return };
        match app.apps.title_of(source) {
            Some(title) => self.ui.set_name(title),
            None => self.close(),
        }
    }
}

/// Görüntünün oranına uyan kartın eni ve boyu.
fn board(width: f32, height: f32) -> (f32, f32) {
    (PICTURE * limit(width, height).max(1.1) + 2.0 * SIDE, PICTURE + HEADER + SIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_follows_the_window_shape() {
        assert_eq!(board(1600.0, 1000.0), (260.0, 198.0));
        // Çok dar pencerede başlık sığsın, çok geniş olan ekranı kaplamasın.
        assert_eq!(board(300.0, 1000.0).0, 185.0);
        assert_eq!(board(3840.0, 1000.0).0, 350.0);
    }
}
