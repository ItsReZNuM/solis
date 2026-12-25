//! Takvim dosyası (iCalendar) okuma: Google Takvim'in gizli adresi bu biçimde
//! cevap verir. Yinelenen etkinliklerin yaygın biçimleri açılır.

use crate::lang::tr;
use crate::calendar::Date;
use crate::moment;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub day: Date,
    /// Gece yarısından beri dakika, tüm gün sürüyorsa `None`.
    pub minute: Option<u32>,
    pub title: String,
}

#[derive(Default)]
struct Rule {
    every: String,
    interval: i64,
    until: Option<Date>,
    count: Option<usize>,
    /// Haftanın günleri, 0 pazartesi. İlk sayı ayın kaçıncısı olduğu: 2 ikinci,
    /// -1 sonuncu, 0 hepsi.
    days: Vec<(i64, i64)>,
    /// Ayın günleri; eksiler sondan sayılır.
    dates: Vec<i64>,
}

/// `from` gününden başlayan `days` gündeki etkinlikler, sırayla.
pub fn upcoming(text: &str, from: Date, days: i64) -> Vec<Event> {
    let flat = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let to = from.add_days(days);
    let mut found = vec![];
    // Bir dizinin tek başına değiştirilmiş günleri ayrı etkinlik olarak gelir.
    let mut moved: Vec<(String, Date)> = vec![];
    let blocks: Vec<&str> = flat.split("BEGIN:VEVENT\n").skip(1).filter_map(|b| b.split("END:VEVENT").next()).collect();
    for block in &blocks {
        if let Some((_, id)) = field(block, "RECURRENCE-ID")
            && let Some((day, _)) = when(id)
        {
            moved.push((field(block, "UID").map_or(String::new(), |f| f.1.into()), day));
        }
    }
    for block in blocks {
        let Some((day, minute)) = field(block, "DTSTART").and_then(|(_, value)| when(value)) else { continue };
        if field(block, "STATUS").is_some_and(|(_, s)| s == "CANCELLED") {
            continue;
        }
        let title = field(block, "SUMMARY").map_or(tr("(Adsız)").into(), |(_, t)| t.replace("\\,", ",").replace("\\;", ";").replace("\\n", " ").replace("\\\\", "\\"));
        let id = field(block, "UID").map_or("", |f| f.1);
        let mut skipped: Vec<Date> = block.lines().filter(|l| l.starts_with("EXDATE")).filter_map(|l| l.split_once(':')).flat_map(|(_, v)| v.split(',')).filter_map(|v| Some(when(v)?.0)).collect();
        let rule = field(block, "RRULE").map(|(_, r)| rule(r));
        if rule.is_some() {
            skipped.extend(moved.iter().filter(|(uid, _)| uid == id).map(|(_, day)| *day));
        }
        // Gece yarısı biten etkinlik ertesi güne taşmaz.
        let end = field(block, "DTEND").and_then(|(_, v)| when(v)).map_or(day, |(end, m)| if m.unwrap_or(0) == 0 && end > day { end.add_days(-1) } else { end });
        // Birkaç gün süren etkinlik bugün hâlâ sürüyor olabilir.
        let length = (end.to_days() - day.to_days()).max(0);
        let days = match rule {
            Some(rule) => repeats(day, &rule, from.add_days(-length), to),
            None => vec![day],
        };
        let shown = days.into_iter().filter(|d| d.add_days(length) >= from && *d < to && !skipped.contains(d));
        found.extend(shown.map(|day| Event { day: day.max(from), minute: minute.filter(|_| day >= from), title: title.clone() }));
    }
    found.sort_by_key(|e| (e.day, e.minute));
    found
}

/// Alanın parametreleri ve değeri.
fn field<'a>(block: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    // Hatırlatıcının kendi alanları etkinliğinkilerle karışmasın.
    let own = block.split("BEGIN:VALARM").next()?;
    own.lines().find_map(|line| {
        let rest = line.strip_prefix(name)?;
        if !rest.starts_with([':', ';']) {
            return None;
        }
        let (parameters, value) = rest.split_once(':')?;
        Some((parameters, value.trim()))
    })
}

/// `20261225`, `20261225T143000` veya `20261225T113000Z`.
fn when(value: &str) -> Option<(Date, Option<u32>)> {
    let number = |from: usize, to: usize| value.get(from..to)?.parse::<u32>().ok();
    let day = Date::new(number(0, 4)? as i32, number(4, 6)?, number(6, 8)?);
    if !(1..=12).contains(&day.month) || !(1..=31).contains(&day.day) {
        return None;
    }
    if value.len() < 13 {
        return Some((day, None));
    }
    let minute = number(9, 11)? * 60 + number(11, 13)?;
    if value.ends_with('Z') {
        let (day, minute) = moment::local(day.to_days() * 86_400 + minute as i64 * 60);
        return Some((day, Some(minute)));
    }
    // Saat dilimi yazılıysa da takvimin sahibinin saatidir.
    Some((day, Some(minute)))
}

fn rule(text: &str) -> Rule {
    let mut rule = Rule { interval: 1, ..Default::default() };
    for (name, value) in text.split(';').filter_map(|p| p.split_once('=')) {
        match name {
            "FREQ" => rule.every = value.into(),
            "INTERVAL" => rule.interval = value.parse().unwrap_or(1).max(1),
            "UNTIL" => rule.until = when(value).map(|w| w.0),
            "COUNT" => rule.count = value.parse().ok(),
            "BYDAY" => rule.days = value.split(',').filter_map(weekday).collect(),
            "BYMONTHDAY" => rule.dates = value.split(',').filter_map(|d| d.parse().ok()).collect(),
            _ => {}
        }
    }
    // Bilinmeyen bir kural yanlış günlere yazılmasın, yalnızca ilk gün kalsın.
    if text.contains("BYSETPOS=") {
        rule.every.clear();
    }
    rule
}

/// `TU` her salı, `2TU` ikinci salı, `-1FR` son cuma.
fn weekday(text: &str) -> Option<(i64, i64)> {
    let (nth, name) = text.split_at_checked(text.len().checked_sub(2)?)?;
    let day = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|n| *n == name)?;
    Some((if nth.is_empty() { 0 } else { nth.parse().ok()? }, day as i64))
}

/// Gün, ayın kurallarına uyuyor mu? Kural yoksa başlangıcın gününe bakılır.
fn in_month(day: Date, start: Date, rule: &Rule) -> bool {
    let (at, left) = (day.day as i64, day.shift_month(1).to_days() - day.to_days());
    if !rule.dates.is_empty() && !rule.dates.iter().any(|d| *d == at || *d == -left) {
        return false;
    }
    if rule.days.is_empty() {
        return !rule.dates.is_empty() || day.day == start.day;
    }
    let (nth, last) = ((at - 1) / 7 + 1, -((left - 1) / 7 + 1));
    rule.days.iter().any(|(n, weekday)| *weekday == day.weekday() && (*n == 0 || *n == nth || *n == last))
}

fn repeats(start: Date, rule: &Rule, from: Date, to: Date) -> Vec<Date> {
    let last = rule.until.filter(|u| *u < to).unwrap_or(to);
    let mut found = vec![];
    let mut seen = 0;
    // Yüzyıllık bir dizi bile kısa sürede biter: en çok 40 bin gün gezilir.
    let begin = match rule.count {
        None => start.max(from),
        Some(_) => start,
    };
    let monday = |d: Date| d.to_days() - d.weekday();
    for offset in 0..40_000 {
        let day = begin.add_days(offset);
        if day > last || rule.count.is_some_and(|c| seen >= c) {
            break;
        }
        let gap = day.to_days() - start.to_days();
        let months = (day.year - start.year) as i64 * 12 + day.month as i64 - start.month as i64;
        let hit = match rule.every.as_str() {
            "DAILY" => gap % rule.interval == 0 && (rule.days.is_empty() || rule.days.iter().any(|d| d.1 == day.weekday())),
            "WEEKLY" => {
                let weeks = (monday(day) - monday(start)) / 7;
                weeks % rule.interval == 0 && if rule.days.is_empty() { day.weekday() == start.weekday() } else { rule.days.iter().any(|d| d.1 == day.weekday()) }
            }
            "MONTHLY" => months % rule.interval == 0 && in_month(day, start, rule),
            "YEARLY" => day.month == start.month && (months / 12) % rule.interval == 0 && in_month(day, start, rule),
            _ => gap == 0,
        };
        if hit {
            seen += 1;
            found.push(day);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendar(events: &str) -> String {
        format!("BEGIN:VCALENDAR\r\n{}\r\nEND:VCALENDAR", events.replace('\n', "\r\n"))
    }

    #[test]
    fn plain_and_repeating_events_are_listed() {
        let text = calendar(
            "BEGIN:VEVENT\nUID:1\nDTSTART;TZID=Europe/Istanbul:20261201T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR\nEXDATE;TZID=Europe/Istanbul:20261228T090000\nSUMMARY:Topla\n ntı\\, kısa\nBEGIN:VALARM\nSUMMARY:x\nEND:VALARM\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:2\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261227\nSUMMARY:Gezi\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:3\nDTSTART;VALUE=DATE:20200101\nRRULE:FREQ=YEARLY\nSUMMARY:Yılbaşı\nEND:VEVENT",
        );
        let found = upcoming(&text, Date::new(2026, 12, 25), 14);
        let short: Vec<(u32, Option<u32>, &str)> = found.iter().map(|e| (e.day.day, e.minute, e.title.as_str())).collect();
        assert_eq!(short, [
            (25, None, "Gezi"),
            (25, Some(540), "Toplantı, kısa"),
            (1, None, "Yılbaşı"),
            (1, Some(540), "Toplantı, kısa"),
            (4, Some(540), "Toplantı, kısa"),
        ]);
    }

    #[test]
    fn numbered_weekdays_and_long_events_fall_on_the_right_day() {
        let days = |lines: &str, from: Date, count: i64| -> Vec<(u32, u32)> {
            let text = calendar(&format!("BEGIN:VEVENT\nUID:1\n{lines}\nSUMMARY:x\nEND:VEVENT"));
            upcoming(&text, from, count).iter().map(|e| (e.day.month, e.day.day)).collect()
        };
        let from = Date::new(2026, 12, 25);
        // 8 Aralık 2026 ikinci salı, 25 Aralık son cuma.
        assert_eq!(days("DTSTART:20261208T090000\nRRULE:FREQ=MONTHLY;BYDAY=2TU", from, 60), [(1, 12), (2, 9)]);
        assert_eq!(days("DTSTART:20261127T090000\nRRULE:FREQ=MONTHLY;BYDAY=-1FR", from, 40), [(12, 25), (1, 29)]);
        assert_eq!(days("DTSTART:20261130T090000\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1", from, 40), [(12, 31), (1, 31)]);
        assert_eq!(days("DTSTART:20261201T090000\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU;BYSETPOS=-1", from, 40), []);
        // Gece yarısı biten dün bitti; üç günlük yinelenen hâlâ sürüyor.
        assert_eq!(days("DTSTART:20261224T200000\nDTEND:20261225T000000", from, 5), []);
        assert_eq!(days("DTSTART;VALUE=DATE:20261217\nDTEND;VALUE=DATE:20261220\nRRULE:FREQ=WEEKLY", from, 5), [(12, 25)]);
    }

    #[test]
    fn counted_and_moved_events_stop_in_time() {
        let text = calendar(
            "BEGIN:VEVENT\nUID:1\nDTSTART:20261223T060000Z\nRRULE:FREQ=DAILY;COUNT=4\nSUMMARY:Spor\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:1\nRECURRENCE-ID:20261226T060000Z\nDTSTART:20261227T060000Z\nSUMMARY:Spor\nEND:VEVENT",
        );
        let found = upcoming(&text, Date::new(2026, 12, 25), 14);
        assert_eq!(found.iter().map(|e| e.day.day).collect::<Vec<_>>(), [25, 27]);
        assert!(upcoming("", Date::new(2026, 12, 25), 14).is_empty());
    }
}
