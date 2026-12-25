//! Kişisel hesaplara bilgi vermeyen uygulamalar için hızlı işler: her satır
//! uygulamanın kendi sayfasını açar. Gönderme işini hep kullanıcı orada yapar.

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use serde_json::Value;

use crate::lang::tr;
use crate::http::encode;
use crate::widgets::Card;

/// Simge, yazı (gösterilirken çevrilir), adres.
type Row = (&'static str, &'static str, &'static str);

pub struct Page {
    pub rows: &'static [Row],
    /// Yazı alanının açıklaması, yoksa boş.
    pub ask: &'static str,
}

pub fn page(card: Card) -> Option<Page> {
    let (rows, ask): (&[Row], _) = match card {
        Card::Instagram => (
            &[
                ("\u{E8BD}", "Mesajlar", "https://www.instagram.com/direct/inbox/"),
                ("\u{E9D2}", "Profesyonel pano", "https://www.instagram.com/professional_dashboard/"),
                ("\u{E716}", "Bütün gelen kutuları", "https://business.facebook.com/latest/inbox"),
                ("\u{E721}", "Keşfet", "https://www.instagram.com/explore/"),
            ],
            "",
        ),
        Card::Tiktok => (
            &[
                ("\u{E898}", "Video yükle", "https://www.tiktok.com/tiktokstudio/upload"),
                ("\u{E9D2}", "Analizler", "https://www.tiktok.com/tiktokstudio/analytics"),
                ("\u{E8BD}", "Yorumlar", "https://www.tiktok.com/tiktokstudio/comment"),
                ("\u{E719}", "Satıcı merkezi", "https://seller.tiktok.com/"),
            ],
            "",
        ),
        Card::Whatsapp => (
            &[("\u{E8BD}", "WhatsApp Web", "https://web.whatsapp.com/"), ("\u{E737}", "WhatsApp uygulaması", "whatsapp://")],
            tr("Numara yaz: 90 5xx xxx xx xx"),
        ),
        Card::X => (
            &[
                ("\u{EA8F}", "Bildirimler", "https://x.com/notifications"),
                ("\u{E8BD}", "Mesajlar", "https://x.com/messages"),
                ("\u{E734}", "Yer işaretleri", "https://x.com/i/bookmarks"),
            ],
            tr("Ne düşünüyorsun?"),
        ),
        Card::Google => (
            &[
                ("\u{E753}", "Drive", "https://drive.google.com/"),
                ("\u{E8A5}", "Yeni belge", "https://docs.new"),
                ("\u{E80A}", "Yeni tablo", "https://sheets.new"),
                ("\u{E714}", "Toplantı başlat", "https://meet.google.com/new"),
            ],
            tr("Google'da ara"),
        ),
        _ => return None,
    };
    Some(Page { rows, ask })
}

/// Yazılanı uygulamanın kendi sayfasında açacak adres.
pub fn asked(card: Card, text: &str) -> Option<String> {
    let text = text.trim();
    match card {
        _ if text.is_empty() => None,
        Card::Whatsapp => {
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            // "05xx" ve "5xx" diye yazılan numaralar Türkiye'nindir.
            let digits = match digits.strip_prefix("00").unwrap_or(&digits) {
                d if d.len() == 11 && d.starts_with("05") => format!("9{d}"),
                d if d.len() == 10 && d.starts_with('5') => format!("90{d}"),
                d => d.to_owned(),
            };
            (8..=15).contains(&digits.len()).then(|| format!("https://wa.me/{digits}"))
        }
        Card::X => Some(format!("https://x.com/intent/post?text={}", encode(text))),
        Card::Google => Some(format!("https://www.google.com/search?q={}", encode(text))),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub path: String,
    pub used: SystemTime,
}

impl Project {
    pub fn link(&self) -> String {
        let path: Vec<String> = self.path.split('/').map(encode).collect();
        format!("cursor://file/{}", path.join("/").replacen("%3A", ":", 1))
    }
}

/// Cursor'da son açılan klasörler. Cursor yoksa `None`. Diskten okur.
pub fn projects() -> Option<Vec<Project>> {
    let root = Path::new(&std::env::var_os("APPDATA")?).join("Cursor\\User\\workspaceStorage");
    let mut all: Vec<Project> = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let file = entry.path().join("workspace.json");
            let body: Value = serde_json::from_str(&fs::read_to_string(&file).ok()?).ok()?;
            let path = folder(body["folder"].as_str()?)?;
            let name = path.rsplit('/').find(|p| !p.is_empty())?.to_owned();
            // Klasör her açılışta değişir, dosya yalnızca ilkinde yazılır.
            let used = entry.metadata().and_then(|m| m.modified()).ok()?;
            Path::new(&path).is_dir().then_some(Project { name, path, used })
        })
        .collect();
    all.sort_by_key(|p| std::cmp::Reverse(p.used));
    all.truncate(12);
    Some(all)
}

/// `file:///c%3A/Projeler/a` → `c:/Projeler/a`.
fn folder(uri: &str) -> Option<String> {
    let text = uri.strip_prefix("file:///")?;
    let (mut bytes, mut i) = (vec![], 0);
    while i < text.len() {
        let hex = (text.as_bytes()[i] == b'%').then(|| u8::from_str_radix(text.get(i + 1..i + 3)?, 16).ok()).flatten();
        bytes.push(hex.unwrap_or(text.as_bytes()[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_opens_the_right_page() {
        let phone = |text| asked(Card::Whatsapp, text);
        assert_eq!(phone("0555 111 22 33").as_deref(), Some("https://wa.me/905551112233"));
        assert_eq!(phone("+44 20 7946 0958").as_deref(), Some("https://wa.me/442079460958"));
        assert_eq!(phone("merhaba"), None);
        assert_eq!(asked(Card::X, "a&b").as_deref(), Some("https://x.com/intent/post?text=a%26b"));
        assert_eq!(asked(Card::Google, " "), None);
    }

    #[test]
    fn project_folders_are_read_from_their_addresses() {
        assert_eq!(folder("file:///c%3A/%C4%B0%C5%9F/a%20b").as_deref(), Some("c:/İş/a b"));
        assert_eq!(folder("vscode-remote://ssh/x"), None);
        let project = Project { name: "b".into(), path: "c:/a b".into(), used: SystemTime::UNIX_EPOCH };
        assert_eq!(project.link(), "cursor://file/c:/a%20b");
    }
}
