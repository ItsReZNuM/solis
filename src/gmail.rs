//! Gmail'in okunmamış postaları, Google'ın kendi posta sunucusundan (IMAP,
//! TLS). Yalnızca başlıklar okunur; kutu salt okunur açıldığı için hiçbir posta
//! okundu sayılmaz, silinmez, gönderilmez.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::Networking::HostName;
use windows::Networking::Sockets::{SocketProtectionLevel, StreamSocket};
use windows::Storage::Streams::{Buffer, DataReader, DataWriter, InputStreamOptions};
use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::core::HSTRING;

use crate::lang::tr;
use crate::http::encode;

const HOST: &str = "imap.gmail.com";
const SHOWN: usize = 12;
/// Sunucu susarsa bağlantı bu kadar sonra kesilir.
const PATIENCE: Duration = Duration::from_secs(30);
const LIMIT: usize = 1 << 20;
const REFUSED: &str = "Gmail isteği kabul etmedi";

#[derive(Clone, Debug, PartialEq)]
pub struct Mail {
    pub from: String,
    pub subject: String,
    pub link: String,
}

struct Session {
    socket: StreamSocket,
    count: u32,
}

impl Session {
    fn read(&self) -> windows::core::Result<Vec<u8>> {
        let buffer = self.socket.InputStream()?.ReadAsync(&Buffer::Create(16 * 1024)?, 16 * 1024, InputStreamOptions::Partial)?.join()?;
        let mut bytes = vec![0; buffer.Length()? as usize];
        DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
        Ok(bytes)
    }

    /// Komutu gönderir, bitiş satırına kadar gelen her şeyi döndürür.
    fn command(&mut self, text: &str) -> Result<Vec<u8>, String> {
        self.count += 1;
        let tag = format!("solis{}", self.count);
        let send = || -> windows::core::Result<()> {
            let writer = DataWriter::new()?;
            writer.WriteBytes(format!("{tag} {text}\r\n").as_bytes())?;
            self.socket.OutputStream()?.WriteAsync(&writer.DetachBuffer()?)?.join()?;
            Ok(())
        };
        send().map_err(|e| e.message())?;
        let mut all = Vec::new();
        loop {
            if let Some(ok) = finished(&all, &tag) {
                return if ok { Ok(all) } else { Err(tr(REFUSED).into()) };
            }
            let part = self.read().map_err(|e| e.message())?;
            if part.is_empty() || all.len() > LIMIT {
                return Err(tr("Gmail bağlantısı kesildi").into());
            }
            all.extend(part);
        }
    }
}

/// Bitiş satırı geldiyse başarılı mı?
fn finished(all: &[u8], tag: &str) -> Option<bool> {
    let text = String::from_utf8_lossy(all);
    // Yarım satıra bakıp karar verilmesin.
    let whole = &text[..text.rfind("\r\n")?];
    let line = whole.rsplit("\r\n").next()?.strip_prefix(tag)?;
    Some(line.trim_start().to_ascii_uppercase().starts_with("OK"))
}

/// Okunmamış posta sayısı ve en yenileri. Bekletir.
pub fn fetch(address: &str, password: &str) -> Result<(usize, Vec<Mail>), String> {
    // Google uygulama şifresini dörderli gruplar halinde gösterir.
    let password: String = password.chars().filter(|c| !c.is_whitespace()).collect();
    let socket = StreamSocket::new().map_err(|e| e.message())?;
    let (done, waiting) = mpsc::channel::<()>();
    let watched = socket.clone();
    // Bağlanırken de konuşurken de sonsuza kadar beklenmez.
    thread::spawn(move || {
        if waiting.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
            let _ = watched.Close();
        }
    });
    let connect = || -> windows::core::Result<()> {
        socket.ConnectWithProtectionLevelAsync(&HostName::CreateHostName(&HSTRING::from(HOST))?, &HSTRING::from("993"), SocketProtectionLevel::Tls12)?.join()
    };
    connect().map_err(|e| trf!("Gmail'e bağlanılamadı: {}", e.message()))?;
    let mut session = Session { socket, count: 0 };
    let result = read(&mut session, address, &password);
    drop(done);
    let _ = session.socket.Close();
    result
}

fn read(session: &mut Session, address: &str, password: &str) -> Result<(usize, Vec<Mail>), String> {
    session.command(&format!("LOGIN {} {}", quoted(address)?, quoted(password)?)).map_err(|e| if e == tr(REFUSED) { tr("Gmail adresi veya uygulama şifresi kabul edilmedi").to_owned() } else { e })?;
    session.command("EXAMINE INBOX")?;
    let found = session.command("UID SEARCH X-GM-RAW \"in:inbox category:primary is:unread\"")?;
    let ids = numbers(&String::from_utf8_lossy(&found));
    let mut mails = vec![];
    if !ids.is_empty() {
        let last: Vec<String> = ids.iter().rev().take(SHOWN).map(u64::to_string).collect();
        let heads = session.command(&format!("UID FETCH {} (UID BODY.PEEK[HEADER.FIELDS (FROM SUBJECT MESSAGE-ID)])", last.join(",")))?;
        mails = headers(&heads).iter().map(|h| mail(h)).collect();
        // Sunucu eskiden yeniye verir.
        mails.reverse();
    }
    let _ = session.command("LOGOUT");
    Ok((ids.len(), mails))
}

fn quoted(text: &str) -> Result<String, String> {
    if text.chars().any(char::is_control) || !text.is_ascii() {
        return Err(tr("Adreste veya şifrede kullanılamayan bir harf var").into());
    }
    Ok(format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
}

fn numbers(answer: &str) -> Vec<u64> {
    let mut ids: Vec<u64> = answer.lines().filter_map(|l| l.strip_prefix("* SEARCH")).flat_map(str::split_whitespace).filter_map(|n| n.parse().ok()).collect();
    ids.sort_unstable();
    ids
}

/// `{123}` ile boyu bildirilen başlık parçaları.
fn headers(answer: &[u8]) -> Vec<String> {
    let mut found = vec![];
    let mut rest = answer;
    while let Some(end) = rest.windows(3).position(|w| w == b"}\r\n") {
        let size = rest[..end].iter().rposition(|b| *b == b'{').and_then(|at| std::str::from_utf8(&rest[at + 1..end]).ok()?.parse::<usize>().ok());
        rest = &rest[end + 3..];
        if let Some(size) = size {
            let size = size.min(rest.len());
            found.push(String::from_utf8_lossy(&rest[..size]).into_owned());
            rest = &rest[size..];
        }
    }
    found
}

fn mail(head: &str) -> Mail {
    // Uzun başlıklar boşlukla başlayan satırlarda sürer.
    let flat = head.replace("\r\n ", " ").replace("\r\n\t", " ");
    let field = |name: &str| {
        flat.lines().find_map(|l| l.get(..name.len()).filter(|n| n.eq_ignore_ascii_case(name)).map(|_| l[name.len()..].trim().to_owned())).unwrap_or_default()
    };
    let from = decode(&field("From:"));
    let name = from.split('<').next().unwrap_or_default().trim().trim_matches('"').trim();
    let subject = decode(&field("Subject:"));
    let id = field("Message-ID:");
    let id = id.trim_matches(['<', '>']);
    Mail {
        from: if name.is_empty() { from.trim_matches(['<', '>']).into() } else { name.into() },
        subject: if subject.is_empty() { tr("(Konu yok)").into() } else { subject },
        link: if id.is_empty() { "https://mail.google.com/mail/".into() } else { format!("https://mail.google.com/mail/#search/rfc822msgid%3A{}", encode(id)) },
    }
}

/// `=?UTF-8?B?...?=` biçiminde gelen harfler.
fn decode(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    let mut after_word = false;
    while let Some(at) = rest.find("=?") {
        let mut parts = rest[at + 2..].splitn(4, '?');
        let word = (|| {
            let (charset, kind, body) = (parts.next()?, parts.next()?, parts.next()?);
            let tail = parts.next()?.strip_prefix('=')?;
            let bytes = if kind.eq_ignore_ascii_case("b") { base64(body) } else { quoted_printable(body) };
            Some((letters(&bytes, charset), tail))
        })();
        let before = &rest[..at];
        // İki kodlu parçanın arasındaki boşluk yazıya ait değildir.
        if !(after_word && before.trim().is_empty()) {
            out.push_str(before);
        }
        match word {
            Some((word, tail)) => {
                out.push_str(&word);
                (rest, after_word) = (tail, true);
            }
            None => {
                out.push_str("=?");
                (rest, after_word) = (&rest[at + 2..], false);
            }
        }
    }
    out.push_str(rest);
    out
}

fn base64(text: &str) -> Vec<u8> {
    let (mut out, mut bits, mut count) = (vec![], 0u32, 0);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | value as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

fn quoted_printable(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < bytes.len() {
        let hex = (bytes[i] == b'=').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(if bytes[i] == b'_' { b' ' } else { bytes[i] }));
        i += if hex.is_some() { 3 } else { 1 };
    }
    out
}

fn letters(bytes: &[u8], charset: &str) -> String {
    let page = match charset.to_ascii_lowercase().as_str() {
        "iso-8859-9" | "windows-1254" => 1254,
        "iso-8859-1" | "windows-1252" => 1252,
        "iso-8859-2" => 28592,
        "windows-1251" => 1251,
        "koi8-r" => 20866,
        _ => return String::from_utf8_lossy(bytes).into_owned(),
    };
    let mut wide = vec![0u16; bytes.len()];
    let count = unsafe { MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..count.max(0) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coded_subjects_become_letters() {
        assert_eq!(decode("=?UTF-8?B?xLBsayBzYXTEscWf?="), "İlk satış");
        assert_eq!(decode("=?utf-8?Q?Sipari=C5=9F_?= =?utf-8?Q?haz=C4=B1r?="), "Sipariş hazır");
        assert_eq!(decode("Re: =?ISO-8859-9?Q?=FEifre?= yeni"), "Re: şifre yeni");
        assert_eq!(decode("yarım =?UTF-8?B"), "yarım =?UTF-8?B");
    }

    #[test]
    fn letters_are_read_from_the_answer() {
        let head = "From: \"Ada L.\" <ada@x.com>\r\nSubject: Merhaba\r\n dünya\r\nMessage-ID: <a+b@x>\r\n\r\n";
        let answer = format!("* 3 FETCH (UID 9 BODY[HEADER.FIELDS (FROM)] {{{}}}\r\n{head})\r\nsolis4 OK Success\r\n", head.len());
        let found = headers(answer.as_bytes());
        assert_eq!(found, [head]);
        let mail = mail(&found[0]);
        assert_eq!((mail.from.as_str(), mail.subject.as_str()), ("Ada L.", "Merhaba dünya"));
        assert!(mail.link.ends_with("a%2Bb%40x"));
        assert_eq!(finished(answer.as_bytes(), "solis4"), Some(true));
        assert_eq!(finished(b"* x\r\nsolis4 OK", "solis4"), None);
        assert_eq!(numbers("* SEARCH 4 2 9\r\nsolis3 OK\r\n"), [2, 4, 9]);
    }

    #[test]
    fn a_password_cannot_smuggle_commands() {
        assert!(quoted("a\r\nsolis9 DELETE INBOX").is_err());
        assert_eq!(quoted("a\"b").unwrap(), "\"a\\\"b\"");
    }
}
