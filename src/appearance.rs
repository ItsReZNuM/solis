//! Duvar kağıdına uyan renkler. Önce masaüstünün gerçekten çizdiği görüntüye
//! bakılır; hareketli duvar kağıdı programları Windows'un kaydında görünmez.

use std::ffi::c_void;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::icon;
use crate::palette::{self, Tone};

/// Renk için her 16 noktadan biri yeter.
const STEP: usize = 16;

/// Yavaş olabilir, arayüz iş parçacığında çağrılmaz.
pub fn from_wallpaper() -> Option<Tone> {
    unsafe { desktop() }.map(palette::from_pixels).or_else(from_file)
}

/// Masaüstünün simgelerin arkasında kalan penceresinin görüntüsü.
unsafe fn desktop() -> Option<Vec<[u8; 3]>> {
    unsafe {
        let desktop = FindWindowW(w!("Progman"), None).ok()?;
        let behind = FindWindowExW(Some(desktop), None, w!("WorkerW"), None).unwrap_or(desktop);
        let mut rect = RECT::default();
        GetClientRect(behind, &mut rect).ok()?;
        let (width, height) = (rect.right, rect.bottom);
        if width <= 0 || height <= 0 {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let pixels = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            let drawn = PrintWindow(behind, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
            let _ = GdiFlush();
            let all = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), width as usize * height as usize);
            let pixels: Vec<[u8; 3]> = all
                .chunks(width as usize)
                .step_by(STEP)
                .flat_map(|row| row.iter().step_by(STEP))
                .map(|&[b, g, r, _]| [r, g, b])
                .collect();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            // Simsiyah görüntü, pencerenin çizmediği anlamına gelir.
            (drawn && pixels.iter().any(|p| *p != [0; 3])).then_some(pixels)
        });
        let _ = DeleteDC(dc);
        pixels
    }
}

fn from_file() -> Option<Tone> {
    let mut path = [0u16; 260];
    unsafe {
        SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr().cast()), Default::default()).ok()?;
    }
    let len = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    if len == 0 {
        return None;
    }
    let picture = icon::thumbnail(&String::from_utf16_lossy(&path[..len]), 96)?;
    Some(palette::from_pixels(picture.as_slice().iter().filter(|p| p.a > 200).map(|p| [p.r, p.g, p.b])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Elle çalıştırılır: Windows'un hazır resimlerinden çıkan renkleri yazar.
    #[test]
    #[ignore]
    fn print_colors_of_stock_wallpapers() {
        fn visit(dir: &std::path::Path) {
            for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
                if path.is_dir() {
                    visit(&path);
                } else if let Some(picture) = icon::thumbnail(&path.to_string_lossy(), 96) {
                    let c = palette::from_pixels(picture.as_slice().iter().map(|p| [p.r, p.g, p.b])).dark();
                    println!("RENK|{}|{:?}|{:?}|{:?}|{:?}", path.display(), c.board, c.panel, c.accent, c.on_accent);
                }
            }
        }
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        visit(std::path::Path::new("C:\\Windows\\Web"));
    }
}
