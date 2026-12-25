//! Arayüzün dili. Kaynaktaki yazılar Türkçedir; İngilizceleri, Slint'in de
//! kullandığı `lang/en/LC_MESSAGES/solis.po` dosyasında durur.

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;

use windows::Win32::Globalization::GetUserDefaultLocaleName;

use crate::config::Language;

const PO: &str = include_str!("../lang/en/LC_MESSAGES/solis.po");

type Words = HashMap<&'static str, &'static str>;
/// İngilizce seçildiyse sözlük. Türkçede hiç yüklenmez.
static WORDS: OnceLock<Option<Words>> = OnceLock::new();

/// İlk pencere kurulduktan sonra, yazılar konmadan önce bir kez çağrılır.
pub fn start(language: Language) {
    let english = is_english(language);
    let _ = WORDS.set(english.then(|| read(PO)));
    if english && let Err(e) = slint::select_bundled_translation("en") {
        crate::log(&format!("arayüz dili seçilemedi: {e}"));
    }
}

fn is_english(language: Language) -> bool {
    match language {
        Language::System => !windows_speaks("tr"),
        Language::Turkish => false,
        Language::English => true,
    }
}

/// Ayar değişti ve başka bir dil gerekiyor.
pub fn differs(language: Language) -> bool {
    is_english(language) != english()
}

pub fn english() -> bool {
    WORDS.get().is_some_and(Option::is_some)
}

fn windows_speaks(language: &str) -> bool {
    let mut name = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(&mut name) }.max(1) as usize - 1;
    String::from_utf16_lossy(&name[..len]).split('-').next() == Some(language)
}

/// Gün ve ay adlarının dili; boşsa Windows'un bölge ayarı kullanılır.
pub fn dates() -> &'static str {
    match english() {
        true if !windows_speaks("en") => "en-US",
        false if !windows_speaks("tr") => "tr-TR",
        _ => "",
    }
}

/// Yazının seçili dildeki hali.
pub fn tr(text: &'static str) -> &'static str {
    match WORDS.get() {
        Some(Some(words)) => words.get(text).copied().unwrap_or(text),
        _ => text,
    }
}

/// `format!` gibi, ama kalıbı önce çevirir. Kalıpta yalnızca `{}` ve `{0}` olur.
macro_rules! trf {
    ($text:literal, $($value:expr),+ $(,)?) => { $crate::lang::fill($crate::lang::tr($text), &[$(&$value),+]) };
}

pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    let (mut out, mut rest, mut next) = (String::with_capacity(text.len() + 16), text, 0);
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((place, after)) = after.split_once('}') else { break };
        let at = place.parse().unwrap_or(next);
        next += place.is_empty() as usize;
        // İngilizcede "1 day" ama "2 days": `day{s}` kendinden önceki sayıya bakar.
        if place == "s" {
            if next == 0 || values[next - 1].to_string() != "1" {
                out.push('s');
            }
        } else if let Some(value) = values.get(at) {
            let _ = write!(out, "{value}");
        }
        rest = after;
    }
    out + rest
}

/// Ondalık ayracı: Türkçede virgül.
pub fn decimal(text: String) -> String {
    if english() { text } else { text.replace('.', ",") }
}

fn read(po: &'static str) -> Words {
    let quoted = |line: &'static str, name| line.strip_prefix(name)?.trim().strip_prefix('"')?.strip_suffix('"');
    let mut words = Words::new();
    let mut from = "";
    for line in po.lines() {
        if let Some(text) = quoted(line, "msgid ") {
            from = text;
        } else if let Some(text) = quoted(line, "msgstr ").filter(|text| !from.is_empty() && !text.is_empty()) {
            words.insert(plain(from), plain(text));
        }
    }
    words
}

/// Kaçışlı yazılar azdır ve program boyunca gerekir.
fn plain(text: &'static str) -> &'static str {
    if !text.contains('\\') {
        return text;
    }
    text.replace("\\n", "\n").replace("\\\"", "\"").leak()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kaynaktaki `tr("…")`, `trf!("…"` ve `@tr("…")` yazıları.
    fn in_source() -> Vec<String> {
        let mut found = Vec::new();
        for (folder, starts) in [("src", &["tr(\"", "trf!(\""][..]), ("ui", &["@tr(\""])] {
            for file in std::fs::read_dir(folder).unwrap().flatten() {
                let Ok(text) = std::fs::read_to_string(file.path()) else { continue };
                let text = text.split("#[cfg(test)]").next().unwrap();
                for start in starts.iter().copied() {
                    for (at, _) in text.match_indices(start) {
                        let mut escaped = false;
                        let literal = text[at + start.len()..].chars().take_while(|c| {
                            let end = *c == '"' && !escaped;
                            escaped = *c == '\\' && !escaped;
                            !end
                        });
                        found.push(literal.collect::<String>().replace("\\n", "\n").replace("\\\"", "\""));
                    }
                }
            }
        }
        found
    }

    #[test]
    fn everything_on_screen_has_an_english_text() {
        let words = read(PO);
        let mut wanted = in_source();
        assert!(wanted.len() > 500);
        for kind in crate::widgets::Kind::ALL {
            wanted.extend([kind.info().title.to_owned(), kind.info().hint.to_owned()]);
        }
        wanted.extend(crate::widgets::Card::ALL.iter().map(|c| c.info().title.to_owned()));
        wanted.extend(crate::widgets::GROUPS.iter().map(|g| (*g).to_owned()));
        wanted.extend(["hafta", "nem", "bardak", "kurulu"].map(str::to_owned));
        // Adı iki dilde de aynı olanlar listede durmaz.
        let missing: Vec<String> =
            wanted.into_iter().filter(|w| !words.contains_key(w.as_str()) && w.chars().any(|c| "çğıöşüÇĞİÖŞÜ ".contains(c))).collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn translations_keep_every_value() {
        for (from, to) in read(PO) {
            let places = |text: &str| {
                let mut places: Vec<&str> = text.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(p, _)| p).filter(|p| *p != "s").collect();
                places.sort_unstable();
                places.len()
            };
            assert_eq!(places(from), places(to), "{from}");
        }
    }

    #[test]
    fn values_land_in_their_places() {
        assert_eq!(fill("{} dk", &[&5]), "5 dk");
        assert_eq!(fill("{1} for {0}{0}", &[&'a', &"b"]), "b for aa");
        assert_eq!(fill("düz", &[]), "düz");
        assert_eq!((fill("{} day{s} left", &[&1]), fill("{} day{s} left", &[&12])), ("1 day left".into(), "12 days left".into()));
    }
}
