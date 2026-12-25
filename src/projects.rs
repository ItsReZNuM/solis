//! Cursor'da son açılan projeler, onun kendi klasöründen okunur.

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use serde_json::Value;

use crate::http::encode;

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub path: String,
    pub used: SystemTime,
}

impl Project {
    pub fn link(&self) -> String {
        let path: Vec<String> = self.path.split('/').map(encode).collect();
        format!("cursor://file/{}", path.join("/").replacen("%3A", ":", 1))
    }
}

/// Cursor'da son açılan klasörler. Cursor yoksa `None`. Diskten okur.
pub fn all() -> Option<Vec<Project>> {
    let root = Path::new(&std::env::var_os("APPDATA")?).join("Cursor\\User\\workspaceStorage");
    let mut all: Vec<Project> = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let file = entry.path().join("workspace.json");
            let body: Value = serde_json::from_str(&fs::read_to_string(&file).ok()?).ok()?;
            let path = folder(body["folder"].as_str()?)?;
            let name = path.rsplit('/').find(|p| !p.is_empty())?.to_owned();
            // Klasör her açılışta değişir, dosya yalnızca ilkinde yazılır.
            let used = entry.metadata().and_then(|m| m.modified()).ok()?;
            Path::new(&path).is_dir().then_some(Project { name, path, used })
        })
        .collect();
    all.sort_by_key(|p| std::cmp::Reverse(p.used));
    all.truncate(12);
    Some(all)
}

/// `file:///c%3A/Projeler/a` → `c:/Projeler/a`.
fn folder(uri: &str) -> Option<String> {
    let text = uri.strip_prefix("file:///")?;
    let (mut bytes, mut i) = (vec![], 0);
    while i < text.len() {
        let hex = (text.as_bytes()[i] == b'%').then(|| u8::from_str_radix(text.get(i + 1..i + 3)?, 16).ok()).flatten();
        bytes.push(hex.unwrap_or(text.as_bytes()[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_folders_are_read_from_their_addresses() {
        assert_eq!(folder("file:///c%3A/%C4%B0%C5%9F/a%20b").as_deref(), Some("c:/İş/a b"));
        assert_eq!(folder("vscode-remote://ssh/x"), None);
        let project = Project { name: "b".into(), path: "c:/a b".into(), used: SystemTime::UNIX_EPOCH };
        assert_eq!(project.link(), "cursor://file/c:/a%20b");
    }
}
