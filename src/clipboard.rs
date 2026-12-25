//! Panoya yazı koyar ve son kopyalanan yazıyı okur.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::{Result, w};

pub fn set(text: &str) -> Result<()> {
    put(text, false)
}

/// Şifre: Win+V geçmişine ve buluta gitmesin.
pub fn set_secret(text: &str) -> Result<()> {
    put(text, true)
}

fn put(text: &str, secret: bool) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(None)?;
        let result = (|| {
            EmptyClipboard()?;
            // Önce kurallar, en son yazı: kurallardan biri konamazsa yazı hiç konmaz.
            if secret {
                for rule in [
                    w!("ExcludeClipboardContentFromMonitorProcessing"),
                    w!("CanIncludeInClipboardHistory"),
                    w!("CanUploadToCloudClipboard"),
                ] {
                    // İçindeki sıfır "hayır" demek.
                    give(RegisterClipboardFormatW(rule), &[0, 0])?;
                }
            }
            give(CF_UNICODETEXT.0 as u32, &wide)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Pano açıkken bir biçimi doldurur.
unsafe fn give(format: u32, data: &[u16]) -> Result<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2)?;
        let to = GlobalLock(memory).cast::<u16>();
        let result = if to.is_null() {
            Err(windows::core::Error::from_thread())
        } else {
            std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(format, Some(HANDLE(memory.0))).map(|_| ())
        };
        // Başarılıysa bellek artık panonun.
        if result.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        result
    }
}

/// Kopyalanan yazının en çok `most` harfi. Parola yöneticilerinin "izlenmesin"
/// dediği içerik okunmaz.
pub fn text(most: usize) -> Option<String> {
    unsafe {
        for private in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")] {
            if IsClipboardFormatAvailable(RegisterClipboardFormatW(private)).is_ok() {
                return None;
            }
        }
        OpenClipboard(None).ok()?;
        let read = || {
            let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
            let from = GlobalLock(memory).cast::<u16>();
            if from.is_null() {
                return None;
            }
            let limit = (GlobalSize(memory) / 2).min(most);
            let wide = std::slice::from_raw_parts(from, limit);
            let text = String::from_utf16_lossy(&wide[..wide.iter().position(|c| *c == 0).unwrap_or(limit)]);
            let _ = GlobalUnlock(memory);
            Some(text)
        };
        let text = read();
        let _ = CloseClipboard();
        text
    }
}

/// Bilinen anahtar başlangıçları.
const KEYS: [&str; 8] = ["sk-", "sk_live_", "rk_live_", "ghp_", "github_pat_", "AKIA", "lin_api_", "Bearer "];

/// Uzun bir yazının içinde bile anahtar olduğu belli olanlar.
fn holds_key(text: &str) -> bool {
    let key = |start: &str| {
        text.match_indices(start).any(|(at, _)| {
            let after = text[at + start.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).count();
            after >= 8 && !text[..at].ends_with(|c: char| c.is_alphanumeric())
        })
    };
    // Adresin içine yazılmış parola: `https://ad:parola@sunucu`.
    let signed = text.split("://").skip(1).any(|rest| {
        let host = rest.split(|c: char| c.is_whitespace() || "/?#".contains(c)).next().unwrap_or_default();
        host.rsplit_once('@').is_some_and(|(who, _)| who.contains(':'))
    });
    signed || text.contains("PRIVATE KEY-----") || KEYS.into_iter().any(key)
}

fn is_mail(text: &str) -> bool {
    let plain = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || ".-_+".contains(c));
    text.split_once('@').is_some_and(|(name, host)| plain(name) && plain(host) && host.contains('.') && !host.ends_with('.'))
}

/// Parolaya ya da anahtara benziyor mu? Harfle rakamı veya işareti karıştıran
/// tek parça yazı ekranda gösterilmez, yapay zekâya önerilmez.
pub fn looks_secret(text: &str) -> bool {
    let text = text.trim();
    if holds_key(text) {
        return true;
    }
    if is_mail(text) {
        return false;
    }
    let link = text.contains("://") || text.starts_with("www.") || text.contains(['\\', '/']) && !text.contains(['+', '=']);
    let mixed = text.chars().any(char::is_alphabetic) && text.chars().any(|c| !c.is_alphabetic() && !"-'’.,?".contains(c));
    text.chars().count() >= 6 && !text.contains(char::is_whitespace) && !link && mixed
}

#[cfg(test)]
mod tests {
    use super::looks_secret;

    #[test]
    fn passwords_are_told_apart_from_ordinary_text() {
        for secret in ["ornek1234.!", "Gizli!Kelime", "sk-ant-api03-Ab12", "ghp_a1B2c3D4", "  parola99\n", "aB3/x9+Zk2==", "https://ad:gizli@sunucu.com/x", "API_KEY = sk-ornek123456 # deneme", "Authorization: Bearer abcdef123456", "-----BEGIN PRIVATE KEY-----\nabc"] {
            assert!(looks_secret(secret), "{secret}");
        }
        for plain in ["merhaba", "Yarın 14:30 toplantı", "https://a.b/c?x=1", "C:\\a1\\b.txt", "e-posta", "12345678", "kısa1", "", "ad.soyad@ornek.com", "task-force-alpha toplantısı", "https://a.b/@ad:1"] {
            assert!(!looks_secret(plain), "{plain}");
        }
    }
}
