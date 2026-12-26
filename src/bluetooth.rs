//! Eşleşmiş Bluetooth cihazları: bağlantı, şarj, bağlanma ve yeni eşleşme.
//! Windows'la kendi iş parçacığında konuşur, değişiklikleri olayla öğrenir.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass};
use windows::Devices::Enumeration::*;
use windows::Foundation::TypedEventHandler;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::DEVPROPTYPE;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::*;
use windows::core::{GUID, HSTRING, PCWSTR, Result};

use crate::lang::tr;
use crate::headset::{self, Headset};
use crate::notice::News;
use crate::{App, with_app};

/// Cihazın kendi bildirdiği şarj yüzdesi. Windows Ayarlar da bunu gösterir.
const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// 12 haneli onaltılık adres.
    address: String,
    pub connected: bool,
    pub battery: Option<u8>,
    kind: Class,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Audio,
    Input,
    Phone,
    Computer,
    Other,
}

impl Device {
    pub fn glyph(&self) -> &'static str {
        match self.kind {
            Class::Audio => "\u{E7F6}",
            Class::Input => "\u{E962}",
            Class::Phone => "\u{E8EA}",
            Class::Computer => "\u{E7F8}",
            Class::Other => "\u{E702}",
        }
    }

    pub fn is_audio(&self) -> bool {
        self.kind == Class::Audio
    }
}

/// Eşleştirilebilecek yeni cihaz.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
}

enum Message {
    Refresh,
    Connect(Device, bool),
    Scan(bool),
    Pair(String),
}

pub struct Bluetooth {
    send: Sender<Message>,
    devices: RefCell<Vec<Device>>,
    /// Bluetooth'suz, kendi USB alıcısıyla bağlanan kulaklık.
    headset: Headset,
    usb: RefCell<Option<Device>>,
    found: RefCell<Vec<Found>>,
    /// Sayfanın üstünde duran kısa bilgi.
    status: RefCell<String>,
    /// İlk liste geldi mi? Açılışta zaten bağlı olanlar haber sayılmaz.
    known: std::cell::Cell<bool>,
}

fn tell(action: impl FnOnce(&App) + Send + 'static) {
    crate::on_ui(move || {
        with_app(action);
    });
}

impl Bluetooth {
    pub fn start() -> Self {
        let (send, receive) = channel();
        let sender = send.clone();
        thread::spawn(move || run(receive, sender));
        let headset = Headset::start(|state| tell(move |app| app.bluetooth.headset_read(app, state)));
        Self { send, headset, usb: RefCell::default(), devices: RefCell::default(), found: RefCell::default(), status: RefCell::default(), known: Default::default() }
    }

    pub fn devices(&self) -> Vec<Device> {
        self.usb.borrow().iter().chain(self.devices.borrow().iter()).cloned().collect()
    }

    pub fn found(&self) -> Vec<Found> {
        self.found.borrow().clone()
    }

    pub fn status(&self) -> String {
        self.status.borrow().clone()
    }

    /// Şarj değişimini Windows haber vermez, gösterilirken arada sorulur.
    pub fn refresh(&self) {
        let _ = self.send.send(Message::Refresh);
        self.headset.ask();
    }

    /// Bağlıysa keser, değilse bağlanır.
    pub fn connect(&self, device: &Device) {
        self.status.replace(if device.address.is_empty() {
            tr("Bu kulaklık USB alıcısıyla çalışır, kendi düğmesinden açılır.").into()
        } else if !device.is_audio() {
            tr("Bu cihazı açman yeter, bağlantıyı kendisi kurar.").into()
        } else {
            format!("{} {}", device.name, if device.connected { tr("ayrılıyor…") } else { tr("bağlanıyor…") })
        });
        if device.is_audio() && !device.address.is_empty() {
            let _ = self.send.send(Message::Connect(device.clone(), !device.connected));
        }
        tell(|app| app.quick.refresh(app));
    }

    pub fn scan(&self, on: bool) {
        self.found.borrow_mut().clear();
        self.status.replace(if on { tr("Cihazını eşleştirme moduna al. Aranıyor…").into() } else { String::new() });
        let _ = self.send.send(Message::Scan(on));
    }

    pub fn pair(&self, id: &str) {
        self.status.replace(tr("Eşleştiriliyor…").into());
        let _ = self.send.send(Message::Pair(id.to_owned()));
    }

    fn devices_read(&self, app: &App, devices: Vec<Device>) {
        let before = self.devices.replace(devices.clone());
        if self.known.replace(true) {
            for device in devices.iter().filter(|d| d.is_audio()) {
                let was = before.iter().any(|b| b.id == device.id && b.connected);
                if was != device.connected {
                    self.status.borrow_mut().clear();
                    tell_connection(app, device);
                }
            }
        }
        if before != devices {
            changed(app);
        }
    }

    fn headset_read(&self, app: &App, state: Option<headset::State>) {
        let device = state.map(|state| Device {
            id: "usb".into(),
            name: state.name.into(),
            address: String::new(),
            connected: state.on,
            battery: state.battery,
            kind: Class::Audio,
        });
        let before = self.usb.replace(device.clone());
        if let (Some(before), Some(device)) = (&before, &device)
            && before.connected != device.connected
        {
            tell_connection(app, device);
        }
        if before != device {
            changed(app);
        }
    }
}

fn changed(app: &App) {
    app.tiles.devices_changed(app);
    app.cards.refresh_only(app, &[crate::widgets::Card::Devices]);
    app.quick.refresh(app);
}

fn tell_connection(app: &App, device: &Device) {
    app.notice.show(app, News {
        glyph: device.glyph(),
        name: device.name.clone(),
        detail: if device.connected { tr("Bağlandı") } else { tr("Bağlantı kesildi") }.into(),
        hue: 300.0,
        share: device.battery.map(|b| b as f32 / 100.0),
        ..Default::default()
    });
}

fn run(receive: Receiver<Message>, send: Sender<Message>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    // İzleyiciler bırakılırsa olaylar kesilir.
    let _paired: Vec<DeviceWatcher> = selectors(true).iter().filter_map(|s| watch(s, send.clone()).ok()).collect();
    let mut scanning: Vec<DeviceWatcher> = Vec::new();
    let _ = send.send(Message::Refresh);
    while let Ok(message) = receive.recv() {
        match message {
            Message::Refresh => {
                // Bir cihaz bağlanırken art arda çok sayıda haber gelir.
                thread::sleep(Duration::from_millis(150));
                let mut waiting = Vec::new();
                while let Ok(next) = receive.try_recv() {
                    if !matches!(next, Message::Refresh) {
                        waiting.push(next);
                    }
                }
                for next in waiting {
                    let _ = send.send(next);
                }
                let devices = read();
                tell(move |app| app.bluetooth.devices_read(app, devices));
            }
            Message::Connect(device, on) => {
                let done = switch_audio(&device.address, on).unwrap_or(false);
                if !done {
                    tell(|app| {
                        app.bluetooth.status.replace(tr("Bağlanılamadı. Cihazın açık ve yakında olduğundan emin ol.").into());
                        app.quick.refresh(app);
                    });
                }
                let _ = send.send(Message::Refresh);
            }
            Message::Scan(on) => {
                for watcher in scanning.drain(..) {
                    let _ = watcher.Stop();
                }
                if on {
                    scanning = selectors(false).iter().filter_map(|s| look(s).ok()).collect();
                }
            }
            Message::Pair(id) => {
                let result = pair(&id);
                let text = match result {
                    Ok(true) => tr("Eşleştirildi."),
                    _ => tr("Eşleştirilemedi. Cihaz kod soruyorsa sağ üstteki dişliden Windows ayarını kullan."),
                };
                tell(move |app| {
                    app.bluetooth.found.borrow_mut().retain(|f| f.id != id);
                    app.bluetooth.status.replace(text.into());
                    app.quick.refresh(app);
                });
                let _ = send.send(Message::Refresh);
            }
        }
    }
}

fn selectors(paired: bool) -> Vec<HSTRING> {
    [BluetoothDevice::GetDeviceSelectorFromPairingState(paired), BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired)]
        .into_iter()
        .flatten()
        .collect()
}

fn watch(selector: &HSTRING, send: Sender<Message>) -> Result<DeviceWatcher> {
    let watcher = DeviceInformation::CreateWatcherAqsFilter(selector)?;
    let (added, updated, removed) = (send.clone(), send.clone(), send);
    watcher.Added(&TypedEventHandler::new(move |_, _| {
        let _ = added.send(Message::Refresh);
        Ok(())
    }))?;
    watcher.Updated(&TypedEventHandler::new(move |_, _| {
        let _ = updated.send(Message::Refresh);
        Ok(())
    }))?;
    watcher.Removed(&TypedEventHandler::new(move |_, _| {
        let _ = removed.send(Message::Refresh);
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

fn look(selector: &HSTRING) -> Result<DeviceWatcher> {
    let watcher = DeviceInformation::CreateWatcherAqsFilter(selector)?;
    watcher.Added(&TypedEventHandler::new(|_, info: windows::core::Ref<DeviceInformation>| {
        seen(info.ok()?)
    }))?;
    // Bazı cihazlar adını sonradan söyler.
    watcher.Updated(&TypedEventHandler::new(|_, update: windows::core::Ref<DeviceInformationUpdate>| {
        seen(&DeviceInformation::CreateFromIdAsync(&update.ok()?.Id()?)?.join()?)
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

fn seen(info: &DeviceInformation) -> Result<()> {
    let found = Found { id: info.Id()?.to_string_lossy(), name: info.Name()?.to_string_lossy() };
    // Adını söylemeyen cihazlar listeyi doldurmasın.
    if !found.name.trim().is_empty() {
        tell(move |app| {
            let mut list = app.bluetooth.found.borrow_mut();
            if !list.iter().any(|f| f.name == found.name) {
                list.push(found);
            }
            drop(list);
            app.quick.refresh(app);
        });
    }
    Ok(())
}

fn pair(id: &str) -> Result<bool> {
    let info = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))?.join()?;
    let custom = info.Pairing()?.Custom()?;
    // Yalnızca onay isteyen cihazlar. Kod gerekiyorsa Windows'un penceresi gerekir.
    custom.PairingRequested(&TypedEventHandler::new(|_, args: windows::core::Ref<DevicePairingRequestedEventArgs>| args.ok()?.Accept()))?;
    let result = custom.PairAsync(DevicePairingKinds::ConfirmOnly)?.join()?;
    Ok(matches!(result.Status()?, DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired))
}

fn read() -> Vec<Device> {
    let mut devices: Vec<Device> = Vec::new();
    let nodes = nodes();
    for (index, selector) in selectors(true).iter().enumerate() {
        let list = DeviceInformation::FindAllAsyncAqsFilter(selector).and_then(|found| found.join());
        for info in list.into_iter().flatten() {
            let Ok(id) = info.Id() else { continue };
            let device = if index == 0 { classic(&id) } else { low_energy(&id) };
            if let Ok(mut device) = device {
                // Bazı cihazlar iki türde birden görünür.
                if devices.iter().any(|d| d.address == device.address) {
                    continue;
                }
                device.battery = if device.connected { battery(&nodes, &device.address) } else { None };
                devices.push(device);
            }
        }
    }
    devices.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    devices
}

fn classic(id: &HSTRING) -> Result<Device> {
    let device = BluetoothDevice::FromIdAsync(id)?.join()?;
    let kind = match device.ClassOfDevice()?.MajorClass()? {
        BluetoothMajorClass::AudioVideo => Class::Audio,
        BluetoothMajorClass::Peripheral => Class::Input,
        BluetoothMajorClass::Phone => Class::Phone,
        BluetoothMajorClass::Computer => Class::Computer,
        _ => Class::Other,
    };
    Ok(Device {
        id: id.to_string_lossy(),
        name: device.Name()?.to_string_lossy(),
        address: hex(device.BluetoothAddress()?),
        connected: device.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
        battery: None,
        kind,
    })
}

fn low_energy(id: &HSTRING) -> Result<Device> {
    let device = BluetoothLEDevice::FromIdAsync(id)?.join()?;
    Ok(Device {
        id: id.to_string_lossy(),
        name: device.Name()?.to_string_lossy(),
        address: hex(device.BluetoothAddress()?),
        connected: device.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
        battery: None,
        // LE Audio kulaklıklar yalnızca burada görünür.
        kind: match device.Appearance()?.Category()? {
            0x21 | 0x22 | 0x25 | 0x29 => Class::Audio,
            _ => Class::Other,
        },
    })
}

fn hex(address: u64) -> String {
    format!("{address:012X}")
}

/// Windows'un aygıt ağacındaki Bluetooth düğümleri. Adres adlarının içinde geçer.
fn nodes() -> Vec<String> {
    let mut all = Vec::new();
    for enumerator in ["BTHENUM", "BTHLE", "BTHLEDEVICE", "BTHHFENUM"] {
        let filter = HSTRING::from(enumerator);
        let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        unsafe {
            let mut len = 0;
            if CM_Get_Device_ID_List_SizeW(&mut len, &filter, flags) != CR_SUCCESS || len < 2 {
                continue;
            }
            let mut buffer = vec![0u16; len as usize];
            if CM_Get_Device_ID_ListW(&filter, &mut buffer, flags) == CR_SUCCESS {
                all.extend(buffer.split(|c| *c == 0).filter(|id| !id.is_empty()).map(String::from_utf16_lossy));
            }
        }
    }
    all
}

fn battery(nodes: &[String], address: &str) -> Option<u8> {
    nodes.iter().filter(|id| id.to_uppercase().contains(address)).find_map(|id| unsafe {
        let mut node = 0;
        if CM_Locate_DevNodeW(&mut node, &HSTRING::from(id.as_str()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let (mut kind, mut value, mut size) = (DEVPROPTYPE::default(), 0u8, 1u32);
        let result = CM_Get_DevNode_PropertyW(node, &BATTERY, &mut kind, Some(&mut value), &mut size, 0);
        (result == CR_SUCCESS && value <= 100).then_some(value)
    })
}

/// Bluetooth ses sürücüsüne "bağlan" veya "ayrıl" der. Windows Ayarlar'daki
/// Bağlan düğmesi de aynı yolu kullanır.
fn switch_audio(address: &str, on: bool) -> Result<bool> {
    let address = address.to_lowercase();
    let mut done = false;
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = devices.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
        for i in 0..endpoints.GetCount()? {
            let attempt = || -> Result<bool> {
                let topology: IDeviceTopology = endpoints.Item(i)?.Activate(CLSCTX_ALL, None)?;
                let id = topology.GetConnector(0)?.GetDeviceIdConnectedTo()?;
                let text = id.to_string().unwrap_or_default().to_lowercase();
                let filter = if text.contains(&address) { devices.GetDevice(PCWSTR(id.0)).ok() } else { None };
                CoTaskMemFree(Some(id.0.cast()));
                let Some(filter) = filter else { return Ok(false) };
                let control: IKsControl = filter.Activate(CLSCTX_ALL, None)?;
                let which = if on { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
                let property = KSIDENTIFIER {
                    Anonymous: KSIDENTIFIER_0 {
                        Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: which.0 as u32, Flags: KSPROPERTY_TYPE_GET },
                    },
                };
                let mut returned = 0;
                control.KsProperty(&property, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut returned)?;
                Ok(true)
            };
            done |= attempt().unwrap_or(false);
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_have_twelve_digits() {
        assert_eq!(hex(0x00_1A_7D_DA_71_13), "001A7DDA7113");
    }
}
