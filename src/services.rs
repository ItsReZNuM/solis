//! Kullanıcının kendi hesaplarından gelen bilgiler. Her istek bu bilgisayardan
//! doğrudan servise gider; anahtarlar `vault`ta durur, gelen bilgi yalnızca
//! bellekte tutulur ve hiçbir yere kaydedilmez.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use windows::Data::Xml::Dom::XmlDocument;
use windows::core::HSTRING;

use crate::lang::tr;
use crate::calendar::Date;
use crate::cards::clock;
use crate::finance::number;
use crate::http::{Call, encode, get};
use crate::widgets::{Card, Kind};
use crate::{gmail, ical, moment, vault};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Gmail,
    Events,
    Github,
    Linear,
    Stripe,
    Shopify,
    Youtube,
}

/// Bağlanırken sorulan bir bilgi.
pub struct Step {
    pub hint: &'static str,
    pub help: &'static str,
    pub secret: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub title: String,
    pub detail: String,
    pub value: String,
    pub link: String,
    pub warn: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Bardaki kısa yazı.
    pub badge: String,
    pub big: String,
    pub sub: String,
    pub entries: Vec<Entry>,
    /// Liste boşsa yazılacak olan.
    pub empty: &'static str,
}

const fn step(hint: &'static str, secret: bool, help: &'static str) -> Step {
    Step { hint, help, secret }
}

impl Service {
    pub const ALL: [Service; 7] =
        [Service::Gmail, Service::Events, Service::Github, Service::Linear, Service::Stripe, Service::Shopify, Service::Youtube];

    pub fn card(self) -> Card {
        [Card::Gmail, Card::Events, Card::Github, Card::Linear, Card::Stripe, Card::Shopify, Card::Youtube][self as usize]
    }

    pub fn kind(self) -> Kind {
        [Kind::Gmail, Kind::GoogleCalendar, Kind::GitHub, Kind::Linear, Kind::Stripe, Kind::Shopify, Kind::YouTube][self as usize]
    }

    pub fn of(card: Card) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.card() == card)
    }

    fn key(self) -> &'static str {
        ["gmail", "takvim", "github", "linear", "stripe", "shopify", "youtube"][self as usize]
    }

    /// Servisin kendi sayfası.
    pub fn home(self) -> &'static str {
        [
            "https://mail.google.com/",
            "https://calendar.google.com/",
            "https://github.com/notifications",
            "https://linear.app/",
            "https://dashboard.stripe.com/",
            "https://admin.shopify.com/",
            "https://studio.youtube.com/",
        ][self as usize]
    }

    /// Anahtarın alındığı sayfa.
    pub fn key_page(self) -> &'static str {
        [
            "https://myaccount.google.com/apppasswords",
            "https://calendar.google.com/calendar/r/settings",
            "https://github.com/settings/tokens",
            "https://linear.app/settings/account/security",
            "https://dashboard.stripe.com/apikeys",
            "https://dev.shopify.com/dashboard",
            "https://www.youtube.com/account_advanced",
        ][self as usize]
    }

    pub fn steps(self) -> &'static [Step] {
        const GMAIL: [Step; 2] = [
            step("ad@gmail.com", false, "Önce Gmail adresini yaz."),
            step("16 harfli uygulama şifresi", true, "Google'dan bir uygulama şifresi al ve buraya yapıştır; sen dönene kadar bu kart açık kalır. Hesabında iki adımlı doğrulama açık olmalı. Asıl şifreni yazma."),
        ];
        const EVENTS: [Step; 1] =
            [step("https://calendar.google.com/…/basic.ics", true, "Google Takvim ayarlarında takvimini seç, \"iCal biçiminde gizli adres\" satırını kopyalayıp buraya yapıştır.")];
        const GITHUB: [Step; 1] =
            [step("ghp_… veya github_pat_…", true, "GitHub'dan bir erişim anahtarı al. Bildirimleri ve çekme isteklerini okuma izni yeter.")];
        const LINEAR: [Step; 1] = [step("lin_api_…", true, "Linear'da güvenlik ayarlarından kişisel bir API anahtarı al.")];
        const STRIPE: [Step; 1] =
            [step("rk_live_…", true, "Stripe'tan kısıtlı bir anahtar al: Balance ve Charges için yalnızca okuma izni ver.")];
        const SHOPIFY: [Step; 3] = [
            step("magazam.myshopify.com", false, "Mağazanın myshopify adresini yaz."),
            step("Client ID", false, "Shopify Dev Dashboard'da siparişleri okuyan bir uygulama oluşturup mağazana kur, Client ID'sini yaz."),
            step("Client secret", true, "Aynı uygulamanın gizli anahtarını yaz."),
        ];
        const YOUTUBE: [Step; 1] = [step("@kanaladi", false, "Kanalının adını veya adresini yaz. Şifre gerekmez, yalnızca herkese açık bilgiler okunur.")];
        [&GMAIL[..], &EVENTS, &GITHUB, &LINEAR, &STRIPE, &SHOPIFY, &YOUTUBE][self as usize]
    }

    pub fn is_linked(self) -> bool {
        vault::load(self.key()).is_some()
    }

    pub fn save(self, answers: &[String]) -> Result<(), String> {
        vault::save(self.key(), &answers.join("\n"))
    }

    pub fn forget(self) -> Result<(), String> {
        vault::forget(self.key()).map_err(|e| e.to_string())
    }

    /// Bekletir, COM'u kurulu ayrı iş parçacığından çağrılmalı.
    pub fn fetch(self) -> Result<Report, String> {
        let saved = vault::load(self.key()).ok_or(tr("Bağlı değil"))?;
        let answers: Vec<&str> = saved.split('\n').map(str::trim).collect();
        let answer = |i: usize| answers.get(i).copied().unwrap_or_default();
        match self {
            // Google şifreyi dörderli, araları bölünemez boşlukla gösterir.
            Service::Gmail => gmail(answer(0), &answer(1).split_whitespace().collect::<String>()),
            Service::Events => events(answer(0)),
            Service::Github => github(answer(0)),
            Service::Linear => linear(answer(0)),
            Service::Stripe => stripe(answer(0)),
            Service::Shopify => shopify(answer(0), answer(1), answer(2)),
            Service::Youtube => youtube(answer(0)),
        }
    }
}

fn read(call: Call) -> Result<Value, String> {
    let (status, text) = call.send()?;
    match status {
        200 => serde_json::from_str(&text).map_err(|_| tr("Anlaşılmayan bir cevap geldi").into()),
        403 if text.contains("rate limit") => Err(tr("Servis biraz beklememizi istiyor").into()),
        401 | 403 => Err(tr("Anahtar kabul edilmedi ya da izni eksik").into()),
        404 => Err(tr("Bulunamadı, yazdığın bilgileri kontrol et").into()),
        429 => Err(tr("Servis biraz beklememizi istiyor").into()),
        _ => Err(trf!("Servis {} döndürdü", status)),
    }
}

/// Tarayıcıya yalnızca güvenli web adresi verilir.
fn web(link: &str) -> String {
    if link.starts_with("https://") { link.into() } else { String::new() }
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn word(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn gmail(address: &str, password: &str) -> Result<Report, String> {
    let (count, mails) = gmail::fetch(address, password)?;
    Ok(Report {
        badge: count.to_string(),
        sub: if count == 0 { String::new() } else { trf!("{} okunmamış", count) },
        entries: mails.into_iter().map(|m| Entry { title: m.subject, detail: m.from, link: m.link, ..Default::default() }).collect(),
        empty: tr("Okunmamış posta yok"),
        ..Default::default()
    })
}

/// "https://" ile başlayan adresin sunucusu ve kalanı.
fn parts(link: &str) -> Option<(&str, String)> {
    let rest = link.trim().strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    Some((host, format!("/{path}")))
}

fn events(link: &str) -> Result<Report, String> {
    let (host, path) = parts(link).filter(|(host, _)| *host == "calendar.google.com").ok_or(tr("Bu bir Google Takvim adresi değil"))?;
    let (status, text) = Call { host, path: &path, private: true, large: true, ..Default::default() }.send().map_err(|e| trf!("Takvim adresi açılamadı: {}", e))?;
    if status != 200 {
        return Err(tr("Takvim adresi açılamadı").into());
    }
    if !text.contains("BEGIN:VCALENDAR") {
        return Err(tr("Bu adreste takvim yok. Gizli iCal adresini kopyaladığından emin ol.").into());
    }
    let (today, now) = moment::local(moment::now());
    Ok(calendar(&text, today, now))
}

fn calendar(text: &str, today: Date, now: u32) -> Report {
    let coming: Vec<ical::Event> = ical::upcoming(text, today, 14).into_iter().filter(|e| e.day > today || e.minute.is_none_or(|m| m + 15 >= now)).collect();
    let here = coming.iter().filter(|e| e.day == today).count();
    let badge = match coming.first() {
        Some(e) if e.day == today => e.minute.map_or(e.title.clone(), |m| format!("{} {}", clock(m), e.title)),
        _ => tr("Bugün boş").into(),
    };
    Report {
        badge,
        sub: if here == 0 { tr("Bugün boş").into() } else { trf!("Bugün {}", here) },
        entries: coming
            .into_iter()
            .take(20)
            .map(|e| Entry {
                detail: crate::island::day_name(e.day, today),
                value: e.minute.map(clock).unwrap_or_default(),
                link: "https://calendar.google.com/calendar/r/agenda".into(),
                title: e.title,
                warn: false,
            })
            .collect(),
        empty: tr("Önümüzdeki iki hafta boş"),
        ..Default::default()
    }
}

fn github(token: &str) -> Result<Report, String> {
    let bearer = format!("Bearer {token}");
    let headers = [("Authorization", bearer.as_str()), ("Accept", "application/vnd.github+json"), ("X-GitHub-Api-Version", "2022-11-28")];
    let ask = |path: &str| read(Call { host: "api.github.com", path, headers: &headers, ..Default::default() });
    let mine = ask("/search/issues?q=is%3Aopen+is%3Apr+author%3A%40me&per_page=10")?;
    let review = ask("/search/issues?q=is%3Aopen+is%3Apr+review-requested%3A%40me&per_page=10")?;
    // Bu izin verilmemiş olabilir, gerisi yine gösterilir.
    let news = ask("/notifications?per_page=30").unwrap_or(Value::Null);
    Ok(pulls(&mine, &review, &news))
}

fn pulls(mine: &Value, review: &Value, news: &Value) -> Report {
    let list = |all: &Value, detail: &str, warn: bool| -> Vec<Entry> {
        rows(&all["items"])
            .map(|pull| {
                let link = web(pull["html_url"].as_str().unwrap_or_default());
                let place = link.trim_start_matches("https://github.com/").split("/pull/").next().unwrap_or_default().to_owned();
                Entry { title: word(&pull["title"]), detail: format!("{detail}, {place}"), value: format!("#{}", pull["number"]), link, warn }
            })
            .collect()
    };
    let mut entries = list(review, tr("İncelemeni bekliyor"), true);
    entries.extend(list(mine, tr("Senin"), false));
    entries.extend(rows(news).map(|n| Entry {
        title: word(&n["subject"]["title"]),
        detail: word(&n["repository"]["full_name"]),
        link: "https://github.com/notifications".into(),
        ..Default::default()
    }));
    let waiting = review["total_count"].as_u64().unwrap_or(0);
    let unread = rows(news).count();
    Report {
        badge: (waiting as usize + unread).to_string(),
        sub: match (waiting, unread) {
            (0, 0) => String::new(),
            (0, n) => trf!("{} bildirim", n),
            (w, _) => trf!("{} inceleme", w),
        },
        entries,
        empty: tr("Bekleyen bir şey yok"),
        ..Default::default()
    }
}

fn linear(key: &str) -> Result<Report, String> {
    let query = "query { viewer { assignedIssues(first: 25, orderBy: updatedAt, filter: { state: { type: { nin: [\"completed\", \"canceled\"] } } }) \
        { nodes { identifier title url dueDate priority state { name } } } } }";
    let body = json!({ "query": query }).to_string();
    let headers = [("Authorization", key), ("Content-Type", "application/json")];
    let answer = read(Call { host: "api.linear.app", path: "/graphql", headers: &headers, body: Some(&body), ..Default::default() })?;
    if answer["data"]["viewer"].is_null() {
        return Err(tr("Linear isteği kabul etmedi, anahtarı kontrol et").into());
    }
    Ok(issues(&answer, Date::today()))
}

fn issues(answer: &Value, today: Date) -> Report {
    let mut nodes: Vec<&Value> = rows(&answer["data"]["viewer"]["assignedIssues"]["nodes"]).collect();
    // Linear'da 1 acil, 4 düşük, 0 önceliksiz demek.
    nodes.sort_by_key(|n| match n["priority"].as_f64().unwrap_or(0.0) as i64 {
        0 => 5,
        p => p,
    });
    let entries: Vec<Entry> = nodes
        .into_iter()
        .map(|n| {
            let due = n["dueDate"].as_str().and_then(Date::parse);
            Entry {
                title: word(&n["title"]),
                detail: format!("{}, {}", word(&n["identifier"]), word(&n["state"]["name"])),
                value: due.map(|d| d.format("d MMM")).unwrap_or_default(),
                warn: due.is_some_and(|d| d <= today),
                link: web(n["url"].as_str().unwrap_or_default()),
            }
        })
        .collect();
    Report { badge: entries.len().to_string(), sub: trf!("{} açık iş", entries.len()), entries, empty: tr("Üstünde açık iş yok"), ..Default::default() }
}

/// Stripe tutarı kuruş cinsinden verir; bazı paraların kuruşu yoktur.
fn money(minor: i64, currency: &str) -> String {
    const WHOLE: [&str; 16] = ["bif", "clp", "djf", "gnf", "jpy", "kmf", "krw", "mga", "pyg", "rwf", "ugx", "vnd", "vuv", "xaf", "xof", "xpf"];
    if WHOLE.contains(&currency) { price(minor as f64, currency, 0) } else { price(minor as f64 / 100.0, currency, 2) }
}

fn price(value: f64, currency: &str, digits: usize) -> String {
    let text = number(value, digits);
    match currency.to_ascii_lowercase().as_str() {
        "try" => format!("₺{text}"),
        "usd" => format!("${text}"),
        "eur" => format!("€{text}"),
        "gbp" => format!("£{text}"),
        other => format!("{text} {}", other.to_ascii_uppercase()),
    }
}

/// Servisler bir seferde en çok 100 kayıt verir; hepsi bugünse fazlası olabilir.
fn more(count: usize) -> &'static str {
    if count >= 100 { "+" } else { "" }
}

/// Birkaç para birimi varsa her biri ayrı toplanır.
fn totals<T: Copy>(sums: &BTreeMap<String, T>, show: impl Fn(T, &str) -> String) -> String {
    sums.iter().map(|(currency, sum)| show(*sum, currency)).collect::<Vec<_>>().join(" + ")
}

fn stripe(key: &str) -> Result<Report, String> {
    let bearer = format!("Bearer {key}");
    let headers = [("Authorization", bearer.as_str())];
    let ask = |path: &str| read(Call { host: "api.stripe.com", path, headers: &headers, ..Default::default() });
    let charges = ask("/v1/charges?limit=100")?;
    let balance = ask("/v1/balance").unwrap_or(Value::Null);
    Ok(sales(&charges, &balance, moment::at(Date::today(), 0)))
}

fn sales(charges: &Value, balance: &Value, midnight: i64) -> Report {
    let mut today: BTreeMap<String, i64> = BTreeMap::new();
    let mut entries = vec![];
    let mut count = 0usize;
    for charge in rows(&charges["data"]) {
        let (amount, currency) = (charge["amount"].as_i64().unwrap_or(0) - charge["amount_refunded"].as_i64().unwrap_or(0), word(&charge["currency"]));
        // Yalnızca ayrılmış, daha çekilmemiş para gelir sayılmaz.
        let (paid, at) = (charge["paid"] == true && charge["captured"] != false, charge["created"].as_i64().unwrap_or(0));
        if paid && at >= midnight {
            *today.entry(currency.clone()).or_default() += amount;
            count += 1;
        }
        if entries.len() < 12 {
            let who = [&charge["billing_details"]["name"], &charge["description"]].iter().find_map(|v| v.as_str()).unwrap_or(tr("Ödeme")).to_owned();
            entries.push(Entry {
                title: who,
                detail: if paid { moment::ago(at) } else { trf!("Başarısız, {}", moment::ago(at)) },
                value: money(amount, &currency),
                link: format!("https://dashboard.stripe.com/payments/{}", encode(charge["payment_intent"].as_str().or(charge["id"].as_str()).unwrap_or_default())),
                warn: !paid,
            });
        }
    }
    let more = more(count);
    let sum = if today.is_empty() { "0".into() } else { format!("{}{more}", totals(&today, money)) };
    let ready = rows(&balance["available"]).map(|b| money(b["amount"].as_i64().unwrap_or(0), b["currency"].as_str().unwrap_or_default())).collect::<Vec<_>>().join(" + ");
    Report {
        badge: sum.clone(),
        big: sum,
        sub: if ready.is_empty() { trf!("Bugün {}{} ödeme", count, more) } else { trf!("Bakiye {}", ready) },
        entries,
        empty: tr("Henüz ödeme yok"),
    }
}

/// Yalnızca Shopify'ın kendi sunucuları: anahtar başka yere gitmesin.
fn shop_host(text: &str) -> Option<String> {
    let name = text.trim().trim_start_matches("https://").split('/').next()?.trim_end_matches(".myshopify.com").to_ascii_lowercase();
    let fine = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    fine.then(|| format!("{name}.myshopify.com"))
}

fn shopify(shop: &str, id: &str, secret: &str) -> Result<Report, String> {
    let host = shop_host(shop).ok_or(tr("Mağaza adresi magazam.myshopify.com biçiminde olmalı"))?;
    let form = format!("grant_type=client_credentials&client_id={}&client_secret={}", encode(id), encode(secret));
    let headers = [("Content-Type", "application/x-www-form-urlencoded")];
    let token = read(Call { host: &host, path: "/admin/oauth/access_token", headers: &headers, body: Some(&form), ..Default::default() })?;
    let token = token["access_token"].as_str().ok_or(tr("Shopify erişim vermedi"))?.to_owned();
    let query = "{ orders(first: 100, sortKey: CREATED_AT, reverse: true) { nodes { legacyResourceId name createdAt displayFulfillmentStatus cancelledAt \
        currentTotalPriceSet { shopMoney { amount currencyCode } } } } }";
    let body = json!({ "query": query }).to_string();
    let headers = [("X-Shopify-Access-Token", token.as_str()), ("Content-Type", "application/json")];
    let answer = read(Call { host: &host, path: "/admin/api/2026-10/graphql.json", headers: &headers, body: Some(&body), ..Default::default() })?;
    if answer["data"]["orders"].is_null() {
        return Err(tr("Siparişler okunamadı: uygulamanın read_orders izni olmalı").into());
    }
    Ok(orders(&answer, &host, moment::at(Date::today(), 0)))
}

fn orders(answer: &Value, host: &str, midnight: i64) -> Report {
    let mut today: BTreeMap<String, f64> = BTreeMap::new();
    let (mut count, mut open) = (0usize, 0);
    let mut entries = vec![];
    for order in rows(&answer["data"]["orders"]["nodes"]) {
        let money = &order["currentTotalPriceSet"]["shopMoney"];
        let (amount, currency) = (money["amount"].as_str().and_then(|a| a.parse::<f64>().ok()).unwrap_or(0.0), word(&money["currencyCode"]));
        let at = order["createdAt"].as_str().and_then(moment::parse).unwrap_or(0);
        let cancelled = !order["cancelledAt"].is_null();
        let waiting = !cancelled && order["displayFulfillmentStatus"] != "FULFILLED";
        open += waiting as usize;
        if !cancelled && at >= midnight {
            *today.entry(currency.clone()).or_default() += amount;
            count += 1;
        }
        if entries.len() < 12 {
            let state = if cancelled { tr("İptal") } else if waiting { tr("Hazırlanacak") } else { tr("Gönderildi") };
            entries.push(Entry {
                title: word(&order["name"]),
                detail: format!("{state}, {}", moment::ago(at)),
                value: price(amount, &currency, 2),
                link: format!("https://{host}/admin/orders/{}", encode(order["legacyResourceId"].as_str().unwrap_or_default())),
                warn: waiting,
            });
        }
    }
    let more = more(count);
    let sum = if today.is_empty() { "0".into() } else { format!("{}{more}", totals(&today, |sum, currency| price(sum, currency, 2))) };
    Report { badge: sum.clone(), big: sum, sub: trf!("Bugün {}{}, bekleyen {}", count, more, open), entries, empty: tr("Henüz sipariş yok") }
}

fn youtube(channel: &str) -> Result<Report, String> {
    let name = channel_name(channel);
    let id = if is_channel(name) {
        name.to_owned()
    } else {
        let page = get("www.youtube.com", &format!("/@{}", encode(name.trim_start_matches('@')))).map_err(|_| tr("Bu adda bir kanal bulunamadı").to_owned())?;
        page.split("/channel/").skip(1).filter_map(|rest| rest.get(..24)).find(|id| is_channel(id)).ok_or(tr("Kanal bulunamadı"))?.to_owned()
    };
    videos(&get("www.youtube.com", &format!("/feeds/videos.xml?channel_id={id}")).map_err(|_| tr("Kanalın videoları okunamadı").to_owned())?)
}

/// Kanalın adı, `@adı` ya da herhangi bir sayfasının adresinden kanalın kendisi.
fn channel_name(text: &str) -> &str {
    let path = text.trim().split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let after = parts.iter().position(|p| matches!(*p, "channel" | "c" | "user")).and_then(|i| parts.get(i + 1));
    parts.iter().find(|p| p.starts_with('@')).or(after).or(parts.last()).copied().unwrap_or_default()
}

fn is_channel(text: &str) -> bool {
    text.len() == 24 && text.starts_with("UC") && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn videos(body: &str) -> Result<Report, String> {
    let read = || -> windows::core::Result<(String, Vec<Entry>)> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(body))?;
        let first = |node: &windows::Data::Xml::Dom::IXmlNode, path: &str| {
            // Akış birkaç ad alanı kullanıyor, yalnızca ada bakılır.
            node.SelectSingleNode(&HSTRING::from(path)).and_then(|n| n.InnerText()).map(|t| t.to_string_lossy()).unwrap_or_default()
        };
        let owner = document.SelectSingleNode(&HSTRING::from("/*/*[local-name()='title']")).and_then(|n| n.InnerText()).map(|t| t.to_string_lossy()).unwrap_or_default();
        let nodes = document.GetElementsByTagName(&HSTRING::from("entry"))?;
        let mut found = vec![];
        for i in 0..nodes.Length()? {
            let node = nodes.Item(i)?;
            let id = first(&node, "*[local-name()='videoId']");
            let views: i64 = first(&node, ".//*[local-name()='statistics']/@views").parse().unwrap_or(0);
            let at = moment::parse(&first(&node, "*[local-name()='published']")).unwrap_or(0);
            found.push(Entry {
                title: first(&node, "*[local-name()='title']"),
                detail: moment::ago(at),
                value: number(views as f64, 0),
                link: format!("https://www.youtube.com/watch?v={}", encode(&id)),
                warn: false,
            });
        }
        Ok((owner, found))
    };
    let (owner, found) = read().map_err(|e| e.message())?;
    let latest = found.first().map(|video| video.value.clone()).unwrap_or_default();
    Ok(Report {
        badge: if latest.is_empty() { tr("Video yok").into() } else { latest.clone() },
        big: latest,
        sub: owner,
        entries: found,
        empty: tr("Kanalda video yok"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todays_sales_are_added_per_currency() {
        let charges = json!({"data": [
            {"amount": 129900, "amount_refunded": 0, "currency": "try", "paid": true, "created": 1000, "billing_details": {"name": "Ada"}, "payment_intent": "pi_1"},
            {"amount": 5000, "amount_refunded": 1000, "currency": "usd", "paid": true, "created": 1001, "description": "Plan", "id": "ch_2"},
            {"amount": 700, "currency": "jpy", "paid": false, "created": 1002, "id": "ch_3"},
            {"amount": 900, "currency": "usd", "paid": true, "created": 10, "id": "ch_4"}]});
        let report = sales(&charges, &json!({"available": [{"amount": 250, "currency": "eur"}]}), 500);
        assert_eq!(report.big, "₺1.299,00 + $40,00");
        assert_eq!(report.sub, "Bakiye €2,50");
        assert_eq!((report.entries[0].title.as_str(), report.entries[2].value.as_str(), report.entries[2].warn), ("Ada", "700 JPY", true));
    }

    #[test]
    fn a_channel_is_found_in_any_of_its_addresses() {
        for text in ["@ornek", "https://www.youtube.com/@ornek", "youtube.com/@ornek/videos", "https://www.youtube.com/@ornek?si=12a", "https://www.youtube.com/@ornek/shorts/"] {
            assert_eq!(channel_name(text), "@ornek", "{text}");
        }
        assert_eq!(channel_name("ornek kanal"), "ornek kanal");
        assert_eq!(channel_name("https://www.youtube.com/channel/UC123/videos"), "UC123");
        assert_eq!(channel_name("https://www.youtube.com/c/Ornek/about"), "Ornek");
        assert_eq!(channel_name(""), "");
    }

    #[test]
    fn secrets_only_go_to_the_shop() {
        assert_eq!(shop_host("https://Magazam.myshopify.com/admin").as_deref(), Some("magazam.myshopify.com"));
        assert_eq!(shop_host("magazam").as_deref(), Some("magazam.myshopify.com"));
        assert_eq!(shop_host("kotu.com"), None);
        assert_eq!(parts("https://a.b/c/d?e").unwrap(), ("a.b", "/c/d?e".into()));
        assert!(events("https://baska.com/x.ics").is_err());
    }

    #[test]
    fn orders_and_issues_are_summed_up() {
        let answer = json!({"data": {"orders": {"nodes": [
            {"legacyResourceId": "7", "name": "#1002", "createdAt": "1970-01-01T01:00:00Z", "displayFulfillmentStatus": "UNFULFILLED", "cancelledAt": null, "currentTotalPriceSet": {"shopMoney": {"amount": "150.5", "currencyCode": "TRY"}}},
            {"legacyResourceId": "6", "name": "#1001", "createdAt": "1970-01-01T00:00:00Z", "displayFulfillmentStatus": "FULFILLED", "cancelledAt": null, "currentTotalPriceSet": {"shopMoney": {"amount": "10", "currencyCode": "TRY"}}}]}}});
        let report = orders(&answer, "m.myshopify.com", 60);
        assert_eq!((report.big.as_str(), report.sub.as_str()), ("₺150,50", "Bugün 1, bekleyen 1"));
        assert_eq!(report.entries[0].link, "https://m.myshopify.com/admin/orders/7");
        let answer = json!({"data": {"viewer": {"assignedIssues": {"nodes": [
            {"identifier": "A-1", "title": "Sonra", "priority": 0, "url": "javascript:x", "state": {"name": "Todo"}},
            {"identifier": "A-2", "title": "Acil", "priority": 1, "url": "https://linear.app/a", "dueDate": "2026-12-24", "state": {"name": "Todo"}}]}}}});
        let report = issues(&answer, Date::new(2026, 12, 25));
        assert_eq!((report.entries[0].title.as_str(), report.entries[0].warn, report.entries[1].link.as_str()), ("Acil", true, ""));
    }

    #[test]
    fn pull_requests_waiting_for_you_come_first() {
        let pull = |title: &str, n: u32| json!({"title": title, "number": n, "html_url": format!("https://github.com/a/b/pull/{n}")});
        let report = pulls(&json!({"total_count": 1, "items": [pull("Benim", 1)]}), &json!({"total_count": 1, "items": [pull("Bak", 2)]}), &Value::Null);
        assert_eq!((report.badge.as_str(), report.entries[0].title.as_str(), report.entries[0].detail.as_str()), ("1", "Bak", "İncelemeni bekliyor, a/b"));
    }

    #[test]
    fn videos_are_read_from_the_feed() {
        let body = r#"<?xml version="1.0"?><feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/" xmlns="http://www.w3.org/2005/Atom"><title>Kanal</title>
            <entry><yt:videoId>abc</yt:videoId><title>İlk</title><published>2026-12-01T10:00:00+00:00</published><media:group><media:title>x</media:title><media:community><media:statistics views="12345"/></media:community></media:group></entry></feed>"#;
        let report = videos(body).unwrap();
        assert_eq!((report.big.as_str(), report.sub.as_str(), report.entries[0].title.as_str()), ("12.345", "Kanal", "İlk"));
        assert!(is_channel("UC_x5XG1OV2P6uZZ5FSM9Ttw") && !is_channel("@ad"));
    }
}
