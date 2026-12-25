//! Cam tema: açılan pencerenin arkasındaki ekran bulanıklaştırılıp zemin olur.
//!
//! Pencerelerimiz saydamlığını kendisi çizdiği için Windows'un hazır bulanıklığı
//! yuvarlak köşelere ve açılış hareketine uymuyor. Onun yerine pencere açılırken
//! ekrana bir kez bakılır; açık durdukça iş yapmaz, kapanınca görüntü bırakılır.
//! Görüntü yalnızca bellekte durur.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use crate::Theme;
use crate::geometry::Rect;
use crate::lens;

/// Bulanık görüntünün bir hücresi ekranda bu kadar nokta tutar.
const CELL: usize = 8;
/// Hücre cinsinden; üç geçişte yaklaşık 28 noktalık yumuşaklık verir.
const RADIUS: usize = 3;
/// Ekrana verilen görüntü yarı boydadır. Bulanık olduğu için fark edilmez.
const HALF: usize = 2;
/// Arka arkaya açılan pencereler aynı görüntüyü kullanır, ama sonsuza kadar değil.
const FRESH: Duration = Duration::from_secs(60);

/// Küçültülüp bulanıklaştırılmış ekran, renk başına 0 ile 255 arası.
#[derive(Clone)]
pub struct Soft {
    cells: Vec<[f32; 3]>,
    columns: usize,
    rows: usize,
    /// Ekrandaki yeri, fiziksel piksel.
    area: Rect,
}

struct Taken {
    soft: Soft,
    image: Image,
    at: Instant,
}

/// Pencerenin zeminine verilen görüntü ve pencereye göre yeri, mantıksal piksel.
#[derive(Default)]
struct View {
    image: Image,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

struct Pane {
    hwnd: HWND,
    corner: Cell<(i32, i32)>,
    show: Box<dyn Fn(View)>,
    scale: Box<dyn Fn() -> f32>,
}

#[derive(Default)]
struct State {
    /// Cam tema seçiliyse açık mı koyu mu olduğu.
    light: Cell<Option<bool>>,
    panes: RefCell<Vec<Pane>>,
    taken: RefCell<Option<Taken>>,
    wallpaper: RefCell<Option<Soft>>,
}

thread_local! {
    static STATE: State = State::default();
}

/// Bundan sonra pencere her yerleştirildiğinde arkası ona verilir.
pub fn watch<T: ComponentHandle + 'static>(hwnd: HWND, ui: &T)
where
    for<'a> Theme<'a>: slint::Global<'a, T>,
{
    let (weak, own) = (ui.as_weak(), ui.as_weak());
    let show = move |view: View| {
        if let Some(ui) = weak.upgrade() {
            give(ui.global::<Theme>(), view);
        }
    };
    let scale = move || own.upgrade().map_or(1.0, |ui| ui.window().scale_factor());
    STATE.with(|s| s.panes.borrow_mut().push(Pane { hwnd, corner: Cell::default(), show: Box::new(show), scale: Box::new(scale) }));
}

fn give(theme: Theme<'_>, view: View) {
    theme.set_behind(view.image);
    theme.set_behind_x(view.x);
    theme.set_behind_y(view.y);
    theme.set_behind_width(view.width);
    theme.set_behind_height(view.height);
}

/// Pencere birazdan (`x`, `y`) noktasında görünecek ya da oraya taşınıyor.
pub fn placed(hwnd: HWND, x: i32, y: i32) {
    STATE.with(|s| {
        let Some(light) = s.light.get() else { return };
        let panes = s.panes.borrow();
        let Some(pane) = panes.iter().find(|p| p.hwnd == hwnd) else { return };
        pane.corner.set((x, y));
        let screen = lens::monitor_at(POINT { x, y });
        // Başka bir penceremiz açıkken yeniden bakılırsa onun da resmi çıkardı.
        let usable = s.taken.borrow().as_ref().is_some_and(|t| t.soft.area == screen && t.at.elapsed() < FRESH);
        let others = panes.iter().any(|p| visible(p.hwnd));
        // Yalnızca yeri değişen açık pencere kendi resmini zemini yapmasın.
        if !(usable && others) && !visible(hwnd) {
            let taken = lens::grab(screen).map(|bgra| {
                let soft = Soft::of(bgra.as_chunks::<4>().0, screen);
                Taken { image: soft.picture(screen, light), soft, at: Instant::now() }
            });
            s.taken.replace(taken);
        }
        s.dress(pane);
    });
}

/// Gizlenen pencerenin görüntüsü bırakılır. Pencerenin kendi mesajının içinden
/// çağrıldığı için iş sıraya konur.
pub fn hidden(hwnd: HWND) {
    if !STATE.with(|s| s.light.get().is_some() && s.panes.borrow().iter().any(|p| p.hwnd == hwnd)) {
        return;
    }
    let window = hwnd.0 as isize;
    crate::on_ui(move || {
        STATE.with(|s| {
            let panes = s.panes.borrow();
            let gone = panes.iter().find(|p| p.hwnd.0 as isize == window && !visible(p.hwnd));
            if let Some(pane) = gone {
                (pane.show)(View::default());
            }
            if !panes.iter().any(|p| visible(p.hwnd)) {
                s.taken.take();
            }
        });
    });
}

/// Tema değişti. `light`: cam tema seçiliyse açık mı?
pub fn set(light: Option<bool>) {
    STATE.with(|s| {
        if s.light.replace(light) == light {
            return;
        }
        let Some(light) = light else {
            s.taken.take();
            s.wallpaper.take();
            return s.panes.borrow().iter().for_each(|p| (p.show)(View::default()));
        };
        if let Some(taken) = &mut *s.taken.borrow_mut() {
            taken.image = taken.soft.picture(taken.soft.area, light);
        }
        s.panes.borrow().iter().filter(|p| visible(p.hwnd)).for_each(|p| s.dress(p));
    });
}

pub fn set_wallpaper(soft: Option<Soft>) {
    STATE.with(|s| {
        if s.light.get().is_none() {
            return;
        }
        s.wallpaper.replace(soft);
        if s.taken.borrow().is_none() {
            s.panes.borrow().iter().filter(|p| visible(p.hwnd)).for_each(|p| s.dress(p));
        }
    });
}

/// Ekran düzeni duvar kağıdına bakıldıktan sonra değişti mi?
pub fn outgrown() -> bool {
    STATE.with(|s| s.wallpaper.borrow().as_ref().is_some_and(|w| w.area != lens::all_screens()))
}

/// Barın arkasında hep duvar kağıdı vardır, pencereler onun yerine giremez.
pub fn under_bar(theme: Theme<'_>, rect: Rect, scale: f32) {
    let view = STATE.with(|s| {
        let light = s.light.get()?;
        let wallpaper = s.wallpaper.borrow();
        Some(View {
            image: wallpaper.as_ref()?.picture(rect, light),
            width: (rect.right - rect.left) as f32 / scale,
            height: (rect.bottom - rect.top) as f32 / scale,
            ..Default::default()
        })
    });
    give(theme, view.unwrap_or_default());
}

fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) }.as_bool()
}

impl State {
    fn dress(&self, pane: &Pane) {
        let (x, y) = pane.corner.get();
        let screen = lens::monitor_at(POINT { x, y });
        let taken = self.taken.borrow();
        let taken = taken.as_ref().filter(|t| t.soft.area == screen);
        let wallpaper = self.wallpaper.borrow();
        // Pencere açıkken cam temaya geçildiyse ekrana bakmak pencerenin kendisini de çekerdi.
        let (image, area) = match (taken, &*wallpaper, self.light.get()) {
            (Some(taken), ..) => (taken.image.clone(), taken.soft.area),
            (None, Some(soft), Some(light)) => (soft.picture(soft.area, light), soft.area),
            _ => return (pane.show)(View::default()),
        };
        let scale = (pane.scale)();
        (pane.show)(View {
            image,
            x: (area.left - x) as f32 / scale,
            y: (area.top - y) as f32 / scale,
            width: (area.right - area.left) as f32 / scale,
            height: (area.bottom - area.top) as f32 / scale,
        });
    }
}

impl Soft {
    /// `pixels` mavi, yeşil, kırmızı sırasıyla `area` boyunda.
    pub fn of(pixels: &[[u8; 4]], area: Rect) -> Self {
        let width = (area.right - area.left).max(1) as usize;
        let height = pixels.len() / width;
        let (columns, rows) = (width.div_ceil(CELL), height.div_ceil(CELL));
        let mut cells = Vec::with_capacity(columns * rows);
        for band in pixels.chunks(width * CELL) {
            let mut sums = vec![[0u32; 4]; columns];
            for row in band.chunks(width) {
                for (sum, block) in sums.iter_mut().zip(row.chunks(CELL)) {
                    for &[b, g, r, _] in block {
                        sum[0] += r as u32;
                        sum[1] += g as u32;
                        sum[2] += b as u32;
                    }
                    sum[3] += block.len() as u32;
                }
            }
            cells.extend(sums.iter().map(|&[r, g, b, count]| [r, g, b].map(|v| v as f32 / count.max(1) as f32)));
        }
        let mut soft = Self { cells, columns, rows, area };
        for _ in 0..3 {
            soft.smooth(columns, rows, 1, columns);
            soft.smooth(rows, columns, columns, 1);
        }
        soft
    }

    /// `count` tane çizgiyi `length` boyunca ortalar. Kenarda son hücre sürer.
    fn smooth(&mut self, length: usize, count: usize, step: usize, next: usize) {
        let mut line = vec![[0f32; 3]; length];
        for start in (0..count).map(|i| i * next) {
            for (i, to) in line.iter_mut().enumerate() {
                *to = self.cells[start + i * step];
            }
            let last = length - 1;
            for i in 0..length {
                let mut sum = [0f32; 3];
                for j in 0..=2 * RADIUS {
                    let from = line[(i + j).saturating_sub(RADIUS).min(last)];
                    (0..3).for_each(|c| sum[c] += from[c]);
                }
                self.cells[start + i * step] = sum.map(|v| v / (2 * RADIUS + 1) as f32);
            }
        }
    }

    /// Ekranın `part` parçası, yarı boyda ve temaya göre yumuşatılmış renklerle.
    fn picture(&self, part: Rect, light: bool) -> Image {
        let cells: Vec<[f32; 3]> = self.cells.iter().map(|c| calm(*c, light)).collect();
        let size = |from: i32, to: i32| ((to - from).max(1) as usize).div_ceil(HALF);
        let (width, height) = (size(part.left, part.right), size(part.top, part.bottom));
        // Hedef noktanın ortasının iki yanındaki hücreler ve ikincinin payı.
        let spots = |count: usize, offset: i32, cells: usize| -> Vec<(usize, usize, f32)> {
            (0..count)
                .map(|i| {
                    let at = (offset as f32 + (i as f32 + 0.5) * HALF as f32) / CELL as f32 - 0.5;
                    let at = at.clamp(0.0, (cells - 1) as f32);
                    (at as usize, (at as usize + 1).min(cells - 1), at.fract())
                })
                .collect()
        };
        let across = spots(width, part.left - self.area.left, self.columns);
        let down = spots(height, part.top - self.area.top, self.rows);
        let mix = |a: [f32; 3], b: [f32; 3], share: f32| [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * share);
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width as u32, height as u32);
        for (y, (row, (top, bottom, share))) in pixels.make_mut_slice().chunks_mut(width).zip(down).enumerate() {
            let line: Vec<[f32; 3]> = (0..self.columns).map(|x| mix(cells[top * self.columns + x], cells[bottom * self.columns + x], share)).collect();
            for (x, (to, &(left, right, share))) in row.iter_mut().zip(&across).enumerate() {
                // Yavaş geçişlerde renk basamakları görünmesin diye hafif bir pütür.
                let grain = GRAIN[y % 4][x % 4];
                let [r, g, b] = mix(line[left], line[right], share).map(|v| (v + grain) as u8);
                *to = Rgb8Pixel { r, g, b };
            }
        }
        Image::from_rgb8(pixels)
    }
}

const GRAIN: [[f32; 4]; 4] =
    [[0.03, 0.53, 0.16, 0.66], [0.78, 0.28, 0.91, 0.41], [0.22, 0.72, 0.09, 0.59], [0.97, 0.47, 0.84, 0.34]];

/// Renkleri biraz canlandırır, parlaklığı yazının okunacağı aralığa çeker:
/// koyu temada beyaz bir pencere, açık temada siyah bir pencere yazıyı boğmasın.
fn calm(color: [f32; 3], light: bool) -> [f32; 3] {
    let bright = 0.21 * color[0] + 0.72 * color[1] + 0.07 * color[2];
    let press = |v: f32, most: f32| most * (1.0 - (-v / (most * 0.75)).exp());
    let to = if light { 255.0 - press(255.0 - bright, 90.0) } else { 6.0 + press(bright, 105.0) };
    // Koyuyken renk payı parlaklıkla birlikte küçülür, açıkken büyümez.
    let vivid = 1.2 * (to / bright.max(1.0)).min(1.0) * if light { 0.6 } else { 1.0 };
    color.map(|v| (to + (v - bright) * vivid).clamp(0.0, 254.0))
}

/// Zeminin üstündeki tema renginin payı. `solid`: ayardaki doluluk, yüzde.
pub fn veil(solid: u32) -> f32 {
    0.14 + 0.28 * solid as f32 / 100.0
}

/// Resim galerisi için örnek bir ekran.
#[cfg(test)]
pub fn sample(theme: &Theme<'_>, area: Rect, light: bool) {
    let (width, height) = ((area.right - area.left) as usize, (area.bottom - area.top) as usize);
    let pixels: Vec<[u8; 4]> = (0..width * height)
        .map(|i| {
            let (x, y) = (i % width, i / width);
            let window = (500..800).contains(&x) && (60..420).contains(&y);
            if window { [250, 250, 250, 0] } else { [(90 + x * 160 / width) as u8, (150 - y * 100 / height) as u8, (30 + (x / 3 + y / 2) % 220) as u8, 0] }
        })
        .collect();
    theme.set_behind(Soft::of(&pixels, area).picture(area, light));
    theme.set_behind_width(width as f32);
    theme.set_behind_height(height as f32);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MIN_SOLID;
    use crate::palette::{Tone, contrast};
    use crate::themes::Theme;

    const AREA: Rect = Rect { left: 100, top: 50, right: 420, bottom: 210 };

    fn screen(color: impl Fn(usize, usize) -> [u8; 3]) -> Soft {
        let pixels: Vec<[u8; 4]> = (0..320 * 160).map(|i| color(i % 320, i / 320)).map(|[r, g, b]| [b, g, r, 0]).collect();
        Soft::of(&pixels, AREA)
    }

    #[test]
    fn text_stays_readable_over_any_window() {
        for (theme, text) in [(Theme::Glass, [242, 243, 247]), (Theme::GlassLight, [26, 27, 32])] {
            for tone in [Tone::default(), Tone { h: 0.15, accent_s: 0.85, surface_s: 0.16 }] {
                let colors = theme.colors(tone, false);
                for back in [[255; 3], [0; 3], [255, 230, 0], [0, 60, 255], [255, 0, 0], [0, 255, 120], [128; 3]] {
                    let behind = calm(back.map(|v: i32| v as f32), colors.light);
                    for (solid, least) in [(100, 7.0), (MIN_SOLID, 4.5)] {
                        let veil = veil(solid);
                        let seen = [0, 1, 2].map(|c| (behind[c] * (1.0 - veil) + colors.panel[c] as f32 * veil) as u8);
                        let got = contrast(text, seen);
                        assert!(got > least, "{theme:?} {back:?} %{solid}: {got}");
                    }
                }
            }
        }
    }

    #[test]
    fn sharp_edges_disappear_but_sides_stay() {
        let soft = screen(|x, _| if x < 160 { [0; 3] } else { [255; 3] });
        let row = &soft.cells[soft.columns * 10..soft.columns * 11];
        assert!(row[0][0] < 1.0 && row[soft.columns - 1][0] > 254.0);
        assert!(row.windows(2).all(|w| w[1][0] >= w[0][0] - 0.01 && w[1][0] - w[0][0] < 50.0));
    }

    #[test]
    fn a_part_is_cut_from_its_own_place() {
        let soft = screen(|x, _| if x < 160 { [0; 3] } else { [255; 3] });
        let brightness = |left| {
            let part = Rect { left, top: 60, right: left + 41, bottom: 101 };
            let picture = soft.picture(part, false).to_rgb8().unwrap();
            assert_eq!((picture.width(), picture.height()), (21, 21));
            picture.as_slice()[0].r
        };
        assert!(brightness(110) < 10 && brightness(370) > 90);
        // Ekranın dışına taşan yer en yakın kenarın rengini sürdürür.
        assert!(brightness(600) > 90 && brightness(-300) < 10);
    }

    /// Elle çalıştırılır: tam ekranda ne kadar sürdüğünü yazar.
    #[test]
    #[ignore]
    fn print_how_long_a_screen_takes() {
        let area = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let mut bgra = vec![];
        for _ in 0..4 {
            let start = Instant::now();
            bgra = lens::grab(area).unwrap();
            println!("SURE|ekrana bakmak|{:?}", start.elapsed());
        }
        let start = Instant::now();
        let soft = Soft::of(bgra.as_chunks::<4>().0, area);
        println!("SURE|bulanıklık|{:?}", start.elapsed());
        let start = Instant::now();
        let picture = soft.picture(area, false);
        println!("SURE|resim|{:?} {:?}", start.elapsed(), picture.size());
    }
}
