//! Yapay zekâ kullanım limitleri. Codex kendi oturum dosyalarına, Claude Code
//! ise durum satırına yazar; ikisi de bu bilgisayarda okunur. Gemini'ninki
//! Google'ın kendi aracı `agy`ye, DeepSeek'in bakiyesi kendi sunucusuna sorulur.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, WaitForSingleObject};

use crate::finance::number;
use crate::http::Call;
use crate::lang::tr;
use crate::widgets::Kind;
use crate::{config, moment, vault};

/// Claude Code'un durum satırı olarak çalıştırdığı komutun bayrağı.
const FLAG: &str = "--claude-limits";

/// `agy` en çok bu kadar beklenir, milisaniye.
const PATIENCE: u32 = 30_000;
/// DeepSeek anahtarının kasadaki adı.
const KEY: &str = "deepseek";
/// DeepSeek anahtarının alındığı sayfa.
pub const KEY_PAGE: &str = "https://platform.deepseek.com/api_keys";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ai {
    Claude,
    ChatGpt,
    Gemini,
    DeepSeek,
}

impl Ai {
    pub const ALL: [Ai; 4] = [Ai::Claude, Ai::ChatGpt, Ai::Gemini, Ai::DeepSeek];

    pub fn name(self) -> &'static str {
        ["Claude", "ChatGPT", "Gemini", "DeepSeek"][self as usize]
    }

    /// Yalnızca bunu gösteren widget.
    pub fn kind(self) -> Kind {
        [Kind::Claude, Kind::ChatGpt, Kind::Gemini, Kind::DeepSeek][self as usize]
    }

    /// Diskte durmayıp sorulanlar.
    pub fn is_remote(self) -> bool {
        matches!(self, Ai::Gemini | Ai::DeepSeek)
    }

    /// Uzaktakinin limitleri. Bekletir, ayrı iş parçacığından çağrılmalı.
    pub fn ask(self) -> Result<Vec<Limit>, String> {
        match self {
            Ai::Gemini => ask_gemini(),
            Ai::DeepSeek => ask_deepseek(),
            _ => Ok(vec![]),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub ai: Ai,
    pub name: String,
    /// 0 ile 1 arası.
    pub used: f32,
    /// Sıfırlanacağı an, 1970'ten beri saniye.
    pub resets: i64,
    /// Yüzde yerine kalan para, limiti olmayan DeepSeek'te.
    pub left: String,
}

impl Limit {
    /// Süresi dolan pencere sıfırlanmıştır, eski oranı gösterilmez.
    pub fn at(mut self, now: i64) -> Self {
        if self.resets > 0 && self.resets <= now {
            self.used = 0.0;
        }
        self
    }

    pub fn is_low(&self) -> bool {
        self.used >= 0.9
    }

    /// "%42" ya da kalan para.
    pub fn text(&self) -> String {
        if self.left.is_empty() { trf!("%{}", format_args!("{:.0}", self.used * 100.0)) } else { self.left.clone() }
    }
}

fn file() -> Option<PathBuf> {
    Some(config::dir().ok()?.join("claude-limits.json"))
}

fn home(rest: &str) -> Option<PathBuf> {
    Some(Path::new(&std::env::var_os("USERPROFILE")?).join(rest))
}

/// Durum satırı olarak çağrıldıysa işini yapar ve `true` döner.
pub fn run_if_requested() -> bool {
    if std::env::args().nth(1).as_deref() != Some(FLAG) {
        return false;
    }
    let mut text = String::new();
    if std::io::stdin().take(1 << 20).read_to_string(&mut text).is_err() {
        return true;
    }
    let body: Value = serde_json::from_str(&text).unwrap_or_default();
    let limits = &body["rate_limits"];
    if limits.is_object()
        && let Some(file) = file()
    {
        // Yalnızca oranlar saklanır; klasör, oturum gibi başka hiçbir şey alınmaz.
        let kept = json!({ "five_hour": limits["five_hour"], "seven_day": limits["seven_day"] }).to_string();
        if fs::read_to_string(&file).ok().as_deref() != Some(&kept) {
            let _ = config::write(&file, &kept);
        }
    }
    let short: Vec<String> = claude(limits).iter().map(|l| format!("{} %{:.0}", l.name.trim_start_matches("Claude, "), l.used * 100.0)).collect();
    let _ = write!(std::io::stdout(), "{}", if short.is_empty() { word(&body["model"]["display_name"]) } else { short.join(" · ") });
    true
}

fn word(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn limit(ai: Ai, name: String, window: &Value, percent: &str) -> Option<Limit> {
    Some(Limit { ai, name, used: window[percent].as_f64()? as f32 / 100.0, resets: window["resets_at"].as_i64().unwrap_or(0), left: String::new() })
}

fn claude(limits: &Value) -> Vec<Limit> {
    [("five_hour", tr("Claude, 5 saat")), ("seven_day", tr("Claude, hafta"))].iter().filter_map(|(key, name)| limit(Ai::Claude, (*name).into(), &limits[*key], "used_percentage")).collect()
}

fn codex(line: &str) -> Option<Vec<Limit>> {
    let value: Value = serde_json::from_str(line).ok()?;
    let limits = &value["payload"]["rate_limits"];
    if value["payload"]["type"] != "token_count" || !limits.is_object() {
        return None;
    }
    let found: Vec<Limit> = ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let window = &limits[*key];
            let name = match window["window_minutes"].as_i64()? {
                m if m < 1440 => trf!("ChatGPT, {} saat", (m as f64 / 60.0).round()),
                10_080 => tr("ChatGPT, hafta").into(),
                m => trf!("ChatGPT, {} gün", (m as f64 / 1440.0).round()),
            };
            limit(Ai::ChatGpt, name, window, "used_percent")
        })
        .collect();
    // Boş gelen satır, önceki dolu satırı gizlemesin.
    (!found.is_empty()).then_some(found)
}

/// Yıl, ay ve gün klasörlerinin en yenisindeki en yeni oturumlar.
fn sessions(root: &Path) -> Vec<PathBuf> {
    fn newest(dir: &Path) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }
    let days = newest(root).into_iter().take(2).flat_map(|y| newest(&y)).take(3).flat_map(|m| newest(&m));
    days.flat_map(|d| newest(&d)).filter(|f| f.extension().is_some_and(|e| e == "jsonl")).take(8).collect()
}

/// Dosyanın son parçası yeter, oturumlar çok büyüyebiliyor.
fn tail(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(256 * 1024))).ok()?;
    let mut bytes = vec![];
    file.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Diskten okur, ayrı iş parçacığından çağrılmalı.
pub fn read() -> Vec<Limit> {
    let mut found = file()
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|v| claude(&v))
        .unwrap_or_default();
    if let Some(root) = home(".codex\\sessions") {
        found.extend(sessions(&root).iter().filter_map(|f| tail(f)?.lines().rev().find_map(codex)).next().unwrap_or_default());
    }
    found
}

/// `agy usage --json` hesabın limitlerini yazar; soruyu Google'a o sorar, girişi de ondadır.
fn ask_gemini() -> Result<Vec<Limit>, String> {
    let mut child = Command::new("agy")
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|_| tr("Antigravity (agy) kurulu değil"))?;
    let out = child.stdout.take();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        out.map(|o| o.take(1 << 20).read_to_string(&mut text));
        let _ = send.send(text);
    });
    let ended = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), PATIENCE) } == WAIT_OBJECT_0;
    if !ended {
        let _ = child.kill();
    }
    let well = child.wait().is_ok_and(|status| status.success());
    // Aracın geride bıraktığı bir süreç çıktıyı açık tutarsa da beklemeyiz.
    let text = receive.recv_timeout(std::time::Duration::from_secs(2)).ok().filter(|_| ended && well).ok_or(tr("Antigravity cevap vermedi"))?;
    let found = gemini(&serde_json::from_str(&text).unwrap_or_default());
    if found.is_empty() { Err(tr("Antigravity'ye giriş yap (agy login)").into()) } else { Ok(found) }
}

fn gemini(body: &Value) -> Vec<Limit> {
    let groups = body["command"]["data"]["groups"].as_array().into_iter().flatten();
    // Antigravity başka modelleri de sunabiliyor, onların limiti ayrı.
    let buckets = groups.filter(|g| g["name"].as_str().is_some_and(|n| n.contains("Gemini"))).flat_map(|g| g["buckets"].as_array().into_iter().flatten());
    let mut found: Vec<Limit> = buckets
        .filter_map(|b| {
            let name = match b["window"].as_str()? {
                "5h" => tr("Gemini, 5 saat"),
                "weekly" => tr("Gemini, hafta"),
                _ => return None,
            };
            let used = 1.0 - b["remaining_fraction"].as_f64()?.clamp(0.0, 1.0) as f32;
            let resets = b["reset_time"].as_str().and_then(moment::parse).unwrap_or(0);
            Some(Limit { ai: Ai::Gemini, name: name.into(), used, resets, left: String::new() })
        })
        .collect();
    found.sort_by_key(|l| l.resets);
    found
}

pub fn has_key() -> bool {
    vault::load(KEY).is_some()
}

pub fn save_key(key: &str) -> Result<(), String> {
    vault::save(KEY, key)
}

pub fn forget_key() -> Result<(), String> {
    vault::forget(KEY).map_err(|e| e.message())
}

fn ask_deepseek() -> Result<Vec<Limit>, String> {
    let bearer = format!("Bearer {}", vault::load(KEY).ok_or(tr("Bağlı değil"))?);
    let (status, text) = Call { host: "api.deepseek.com", path: "/user/balance", headers: &[("Authorization", &bearer)], ..Default::default() }.send()?;
    match status {
        200 => deepseek(&serde_json::from_str(&text).unwrap_or_default()).ok_or(tr("Anlaşılmayan bir cevap geldi").into()),
        401 | 403 => Err(tr("Anahtar kabul edilmedi").into()),
        _ => Err(trf!("Servis {} döndürdü", status)),
    }
}

/// Yetmeyen bakiye dolmuş limit sayılır, uyarı rengini alır.
fn deepseek(body: &Value) -> Option<Vec<Limit>> {
    let enough = body["is_available"].as_bool()?;
    let wallets = body["balance_infos"].as_array()?.iter().filter_map(|w| {
        let total = number(w["total_balance"].as_str()?.parse().ok()?, 2);
        Some(match w["currency"].as_str()? {
            "USD" => format!("${total}"),
            "CNY" => format!("¥{total}"),
            other => format!("{total} {other}"),
        })
    });
    let left = wallets.collect::<Vec<_>>().join(" · ");
    (!left.is_empty()).then(|| vec![Limit { ai: Ai::DeepSeek, name: tr("DeepSeek, bakiye").into(), used: if enough { 0.0 } else { 1.0 }, resets: 0, left }])
}

/// Claude Code'u kendi terminal penceresinde açar.
pub fn open_claude() -> std::io::Result<()> {
    let exe = home(".local\\bin\\claude.exe").filter(|p| p.exists()).map_or("claude".into(), |p| p.to_string_lossy().into_owned());
    let mut terminal = Command::new("cmd.exe");
    if let Some(home) = home("") {
        terminal.current_dir(home);
    }
    terminal.raw_arg(format!("/d /s /k \"\"{exe}\"\"")).creation_flags(CREATE_NEW_CONSOLE.0).spawn().map(drop)
}

fn settings() -> Option<PathBuf> {
    home(".claude\\settings.json")
}

fn command() -> Option<String> {
    // Git Bash ters çizgiyi yutuyor.
    let exe = std::env::current_exe().ok()?.to_string_lossy().replace('\\', "/");
    Some(format!("\"{exe}\" {FLAG}"))
}

/// Claude Code bu bilgisayarda var mı, varsa bize bağlı mı?
pub fn claude_link() -> Option<bool> {
    let path = settings()?;
    if !path.parent()?.is_dir() {
        return None;
    }
    Some(fs::read_to_string(path).is_ok_and(|text| text.contains(FLAG)))
}

/// Claude Code'un ayarına durum satırını ekler. Kullanıcının düğmeye basması gerekir.
pub fn link_claude() -> Result<(), String> {
    let path = settings().ok_or(tr("Kullanıcı klasörü bulunamadı"))?;
    let old = if path.exists() { fs::read_to_string(&path).map_err(|e| e.to_string())? } else { "{}\n".into() };
    let new = with_line(&old, &command().ok_or(tr("Programın yeri bulunamadı"))?)?;
    // Dosya Claude Code'un; değiştirmeden önceki hali yanında durur.
    if path.exists() {
        fs::copy(&path, path.with_extension("json.solis-yedek")).map_err(|e| e.to_string())?;
    }
    config::write(&path, &new).map_err(|e| e.to_string())
}

pub fn unlink_claude() -> Result<(), String> {
    let path = settings().ok_or(tr("Kullanıcı klasörü bulunamadı"))?;
    let old = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let new = without_line(&old).ok_or(tr("Ayar elle değiştirilmiş, dosyadan silmen gerekiyor"))?;
    config::write(&path, &new).map_err(|e| e.to_string())?;
    // İkisi de bizim; dosya eski halindeyken gerekmezler.
    for file in file().into_iter().chain([path.with_extension("json.solis-yedek")]) {
        let _ = fs::remove_file(file);
    }
    Ok(())
}

/// Dosyanın geri kalanı harfi harfine korunur.
fn with_line(old: &str, command: &str) -> Result<String, String> {
    let value: Value = serde_json::from_str(old.trim_start_matches('\u{feff}')).map_err(|_| tr("Claude Code'un ayar dosyası okunamadı"))?;
    let map = value.as_object().ok_or(tr("Claude Code'un ayar dosyası okunamadı"))?;
    if map.contains_key("statusLine") {
        return Err(tr("Claude Code'da zaten başka bir durum satırın var, ona dokunmadım").into());
    }
    let at = old.find('{').unwrap_or(0) + 1;
    let line = format!("\n  \"statusLine\": {}{}", json!({"type": "command", "command": command}), if map.is_empty() { "\n" } else { "," });
    Ok(format!("{}{line}{}", &old[..at], &old[at..]))
}

/// `statusLine` bizim yazdığımız içerikteyse, dosya nasıl biçimlenmiş olursa olsun çıkarır.
fn without_line(old: &str) -> Option<String> {
    let parse = |text: &str| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok();
    let mut rest = parse(old)?;
    let line = rest.as_object_mut()?.remove("statusLine")?;
    let ours = line["type"] == "command" && line["command"].as_str().is_some_and(|c| c.ends_with(FLAG)) && line.as_object()?.len() == 2;
    if !ours {
        return None;
    }
    let (from, to) = member(old, "statusLine")?;
    let new = format!("{}{}", &old[..from], &old[to..]);
    (parse(&new)? == rest).then_some(new)
}

/// En dıştaki nesnede bu adlı üyenin, bir virgülüyle birlikte yeri.
fn member(text: &str, name: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let blank = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        at
    };
    let string = |mut at: usize| {
        at += 1;
        while *bytes.get(at)? != b'"' {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        Some(at + 1)
    };
    // Önceki üyenin bittiği yer: `{` işaretinden sonrası ya da virgülün kendisi.
    let (mut before, mut at) = (text.find('{')? + 1, text.find('{')? + 1);
    loop {
        let key = blank(at);
        let key_end = string(key).filter(|_| bytes[key] == b'"')?;
        at = blank(key_end);
        let mut depth = 0;
        loop {
            match *bytes.get(at)? {
                b'"' => {
                    at = string(at)?;
                    continue;
                }
                b'{' | b'[' => depth += 1,
                b'}' | b']' if depth > 0 => depth -= 1,
                b'}' | b',' if depth == 0 => break,
                _ => {}
            }
            at += 1;
        }
        let last = bytes[at] == b'}';
        if text[key + 1..key_end - 1] == *name {
            let first = bytes[before] != b',';
            return Some(match (first, last) {
                // Sonraki üye kendi satır başıyla kalır.
                (true, false) => (before, at + 1),
                (true, true) => (before, at),
                (false, _) => (before, if last { text[..at].trim_end().len() } else { at }),
            });
        }
        if last {
            return None;
        }
        before = at;
        at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_read_from_both_tools() {
        let all = claude(&json!({"five_hour": {"used_percentage": 42.4, "resets_at": 200}, "seven_day": {"used_percentage": 80, "resets_at": 50}}));
        let all: Vec<Limit> = all.into_iter().map(|l| l.at(100)).collect();
        assert_eq!((all[0].name.as_str(), all[1].used), ("Claude, 5 saat", 0.0));
        assert!((all[0].used - 0.424).abs() < 1e-5);
        let line = r#"{"payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":12.0,"window_minutes":300,"resets_at":900},"secondary":{"used_percent":5,"window_minutes":10080,"resets_at":900}}}}"#;
        let all = codex(line).unwrap();
        assert_eq!((all[0].name.as_str(), all[1].name.as_str(), all[0].used), ("ChatGPT, 5 saat", "ChatGPT, hafta", 0.12));
        assert_eq!(codex("{}"), None);
    }

    #[test]
    fn gemini_and_deepseek_answers_are_read() {
        let bucket = |window, left, reset| json!({"window": window, "remaining_fraction": left, "reset_time": reset});
        let body = json!({"command": {"data": {"groups": [
            {"name": "Gemini Models", "buckets": [bucket("weekly", 0.75, "1970-01-08T00:00:00Z"), bucket("5h", 0.5, "1970-01-01T05:00:00Z"), json!({"window": "daily"})]},
            {"name": "Other Models", "buckets": [bucket("5h", 0.0, "1970-01-01T05:00:00Z")]}]}}});
        let all = gemini(&body);
        assert_eq!(all.iter().map(|l| (l.name.as_str(), l.used, l.resets)).collect::<Vec<_>>(), [("Gemini, 5 saat", 0.5, 18_000), ("Gemini, hafta", 0.25, 604_800)]);
        assert!(gemini(&json!({"status": "ERROR"})).is_empty());
        let body = json!({"is_available": false, "balance_infos": [{"currency": "USD", "total_balance": "1110.5"}, {"currency": "CNY", "total_balance": "2.00"}]});
        let all = deepseek(&body).unwrap();
        assert_eq!((all[0].text().as_str(), all[0].is_low()), ("$1.110,50 · ¥2,00", true));
        assert_eq!(deepseek(&json!({"error": {}})), None);
    }

    #[test]
    fn other_settings_survive_word_for_word() {
        for old in ["{\n  \"b\": 1,\n  \"a\": [2]\n}\n", "{}", "\u{feff}{\"x\": {}}", "{\r\n  \"b\": 1\r\n}\r\n"] {
            let new = with_line(old, "\"C:/a b/solis.exe\" --claude-limits").unwrap();
            let value: Value = serde_json::from_str(new.trim_start_matches('\u{feff}')).unwrap();
            assert_eq!(value["statusLine"]["command"], "\"C:/a b/solis.exe\" --claude-limits");
            assert!(with_line(&new, "x").is_err());
            let back = without_line(&new).unwrap();
            assert_eq!(back.trim_end().trim_end_matches('}').trim_end(), old.trim_end().trim_end_matches('}').trim_end());
        }
        // Claude Code dosyayı kendi biçimiyle yeniden yazmış.
        let ours = "\"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"\\\"C:/a b/solis.exe\\\" --claude-limits\"\n  }";
        assert_eq!(without_line(&format!("{{\n  \"a\": \"}},\",\n  {ours},\n  \"b\": [1, 2]\n}}")).unwrap(), "{\n  \"a\": \"},\",\n  \"b\": [1, 2]\n}");
        assert_eq!(without_line(&format!("{{\n  \"a\": 1,\n  {ours}\n}}")).unwrap(), "{\n  \"a\": 1\n}");
        assert_eq!(without_line(&format!("{{\"a\": 1, {ours}, \"b\": 2}}")).unwrap(), "{\"a\": 1, \"b\": 2}");
        assert_eq!(without_line(&ours.replace("command\",", "command\", \"padding\": 1,")), None);
        assert_eq!(without_line("{\"statusLine\": {\"type\": \"command\", \"command\": \"baska\"}}"), None);
        assert_eq!(without_line("{}"), None);
    }
}
