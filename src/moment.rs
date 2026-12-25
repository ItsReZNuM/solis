//! Servislerin verdiği zamanlar: 1970'ten beri geçen saniye ile bu
//! bilgisayarın saati arasında çeviri.

use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Time::{SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};

use crate::calendar::Date;

const DAY: i64 = 86_400;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn split(seconds: i64) -> SYSTEMTIME {
    let (date, rest) = (Date::from_days(seconds.div_euclid(DAY)), seconds.rem_euclid(DAY));
    SYSTEMTIME {
        wYear: date.year as u16,
        wMonth: date.month as u16,
        wDay: date.day as u16,
        wHour: (rest / 3600) as u16,
        wMinute: (rest / 60 % 60) as u16,
        wSecond: (rest % 60) as u16,
        ..Default::default()
    }
}

fn join(t: &SYSTEMTIME) -> i64 {
    Date::new(t.wYear as i32, t.wMonth as u32, t.wDay as u32).to_days() * DAY + t.wHour as i64 * 3600 + t.wMinute as i64 * 60 + t.wSecond as i64
}

/// O anın buradaki günü ve gece yarısından beri dakikası.
pub fn local(seconds: i64) -> (Date, u32) {
    let (utc, mut here) = (split(seconds), SYSTEMTIME::default());
    if unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut here) }.is_err() {
        here = utc;
    }
    (Date::new(here.wYear as i32, here.wMonth as u32, here.wDay as u32), here.wHour as u32 * 60 + here.wMinute as u32)
}

/// Buradaki bir gün ve dakikanın 1970'ten beri saniyesi.
pub fn at(date: Date, minute: u32) -> i64 {
    let here = split(date.to_days() * DAY + minute as i64 * 60);
    let mut utc = SYSTEMTIME::default();
    match unsafe { TzSpecificLocalTimeToSystemTime(None, &here, &mut utc) } {
        Ok(()) => join(&utc),
        Err(_) => join(&here),
    }
}

/// `2026-12-25T10:30:00Z` veya `+03:00` ile biten yazılış.
pub fn parse(text: &str) -> Option<i64> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let date = Date::parse(text.get(..10)?)?;
    let seconds = date.to_days() * DAY + number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)?;
    let zone = text.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let shift = match zone.as_bytes().first() {
        Some(sign @ (b'+' | b'-')) => {
            let minutes = zone.get(1..3)?.parse::<i64>().ok()? * 60 + zone.get(4..6)?.parse::<i64>().ok()?;
            if *sign == b'+' { minutes } else { -minutes }
        }
        _ => 0,
    };
    Some(seconds - shift * 60)
}

/// "3 sa önce" gibi.
pub fn ago(seconds: i64) -> String {
    crate::recent::ago(UNIX_EPOCH + std::time::Duration::from_secs(seconds.max(0) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_are_taken_into_account() {
        assert_eq!(parse("1970-01-02T00:00:00Z"), Some(DAY));
        assert_eq!(parse("1970-01-01T03:00:05.123+03:00"), Some(5));
        assert_eq!(parse("1969-12-31T19:00:00-05:00"), Some(0));
        assert_eq!(parse("bozuk"), None);
    }

    #[test]
    fn local_time_goes_both_ways() {
        let date = Date::new(2026, 12, 25);
        assert_eq!(local(at(date, 615)), (date, 615));
    }
}
