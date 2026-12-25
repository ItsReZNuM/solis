//! Pencerelerin simgelerini Slint görüntüsüne çevirir.

use std::ffi::c_void;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_CROPTOSQUARE, SIIGBF_ICONONLY};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PWSTR};

const SIZE_PX: i32 = 32;
/// Pencere simgelerinin arayüzdeki boyu.
pub const APP: f32 = 22.0;

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// Pencerenin simgesi ve `number`ı.
pub fn of_window(hwnd: HWND, store_app: bool) -> (Image, isize) {
    let own = window_icon(hwnd);
    // Mağaza uygulamalarının penceresi ortak bir çerçeveye ait, simgesi kimliğinden bulunur.
    let from_window = || own.and_then(pixels_of).map(Image::from_rgba8_premultiplied);
    let from_app = || app_id(hwnd).and_then(|id| shell_image(&format!("shell:AppsFolder\\{id}")));
    let from_exe = || exe_path(hwnd).and_then(|path| shell_image(&path));
    let image = if store_app { from_app().or_else(from_window) } else { from_window().or_else(from_app) };
    (fit(&image.or_else(from_exe).unwrap_or_default(), APP), own.map_or(0, |icon| icon.0 as isize))
}

/// Pencerenin verdiği simgenin numarası, vermiyorsa 0. Değişmediyse simgeyi
/// yeniden çizmeye gerek yoktur.
pub fn number(hwnd: HWND) -> isize {
    window_icon(hwnd).map_or(0, |icon| icon.0 as isize)
}

fn window_icon(hwnd: HWND) -> Option<HICON> {
    let ask = |which: u32| {
        let mut result = 0usize;
        // Yanıt vermeyen uygulama barı bekletmesin.
        let ok = unsafe {
            SendMessageTimeoutW(hwnd, WM_GETICON, WPARAM(which as usize), LPARAM(0), SMTO_ABORTIFHUNG, 60, Some(&mut result))
        };
        (ok.0 != 0 && result != 0).then_some(result)
    };
    let class = |index| Some(unsafe { GetClassLongPtrW(hwnd, index) }).filter(|icon| *icon != 0);
    ask(ICON_BIG)
        .or_else(|| class(GCLP_HICON))
        .or_else(|| ask(ICON_SMALL2))
        .or_else(|| class(GCLP_HICONSM))
        .map(|icon| HICON(icon as *mut c_void))
}

pub fn app_id(hwnd: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        id.filter(|id| !id.is_empty())
    }
}

/// Mağaza paketinden çalışan sürecin kimliği. Penceresi kendi kimliğini
/// söylemeyen uygulamalar (Claude gibi) için.
pub fn package_id(hwnd: HWND) -> Option<String> {
    package_of(crate::apps::process_of(hwnd))
}

pub fn package_of(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 256];
        let mut len = buffer.len() as u32;
        let result = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buffer.as_mut_ptr())));
        let _ = CloseHandle(process);
        (result.is_ok() && len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
    }
}

pub fn exe_path(hwnd: HWND) -> Option<String> {
    process_path(crate::apps::process_of(hwnd))
}

pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&buffer[..len as usize]))
    }
}

pub fn header(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // Satırlar yukarıdan aşağı.
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}

const BYTES: usize = (SIZE_PX * SIZE_PX * 4) as usize;

fn shell_image(name: &str) -> Option<Image> {
    shell_pixels(name, SIZE_PX).map(Image::from_rgba8_premultiplied)
}

/// Dosyanın veya `shell:` adının simgesi. Her iş parçacığından çağrılabilir.
/// Kabuğun verdiği görüntü zaten saydamlıkla çarpılmış BGRA'dır.
pub fn shell_pixels(name: &str, size: i32) -> Option<Pixels> {
    square(name, size, SIIGBF_ICONONLY)
}

/// Resim dosyasının ortasından kare bir küçük görüntü.
pub fn thumbnail(path: &str, size: i32) -> Option<Pixels> {
    square(path, size, SIIGBF_CROPTOSQUARE)
}

fn square(name: &str, size: i32, flags: SIIGBF) -> Option<Pixels> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(name), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: size, cy: size }, flags).ok()?;
        let dc = CreateCompatibleDC(None);
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let mut info = header(size, size);
        let rows = GetDIBits(dc, bitmap, 0, size as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        (rows == size).then(|| pixels_from(&pixels, size))
    }
}

/// Simge siyah ve beyaz zemine çizilir, aradaki fark saydamlığı verir. Böylece
/// saydamlık bilgisi olmayan eski simgeler de doğru çıkar.
pub fn pixels_of(icon: HICON) -> Option<Pixels> {
    let black = unsafe { draw_on(icon, 0x00)? };
    let white = unsafe { draw_on(icon, 0xff)? };
    let mut pixels = black;
    for (pixel, white) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(white.as_chunks::<4>().0) {
        pixel[3] = alpha([pixel[0], pixel[1], pixel[2]], [white[0], white[1], white[2]]);
    }
    pixels.iter().any(|b| *b != 0).then(|| pixels_from(&pixels, SIZE_PX))
}

fn alpha(on_black: [u8; 3], on_white: [u8; 3]) -> u8 {
    let see_through = (0..3).map(|i| on_white[i].saturating_sub(on_black[i])).max().unwrap_or(0);
    // Çarpılmış renk, saydamlıktan büyük olamaz.
    (255 - see_through).max(on_black.into_iter().max().unwrap_or(0))
}

unsafe fn draw_on(icon: HICON, background: u8) -> Option<Vec<u8>> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let pixels = CreateDIBSection(Some(dc), &header(SIZE_PX, SIZE_PX), DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            std::ptr::write_bytes(bits.cast::<u8>(), background, BYTES);
            let drawn = DrawIconEx(dc, 0, 0, icon, SIZE_PX, SIZE_PX, 0, None, DI_NORMAL);
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), BYTES).to_vec();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            drawn.ok().map(|()| pixels)
        });
        let _ = DeleteDC(dc);
        pixels
    }
}

/// Ekranda bu boyda duracak görüntü. Çizici küçültürken nokta atladığı için
/// kenarlar tırtıklı olmasın diye küçültme burada, alan ortalamasıyla yapılır.
/// Kare olmayan görüntünün ortası alınır. Büyütme yapılmaz.
pub fn fit(image: &Image, size: f32) -> Image {
    let size = (size * scale()).round() as u32;
    match image.to_rgba8_premultiplied() {
        Some(pixels) if pixels.width().min(pixels.height()) > size && size > 0 => Image::from_rgba8_premultiplied(shrink(&pixels, size)),
        _ => image.clone(),
    }
}

/// En çok dört küçük simge, tek bir uygulama simgesi boyunda.
pub fn group(icons: &[Image]) -> Image {
    let scale = scale();
    let side = (APP * scale).round() as u32;
    let small = (if icons.len() == 1 { 14.0 } else { 10.0 } * scale).round() as u32;
    let mut whole = Pixels::new(side, side);
    for (i, icon) in icons.iter().take(4).enumerate() {
        let Some(pixels) = icon.to_rgba8_premultiplied().filter(|p| p.width().min(p.height()) >= small) else { continue };
        let pixels = shrink(&pixels, small);
        let end = side - small;
        let (left, top) = match (icons.len(), i) {
            (1, _) => (end / 2, end / 2),
            (2, i) => (end * i as u32, end / 2),
            (_, i) => (end * (i as u32 % 2), end * (i as u32 / 2)),
        };
        for y in 0..small {
            let to = ((top + y) * side + left) as usize;
            let from = (y * small) as usize;
            whole.make_mut_slice()[to..to + small as usize].copy_from_slice(&pixels.as_slice()[from..from + small as usize]);
        }
    }
    Image::from_rgba8_premultiplied(whole)
}

fn scale() -> f32 {
    crate::appbar::primary_monitor().map_or(1.0, |(_, dpi)| dpi as f32 / 96.0)
}

fn shrink(from: &Pixels, size: u32) -> Pixels {
    let (width, height) = (from.width(), from.height());
    let side = width.min(height);
    let (left, top) = ((width - side) / 2, (height - side) / 2);
    let step = side as f32 / size as f32;
    // Hedef noktanın kapladığı kaynak noktalar ve payları.
    let spans: Vec<Vec<(u32, f32)>> = (0..size)
        .map(|i| {
            let (start, end) = (i as f32 * step, ((i + 1) as f32 * step).min(side as f32));
            (start as u32..end.ceil() as u32).map(|p| (p, end.min(p as f32 + 1.0) - start.max(p as f32))).collect()
        })
        .collect();
    let source = from.as_slice();
    let mut to = Pixels::new(size, size);
    for (at, pixel) in to.make_mut_slice().iter_mut().enumerate() {
        let mut sum = [0f32; 4];
        let mut weight = 0f32;
        for (y, share_y) in &spans[at / size as usize] {
            for (x, share_x) in &spans[at % size as usize] {
                let p = source[((top + y) * width + left + x) as usize];
                let share = share_x * share_y;
                weight += share;
                for (total, value) in sum.iter_mut().zip([p.r, p.g, p.b, p.a]) {
                    *total += value as f32 * share;
                }
            }
        }
        let [r, g, b, a] = sum.map(|v| (v / weight).round() as u8);
        *pixel = Rgba8Pixel { r, g, b, a };
    }
    to
}

fn pixels_from(bgra: &[u8], size: i32) -> Pixels {
    let mut buffer = Pixels::new(size as u32, size as u32);
    for (to, from) in buffer.make_mut_slice().iter_mut().zip(bgra.as_chunks::<4>().0) {
        *to = Rgba8Pixel { r: from[2], g: from[1], b: from[0], a: from[3] };
    }
    buffer
}

#[cfg(test)]
mod tests {
    use super::{Pixels, Rgba8Pixel, alpha, shrink};

    #[test]
    fn shrinking_averages_and_crops_the_middle() {
        let mut wide = Pixels::new(8, 4);
        for (i, p) in wide.make_mut_slice().iter_mut().enumerate() {
            let inside = (2..6).contains(&(i % 8));
            *p = Rgba8Pixel { r: if i % 2 == 0 { 200 } else { 100 }, g: if inside { 0 } else { 255 }, b: 9, a: 255 };
        }
        let small = shrink(&wide, 2);
        assert_eq!((small.width(), small.height()), (2, 2));
        assert!(small.as_slice().iter().all(|p| *p == Rgba8Pixel { r: 150, g: 0, b: 9, a: 255 }));
        assert_eq!(shrink(&wide, 3).as_slice()[4].b, 9);
    }

    #[test]
    fn alpha_comes_from_the_difference_between_backgrounds() {
        assert_eq!(alpha([0, 0, 0], [255, 255, 255]), 0);
        assert_eq!(alpha([10, 200, 30], [10, 200, 30]), 255);
        assert_eq!(alpha([64, 0, 0], [191, 127, 127]), 128);
    }
}
