//! Bağlantı durumu, Wi-Fi ve Bluetooth anahtarları. Olayla güncellenir.

use std::sync::mpsc::{Sender, channel};
use std::thread;

use windows::Devices::Radios::{Radio as Device, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler};
use windows::core::Result;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub name: String,
    pub online: bool,
    pub wireless: bool,
    /// Wi-Fi çubukları, 0 ile 5 arası.
    pub bars: u8,
    /// `None`: bilgisayarda bu donanım yok.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Radio {
    Wifi,
    Bluetooth,
}

enum Message {
    Changed,
    Toggle(Radio),
}

pub struct Network(Sender<Message>);

impl Network {
    /// `on_change` ayrı iş parçacığında çağrılır.
    pub fn start(on_change: impl Fn(Status) + Send + 'static) -> Self {
        let (send, receive) = channel();
        let sender = send.clone();
        thread::spawn(move || {
            let changed = sender.clone();
            let watching = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
                let _ = changed.send(Message::Changed);
                Ok(())
            }));
            if let Err(e) = watching {
                crate::log(&format!("ağ durumu izlenemiyor: {e}"));
            }
            let radios = radios(&sender).unwrap_or_default();
            let _ = sender.send(Message::Changed);
            while let Ok(message) = receive.recv() {
                if let Message::Toggle(which) = message
                    && let Err(e) = toggle(&radios, which)
                {
                    crate::log(&format!("anahtar değiştirilemedi: {e}"));
                }
                on_change(status(&radios));
            }
        });
        Self(send)
    }

    pub fn toggle(&self, which: Radio) {
        let _ = self.0.send(Message::Toggle(which));
    }
}

fn radios(send: &Sender<Message>) -> Result<Vec<Device>> {
    let mut found = Vec::new();
    for radio in Device::GetRadiosAsync()?.join()? {
        let changed = send.clone();
        radio.StateChanged(&TypedEventHandler::new(move |_, _| {
            let _ = changed.send(Message::Changed);
            Ok(())
        }))?;
        found.push(radio);
    }
    Ok(found)
}

fn kind(which: Radio) -> RadioKind {
    match which {
        Radio::Wifi => RadioKind::WiFi,
        Radio::Bluetooth => RadioKind::Bluetooth,
    }
}

fn find(radios: &[Device], which: Radio) -> Option<&Device> {
    radios.iter().find(|r| r.Kind() == Ok(kind(which)))
}

fn toggle(radios: &[Device], which: Radio) -> Result<()> {
    let Some(radio) = find(radios, which) else { return Ok(()) };
    let to = if radio.State()? == RadioState::On { RadioState::Off } else { RadioState::On };
    radio.SetStateAsync(to)?.join().map(|_| ())
}

fn status(radios: &[Device]) -> Status {
    let is_on = |which| find(radios, which).map(|r| r.State() == Ok(RadioState::On));
    let mut status = Status { wifi: is_on(Radio::Wifi), bluetooth: is_on(Radio::Bluetooth), ..Default::default() };
    // Bağlantı yoksa Windows boş değer, yani hata döndürür.
    if let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() {
        status.name = profile.ProfileName().map(|n| n.to_string_lossy()).unwrap_or_default();
        status.online = profile.GetNetworkConnectivityLevel() == Ok(NetworkConnectivityLevel::InternetAccess);
        status.wireless = profile.IsWlanConnectionProfile().unwrap_or(false);
        status.bars = profile.GetSignalBars().and_then(|b| b.Value()).unwrap_or(0);
    }
    status
}
