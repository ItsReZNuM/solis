//! İşlemci, ağ hızı ve disk ölçümleri. Windows bunlar için olay vermez;
//! yalnızca ilgili widget bardayken, tek bir ortak zamanlayıcıyla okunur.

use std::time::Instant;

use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetSystemTimes;

/// Ardışık iki okumanın farkından yüzde ve hız çıkarır.
#[derive(Default)]
pub struct Meters {
    cpu: Option<(u64, u64)>,
    network: Option<(u64, u64, Instant)>,
    /// Gerçek ağ kartları. Bütün listeyi okumak pahalıdır, bir kez yapılır.
    cards: Vec<u32>,
}

impl Meters {
    /// İlk okumada karşılaştırılacak değer yoktur.
    pub fn cpu(&mut self) -> Option<i32> {
        let now = cpu_times()?;
        let before = self.cpu.replace(now)?;
        Some(busy(before, now))
    }

    /// Kablo takıldı veya başka ağa geçildi: kartlar yeniden bulunur.
    pub fn network_changed(&mut self) {
        self.cards.clear();
        self.network = None;
    }

    /// İndirme ve yükleme, saniyede bayt.
    pub fn network(&mut self) -> Option<(f64, f64)> {
        if self.cards.is_empty() {
            self.cards = cards();
        }
        let Some((down, up)) = traffic(&self.cards) else {
            self.cards.clear();
            return None;
        };
        let now = Instant::now();
        let (old_down, old_up, at) = self.network.replace((down, up, now))?;
        let seconds = now.duration_since(at).as_secs_f64().max(0.001);
        Some((down.saturating_sub(old_down) as f64 / seconds, up.saturating_sub(old_up) as f64 / seconds))
    }
}

/// Boşta geçen ve toplam süre.
fn cpu_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    // Çekirdek süresi boşta geçeni de içerir.
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn busy(before: (u64, u64), now: (u64, u64)) -> i32 {
    let idle = now.0.saturating_sub(before.0) as f64;
    let total = now.1.saturating_sub(before.1) as f64;
    if total == 0.0 { 0 } else { ((1.0 - idle / total) * 100.0).round().clamp(0.0, 100.0) as i32 }
}

/// Çalışan donanım kartlarının sıraları.
fn cards() -> Vec<u32> {
    unsafe {
        let mut table = std::ptr::null_mut();
        if GetIfTable2(&mut table) != ERROR_SUCCESS {
            return Vec::new();
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let cards = rows
            .iter()
            // İlk bit: donanım kartı. Sanal kartlar aynı baytı ikinci kez sayar.
            .filter(|row| row.InterfaceAndOperStatusFlags._bitfield & 1 != 0 && row.OperStatus == IfOperStatusUp)
            .map(|row| row.InterfaceIndex)
            .collect();
        FreeMibTable(table.cast());
        cards
    }
}

/// Bu kartlardan geçen toplam bayt. Biri kapandıysa `None`.
fn traffic(cards: &[u32]) -> Option<(u64, u64)> {
    let mut sum = (0, 0);
    for index in cards {
        let mut row = MIB_IF_ROW2 { InterfaceIndex: *index, ..Default::default() };
        if unsafe { GetIfEntry2(&mut row) } != ERROR_SUCCESS || row.OperStatus != IfOperStatusUp {
            return None;
        }
        sum = (sum.0 + row.InOctets, sum.1 + row.OutOctets);
    }
    Some(sum)
}

/// Bilgisayar ne kadar süredir açık, dakika.
pub fn uptime_minutes() -> u64 {
    unsafe { GetTickCount64() / 60_000 }
}

/// 1,4 MB gibi kısa yazı. Genişlik oynamasın diye en çok üç rakam.
pub fn size(bytes: f64) -> String {
    let (mut value, mut unit) = (bytes / 1024.0, 0);
    while value >= 999.5 && unit < 3 {
        value /= 1024.0;
        unit += 1;
    }
    let name = ["KB", "MB", "GB", "TB"][unit];
    if unit == 0 || value >= 9.95 {
        format!("{value:.0} {name}")
    } else {
        crate::lang::decimal(format!("{value:.1} {name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_is_the_share_of_time_not_idle() {
        assert_eq!(busy((0, 0), (75, 100)), 25);
        assert_eq!(busy((10, 100), (10, 200)), 100);
        assert_eq!(busy((10, 100), (10, 100)), 0);
    }

    #[test]
    fn sizes_stay_short() {
        assert_eq!(size(0.0), "0 KB");
        assert_eq!(size(500.0 * 1024.0), "500 KB");
        assert_eq!(size(1.42 * 1024.0 * 1024.0), "1,4 MB");
        assert_eq!(size(37.6 * 1024.0 * 1024.0), "38 MB");
        assert_eq!(size(214.0 * 1024f64.powi(3)), "214 GB");
    }

    #[test]
    fn this_computer_can_be_measured() {
        assert!(cpu_times().is_some() && traffic(&cards()).is_some());
    }
}
