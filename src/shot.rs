//! Panodaki resimler: sıkıştırma, küçültme ve Windows'un biçimine çevirme.

use std::hash::{DefaultHasher, Hash, Hasher};

use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Graphics::Gdi::*;

/// Bundan büyük resim geçmişe alınmaz, piksel.
const LARGEST: i64 = 50_000_000;
/// Listede ve adanın yanında görünen küçük halinin sınırı.
const THUMB: (usize, usize) = (400, 220);

/// Bellekte sıkıştırılmış duran bir resim.
pub struct Shot {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub thumb: SharedPixelBuffer<Rgba8Pixel>,
    /// Aynı resim iki kez kopyalanınca tanımak için.
    pub print: u64,
}

impl Shot {
    /// `bgra`: satırları yukarıdan aşağı, piksel başına dört bayt.
    pub fn of(bgra: &[u8], width: u32, height: u32) -> Option<Self> {
        let pixels = bgra.as_chunks::<4>().0;
        if width == 0 || height == 0 || pixels.len() != width as usize * height as usize {
            return None;
        }
        let mut print = DefaultHasher::new();
        let rgb: Vec<u8> = pixels.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
        // Boş bayt katılmaz: aynı resmi başka bir program başka değerle koyabilir.
        (width, height, &rgb).hash(&mut print);
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.write_header().ok()?.write_image_data(&rgb).ok()?;
        png.shrink_to_fit();
        Some(Self { png, width, height, thumb: shrink(pixels, width as usize, height as usize), print: print.finish() })
    }

    /// Diskten gelen resim. Küçük hali ve izi yeniden çıkarılır.
    pub fn open(png: &[u8]) -> Option<Self> {
        let (rgb, width, height) = decode(png)?;
        let bgra: Vec<u8> = rgb.as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 0]).collect();
        Self::of(&bgra, width, height)
    }

    /// Bellekte tuttuğu yer, bayt.
    pub fn weight(&self) -> usize {
        self.png.len() + self.thumb.as_bytes().len()
    }

    /// Panonun beklediği biçim: başlık ve aşağıdan yukarı satırlar.
    pub fn dib(&self) -> Option<Vec<u8>> {
        let (rgb, ..) = decode(&self.png)?;
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.width as i32,
            biHeight: self.height as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: self.width * self.height * 4,
            ..Default::default()
        };
        // Yalnızca sayılardan oluşan bir yapının baytları.
        let head = unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<BITMAPINFOHEADER>()) };
        let mut out = Vec::with_capacity(head.len() + header.biSizeImage as usize);
        out.extend_from_slice(head);
        for row in rgb.chunks_exact(self.width as usize * 3).rev() {
            out.extend(row.as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]));
        }
        Some(out)
    }
}

/// Kendi yazdığımız PNG: noktaları kırmızı, yeşil, mavi.
fn decode(png: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().ok()?;
    let mut rgb = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut rgb).ok()?;
    Some((rgb, frame.width, frame.height))
}

/// Bir bitmap'in noktaları: mavi, yeşil, kırmızı ve boş bayt.
pub fn pixels_of(bitmap: HBITMAP) -> Option<(Vec<u8>, u32, u32)> {
    let mut info = BITMAP::default();
    unsafe {
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        if width <= 0 || height <= 0 || width as i64 * height as i64 > LARGEST {
            return None;
        }
        let mut bgra = vec![0u8; width as usize * height as usize * 4];
        let mut header = crate::icon::header(width, height);
        let screen = GetDC(None);
        let rows = GetDIBits(screen, bitmap, 0, height as u32, Some(bgra.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        (rows == height).then_some((bgra, width as u32, height as u32))
    }
}

/// Her noktası, kapladığı alanın ortalaması olan küçük hali.
fn shrink(from: &[[u8; 4]], width: usize, height: usize) -> SharedPixelBuffer<Rgba8Pixel> {
    let share = (THUMB.0 as f32 / width as f32).min(THUMB.1 as f32 / height as f32).min(1.0);
    let small = |size: usize| ((size as f32 * share).round() as usize).max(1);
    let (w, h) = (small(width), small(height));
    let mut to = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    for (i, pixel) in to.make_mut_slice().iter_mut().enumerate() {
        let span = |at: usize, small: usize, large: usize| {
            let start = at * large / small;
            start..((at + 1) * large / small).max(start + 1)
        };
        let (mut sum, mut count) = ([0u32; 3], 0);
        for y in span(i / w, h, height) {
            for p in &from[y * width..][span(i % w, w, width)] {
                (0..3).for_each(|c| sum[c] += p[c] as u32);
                count += 1;
            }
        }
        let [b, g, r] = sum.map(|s| (s / count) as u8);
        *pixel = Rgba8Pixel::new(r, g, b, 255);
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_survives_the_round_trip() {
        let (width, height) = (5u32, 3u32);
        let bgra: Vec<u8> = (0..width * height).flat_map(|i| [i as u8, 100 + i as u8, 200 - i as u8, 0]).collect();
        let shot = Shot::of(&bgra, width, height).unwrap();
        let dib = shot.dib().unwrap();
        assert_eq!(dib.len(), 40 + bgra.len());
        // Son satır başa gelir.
        assert_eq!(dib[40..44], [10, 110, 190, 255]);
        assert_eq!(dib[40 + 2 * 20..][..4], [0, 100, 200, 255]);
        assert_eq!((shot.thumb.width(), shot.thumb.height()), (5, 3));
        assert_eq!(shot.thumb.as_slice()[1], Rgba8Pixel::new(199, 101, 1, 255));
        assert_eq!(shot.print, Shot::of(&bgra, width, height).unwrap().print);
        assert!(Shot::of(&bgra, 4, 3).is_none());
    }

    #[test]
    fn large_pictures_shrink_to_their_average() {
        let bgra: Vec<u8> = (0..800 * 100).flat_map(|i| if i % 2 == 0 { [0, 0, 0, 0] } else { [200, 100, 50, 0] }).collect();
        let shot = Shot::of(&bgra, 800, 100).unwrap();
        assert_eq!((shot.thumb.width(), shot.thumb.height()), (400, 50));
        assert_eq!(shot.thumb.as_slice()[777], Rgba8Pixel::new(25, 50, 100, 255));
    }
}
