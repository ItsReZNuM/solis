//! Zamanlayıcının hesabı. Saat dışarıdan verilir, kendi başına çalışmaz.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Countdown {
    total: Duration,
    state: State,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Running { ends: Instant },
    Paused { left: Duration },
}

impl Countdown {
    pub fn start(total: Duration, now: Instant) -> Self {
        Self { total, state: State::Running { ends: now + total } }
    }

    pub fn left(&self, now: Instant) -> Duration {
        match self.state {
            State::Running { ends } => ends.saturating_duration_since(now),
            State::Paused { left } => left,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.left(now).is_zero()
    }

    pub fn toggle(&mut self, now: Instant) {
        self.state = match self.state {
            State::Running { .. } => State::Paused { left: self.left(now) },
            State::Paused { left } => State::Running { ends: now + left },
        };
    }

    /// Toplamı değiştirir, geçen süre aynı kalır.
    pub fn resize(&mut self, total: Duration, now: Instant) {
        let left = total.saturating_sub(self.total.saturating_sub(self.left(now)));
        self.total = total;
        self.state = match self.state {
            State::Running { .. } => State::Running { ends: now + left },
            State::Paused { .. } => State::Paused { left },
        };
    }

    pub fn add(&mut self, extra: Duration) {
        self.total += extra;
        match &mut self.state {
            State::Running { ends } => *ends += extra,
            State::Paused { left } => *left += extra,
        }
    }

    /// Kalan sürenin oranı, 1'den 0'a.
    pub fn progress(&self, now: Instant) -> f32 {
        (self.left(now).as_secs_f32() / self.total.as_secs_f32().max(0.001)).clamp(0.0, 1.0)
    }

    pub fn text(&self, now: Instant) -> String {
        format(self.left(now))
    }

    /// Gösterilen saniyenin değişeceği ana kadar geçecek süre.
    pub fn next_tick(&self, now: Instant) -> Duration {
        let part = self.left(now).subsec_millis() as u64;
        Duration::from_millis(if part == 0 { 1000 } else { part } + 5)
    }
}

/// Yukarı yuvarlanır: 5 dakikalık sayaç 05:00 ile başlar, 00:00'da biter.
pub fn format(left: Duration) -> String {
    let seconds = left.as_millis().div_ceil(1000);
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn counts_down_and_ends() {
        let t = Instant::now();
        let c = Countdown::start(S(300), t);
        assert_eq!(c.text(t), "05:00");
        assert_eq!(c.text(t + S(61)), "03:59");
        assert!(!c.is_over(t + S(299)));
        assert!(c.is_over(t + S(300)));
        assert_eq!(c.text(t + S(400)), "00:00");
    }

    #[test]
    fn pausing_keeps_the_time_left() {
        let t = Instant::now();
        let mut c = Countdown::start(S(60), t);
        c.toggle(t + S(20));
        assert_eq!(c.left(t + S(500)), S(40));
        c.toggle(t + S(500));
        assert_eq!(c.left(t + S(510)), S(30));
    }

    #[test]
    fn adding_time_extends_the_total() {
        let t = Instant::now();
        let mut c = Countdown::start(S(60), t);
        c.add(S(60));
        assert_eq!(c.left(t), S(120));
        assert_eq!(c.progress(t + S(60)), 0.5);
    }

    #[test]
    fn ticks_when_the_shown_second_changes() {
        let t = Instant::now();
        let c = Countdown::start(S(10), t);
        assert_eq!(c.next_tick(t + Duration::from_millis(250)), Duration::from_millis(755));
    }

    #[test]
    fn hours_are_shown_when_needed() {
        assert_eq!(format(S(3725)), "1:02:05");
    }

    #[test]
    fn new_length_keeps_the_time_already_passed() {
        let t = Instant::now();
        let mut c = Countdown::start(S(1500), t);
        c.resize(S(1800), t + S(600));
        assert_eq!(c.left(t + S(600)), S(1200));
        c.toggle(t + S(600));
        c.resize(S(300), t + S(700));
        assert!(c.is_over(t + S(700)));
    }
}
