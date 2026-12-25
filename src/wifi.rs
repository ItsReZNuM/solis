//! Yakındaki Wi-Fi ağları ve onlara bağlanma. Kendi iş parçacığında çalışır.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::mpsc::{Sender, channel};
use std::thread;

use windows::Devices::WiFi::*;
use windows::Networking::Connectivity::NetworkAuthenticationType;
use windows::Security::Credentials::PasswordCredential;
use windows::core::{HSTRING, Result};

use crate::lang::tr;
use crate::App;

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub name: String,
    pub bars: u8,
    pub locked: bool,
}

enum Message {
    Scan,
    Connect(String, Option<String>),
    Leave,
}

pub struct Wifi {
    /// İlk istekte başlar.
    send: OnceCell<Sender<Message>>,
    spots: RefCell<Vec<Spot>>,
    status: RefCell<String>,
    /// Parolası beklenen ağ.
    asking: RefCell<Option<String>>,
    busy: Cell<bool>,
}

fn tell(action: impl FnOnce(&App, &Wifi) + Send + 'static) {
    crate::on_app(move |app| {
        action(app, &app.wifi);
        app.quick.refresh(app);
    });
}

fn start() -> Sender<Message> {
    let (send, receive) = channel();
    thread::spawn(move || {
        // Kart ancak sayfa açılınca aranır; ilk istek konum izni de ister.
        let mut card: Option<WiFiAdapter> = None;
        while let Ok(message) = receive.recv() {
            if card.is_none() {
                card = adapter().inspect_err(|e| crate::log(&format!("Wi-Fi kartı açılamadı: {e}"))).ok();
            }
            let Some(card) = &card else {
                tell(|_, wifi| wifi.report(tr("Ağlar okunamadı. Windows'ta konum iznini açman gerekebilir.")));
                continue;
            };
            match message {
                Message::Scan => match scan(card) {
                    Ok(spots) => tell(move |_, wifi| {
                        wifi.busy.set(false);
                        wifi.status.borrow_mut().clear();
                        wifi.spots.replace(spots);
                    }),
                    Err(e) => {
                        crate::log(&format!("ağlar aranamadı: {e}"));
                        tell(|_, wifi| wifi.report(tr("Ağlar aranamadı.")));
                    }
                },
                Message::Leave => {
                    let _ = card.Disconnect();
                }
                Message::Connect(name, password) => {
                    let asked = password.is_some();
                    let result = connect(card, &name, password);
                    tell(move |_, wifi| match result {
                        Ok(WiFiConnectionStatus::Success) => {
                            wifi.report("");
                            wifi.asking.take();
                        }
                        Ok(WiFiConnectionStatus::InvalidCredential) => {
                            wifi.report(if asked { tr("Parola yanlış.") } else { "" });
                            wifi.asking.replace(Some(name));
                        }
                        Ok(_) => wifi.report(tr("Bağlanılamadı.")),
                        Err(e) => {
                            crate::log(&format!("ağa bağlanılamadı: {e}"));
                            wifi.report(tr("Bağlanılamadı."));
                        }
                    });
                }
            }
        }
    });
    send
}

impl Wifi {
    pub fn new() -> Self {
        Self { send: OnceCell::new(), spots: RefCell::default(), status: RefCell::default(), asking: RefCell::default(), busy: Cell::default() }
    }

    fn send(&self, message: Message) {
        let _ = self.send.get_or_init(start).send(message);
    }

    fn report(&self, text: &str) {
        self.busy.set(false);
        self.status.replace(text.into());
    }

    pub fn spots(&self) -> Vec<Spot> {
        self.spots.borrow().clone()
    }

    pub fn status(&self) -> String {
        self.status.borrow().clone()
    }

    pub fn is_asking(&self, name: &str) -> bool {
        self.asking.borrow().as_deref() == Some(name)
    }

    pub fn stop_asking(&self) -> bool {
        self.asking.take().is_some()
    }

    pub fn scan(&self) {
        if !self.busy.replace(true) {
            if self.spots.borrow().is_empty() {
                self.status.replace(tr("Ağlar aranıyor…").into());
            }
            self.send(Message::Scan);
        }
    }

    /// Parola verilmezse Windows'un sakladığı parolayla denenir.
    pub fn connect(&self, name: &str, password: Option<String>) {
        self.status.replace(trf!("{} ağına bağlanılıyor…", name));
        self.send(Message::Connect(name.to_owned(), password));
    }

    pub fn leave(&self) {
        self.send(Message::Leave);
    }
}

fn adapter() -> Result<WiFiAdapter> {
    if WiFiAdapter::RequestAccessAsync()?.join()? != WiFiAccessStatus::Allowed {
        return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
    }
    WiFiAdapter::FindAllAdaptersAsync()?.join()?.GetAt(0)
}

fn scan(card: &WiFiAdapter) -> Result<Vec<Spot>> {
    card.ScanAsync()?.join()?;
    let mut spots: Vec<Spot> = Vec::new();
    for network in card.NetworkReport()?.AvailableNetworks()? {
        let name = network.Ssid()?.to_string_lossy();
        if name.is_empty() {
            continue;
        }
        let bars = network.SignalBars()?;
        let kind = network.SecuritySettings()?.NetworkAuthenticationType()?;
        let locked = !matches!(kind, NetworkAuthenticationType::None | NetworkAuthenticationType::Open80211);
        // Aynı ağın birden çok vericisi olabilir, en güçlüsü yeter.
        match spots.iter_mut().find(|s| s.name == name) {
            Some(spot) => spot.bars = spot.bars.max(bars),
            None => spots.push(Spot { name, bars, locked }),
        }
    }
    spots.sort_by_key(|s| std::cmp::Reverse(s.bars));
    Ok(spots)
}

fn connect(card: &WiFiAdapter, name: &str, password: Option<String>) -> Result<WiFiConnectionStatus> {
    let mut best: Option<WiFiAvailableNetwork> = None;
    for network in card.NetworkReport()?.AvailableNetworks()? {
        if network.Ssid()?.to_string_lossy() == name && best.as_ref().is_none_or(|b| b.SignalBars() < network.SignalBars()) {
            best = Some(network);
        }
    }
    let Some(network) = best else { return Ok(WiFiConnectionStatus::NetworkNotAvailable) };
    let result = match password {
        Some(password) => {
            let credential = PasswordCredential::new()?;
            credential.SetPassword(&HSTRING::from(password))?;
            card.ConnectWithPasswordCredentialAsync(&network, WiFiReconnectionKind::Automatic, &credential)?.join()?
        }
        None => card.ConnectAsync(&network, WiFiReconnectionKind::Automatic)?.join()?,
    };
    result.ConnectionStatus()
}
