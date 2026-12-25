//! Barın ekrandaki yerinin hesabı. Win32 çağrısı içermez.

use crate::config::Edge;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

/// %100 ölçekteki yüksekliği ekranın ölçeğine çevirir.
pub fn scale(height: u32, dpi: u32) -> i32 {
    ((height * dpi + 48) / 96) as i32
}

/// `area` içinde, verilen kenara yapışık `height` piksellik şerit.
pub fn strip(area: Rect, edge: Edge, height: i32) -> Rect {
    match edge {
        Edge::Top => Rect { bottom: area.top + height, ..area },
        Edge::Bottom => Rect { top: area.bottom - height, ..area },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };

    #[test]
    fn strip_sticks_to_the_edge() {
        assert_eq!(strip(SCREEN, Edge::Top, 44), Rect { bottom: 44, ..SCREEN });
        assert_eq!(strip(SCREEN, Edge::Bottom, 44), Rect { top: 1036, ..SCREEN });
    }

    #[test]
    fn strip_stays_above_the_windows_taskbar() {
        let free = Rect { bottom: 1032, ..SCREEN };
        assert_eq!(strip(free, Edge::Bottom, 44), Rect { top: 988, bottom: 1032, ..SCREEN });
    }

    #[test]
    fn height_follows_display_scale() {
        assert_eq!(scale(44, 96), 44);
        assert_eq!(scale(44, 120), 55);
        assert_eq!(scale(44, 144), 66);
    }
}
