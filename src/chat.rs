//! Yapay zekâya hızlı soru kartı. Konuşma yalnızca bellekte durur; kart yeni
//! bir konuşmaya geçince veya program kapanınca yok olur.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::Win32::System::Registry::{HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW};
use windows::core::w;

use crate::lang::tr;
use crate::ai::{Ai, Turn};
use crate::cards::{line, list, words};
use crate::notice::News;
use crate::widgets::{Card, Kind};
use crate::{App, CardState, Line, Setting, catalog, clipboard, launch, vault};

/// Kopyalanan yazıyla yapılabilecek işler: düğmesi ve sorusu.
const JOBS: [(&str, &str); 4] = [
    ("Özetle", "Şu yazıyı kısaca özetle"),
    ("Çevir", "Şu yazı Türkçeyse İngilizceye, değilse Türkçeye çevir"),
    ("Açıkla", "Şunu basitçe açıkla"),
    ("Düzelt", "Şu yazının yazım ve anlatım hatalarını düzelt, yalnızca düzeltilmiş halini ver"),
];

/// Kopyalanan yazının en çok bu kadarı sorulur.
const LONG: usize = 100_000;

#[derive(Clone, Copy, Default, PartialEq)]
enum View {
    #[default]
    Talk,
    Models,
    Key,
}

#[derive(Default)]
pub struct Chat {
    ai: Cell<Ai>,
    view: Cell<View>,
    turns: RefCell<Vec<Turn>>,
    busy: Cell<bool>,
    problem: RefCell<String>,
    /// Kart açılırken panoda duran yazı.
    note: RefCell<String>,
    models: RefCell<HashMap<Ai, Vec<String>>>,
    keys: RefCell<HashMap<Ai, bool>>,
    /// Kopyalanan yazı `LONG`'a sığmadı.
    cut: Cell<bool>,
    /// "Anahtarı sil"e bir kez basıldı, ikincisi siler.
    sure: Cell<bool>,
    /// Anahtar değişince eski hesabın model listesi atılsın diye artar.
    account: Cell<u32>,
    /// Konuşma değişince eski sorunun cevabı atılsın diye artar.
    round: Cell<u32>,
}

pub fn ai_of(kind: Kind) -> Option<Ai> {
    Some(match kind {
        Kind::Claude => Ai::Claude,
        Kind::ChatGpt => Ai::Openai,
        Kind::Gemini => Ai::Gemini,
        Kind::DeepSeek => Ai::Deepseek,
        _ => return None,
    })
}

/// Claude'un masaüstü uygulaması adreslerini karşılıyor mu?
fn has_claude_app() -> bool {
    let mut key = HKEY::default();
    unsafe {
        let found = RegOpenKeyExW(HKEY_CLASSES_ROOT, w!("claude\\shell\\open\\command"), None, KEY_READ, &mut key).is_ok();
        if found {
            let _ = RegCloseKey(key);
        }
        found
    }
}

impl Chat {
    /// Kart açılıyor. Pano yalnızca bu anda okunur.
    pub fn opened(&self, ai: Option<Ai>) {
        let copied = clipboard::text(LONG).filter(|text| !clipboard::looks_secret(text)).unwrap_or_default();
        self.cut.set(copied.encode_utf16().count() >= LONG);
        self.sure.set(false);
        self.note.replace(copied.trim().to_owned());
        self.view.set(View::Talk);
        if let Some(ai) = ai {
            self.switch(ai);
        }
    }

    /// Anahtar ve model sayfasından sohbete döner. Zaten oradaysa `false`.
    pub fn back(&self) -> bool {
        self.sure.set(false);
        self.view.replace(View::Talk) != View::Talk
    }

    fn switch(&self, ai: Ai) {
        if self.ai.replace(ai) != ai {
            self.restart();
        }
    }

    fn restart(&self) {
        self.round.set(self.round.get() + 1);
        self.busy.set(false);
        self.turns.borrow_mut().clear();
        self.problem.borrow_mut().clear();
        self.view.set(View::Talk);
    }

    fn has_key(&self, ai: Ai) -> bool {
        *self.keys.borrow_mut().entry(ai).or_insert_with(|| vault::load(ai.key()).is_some())
    }

    fn model(&self, app: &App, ai: Ai) -> Option<String> {
        app.tiles.saved().models.get(ai.key()).cloned().or_else(|| self.models.borrow().get(&ai)?.first().cloned())
    }

    pub fn state(&self, app: &App) -> (CardState, Vec<Line>) {
        let ai = self.ai.get();
        let (keyed, turns, note) = (self.has_key(ai), self.turns.borrow(), self.note.borrow());
        let model = self.model(app, ai);
        let base = CardState {
            title: ai.name().into(),
            sub: if keyed { model.clone().unwrap_or(tr("Model seç").into()) } else { String::new() }.into(),
            value: ai.hue(),
            settings: list(Ai::ALL.map(|a| Setting { name: a.mark().into(), value: a.name().into(), on: a == ai, ..Default::default() }).to_vec()),
            warn: self.busy.get(),
            ..Default::default()
        };
        match self.view.get() {
            View::Models => {
                let models = self.models.borrow();
                let lines = models.get(&ai).into_iter().flatten().map(|m| line(if Some(m) == model.as_ref() { "\u{E73E}" } else { " " }, m.as_str())).collect();
                let problem = self.problem.borrow();
                let note = if problem.is_empty() { tr("Modeller soruluyor…") } else { &problem };
                (CardState { mode: 2, note: note.into(), ..base }, lines)
            }
            View::Key => {
                let note = trf!(
                    "Cevaplar bu kartta görünsün istersen {0} API anahtarını yaz. Anahtar Windows'un şifreli kasasında durur, yalnızca {0} sunucusuna gider. API kullanımı aboneliğinden ayrı ücretlendirilir.",
                    ai.name()
                );
                let actions: &[&str] = if keyed { &[tr("Anahtar sayfasını aç"), if self.sure.get() { tr("Silinsin mi?") } else { tr("Anahtarı sil") }] } else { &[tr("Anahtar sayfasını aç")] };
                (CardState { mode: 3, note: note.into(), big: self.problem.borrow().as_str().into(), actions: words(actions), secret: true, ask: tr("API anahtarı").into(), ..base }, vec![])
            }
            View::Talk => {
                let ask = trf!("{} sor", dative(ai));
                match turns.iter().rev().find(|t| t.mine) {
                    Some(question) => {
                        let answer = turns.last().filter(|t| !t.mine);
                        let problem = self.problem.borrow();
                        let note = answer.map_or(if self.busy.get() { tr("Düşünüyor…") } else { &problem }, |t| &t.text);
                        (CardState { mode: 1, big: question.text.as_str().into(), note: note.into(), ask: tr("Devam et").into(), actions: words(&[tr("Kopyala"), tr("Yeni konuşma")]), ..base }, vec![])
                    }
                    None => {
                        let shown: String = note.chars().take(600).collect();
                        let jobs: Vec<&str> = if shown.is_empty() { vec![] } else { JOBS.iter().map(|j| tr(j.0)).collect() };
                        let fill = match (self.cut.get() && !jobs.is_empty(), keyed) {
                            (true, _) => tr("Yazı çok uzun, ilk 100.000 harfi sorulur."),
                            (_, true) => "",
                            _ => tr("Soru kendi uygulamasında açılır."),
                        };
                        (CardState { mode: 0, note: shown.into(), ask: ask.into(), actions: words(&jobs), fill: fill.into(), ..base }, vec![])
                    }
                }
            }
        }
    }

    /// 0..9 alttaki düğmeler, 10 model, 11 anahtar, 20 ve sonrası yapay zekâ seçimi.
    pub fn action(&self, app: &App, which: usize) {
        let ai = self.ai.get();
        let sure = self.sure.take();
        match (which, self.view.get()) {
            (10, View::Models) | (11, View::Key) => self.view.set(View::Talk),
            (10, _) => {
                self.view.set(View::Models);
                self.want_models(ai);
            }
            (11, _) => {
                self.problem.borrow_mut().clear();
                self.view.set(View::Key);
            }
            (20.., _) => {
                if let Some(ai) = Ai::ALL.get(which - 20) {
                    self.view.set(View::Talk);
                    self.switch(*ai);
                }
            }
            (0, View::Key) => {
                launch(ai.key_page());
                app.island.close();
            }
            (_, View::Key) => {
                if !sure {
                    return self.sure.set(true);
                }
                if let Err(e) = vault::forget(ai.key()) {
                    self.problem.replace(trf!("Anahtar silinemedi: {}", e));
                    return;
                }
                self.account.set(self.account.get() + 1);
                self.keys.borrow_mut().remove(&ai);
                self.models.borrow_mut().remove(&ai);
                self.restart();
            }
            (0, View::Talk) if !self.turns.borrow().is_empty() => {
                let answer = self.turns.borrow().last().filter(|t| !t.mine).map(|t| t.text.clone());
                crate::cards::copy(answer);
            }
            (_, View::Talk) if !self.turns.borrow().is_empty() => self.restart(),
            (_, View::Talk) => {
                if let Some((_, job)) = JOBS.get(which) {
                    let prompt = format!("{}:\n\n{}", tr(job), self.note.borrow());
                    self.ask(app, &prompt);
                }
            }
            _ => {}
        }
    }

    pub fn pick_model(&self, app: &App, row: usize) {
        let ai = self.ai.get();
        let model = self.models.borrow().get(&ai).and_then(|m| m.get(row).cloned());
        if let Some(model) = model {
            app.tiles.change_saved(|s| _ = s.models.insert(ai.key().into(), model));
        }
        self.view.set(View::Talk);
    }

    pub fn text(&self, app: &App, text: &str) {
        let (ai, text) = (self.ai.get(), text.trim());
        if text.is_empty() {
            return;
        }
        if self.view.get() != View::Key {
            return self.ask(app, text);
        }
        match vault::save(ai.key(), text) {
            Ok(()) => {
                self.account.set(self.account.get() + 1);
                self.keys.borrow_mut().insert(ai, true);
                self.models.borrow_mut().remove(&ai);
                self.problem.borrow_mut().clear();
                self.view.set(View::Models);
                self.want_models(ai);
            }
            Err(e) => _ = self.problem.replace(e),
        }
    }

    fn want_models(&self, ai: Ai) {
        if self.models.borrow().contains_key(&ai) {
            return;
        }
        self.problem.borrow_mut().clear();
        let account = self.account.get();
        catalog::worker(move || {
            let models = vault::load(ai.key()).ok_or(tr("Anahtar yok").to_owned()).and_then(|key| ai.models(&key));
            crate::on_app(move |app| {
                let chat = &app.cards.chat;
                if chat.account.get() != account {
                    return;
                }
                match models {
                    Ok(models) => _ = chat.models.borrow_mut().insert(ai, models),
                    Err(e) if chat.ai.get() == ai => _ = chat.problem.replace(e),
                    Err(_) => {}
                }
                app.cards.refresh_only(app, &[Card::Chat]);
            });
        });
    }

    fn ask(&self, app: &App, prompt: &str) {
        let ai = self.ai.get();
        if self.busy.get() {
            return;
        }
        if !self.has_key(ai) {
            let opening = ai.open(prompt, has_claude_app());
            if opening.paste {
                crate::cards::copy(Some(prompt.to_owned()));
                app.notice.show(app, News {
                    glyph: "\u{E8C8}",
                    name: tr("Sorun kopyalandı").into(),
                    detail: trf!("{} açılınca Ctrl+V ile yapıştır", ai.name()),
                    hue: ai.hue(),
                    ..Default::default()
                });
            }
            launch(&opening.link);
            return app.island.close();
        }
        self.problem.borrow_mut().clear();
        {
            let mut turns = self.turns.borrow_mut();
            // Cevapsız kalan soru yenisiyle değişir, iki soru art arda gitmez.
            if turns.last().is_some_and(|t| t.mine) {
                turns.pop();
            }
            turns.push(Turn { mine: true, text: prompt.to_owned() });
        }
        self.busy.set(true);
        let (turns, round) = (self.turns.borrow().clone(), self.round.get());
        let model = self.model(app, ai);
        catalog::worker(move || {
            let answer = (|| {
                let key = vault::load(ai.key()).ok_or(tr("Anahtar bulunamadı"))?;
                let model = match model {
                    Some(model) => model,
                    None => ai.models(&key)?.swap_remove(0),
                };
                ai.ask(&key, &model, &turns)
            })();
            crate::on_app(move |app| {
                let chat = &app.cards.chat;
                if chat.round.get() != round {
                    return;
                }
                chat.busy.set(false);
                match answer {
                    Ok(text) => chat.turns.borrow_mut().push(Turn { mine: false, text }),
                    Err(e) => _ = chat.problem.replace(e),
                }
                app.cards.refresh_only(app, &[Card::Chat]);
            });
        });
    }
}

/// "Claude'a", "ChatGPT'ye"...
pub fn dative(ai: Ai) -> &'static str {
    if crate::lang::english() {
        return ["Claude", "ChatGPT", "Gemini", "DeepSeek"][ai as usize];
    }
    ["Claude'a", "ChatGPT'ye", "Gemini'ye", "DeepSeek'e"][ai as usize]
}
