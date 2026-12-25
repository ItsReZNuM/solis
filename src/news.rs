//! Haber başlıkları, TRT Haber'in herkese açık RSS akışlarından. Metin
//! alınmaz; tıklanan haber tarayıcıda, kendi sitesinde açılır.

use windows::Data::Xml::Dom::XmlDocument;
use windows::core::HSTRING;

use crate::lang::tr;
use crate::http;

const HOST: &str = "www.trthaber.com";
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

    fn path(self) -> String {
        let name = ["gundem", "dunya", "ekonomi", "spor", "bilim_teknoloji", "saglik", "kultur_sanat"][self as usize];
        format!("/{name}_articles.rss")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub link: String,
    /// "Thu, 24 Dec 2026 09:41:00 +0300" içindeki saat.
    pub time: String,
}

/// Bekletir, COM'u kurulu ayrı iş parçacığından çağrılmalı.
pub fn fetch(topic: Topic) -> Result<Vec<Item>, String> {
    parse(&http::get(HOST, &topic.path())?)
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
            let text = |name: &str| {
                node.SelectSingleNode(&HSTRING::from(name))
                    .and_then(|n| n.InnerText())
                    .map(|t| t.to_string_lossy().trim().to_owned())
                    .unwrap_or_default()
            };
            let (title, link) = (unescape(&text("title")), text("link"));
            // Bağlantı tarayıcıya verilecek, başka tür adres kabul edilmez.
            if !title.is_empty() && link.starts_with("https://") {
                items.push(Item { title, link, time: clock(&text("pubDate")) });
            }
        }
        Ok(items)
    };
    read().map_err(|e| e.to_string())
}

fn clock(date: &str) -> String {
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
    }
}
