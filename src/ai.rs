//! Hızlı soru sorulan yapay zekâlar. Anahtar yoksa soru, servisin kendi
//! uygulamasında veya sitesinde açılır; kullanıcı kendi anahtarını yazdıysa
//! cevap doğrudan servisten alınır.

use serde_json::{Value, json};

use crate::lang::tr;
use crate::http::{Call, encode};
use crate::marks;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ai {
    #[default]
    Claude,
    Openai,
    Gemini,
    Deepseek,
}

/// Konuşmanın bir adımı.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub mine: bool,
    pub text: String,
}

/// Sorunun servisin kendi yerinde nasıl açılacağı.
#[derive(Debug, PartialEq)]
pub struct Opening {
    pub link: String,
    /// Adrese sığmadı veya servis desteklemiyor: yazı panoya konmalı.
    pub paste: bool,
}

/// Windows bundan uzun web adreslerini açmıyor.
const LINK_LIMIT: usize = 2000;
const RULES: &str = "You answer inside a small desktop card. Reply in the language of the user's message. \
    Be brief and direct. Use plain text only: no Markdown, no headings, no tables.";

impl Ai {
    pub const ALL: [Ai; 4] = [Ai::Claude, Ai::Openai, Ai::Gemini, Ai::Deepseek];

    pub fn name(self) -> &'static str {
        ["Claude", "ChatGPT", "Gemini", "DeepSeek"][self as usize]
    }

    pub fn mark(self) -> &'static str {
        [marks::CLAUDE, marks::OPENAI, marks::GEMINI, marks::DEEPSEEK][self as usize]
    }

    pub fn hue(self) -> f32 {
        [40.0, 165.0, 265.0, 250.0][self as usize]
    }

    /// Anahtarın kasadaki adı.
    pub fn key(self) -> &'static str {
        ["claude", "openai", "gemini", "deepseek"][self as usize]
    }

    /// Anahtarın alındığı sayfa.
    pub fn key_page(self) -> &'static str {
        [
            "https://platform.claude.com/settings/keys",
            "https://platform.openai.com/api-keys",
            "https://aistudio.google.com/apikey",
            "https://platform.deepseek.com/api_keys",
        ][self as usize]
    }

    fn host(self) -> &'static str {
        ["api.anthropic.com", "api.openai.com", "generativelanguage.googleapis.com", "api.deepseek.com"][self as usize]
    }

    /// `app`: Claude'un masaüstü uygulaması kurulu mu?
    pub fn open(self, prompt: &str, app: bool) -> Opening {
        let q = encode(prompt);
        let (plain, asked) = match self {
            Ai::Claude if app => ("claude://claude.ai/new", Some(format!("claude://claude.ai/new?q={q}"))),
            Ai::Claude => ("https://claude.ai/new", Some(format!("https://claude.ai/new?q={q}"))),
            Ai::Openai => ("https://chatgpt.com/", Some(format!("https://chatgpt.com/?q={q}"))),
            // İkisinin de belgelenmiş bir soru adresi yok.
            Ai::Gemini => ("https://gemini.google.com/app", None),
            Ai::Deepseek => ("https://chat.deepseek.com/", None),
        };
        match asked.filter(|link| !prompt.is_empty() && link.len() <= LINK_LIMIT) {
            Some(link) => Opening { link, paste: false },
            None => Opening { link: plain.into(), paste: !prompt.is_empty() },
        }
    }

    fn call(self, key: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let bearer = format!("Bearer {key}");
        let mut headers = match self {
            Ai::Claude => vec![("x-api-key", key), ("anthropic-version", "2023-06-01"), ("anthropic-beta", "server-side-fallback-2026-07-01")],
            Ai::Gemini => vec![("x-goog-api-key", key)],
            Ai::Openai | Ai::Deepseek => vec![("Authorization", bearer.as_str())],
        };
        let body = body.map(|b| b.to_string());
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        let (status, text) = Call { host: self.host(), path, headers: &headers, body: body.as_deref(), patient: body.is_some(), ..Default::default() }.send()?;
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        match status {
            200 => Ok(value),
            401 | 403 => Err(tr("Anahtar kabul edilmedi. Sağ üstteki anahtardan yenisini yazabilirsin.").into()),
            429 => Err(tr("Servis şu an daha fazla soru almıyor: kota dolmuş ya da çok sık sorulmuş olabilir.").into()),
            _ => Err(value["error"]["message"].as_str().map_or(trf!("{} {} döndürdü.", self.name(), status), |m| m.chars().take(300).collect())),
        }
    }

    /// Bu anahtarla kullanılabilen modeller, önerilen başta.
    pub fn models(self, key: &str) -> Result<Vec<String>, String> {
        let path = match self {
            Ai::Claude => "/v1/models?limit=100",
            Ai::Openai => "/v1/models",
            Ai::Gemini => "/v1beta/models?pageSize=200",
            Ai::Deepseek => "/models",
        };
        let models = pick(self, &self.call(key, path, None)?);
        if models.is_empty() { Err(tr("Bu anahtarla kullanılabilen model bulunamadı.").into()) } else { Ok(models) }
    }

    pub fn ask(self, key: &str, model: &str, turns: &[Turn]) -> Result<String, String> {
        let messages = |mine: &str, other: &str| -> Vec<Value> { turns.iter().map(|t| json!({"role": if t.mine { mine } else { other }, "content": t.text})).collect() };
        let (path, body) = match self {
            Ai::Claude => {
                let mut body = json!({"model": model, "max_tokens": 16000, "system": RULES, "messages": messages("user", "assistant")});
                // Güvenlik süzgecine takılan soruyu servis başka bir modele sorar; eski modeller bunu tanımıyor.
                if ["claude-opus-5", "claude-sonnet-5", "claude-fable-5"].iter().any(|new| model.starts_with(new)) {
                    body["fallbacks"] = json!("default");
                }
                ("/v1/messages".into(), body)
            }
            Ai::Openai => ("/v1/responses".into(), json!({
                "model": model, "instructions": RULES, "input": messages("user", "assistant"), "store": false,
            })),
            Ai::Gemini => (format!("/v1beta/models/{}:generateContent", encode(model)), json!({
                "systemInstruction": {"parts": [{"text": RULES}]},
                "contents": turns.iter().map(|t| json!({"role": if t.mine { "user" } else { "model" }, "parts": [{"text": t.text}]})).collect::<Vec<_>>(),
            })),
            Ai::Deepseek => {
                let mut all = vec![json!({"role": "system", "content": RULES})];
                all.extend(messages("user", "assistant"));
                ("/chat/completions".into(), json!({"model": model, "messages": all, "stream": false}))
            }
        };
        answer(self, &self.call(key, &path, Some(body))?)
    }
}

/// Model listesinden sohbete uygun olanlar.
fn pick(ai: Ai, list: &Value) -> Vec<String> {
    let id = |m: &Value| m["id"].as_str().map(str::to_owned);
    let rows = |name: &str| list[name].as_array().cloned().unwrap_or_default();
    match ai {
        Ai::Claude => {
            let mut all: Vec<String> = rows("data").iter().filter_map(id).collect();
            if let Some(at) = all.iter().position(|m| m == "claude-opus-5-6") {
                let first = all.remove(at);
                all.insert(0, first);
            }
            all
        }
        Ai::Openai => {
            const OTHER: [&str; 10] = ["audio", "realtime", "image", "transcribe", "tts", "search", "instruct", "embedding", "codex", "live"];
            let mut all: Vec<(i64, String)> = rows("data")
                .iter()
                .filter_map(|m| Some((m["created"].as_i64().unwrap_or(0), id(m)?)))
                .filter(|(_, name)| name.starts_with("gpt-") && !OTHER.iter().any(|o| name.contains(o)))
                .collect();
            all.sort_by(|a, b| b.cmp(a));
            all.into_iter().map(|(_, name)| name).collect()
        }
        Ai::Gemini => {
            const OTHER: [&str; 6] = ["image", "tts", "audio", "embedding", "live", "robotics"];
            let mut all: Vec<String> = rows("models")
                .iter()
                .filter(|m| m["supportedGenerationMethods"].as_array().is_some_and(|a| a.iter().any(|v| v == "generateContent")))
                .filter_map(|m| m["name"].as_str()?.strip_prefix("models/").map(str::to_owned))
                .filter(|name| name.starts_with("gemini") && !OTHER.iter().any(|o| name.contains(o)))
                .collect();
            // Her zaman en yeni sürümü gösteren adlar başa.
            all.sort_by_key(|name| !name.ends_with("-latest"));
            all
        }
        Ai::Deepseek => rows("data").iter().filter_map(id).collect(),
    }
}

/// Cevabın yazısı.
fn answer(ai: Ai, body: &Value) -> Result<String, String> {
    let texts = |rows: &Value, kind: &str| -> String {
        rows.as_array().into_iter().flatten().filter(|b| kind.is_empty() || b["type"] == kind).filter_map(|b| b["text"].as_str()).collect()
    };
    let (text, cut) = match ai {
        Ai::Claude => {
            if body["stop_reason"] == "refusal" {
                return Err(tr("Claude bu soruyu cevaplamak istemedi.").into());
            }
            (texts(&body["content"], "text"), body["stop_reason"] == "max_tokens")
        }
        Ai::Openai => {
            let parts = body["output"].as_array().into_iter().flatten().filter(|o| o["type"] == "message");
            (parts.map(|o| texts(&o["content"], "output_text")).collect(), body["status"] == "incomplete")
        }
        Ai::Gemini => {
            let first = &body["candidates"][0];
            (texts(&first["content"]["parts"], ""), first["finishReason"] == "MAX_TOKENS")
        }
        Ai::Deepseek => {
            let first = &body["choices"][0];
            (first["message"]["content"].as_str().unwrap_or_default().into(), first["finish_reason"] == "length")
        }
    };
    let text = text.trim();
    match (text.is_empty(), cut) {
        (true, _) => Err(tr("Boş cevap geldi, bir daha dener misin?").into()),
        (_, true) => Ok(trf!("{}\n\n(Cevap uzunluk sınırında kesildi.)", text)),
        _ => Ok(text.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_open_in_the_right_place() {
        assert_eq!(Ai::Claude.open("a b", true), Opening { link: "claude://claude.ai/new?q=a%20b".into(), paste: false });
        assert_eq!(Ai::Openai.open("a", false).link, "https://chatgpt.com/?q=a");
        assert!(Ai::Gemini.open("a", false).paste);
        assert_eq!(Ai::Openai.open(&"ş".repeat(900), false), Opening { link: "https://chatgpt.com/".into(), paste: true });
        assert!(!Ai::Deepseek.open("", false).paste);
    }

    #[test]
    fn every_answer_shape_is_read() {
        let claude = json!({"stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "Selam"}]});
        assert_eq!(answer(Ai::Claude, &claude).unwrap(), "Selam");
        assert!(answer(Ai::Claude, &json!({"stop_reason": "refusal", "content": []})).is_err());
        let openai = json!({"status": "completed", "output": [{"type": "reasoning"}, {"type": "message", "content": [{"type": "output_text", "text": "Selam"}]}]});
        assert_eq!(answer(Ai::Openai, &openai).unwrap(), "Selam");
        assert_eq!(answer(Ai::Gemini, &json!({"candidates": [{"content": {"parts": [{"text": "Se"}, {"text": "lam"}]}}]})).unwrap(), "Selam");
        assert_eq!(answer(Ai::Deepseek, &json!({"choices": [{"message": {"content": "Selam"}}]})).unwrap(), "Selam");
        assert!(answer(Ai::Gemini, &json!({})).is_err());
    }

    #[test]
    fn only_chat_models_are_offered() {
        let list = json!({"data": [{"id": "gpt-5", "created": 1}, {"id": "gpt-6", "created": 2}, {"id": "gpt-image-2", "created": 3}, {"id": "whisper-1", "created": 4}]});
        assert_eq!(pick(Ai::Openai, &list), ["gpt-6", "gpt-5"]);
        let list = json!({"models": [
            {"name": "models/gemini-3-pro", "supportedGenerationMethods": ["generateContent"]},
            {"name": "models/gemini-flash-latest", "supportedGenerationMethods": ["generateContent"]},
            {"name": "models/gemini-embedding-1", "supportedGenerationMethods": ["embedContent"]}]});
        assert_eq!(pick(Ai::Gemini, &list), ["gemini-flash-latest", "gemini-3-pro"]);
        assert_eq!(pick(Ai::Claude, &json!({"data": [{"id": "claude-x"}, {"id": "claude-opus-5-6"}]}))[0], "claude-opus-5-6");
    }
}
