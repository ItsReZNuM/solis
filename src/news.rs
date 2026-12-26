//! Haber başlıkları, herkese açık RSS akışlarından: Türkçede TRT Haber'in, öteki
//! dillerde Deutsche Welle'nin. Metin alınmaz; tıklanan haber tarayıcıda, kendi
//! sitesinde açılır.

use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::core::{HSTRING, Interface};

use crate::config::Language;
use crate::http;
use crate::lang::{current, tr};

const SHOWN: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Topic {
    Headlines,
    World,
    Economy,
    Sport,
    Tech,
    Health,
    Culture,
}

impl Topic {
    pub const ALL: [Topic; 7] =
        [Topic::Headlines, Topic::World, Topic::Economy, Topic::Sport, Topic::Tech, Topic::Health, Topic::Culture];

    pub fn name(self) -> &'static str {
        [tr("Gündem"), tr("Dünya"), tr("Ekonomi"), tr("Spor"), tr("Bilim ve teknoloji"), tr("Sağlık"), tr("Kültür ve sanat")][self as usize]
    }

    /// Bu dilde kendi akışı olmayan konunun yerine manşetler gösterilir.
    pub fn settled(self) -> Self {
        if feeds(current())[self as usize].is_empty() { Self::Headlines } else { self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub link: String,
    /// "Thu, 24 Dec 2026 09:41:00 +0300" içindeki saat.
    pub time: String,
}

/// Bu dilde kendi akışı olan konular.
pub fn topics() -> Vec<Topic> {
    Topic::ALL.iter().copied().filter(|topic| topic.settled() == *topic).collect()
}

/// Konuların akışları, `Topic::ALL` sırasıyla.
fn feeds(language: Language) -> [&'static str; 7] {
    match language {
        Language::Turkish => ["gundem", "dunya", "ekonomi", "spor", "bilim_teknoloji", "saglik", "kultur_sanat"],
        Language::German => ["de-top", "", "de-eco", "de-sport", "de-wissenschaft", "", "de-cul"],
        Language::Spanish => ["sp-top", "", "sp-eco", "", "", "", "sp-cul"],
        Language::French => ["fre-all", "", "", "", "", "", ""],
        Language::Portuguese => ["br-top", "", "", "", "", "", ""],
        Language::Russian => ["ru-top", "", "ru-eco", "", "", "", ""],
        Language::Arabic => ["ar-top", "", "", "", "", "", ""],
        Language::Persian => ["per-all", "", "", "", "", "", ""],
        Language::Chinese => ["chi-all", "", "", "", "", "", ""],
        _ => ["en-top", "en-world", "en-bus", "en-sports", "en-science", "", "en-cul"],
    }
}

/// Haberlerin kaynağı.
pub fn source() -> &'static str {
    if current() == Language::Turkish { "TRT Haber" } else { "Deutsche Welle" }
}

/// Bekletir, COM'u kurulu ayrı iş parçacığından çağrılmalı.
pub fn fetch(topic: Topic) -> Result<Vec<Item>, String> {
    let feed = feeds(current())[topic as usize];
    let body = match current() {
        Language::Turkish => http::get("www.trthaber.com", &format!("/{feed}_articles.rss")),
        _ => http::get("rss.dw.com", &format!("/rdf/rss-{feed}")),
    };
    parse(&body?)
}

fn parse(body: &str) -> Result<Vec<Item>, String> {
    let read = || -> windows::core::Result<Vec<Item>> {
        let document = XmlDocument::new()?;
        // Baştaki görünmez işaret XML sayılmaz.
        document.LoadXml(&HSTRING::from(body.trim_start_matches('\u{feff}')))?;
        let nodes = document.GetElementsByTagName(&HSTRING::from("item"))?;
        let mut items = Vec::new();
        for i in 0..nodes.Length()?.min(SHOWN as u32) {
            let node = nodes.Item(i)?;
            // Bazı akışlar ad alanı kullanır; XPath onları adıyla bulamaz.
            let item: XmlElement = node.cast()?;
            let text = |name: &str| {
                item.GetElementsByTagName(&HSTRING::from(name))
                    .and_then(|found| found.Item(0))
                    .and_then(|n| n.InnerText())
                    .map(|t| t.to_string_lossy().trim().to_owned())
                    .unwrap_or_default()
            };
            let (title, link) = (unescape(&text("title")), text("link"));
            // Bağlantı tarayıcıya verilecek, başka tür adres kabul edilmez.
            if !title.is_empty() && link.starts_with("https://") {
                items.push(Item { title, link, time: clock(&format!("{}{}", text("pubDate"), text("dc:date"))) });
            }
        }
        Ok(items)
    };
    read().map_err(|e| e.to_string())
}

fn clock(date: &str) -> String {
    // "2026-12-26T09:52:20Z": Londra'nın saati, buradakine çevrilir.
    if let Some((_, time)) = date.split_once('T').filter(|_| date.ends_with('Z')) {
        let part = |at: usize| time.get(at..at + 2).and_then(|t| t.parse::<i32>().ok());
        let (Some(hour), Some(minute)) = (part(0), part(3)) else { return String::new() };
        let (here, there) = unsafe { (GetLocalTime(), GetSystemTime()) };
        let ahead = (here.wHour as i32 - there.wHour as i32) * 60 + here.wMinute as i32 - there.wMinute as i32;
        let at = (hour * 60 + minute + ahead).rem_euclid(1440);
        return format!("{:02}:{:02}", at / 60, at % 60);
    }
    date.split_whitespace().find(|part| part.len() >= 5 && part.contains(':') && !part.starts_with(['+', '-'])).map_or(String::new(), |t| t.chars().take(5).collect())
}

/// Bazı başlıklar iki kez kaçışlı gelir.
fn unescape(text: &str) -> String {
    text.replace("&#39;", "'").replace("&quot;", "\"").replace("&rsquo;", "’").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_read_and_odd_links_are_dropped() {
        let body = "\u{feff}<?xml version=\"1.0\"?><rss><channel><title>x</title>\
            <item><title><![CDATA[Ankara&#39;da kar]]></title><link>https://a.b/c</link><pubDate>Thu, 24 Dec 2026 09:41:00 +0300</pubDate></item>\
            <item><title>Kötü</title><link>file:///c:/x.exe</link></item></channel></rss>";
        let items = parse(body).unwrap();
        assert_eq!(items, [Item { title: "Ankara'da kar".into(), link: "https://a.b/c".into(), time: "09:41".into() }]);
        assert!(parse("<html>").is_err());
        let body = "<rdf:RDF xmlns:rdf=\"r\" xmlns=\"http://purl.org/rss/1.0/\" xmlns:dc=\"d\"><channel><title>x</title></channel>\
            <item><title>Schnee</title><link>https://a.b/d</link><dc:date>2026-12-26T09:52:20Z</dc:date></item></rdf:RDF>";
        let items = parse(body).unwrap();
        assert_eq!((items.len(), items[0].title.as_str(), items[0].time.len()), (1, "Schnee", 5));
    }
}
