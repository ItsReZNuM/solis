//! Fiyatlar, haberler ve kullanıcının hesaplarından gelenler. Yalnızca gösterilenler istenir,
//! tazeyken yeniden sorulmaz.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::time::{Duration, Instant};

use crate::finance::{self, Asset, Quote, Range};
use crate::limits::{self, Limit};
use crate::news::{self, Item, Topic};
use crate::services::{Report, Service};
use crate::shortcuts::{self, Project};
use crate::{App, catalog};

const QUOTE_AGE: Duration = Duration::from_secs(5 * 60);
const NEWS_AGE: Duration = Duration::from_secs(15 * 60);
const REPORT_AGE: Duration = Duration::from_secs(5 * 60);
/// Diskten okunanlar.
const LOCAL_AGE: Duration = Duration::from_secs(50);
/// Hata sonrası bu kadar beklenir.
const RETRY: Duration = Duration::from_secs(60);

struct Shelf<K, V> {
    ready: HashMap<K, (V, Instant)>,
    asked: HashSet<K>,
    failed: HashMap<K, (Instant, String)>,
}

impl<K, V> Default for Shelf<K, V> {
    fn default() -> Self {
        Self { ready: HashMap::new(), asked: HashSet::new(), failed: HashMap::new() }
    }
}

impl<K: Hash + Eq + Clone, V> Shelf<K, V> {
    /// İstenmesi gerekiyorsa işaretler ve `true` döner.
    fn ask(&mut self, key: &K, age: Duration, now: Instant) -> bool {
        let fresh = |at: &Instant, age| now.duration_since(*at) < age;
        if self.ready.get(key).is_some_and(|(_, at)| fresh(at, age)) || self.failed.get(key).is_some_and(|(at, _)| fresh(at, RETRY)) {
            return false;
        }
        self.asked.insert(key.clone())
    }

    fn answer(&mut self, key: K, value: Result<V, String>, now: Instant) {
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
    /// Hesap değişince eski hesabın yoldaki cevabı atılsın diye artar.
    round: Cell<u32>,
    limits: RefCell<Shelf<(), Limits>>,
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
        self.round.set(self.round.get() + 1);
        self.linked.borrow_mut().remove(&service);
        self.reports.borrow_mut().forget(&service);
    }

    pub fn want_report(&self, service: Service) {
        if !self.is_linked(service) || !self.reports.borrow_mut().ask(&service, REPORT_AGE, Instant::now()) {
            return;
        }
        let round = self.round.get();
        catalog::worker(move || {
            let report = service.fetch();
            arrived(move |app| {
                let mut reports = app.feeds.reports.borrow_mut();
                if app.feeds.round.get() == round {
                    reports.answer(service, report, Instant::now());
                } else {
                    // Bu arada bir hesap değişti: hangisininki belli değil, yeniden sorulur.
                    reports.asked.remove(&service);
                }
            });
        });
    }

    /// Limitler ve Claude Code'un bağlı olup olmadığı.
    pub fn limits(&self) -> Option<(Vec<Limit>, Option<bool>)> {
        if self.limits.borrow_mut().ask(&(), LOCAL_AGE, Instant::now()) {
            catalog::worker(|| {
                let found = (limits::read(), limits::claude_link());
                arrived(move |app| app.feeds.limits.borrow_mut().answer((), Ok(found), Instant::now()));
            });
        }
        self.limits.borrow().ready.get(&()).map(|(found, _)| found.clone())
    }

    pub fn forget_limits(&self) {
        self.limits.borrow_mut().forget(&());
    }

    /// Cursor'ın son projeleri. Cursor kurulu değilse hata, okunurken `None`.
    pub fn projects(&self) -> Option<Result<Vec<Project>, ()>> {
        if self.projects.borrow_mut().ask(&(), LOCAL_AGE, Instant::now()) {
            catalog::worker(|| {
                let found = shortcuts::projects().ok_or_else(String::new);
                arrived(move |app| app.feeds.projects.borrow_mut().answer((), found, Instant::now()));
            });
        }
        let shelf = self.projects.borrow();
        if shelf.failed.contains_key(&()) { Some(Err(())) } else { shelf.ready.get(&()).map(|(found, _)| Ok(found.clone())) }
    }

    pub fn want_quote(&self, asset: &Asset, range: Range) {
        let key = (asset.clone(), range);
        if !self.quotes.borrow_mut().ask(&key, QUOTE_AGE, Instant::now()) {
            return;
        }
        catalog::worker(move || {
            let quote = finance::fetch(&key.0, key.1).inspect_err(|e| crate::log(&format!("fiyat alınamadı ({}): {e}", key.0.name())));
            arrived(move |app| app.feeds.quotes.borrow_mut().answer(key, quote, Instant::now()));
        });
    }

    pub fn want_news(&self, topic: Topic) {
        if !self.news.borrow_mut().ask(&topic, NEWS_AGE, Instant::now()) {
            return;
        }
        catalog::worker(move || {
            let items = news::fetch(topic).inspect_err(|e| crate::log(&format!("haberler alınamadı ({}): {e}", topic.name())));
            arrived(move |app| app.feeds.news.borrow_mut().answer(topic, items, Instant::now()));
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
        assert!(shelf.ask(&1, s(300), t));
        assert!(!shelf.ask(&1, s(300), t));
        shelf.answer(1, Err("yok".into()), t);
        assert!(!shelf.ask(&1, s(300), t + s(30)));
        assert!(shelf.ask(&1, s(300), t + s(61)));
        shelf.answer(1, Ok(7), t + s(61));
        assert!(!shelf.ask(&1, s(300), t + s(300)));
        assert!(shelf.ask(&1, s(300), t + s(361)));
    }
}
