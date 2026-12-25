//! Yapay zekâ kullanım limitleri. Codex kendi oturum dosyalarına, Claude Code
//! ise durum satırına yazar; ikisi de yalnızca bu bilgisayarda okunur ve
//! hiçbir yere gönderilmez.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::lang::tr;
use crate::{config, moment};

/// Claude Code'un durum satırı olarak çalıştırdığı komutun bayrağı.
const FLAG: &str = "--claude-limits";

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub name: String,
    /// 0 ile 1 arası.
    pub used: f32,
    /// Sıfırlanacağı an, 1970'ten beri saniye.
    pub resets: i64,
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
    let short: Vec<String> = claude(limits, 0).iter().map(|l| format!("{} %{:.0}", l.name.trim_start_matches("Claude, "), l.used * 100.0)).collect();
    let _ = write!(std::io::stdout(), "{}", if short.is_empty() { word(&body["model"]["display_name"]) } else { short.join(" · ") });
    true
}

fn word(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

/// Süresi dolan pencere sıfırlanmıştır, eski oranı gösterilmez.
fn limit(name: String, window: &Value, percent: &str, now: i64) -> Option<Limit> {
    let used = window[percent].as_f64()? as f32 / 100.0;
    let resets = window["resets_at"].as_i64().unwrap_or(0);
    Some(Limit { name, used: if resets > 0 && resets <= now { 0.0 } else { used }, resets })
}

fn claude(limits: &Value, now: i64) -> Vec<Limit> {
    [("five_hour", tr("Claude, 5 saat")), ("seven_day", tr("Claude, hafta"))].iter().filter_map(|(key, name)| limit((*name).into(), &limits[*key], "used_percentage", now)).collect()
}

fn codex(line: &str, now: i64) -> Option<Vec<Limit>> {
    let value: Value = serde_json::from_str(line).ok()?;
    let limits = &value["payload"]["rate_limits"];
    if value["payload"]["type"] != "token_count" || !limits.is_object() {
        return None;
    }
    let found = ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let window = &limits[*key];
            let name = match window["window_minutes"].as_i64()? {
                m if m < 1440 => trf!("ChatGPT, {} saat", (m as f64 / 60.0).round()),
                10_080 => tr("ChatGPT, hafta").into(),
                m => trf!("ChatGPT, {} gün", (m as f64 / 1440.0).round()),
            };
            limit(name, window, "used_percent", now)
        })
        .collect();
    Some(found)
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
    let now = moment::now();
    let mut found = file()
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|v| claude(&v, now))
        .unwrap_or_default();
    if let Some(root) = home(".codex\\sessions") {
        found.extend(sessions(&root).iter().filter_map(|f| tail(f)?.lines().rev().find_map(|l| codex(l, now))).next().unwrap_or_default());
    }
    found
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
        let all = claude(&json!({"five_hour": {"used_percentage": 42.4, "resets_at": 200}, "seven_day": {"used_percentage": 80, "resets_at": 50}}), 100);
        assert_eq!((all[0].name.as_str(), all[1].used), ("Claude, 5 saat", 0.0));
        assert!((all[0].used - 0.424).abs() < 1e-5);
        let line = r#"{"payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":12.0,"window_minutes":300,"resets_at":900},"secondary":{"used_percent":5,"window_minutes":10080,"resets_at":900}}}}"#;
        let all = codex(line, 100).unwrap();
        assert_eq!((all[0].name.as_str(), all[1].name.as_str(), all[0].used), ("ChatGPT, 5 saat", "ChatGPT, hafta", 0.12));
        assert_eq!(codex("{}", 0), None);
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
