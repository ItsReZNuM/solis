//! Fiyatlar, haberler ve kullanıcının hesaplarından gelenler. Yalnızca gösterilenler istenir,
//! tazeyken yeniden sorulmaz.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use crate::finance::{self, Asset, Quote, Range};
use crate::limits::{self, Ai, Limit};
use crate::news::{self, Item, Topic};
use crate::services::{Report, Service};
use crate::projects::{self, Project};
use crate::{App, catalog, moment};

const QUOTE_AGE: Duration = Duration::from_secs(5 * 60);
const NEWS_AGE: Duration = Duration::from_secs(15 * 60);
const REPORT_AGE: Duration = Duration::from_secs(5 * 60);
/// Diskten okunanlar.
const LOCAL_AGE: Duration = Duration::from_secs(50);
/// Bardaki Gemini ve DeepSeek limitleri: Gemini'yi sormak her seferinde bir program açar.
pub const SLOW_LIMITS: Duration = Duration::from_secs(30 * 60);
/// Kart açıkken daha tazesi istenir.
pub const FRESH_LIMITS: Duration = Duration::from_secs(2 * 60);
/// Hata sonrası bu kadar beklenir.
const RETRY: Duration = Duration::from_secs(60);
/// Bardaki limit sorulamadıysa bir sonraki deneme.
const FAILED_LIMITS: Duration = Duration::from_secs(5 * 60);

struct Shelf<K, V> {
    ready: HashMap<K, (V, Instant)>,
    /// Yoldaki istekler ve sıra numaraları. Bu arada unutulanın cevabı geçersizdir.
    asked: HashMap<K, u32>,
    turn: u32,
    failed: HashMap<K, (Instant, String)>,
}

impl<K, V> Default for Shelf<K, V> {
    fn default() -> Self {
        Self { ready: HashMap::new(), asked: HashMap::new(), turn: 0, failed: HashMap::new() }
    }
}

impl<K: Hash + Eq + Clone, V> Shelf<K, V> {
    /// İstenmesi gerekiyorsa işaretler ve cevabın getireceği sıra numarasını döner.
    fn ask(&mut self, key: &K, age: Duration, now: Instant) -> Option<u32> {
        let fresh = |at: &Instant, age| now.duration_since(*at) < age;
        if self.ready.get(key).is_some_and(|(_, at)| fresh(at, age)) || self.failed.get(key).is_some_and(|(at, _)| fresh(at, RETRY)) || self.asked.contains_key(key) {
            return None;
        }
        self.turn += 1;
        self.asked.insert(key.clone(), self.turn);
        Some(self.turn)
    }

    fn answer(&mut self, key: K, turn: u32, value: Result<V, String>, now: Instant) {
        if self.asked.get(&key) != Some(&turn) {
            return;
        }
        self.asked.remove(&key);
        match value {
            Ok(value) => {
                self.failed.remove(&key);
                self.ready.insert(key, (value, now));
            }
            Err(e) => {
                self.failed.insert(key, (now, e));
            }
        }
    }

    fn forget(&mut self, key: &K) {
        self.ready.remove(key);
        self.asked.remove(key);
        self.failed.remove(key);
    }
}

/// Limitler ve Claude Code bağlantısı (yoksa boş).
type Limits = (Vec<Limit>, Option<bool>);

#[derive(Default)]
pub struct Feeds {
    quotes: RefCell<Shelf<(Asset, Range), Quote>>,
    news: RefCell<Shelf<Topic, Vec<Item>>>,
    reports: RefCell<Shelf<Service, Report>>,
    linked: RefCell<HashMap<Service, bool>>,
    limits: RefCell<Shelf<(), Limits>>,
    asked_limits: RefCell<Shelf<Ai, Vec<Limit>>>,
    deepseek: Cell<Option<bool>>,
    projects: RefCell<Shelf<(), Vec<Project>>>,
}

impl Feeds {
    pub fn quote(&self, asset: &Asset, range: Range) -> Option<Quote> {
        self.quotes.borrow().ready.get(&(asset.clone(), range)).map(|(quote, _)| quote.clone())
    }

    pub fn news(&self, topic: Topic) -> Vec<Item> {
        self.news.borrow().ready.get(&topic).map(|(items, _)| items.clone()).unwrap_or_default()
    }

    pub fn quote_failed(&self, asset: &Asset, range: Range) -> bool {
        self.quotes.borrow().failed.contains_key(&(asset.clone(), range))
    }

    pub fn failed(&self, topic: Topic) -> bool {
        self.news.borrow().failed.contains_key(&topic)
    }

    pub fn is_linked(&self, service: Service) -> bool {
        *self.linked.borrow_mut().entry(service).or_insert_with(|| service.is_linked())
    }

    pub fn report(&self, service: Service) -> Option<Report> {
        self.reports.borrow().ready.get(&service).map(|(report, _)| report.clone())
    }

    /// Son isteğin neden olmadığı.
    pub fn problem(&self, service: Service) -> Option<String> {
        self.reports.borrow().failed.get(&service).map(|(_, e)| e.clone())
    }

    /// Hesap bağlandı, ayrıldı veya elle yenilendi: eldeki bilgi atılır.
    pub fn relink(&self, service: Service) {
        self.linked.borrow_mut().remove(&service);
        self.reports.borrow_mut().forget(&service);
    }

    pub fn want_report(&self, service: Service) {
        if !self.is_linked(service) {
            return;
        }
        let Some(turn) = self.reports.borrow_mut().ask(&service, REPORT_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let report = service.fetch();
            arrived(move |app| app.feeds.reports.borrow_mut().answer(service, turn, report, Instant::now()));
        });
    }

    /// Bu yapay zekâların limitlerini gerekiyorsa yeniler; `age` sorulanlar içindir.
    pub fn want_limits(&self, all: &[Ai], age: Duration) {
        if let Some(turn) = self.limits.borrow_mut().ask(&(), LOCAL_AGE, Instant::now()) {
            catalog::worker(move || {
                let found = (limits::read(), limits::claude_link());
                arrived(move |app| app.feeds.limits.borrow_mut().answer((), turn, Ok(found), Instant::now()));
            });
        }
        for ai in all.iter().copied().filter(|ai| ai.is_remote()) {
            let mut shelf = self.asked_limits.borrow_mut();
            // Kurulu olmayan araç da her dakika yeniden aranmasın.
            let waits = shelf.failed.get(&ai).is_some_and(|(at, _)| at.elapsed() < age.min(FAILED_LIMITS));
            if waits || (ai == Ai::DeepSeek && !self.has_deepseek()) {
                continue;
            }
            let Some(turn) = shelf.ask(&ai, age, Instant::now()) else { continue };
            catalog::worker(move || {
                let found = ai.ask();
                arrived(move |app| app.feeds.asked_limits.borrow_mut().answer(ai, turn, found, Instant::now()));
            });
        }
    }

    /// Eldeki limitler, `Ai::ALL` sırasıyla. Diskten henüz okunmadıysa boş.
    pub fn limits(&self) -> Option<Vec<Limit>> {
        let (local, asked, now) = (self.limits.borrow(), self.asked_limits.borrow(), moment::now());
        let local = &local.ready.get(&())?.0.0;
        let asked = Ai::ALL.iter().filter_map(|ai| asked.ready.get(ai)).flat_map(|(found, _)| found);
        Some(local.iter().chain(asked).map(|l| l.clone().at(now)).collect())
    }

    /// Claude Code bu bilgisayarda var mı, varsa bağlı mı?
    pub fn claude_link(&self) -> Option<bool> {
        self.limits.borrow().ready.get(&())?.0.1
    }

    pub fn has_deepseek(&self) -> bool {
        self.deepseek.get().unwrap_or_else(|| {
            self.deepseek.set(Some(limits::has_key()));
            self.deepseek.get() == Some(true)
        })
    }

    /// Limitin son sorulduğunda neden gelmediği.
    pub fn limit_problem(&self, ai: Ai) -> Option<String> {
        self.asked_limits.borrow().failed.get(&ai).map(|(_, e)| e.clone())
    }

    /// Claude ya da DeepSeek bağlandı veya ayrıldı.
    pub fn forget_limit(&self, ai: Ai) {
        if ai == Ai::DeepSeek {
            self.asked_limits.borrow_mut().forget(&ai);
            self.deepseek.set(None);
        } else {
            self.limits.borrow_mut().forget(&());
        }
    }

    /// Cursor'ın son projeleri. Cursor kurulu değilse hata, okunurken `None`.
    pub fn projects(&self) -> Option<Result<Vec<Project>, ()>> {
        if let Some(turn) = self.projects.borrow_mut().ask(&(), LOCAL_AGE, Instant::now()) {
            catalog::worker(move || {
                let found = projects::all().ok_or_else(String::new);
                arrived(move |app| app.feeds.projects.borrow_mut().answer((), turn, found, Instant::now()));
            });
        }
        let shelf = self.projects.borrow();
        if shelf.failed.contains_key(&()) { Some(Err(())) } else { shelf.ready.get(&()).map(|(found, _)| Ok(found.clone())) }
    }

    pub fn want_quote(&self, asset: &Asset, range: Range) {
        let key = (asset.clone(), range);
        let Some(turn) = self.quotes.borrow_mut().ask(&key, QUOTE_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let quote = finance::fetch(&key.0, key.1).inspect_err(|e| crate::log(&format!("fiyat alınamadı ({}): {e}", key.0.name())));
            arrived(move |app| app.feeds.quotes.borrow_mut().answer(key, turn, quote, Instant::now()));
        });
    }

    pub fn want_news(&self, topic: Topic) {
        let Some(turn) = self.news.borrow_mut().ask(&topic, NEWS_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let items = news::fetch(topic).inspect_err(|e| crate::log(&format!("haberler alınamadı ({}): {e}", topic.name())));
            arrived(move |app| app.feeds.news.borrow_mut().answer(topic, turn, items, Instant::now()));
        });
    }
}

fn arrived(store: impl FnOnce(&App) + Send + 'static) {
    crate::on_app(move |app| {
        store(app);
        app.tiles.feeds_changed(app);
        app.cards.refresh(app);
        app.search.prices_changed();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_asked_twice_while_fresh() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut shelf: Shelf<u8, u8> = Shelf::default();
        let first = shelf.ask(&1, s(300), t).unwrap();
        assert!(shelf.ask(&1, s(300), t).is_none());
        shelf.answer(1, first, Err("yok".into()), t);
        assert!(shelf.ask(&1, s(300), t + s(30)).is_none());
        let second = shelf.ask(&1, s(300), t + s(61)).unwrap();
        shelf.answer(1, second, Ok(7), t + s(61));
        assert!(shelf.ask(&1, s(300), t + s(300)).is_none());
        assert!(shelf.ask(&1, s(300), t + s(361)).is_some());
    }

    #[test]
    fn answers_for_a_forgotten_account_are_thrown_away() {
        let (t, s) = (Instant::now(), Duration::from_secs(300));
        let mut shelf: Shelf<u8, u8> = Shelf::default();
        let old = shelf.ask(&1, s, t).unwrap();
        shelf.forget(&1);
        let new = shelf.ask(&1, s, t).unwrap();
        shelf.answer(1, old, Ok(1), t);
        assert!(shelf.ready.is_empty() && shelf.ask(&1, s, t).is_none());
        shelf.answer(1, new, Ok(2), t);
        assert_eq!(shelf.ready[&1].0, 2);
    }
}
