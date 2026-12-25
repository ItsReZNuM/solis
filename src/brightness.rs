//! Ekran parlaklığı: monitörlerde kendi ayarları üzerinden (DDC/CI), dizüstünün
//! ekranında Windows üzerinden. Yavaş cevap verdikleri için ayrı iş
//! parçacığında konuşulur.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};

use crate::backlight::Backlight;

enum Message {
    Read,
    Set(f32),
}

pub struct Brightness(Sender<Message>);

impl Brightness {
    /// `on_change` ayrı iş parçacığında çağrılır. Ekran desteklemiyorsa `None`.
    pub fn start(on_change: fn(Option<f32>)) -> Self {
        let (send, receive) = channel();
        thread::spawn(move || run(receive, on_change));
        Self(send)
    }

    /// Monitör kendi düğmesiyle değiştirilince haber vermez, gerektikçe sorulur.
    pub fn read(&self) {
        let _ = self.0.send(Message::Read);
    }

    pub fn set(&self, to: f32) {
        let _ = self.0.send(Message::Set(to.clamp(0.0, 1.0)));
    }
}

fn run(receive: Receiver<Message>, on_change: fn(Option<f32>)) {
    let mut backlight: Option<Backlight> = None;
    // Son okumaya dizüstünün kendi ekranı mı cevap verdi?
    let mut built_in = false;
    while let Ok(first) = receive.recv() {
        // Sürgü sürüklenirken biriken isteklerin yalnızca sonuncusu gider; okuma onu silmez.
        let (mut wanted, mut look) = (None, false);
        for message in std::iter::once(first).chain(receive.try_iter()) {
            match message {
                Message::Read => look = true,
                Message::Set(to) => wanted = Some(to),
            }
        }
        if let Some(to) = wanted {
            let done = if built_in {
                backlight.as_ref().is_some_and(|b| b.set(to).inspect_err(|e| crate::log(&format!("ekran parlaklığı ayarlanamadı: {e}"))).is_ok())
            } else {
                let set = monitor(|m| {
                    let (min, _, max) = read(m)?;
                    (unsafe { SetMonitorBrightness(m.hPhysicalMonitor, raw(min, max, to)) } != 0).then_some(())
                });
                set.is_some()
            };
            if done && look {
                // Yavaş ekran hemen sorulunca eski değeri söyler.
                look = false;
                on_change(Some(to));
            }
            // Tek bir aksama sürgüyü gizlemesin; ekran hâlâ cevap veriyor mu diye bakılır.
            look |= !done;
        }
        if look {
            let outer = monitor(|m| read(m).map(|(min, now, max)| level(min, now, max)));
            let inner = if outer.is_some() {
                None
            } else {
                if backlight.is_none() {
                    backlight = Backlight::connect().inspect_err(|e| crate::log(&format!("ekran parlaklığına bağlanılamadı: {e}"))).ok();
                }
                backlight.as_ref().and_then(Backlight::read)
            };
            let was = std::mem::replace(&mut built_in, inner.is_some());
            // Ayar öbür ekrana gitmişse şimdi cevap verene yapılır.
            let late = wanted.filter(|to| built_in && !was && backlight.as_ref().is_some_and(|b| b.set(*to).is_ok()));
            on_change(late.or(outer).or(inner));
        }
    }
}

fn read(monitor: &PHYSICAL_MONITOR) -> Option<(u32, u32, u32)> {
    let (mut min, mut now, mut max) = (0, 0, 0);
    let ok = unsafe { GetMonitorBrightness(monitor.hPhysicalMonitor, &mut min, &mut now, &mut max) } != 0;
    (ok && max > min).then_some((min, now, max))
}

fn level(min: u32, now: u32, max: u32) -> f32 {
    (now.clamp(min, max) - min) as f32 / (max - min) as f32
}

fn raw(min: u32, max: u32, level: f32) -> u32 {
    min + ((max - min) as f32 * level).round() as u32
}

fn monitor<T>(action: impl FnOnce(&PHYSICAL_MONITOR) -> Option<T>) -> Option<T> {
    unsafe {
        let screen = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(screen, &mut count).ok()?;
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(screen, &mut monitors).ok()?;
        let result = monitors.first().and_then(action);
        let _ = DestroyPhysicalMonitors(&monitors);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_range_maps_to_a_slider_and_back() {
        assert_eq!(level(0, 50, 100), 0.5);
        assert_eq!(level(20, 10, 80), 0.0);
        assert_eq!(raw(20, 80, 0.5), 50);
        assert_eq!(raw(0, 100, 1.0), 100);
    }
}
