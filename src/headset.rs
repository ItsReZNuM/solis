//! USB alıcılı kablosuz kulaklıklar: açık mı, şarjı kaç?
//!
//! Bluetooth olmadıkları için Windows bu kulaklıkların şarjını bilmez, ortak bir
//! kuralları da yoktur. Alıcıya kendi HID kanalından, markasının dilinde sorulur;
//! açılıp kapanınca çoğu alıcı kendisi haber verir. Soruların ve cevapların
//! düzeni HeadsetControl projesinin (GPL-3.0) notlarından öğrenildi:
//! <https://github.com/Sapd/HeadsetControl>

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HidD_FreePreparsedData, HidD_GetHidGuid, HidD_GetInputReport, HidD_GetPreparsedData, HidP_GetCaps, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{Error, HSTRING, PCWSTR, Result};

/// Cevap için en çok bu kadar beklenir.
const PATIENCE: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub name: &'static str,
    pub on: bool,
    /// Bazı kulaklıklar şarj olurken yüzde vermez.
    pub battery: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Off,
    On(Option<u8>),
    /// Kulaklık açık, sıradaki soruya geçilir.
    Next,
}

use Answer::{Next, Off, On};

/// Bir soru ve gelen raporu okuyan; soruyla ilgisi yoksa `None` döner.
type Step = (&'static [u8], fn(&[u8]) -> Option<Answer>);

#[derive(Clone, Copy)]
enum Talk {
    Steps(&'static [Step]),
    /// İlk iki soru alıcıyı uyandırır, cevapları beklenmez.
    CorsairV2,
    /// Önce giriş raporunun okunmasını isteyen eski HyperX alıcısı.
    Kingston,
    /// Yeni Logitech'ler. İçindeki, çerçevenin başıdır.
    Centurion(&'static [u8]),
}

struct Model {
    name: &'static str,
    vendor: u16,
    products: &'static [u16],
    /// USB arayüzü; Logitech'te değişebildiği için boş.
    interface: Option<u8>,
    /// Arayüzün birden çok kanalı varsa doğrusunun "usage page" değeri.
    page: Option<u16>,
    talk: Talk,
}

const STEEL: u16 = 0x1038;
const LOGITECH: u16 = 0x046d;
const CORSAIR: u16 = 0x1b1c;
const HP: u16 = 0x03f0;
const KINGSTON: u16 = 0x0951;
const SONY: u16 = 0x054c;

const NOVA: &[u8] = &[0, 0xB0];
/// Logitech uzun rapor boyu; doğru kanal bundan tanınır.
const HIDPP: u16 = 20;

const fn steel(name: &'static str, products: &'static [u16], interface: u8, page: Option<u16>, steps: &'static [Step]) -> Model {
    Model { name, vendor: STEEL, products, interface: Some(interface), page, talk: Talk::Steps(steps) }
}

const fn logitech(name: &'static str, products: &'static [u16], steps: &'static [Step]) -> Model {
    Model { name, vendor: LOGITECH, products, interface: None, page: None, talk: Talk::Steps(steps) }
}

const fn centurion(name: &'static str, products: &'static [u16], head: &'static [u8]) -> Model {
    Model { name, vendor: LOGITECH, products, interface: None, page: Some(0xffa0), talk: Talk::Centurion(head) }
}

const fn hyperx(name: &'static str, vendor: u16, products: &'static [u16], interface: Option<u8>, page: Option<u16>, talk: Talk) -> Model {
    Model { name, vendor, products, interface, page, talk }
}

static MODELS: &[Model] = &[
    steel("Arctis Nova 5", &[0x2232, 0x2253], 3, Some(0xffc0), &[(NOVA, nova_5)]),
    steel("Arctis Nova 3 Wireless", &[0x2269, 0x226d], 3, Some(0xffc0), &[(NOVA, nova_5)]),
    steel("Arctis Nova 7", &[0x2202, 0x2206, 0x220a, 0x223a, 0x227a, 0x22a4], 3, Some(0xffc0), &[(NOVA, nova_7_steps)]),
    steel(
        "Arctis Nova 7",
        &[0x22a1, 0x227e, 0x2258, 0x229e, 0x22ad, 0x22a9, 0x22a5, 0x22a7, 0x2298],
        3,
        Some(0xffc0),
        &[(NOVA, nova_7)],
    ),
    steel("Arctis Nova Pro Wireless", &[0x12e0, 0x12e5], 4, None, &[(&[0x06, 0xB0], nova_pro)]),
    steel("Arctis Nova Pro Omni", &[0x2290], 3, Some(0xffc0), &[(&[0x01, 0xB0], nova_omni)]),
    steel("Arctis GameBuds", &[0x230a], 3, Some(0xffc0), &[(NOVA, gamebuds)]),
    steel("Arctis 7+", &[0x220e, 0x2212, 0x2216, 0x2236], 3, Some(0xffc0), &[(NOVA, arctis_7_plus)]),
    steel("Arctis 7", &[0x1260, 0x12ad, 0x1252, 0x1280], 5, Some(0xff43), &[(&[0x06, 0x18], arctis_7)]),
    steel("Arctis 1 Wireless", &[0x12b3, 0x12b6, 0x12d7, 0x12d5], 3, Some(0xff43), &[(&[0x06, 0x12], arctis_1)]),
    steel("Arctis 9", &[0x12c2, 0x12c4], 0, None, &[(&[0, 0x20], arctis_9)]),
    steel("Arctis Pro Wireless", &[0x1290], 0, None, &[(&[0x41, 0xAA], arctis_pro_link), (&[0x40, 0xAA], arctis_pro)]),
    logitech("Logitech G533", &[0x0a66], &[(&[0x11, 0xff, 0x07, 0x01], hidpp::<0x07, 0x01>)]),
    logitech("Logitech G535", &[0x0ac4], &[(&[0x11, 0xff, 0x05, 0x0d], hidpp::<0x05, 0x0d>)]),
    logitech("Logitech G733", &[0x0ab5, 0x0afe, 0x0b1f], &[(&[0x11, 0xff, 0x08, 0x0a], hidpp::<0x08, 0x0a>)]),
    logitech("Logitech G933", &[0x0a5b], &[(&[0x11, 0xff, 0x08, 0x0a], hidpp::<0x08, 0x0a>)]),
    logitech("Logitech G935", &[0x0a87], &[(&[0x11, 0xff, 0x08, 0x0a], hidpp::<0x08, 0x0a>)]),
    logitech("Logitech G PRO X", &[0x0aa7, 0x0aaa, 0x0aba, 0x0afb, 0x0afc], &[(&[0x11, 0xff, 0x06, 0x0d], hidpp::<0x06, 0x0d>)]),
    centurion("Logitech PRO X 2", &[0x0af7], &[0x51]),
    centurion("Logitech PRO X 3", &[0x0b45], &[0x50, 0x23]),
    centurion("Logitech G522", &[0x0b18], &[0x50, 0x23]),
    centurion("Logitech G325", &[0x0b21], &[0x50, 0x23]),
    hyperx("HyperX Cloud II", HP, &[0x0696, 0x018b], None, Some(0xff90), Talk::Steps(&[(&[0x06, 0xff, 0xbb, 0x02], cloud_2)])),
    hyperx("HyperX Cloud II", KINGSTON, &[0x1718], None, None, Talk::Kingston),
    hyperx("HyperX Cloud Flight", KINGSTON, &[0x16c4, 0x1723], None, None, Talk::Steps(&[(&[0x21, 0xff, 0x05], cloud_flight)])),
    hyperx(
        "HyperX Cloud Alpha",
        HP,
        &[0x098d],
        None,
        None,
        Talk::Steps(&[(&[0x21, 0xbb, 0x03], alpha_link), (&[0x21, 0xbb, 0x0c], alpha_charging), (&[0x21, 0xbb, 0x0b], alpha)]),
    ),
    hyperx("HyperX Cloud Alpha 2", HP, &[0x08be], Some(2), Some(0xff13), Talk::Steps(&[(&[0x52, 0x01], alpha_2_link), (&[0x50, 0x02], alpha_2)])),
    hyperx(
        "HyperX Cloud III S",
        HP,
        &[0x02cc],
        Some(3),
        None,
        Talk::Steps(&[(&[0x0c, 2, 3, 1, 0, 0x02], cloud_3_link), (&[0x0c, 2, 3, 1, 0, 0x06], cloud_3)]),
    ),
    Model {
        name: "Corsair VOID / HS70",
        vendor: CORSAIR,
        products: &[
            0x1b27, 0x0a14, 0x0a16, 0x0a17, 0x0a1d, 0x0a1a, 0x1b2a, 0x1b23, 0x1b29, 0x0a55, 0x0a51, 0x0a52, 0x0a38, 0x0a4f, 0x0a2b, 0x0a75,
            0x0a56,
        ],
        interface: Some(3),
        page: Some(0xffc5),
        talk: Talk::Steps(&[(&[0xC9, 0x64], corsair_void)]),
    },
    Model {
        name: "Corsair Virtuoso",
        vendor: CORSAIR,
        products: &[0x0a64, 0x0a3e],
        interface: Some(3),
        page: Some(0xff42),
        talk: Talk::Steps(&[(&[0x02, 0x09, 0x02, 0x0f], corsair)]),
    },
    Model { name: "Corsair Wireless", vendor: CORSAIR, products: &[0x2a08, 0x2a02, 0x0a97], interface: Some(4), page: None, talk: Talk::CorsairV2 },
    Model {
        name: "Sony INZONE",
        vendor: SONY,
        products: &[0x0ebf, 0x0fa8],
        interface: None,
        page: Some(0xff04),
        talk: Talk::Steps(&[(&[2, 12, 1, 0, 0xFC, 8, 0x96, 0xC3, 0x41, 4, 1, 2, 0, 0xA1], inzone)]),
    },
];

/// Yüzde veren cihazlar kapalıyken çoğu kez sıfır der.
fn percent(level: u8) -> Answer {
    if level == 0 { Off } else { On(Some(level.min(100))) }
}

/// Dört adımlık göstergesi olanlar.
fn quarters(level: u8) -> Answer {
    On(Some(level.min(4) * 25))
}

fn nova_5(data: &[u8]) -> Option<Answer> {
    let [0xB0, link, _, battery, ..] = *data else { return None };
    Some(if link == 2 { Off } else { On(Some(battery.min(100))) })
}

fn nova_7(data: &[u8]) -> Option<Answer> {
    let [0xB0, _, battery, link, ..] = *data else { return None };
    Some(if link == 0 { Off } else { On(Some(battery.min(100))) })
}

fn nova_7_steps(data: &[u8]) -> Option<Answer> {
    let [0xB0, _, battery, link, ..] = *data else { return None };
    Some(if link == 0 { Off } else { quarters(battery) })
}

fn arctis_7_plus(data: &[u8]) -> Option<Answer> {
    let [0xB0, link, battery, ..] = *data else { return None };
    Some(if link == 1 { Off } else { quarters(battery) })
}

fn gamebuds(data: &[u8]) -> Option<Answer> {
    let [0xB0, _, _, left, right, left_battery, right_battery, ..] = *data else { return None };
    // Kutusunda duran sayılmaz, azı gösterilir.
    let lowest = [(left, left_battery), (right, right_battery)].into_iter().filter(|(state, _)| *state == 3).map(|(_, battery)| battery.min(100)).min();
    Some(lowest.map_or(Off, |battery| On(Some(battery))))
}

fn nova_pro(data: &[u8]) -> Option<Answer> {
    if !data.starts_with(&[0x06, 0xB0]) || data.len() < 16 {
        return None;
    }
    Some(if data[15] == 1 { Off } else { On(Some((data[6].min(8) as u16 * 100 / 8) as u8)) })
}

fn nova_omni(data: &[u8]) -> Option<Answer> {
    if !data.starts_with(&[0x01, 0xB0]) || data.len() < 16 || data[6] > 100 {
        return None;
    }
    Some(if data[15] == 1 { Off } else { On(Some(data[6])) })
}

fn arctis_1(data: &[u8]) -> Option<Answer> {
    let [0x06, 0x12, link, battery, ..] = *data else { return None };
    Some(if link == 1 { Off } else { On(Some(battery.min(100))) })
}

fn arctis_7(data: &[u8]) -> Option<Answer> {
    let [0x06, 0x18, battery, ..] = *data else { return None };
    Some(percent(battery))
}

fn arctis_9(data: &[u8]) -> Option<Answer> {
    let [0x20, _, _, battery, ..] = *data else { return None };
    Some(percent((battery.saturating_sub(0x64).min(0x36) as u16 * 100 / 0x36) as u8))
}

fn arctis_pro_link(data: &[u8]) -> Option<Answer> {
    match *data.first()? {
        2 => Some(Off),
        4 => Some(Next),
        _ => None,
    }
}

fn arctis_pro(data: &[u8]) -> Option<Answer> {
    data.first().filter(|level| **level <= 4).map(|level| quarters(*level))
}

/// Logitech gerilim söyler, yüzdeye modelin boşalma eğrisiyle çevrilir.
fn hidpp<const FEATURE: u8, const FUNCTION: u8>(data: &[u8]) -> Option<Answer> {
    let curve: &[(u16, u8)] = match FEATURE {
        0x05 => &[(3310, 0), (3664, 5), (3730, 20), (3766, 30), (3817, 50), (4175, 100)],
        0x06 => &[(3320, 0), (3670, 5), (3740, 20), (3780, 30), (3830, 50), (4150, 100)],
        0x07 => &[(3330, 0), (3680, 5), (3750, 20), (3790, 30), (3850, 50), (4200, 100)],
        _ => &[(3150, 0), (3300, 5), (3500, 10), (3650, 20), (3750, 40), (3850, 60), (3950, 80), (4100, 100)],
    };
    match *data {
        [0x11, _, 0x8F | 0xFF, feature, function, ..] if (feature, function) == (FEATURE, FUNCTION) => Some(Off),
        [0x11, _, feature, function, high, low, ..] if (feature, function) == (FEATURE, FUNCTION) => {
            let volts = u16::from_be_bytes([high, low]);
            Some(if volts < curve[0].0 { Off } else { On(Some(along(curve, volts))) })
        }
        _ => None,
    }
}

fn along(curve: &[(u16, u8)], volts: u16) -> u8 {
    for pair in curve.windows(2) {
        let ((low, from), (high, to)) = (pair[0], pair[1]);
        if volts <= high {
            let share = volts.saturating_sub(low) as u32 * (to - from) as u32 / (high - low) as u32;
            return from + share as u8;
        }
    }
    100
}

fn cloud_2(data: &[u8]) -> Option<Answer> {
    let [0x06, 0xff, 0xbb, 0x02, _, _, _, battery, ..] = *data else { return None };
    Some(percent(battery))
}

fn cloud_2_old(data: &[u8]) -> Option<Answer> {
    let [0x0b, _, 0xbb, 0x02, _, _, _, battery, ..] = *data else { return None };
    Some(percent(battery))
}

fn cloud_flight(data: &[u8]) -> Option<Answer> {
    let [0x21, 0xff, 0x05, high, low, ..] = *data else { return None };
    let volts = u16::from_be_bytes([high, low]);
    Some(match volts {
        0 => Off,
        0x100C.. => On(None),
        _ => On(Some(along(&[(3300, 0), (3648, 5), (3700, 20), (3750, 40), (3800, 55), (3850, 70), (3975, 100)], volts))),
    })
}

fn alpha_link(data: &[u8]) -> Option<Answer> {
    let [0x21, 0xbb, 0x03, link, ..] = *data else { return None };
    Some(if link == 1 { Off } else { Next })
}

fn alpha_charging(data: &[u8]) -> Option<Answer> {
    let [0x21, 0xbb, 0x0c, charging, ..] = *data else { return None };
    Some(if charging == 1 { On(None) } else { Next })
}

fn alpha(data: &[u8]) -> Option<Answer> {
    let [0x21, 0xbb, 0x0b, battery, ..] = *data else { return None };
    Some(On(Some(battery.min(100))))
}

fn alpha_2_link(data: &[u8]) -> Option<Answer> {
    let [0x53, 0x01, link, ..] = *data else { return None };
    Some(if link == 0 { Off } else { Next })
}

fn alpha_2(data: &[u8]) -> Option<Answer> {
    let [0x51, 0x02, battery @ 0..=100, ..] = *data else { return None };
    Some(On(Some(battery)))
}

fn cloud_3_link(data: &[u8]) -> Option<Answer> {
    let [0x0c, _, _, 1, _, 0x02, link, ..] = *data else { return None };
    Some(if link == 2 { Next } else { Off })
}

fn cloud_3(data: &[u8]) -> Option<Answer> {
    let [0x0c, _, _, 1, _, 0x06, battery, ..] = *data else { return None };
    Some(if battery > 100 { Off } else { On(Some(battery)) })
}

fn corsair_void(data: &[u8]) -> Option<Answer> {
    let [0x64, _, battery, _, link, ..] = *data else { return None };
    // En üst bit mikrofonun kaldırıldığını söyler.
    Some(if link == 0 { Off } else { On(Some((battery & 0x7F).min(100))) })
}

fn corsair(data: &[u8]) -> Option<Answer> {
    match *data {
        [1, 1, 2, 0, low, high, ..] => {
            let level = u16::from_le_bytes([low, high]);
            (10..=1000).contains(&level).then(|| On(Some((level / 10) as u8)))
        }
        [1, 1, 2, 5, ..] => Some(Off),
        _ => None,
    }
}

fn corsair_awake(data: &[u8]) -> Option<Answer> {
    data.starts_with(&[1, 1, 2]).then_some(Next)
}

fn inzone(data: &[u8]) -> Option<Answer> {
    let [2, _, 4, 0xFF, _, 0, 0x96, 0xC3, _, 4, 0x10 | 0x20 | 0xA0, _, _, _, battery, ..] = *data else { return None };
    match battery {
        0xFF => Some(Off),
        0..=100 => Some(On(Some(battery))),
        _ => None,
    }
}

/// Başka iş parçacığından "şimdi sor" demeye yarar.
#[derive(Clone, Copy)]
struct Signal(HANDLE);
unsafe impl Send for Signal {}

pub struct Headset(Signal);

struct File(HANDLE);

impl Drop for File {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Headset {
    /// Alıcı takılı değilse `None` gelir. Ayrı iş parçacığında çağrılır.
    pub fn start(changed: impl Fn(Option<State>) + Send + 'static) -> Self {
        let ask = Signal(unsafe { CreateEventW(None, false, true, None) }.unwrap_or_default());
        if !ask.0.is_invalid() {
            thread::spawn(move || {
                let ask = ask;
                loop {
                    // Alıcı takılana kadar yalnızca sorulunca bakılır.
                    unsafe { WaitForMultipleObjects(&[ask.0], false, INFINITE) };
                    if let Some((model, receiver)) = find()
                        && let Err(e) = listen(model, &receiver, ask, &changed)
                    {
                        crate::log(&format!("{} alıcısı dinlenemiyor: {e}", model.name));
                    }
                    changed(None);
                }
            });
        }
        Self(ask)
    }

    pub fn ask(&self) {
        let _ = unsafe { SetEvent(self.0.0) };
    }
}

fn find() -> Option<(&'static Model, Receiver)> {
    let paths = paths();
    paths.iter().find_map(|path| {
        let model = MODELS.iter().find(|model| model.is_at(path))?;
        Some((model, Receiver::open(path, model)?))
    })
}

/// Takılı bütün HID kanallarının yolu.
fn paths() -> Vec<String> {
    unsafe {
        let hid = HidD_GetHidGuid();
        let mut length = 0;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut length, &hid, PCWSTR::null(), flags) != CR_SUCCESS {
            return Vec::new();
        }
        let mut list = vec![0u16; length as usize];
        if CM_Get_Device_Interface_ListW(&hid, PCWSTR::null(), &mut list, flags) != CR_SUCCESS {
            return Vec::new();
        }
        list.split(|c| *c == 0).filter(|path| !path.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

impl Model {
    fn is_at(&self, path: &str) -> bool {
        let path = path.to_lowercase();
        // Tek arayüzlü aygıtın yolunda arayüz yazmaz.
        let interface = self.interface.is_none_or(|n| path.contains(&format!("&mi_{n:02x}")) || (n == 0 && !path.contains("&mi_")));
        interface && self.products.iter().any(|product| path.contains(&format!("vid_{:04x}&pid_{product:04x}", self.vendor)))
    }

    fn suits(&self, caps: &HIDP_CAPS) -> bool {
        let logitech = matches!((self.vendor, self.talk), (LOGITECH, Talk::Steps(_)));
        caps.OutputReportByteLength > 0
            && (!logitech || caps.OutputReportByteLength == HIDPP)
            && self.page.is_none_or(|page| caps.UsagePage == page)
    }

    fn ask(&self, receiver: &Receiver) -> Result<Option<Answer>> {
        match self.talk {
            Talk::Steps(steps) => receiver.steps(steps),
            Talk::CorsairV2 => {
                receiver.send(&[0, 2, 8, 2, 0x13])?;
                receiver.send(&[0, 2, 8, 2, 0x12])?;
                receiver.steps(&[(&[0, 2, 9, 2, 0x12], corsair_awake), (&[0, 2, 9, 2, 0x0f], corsair)])
            }
            Talk::Kingston => {
                let mut report = [0u8; 64];
                report[0] = 0x06;
                let _ = unsafe { HidD_GetInputReport(receiver.device.0, report.as_mut_ptr().cast(), report.len() as u32) };
                receiver.steps(&[(&[6, 0, 2, 0, 0x9A, 0, 0, 0x68, 0x4A, 0x8E, 0x0A, 0, 0, 0, 0xBB, 0x02], cloud_2_old)])
            }
            Talk::Centurion(head) => centurion_battery(receiver, head),
        }
    }
}

/// Alıcının denetim kanalı.
struct Receiver {
    device: File,
    heard: File,
    sent: File,
    question: usize,
    answer: usize,
}

enum Heard {
    Report(Vec<u8>),
    Asked,
    Silence,
}

impl Receiver {
    fn open(path: &str, model: &Model) -> Option<Self> {
        let open = |access| unsafe {
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
            CreateFileW(&HSTRING::from(path), access, share, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).map(File)
        };
        // Yanlış kanal okumaya açılmadan elenir.
        let caps = caps(&open(0).ok()?);
        if !model.suits(&caps) {
            return None;
        }
        let event = || unsafe { CreateEventW(None, true, false, None) }.map(File).ok();
        Some(Self {
            device: open(GENERIC_READ.0 | GENERIC_WRITE.0).ok()?,
            heard: event()?,
            sent: event()?,
            question: caps.OutputReportByteLength as usize,
            answer: caps.InputReportByteLength as usize,
        })
    }

    /// Windows soruyu ancak cihazın bildirdiği tam boyda kabul eder.
    fn send(&self, question: &[u8]) -> Result<()> {
        let mut report = question.to_vec();
        report.resize(self.question, 0);
        unsafe {
            let mut pending = OVERLAPPED { hEvent: self.sent.0, ..Default::default() };
            started(WriteFile(self.device.0, Some(&report), None, Some(&mut pending)))?;
            GetOverlappedResult(self.device.0, &pending, &mut 0, true)
        }
    }

    /// Sıradaki rapor. `ask` verilirse "şimdi sor" da beklemeyi bitirir.
    fn next(&self, ask: Option<Signal>, wait: Option<Duration>) -> Result<Heard> {
        let mut report = vec![0u8; self.answer.max(1)];
        unsafe {
            let mut pending = OVERLAPPED { hEvent: self.heard.0, ..Default::default() };
            started(ReadFile(self.device.0, Some(&mut report), None, Some(&mut pending)))?;
            let events: Vec<HANDLE> = [self.heard.0].into_iter().chain(ask.map(|ask| ask.0)).collect();
            let woke = WaitForMultipleObjects(&events, false, wait.map_or(INFINITE, |wait| wait.as_millis() as u32));
            if woke != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.device.0, Some(&pending));
            }
            let mut size = 0;
            match GetOverlappedResult(self.device.0, &pending, &mut size, true) {
                Ok(()) => {
                    // "Şimdi sor" tam rapor gelirken geldiyse kaybolmasın.
                    if let (Some(ask), true) = (ask, woke.0 == WAIT_OBJECT_0.0 + 1) {
                        let _ = SetEvent(ask.0);
                    }
                    report.truncate(size as usize);
                    // Numarasız raporların başına Windows bir sıfır ekler.
                    if report.first() == Some(&0) {
                        report.remove(0);
                    }
                    Ok(Heard::Report(report))
                }
                Err(e) if woke == WAIT_OBJECT_0 || e.code() != ERROR_OPERATION_ABORTED.to_hresult() => Err(e),
                Err(_) if woke == WAIT_TIMEOUT => Ok(Heard::Silence),
                Err(_) => Ok(Heard::Asked),
            }
        }
    }

    /// Sorar, tanıdığı cevap gelene kadar dinler.
    fn exchange<T>(&self, question: &[u8], mut read: impl FnMut(&[u8]) -> Option<T>) -> Result<Option<T>> {
        self.send(question)?;
        let end = Instant::now() + PATIENCE;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match self.next(None, Some(left))? {
                Heard::Report(report) => {
                    if let Some(answer) = read(&report) {
                        return Ok(Some(answer));
                    }
                }
                _ => break,
            }
        }
        Ok(None)
    }

    fn steps(&self, steps: &[Step]) -> Result<Option<Answer>> {
        for (question, read) in steps {
            match self.exchange(question, read)? {
                Some(Next) => {}
                answer => return Ok(answer),
            }
        }
        Ok(None)
    }

    /// Geciken cevaplar yeni bir haber sanılmasın.
    fn drain(&self) -> Result<()> {
        for _ in 0..32 {
            if !matches!(self.next(None, Some(Duration::from_millis(50)))?, Heard::Report(_)) {
                break;
            }
        }
        Ok(())
    }
}

/// Alıcı çıkarılana kadar dinler.
fn listen(model: &Model, receiver: &Receiver, ask: Signal, changed: &impl Fn(Option<State>)) -> Result<()> {
    let mut last = None;
    let mut tell = |answer: Option<Answer>| {
        let (on, battery) = match answer {
            Some(On(battery)) => (true, battery),
            Some(_) => (false, None),
            // Hiç cevap vermemiş alıcı gösterilmez; verip susan kapanmıştır.
            None if last.is_none() => return,
            None => (false, None),
        };
        let state = Some(State { name: model.name, on, battery });
        if last != state {
            last = state;
            changed(state);
        }
    };
    // Tek soruluk cevaplar kendiliğinden de gelir, başka soruyla karışmaz.
    let direct = match model.talk {
        Talk::Steps([(_, read)]) => Some(*read),
        _ => None,
    };
    let calm = Duration::from_secs(if direct.is_some() { 1 } else { 10 });
    loop {
        tell(model.ask(receiver)?);
        receiver.drain()?;
        let asked = Instant::now();
        loop {
            match receiver.next(Some(ask), None)? {
                Heard::Report(report) => match direct.and_then(|read| read(&report)) {
                    Some(answer) => tell(Some(answer)),
                    // Başka bir haber: kulaklık açılmış, kapanmış ya da takılmış olabilir.
                    None if asked.elapsed() > calm => break,
                    None => {}
                },
                _ => break,
            }
        }
    }
}

fn frame(head: &[u8], payload: &[u8]) -> Vec<u8> {
    [head, &[payload.len() as u8 + 1, 0], payload].concat()
}

fn payload<'a>(head: &[u8], data: &'a [u8]) -> Option<&'a [u8]> {
    let rest = data.strip_prefix(head)?;
    let length = *rest.first()? as usize;
    rest.get(2..length + 1)
}

/// Yeni Logitech'lerde soru alıcıya değil, onun köprüsünden kulaklığa gider.
/// Özelliklerin yeri modele göre değiştiği için önce sorulur.
fn centurion_battery(receiver: &Receiver, head: &[u8]) -> Result<Option<Answer>> {
    let bridge = receiver.exchange(&frame(head, &[0, 1, 0, 3]), |data| match *payload(head, data)? {
        [0, 1, index, ..] => Some(index),
        _ => None,
    })?;
    let Some(bridge) = bridge.filter(|index| *index != 0) else { return Ok(None) };
    let through = |feature: u8, params: &[u8]| {
        let inner = [&[0, feature, 1], params].concat();
        let question = [&[bridge, 0x11, 0, inner.len() as u8], &inner[..]].concat();
        receiver.exchange(&frame(head, &question), |data| bridged(payload(head, data)?, bridge, feature))
    };
    let index = match through(0, &[0x01, 0x04])? {
        Some(Some(index)) if index != 0 => index,
        Some(None) => return Ok(Some(Off)),
        _ => return Ok(None),
    };
    Ok(through(index, &[])?.and_then(|level| match level {
        None => Some(Off),
        Some(level) => (level <= 100).then_some(On(Some(level))),
    }))
}

/// Cevabın ilk baytı; kulaklık yoksa `Some(None)`.
fn bridged(reply: &[u8], bridge: u8, feature: u8) -> Option<Option<u8>> {
    match *reply {
        [0xFF, from, 0x11, ..] if from == bridge => Some(None),
        [from, 0, _, 0, ..] if from == bridge => Some(None),
        [from, 0x10, _, _, 0, of, _, first, ..] if from == bridge && of == feature => Some(Some(first)),
        _ => None,
    }
}

/// `ERROR_IO_PENDING` hata değil, iş sürüyor demektir.
fn started(result: Result<()>) -> Result<()> {
    result.or_else(|e| if e.code() == Error::from(ERROR_IO_PENDING).code() { Ok(()) } else { Err(e) })
}

fn caps(device: &File) -> HIDP_CAPS {
    let mut caps = HIDP_CAPS::default();
    unsafe {
        let mut data = PHIDP_PREPARSED_DATA::default();
        if HidD_GetPreparsedData(device.0, &mut data) != 0 {
            let _ = HidP_GetCaps(data, &mut caps);
            let _ = HidD_FreePreparsedData(data);
        }
    }
    caps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_receiver_belongs_to_one_model() {
        let mut all: Vec<_> = MODELS.iter().flat_map(|m| m.products.iter().map(|p| (m.vendor, *p))).collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn the_right_channel_is_picked_from_its_path() {
        let nova = &MODELS[0];
        assert!(nova.is_at(r"\\?\HID#VID_1038&PID_2232&MI_03#8&1a2b&0&0000#{4d1e55b2}"));
        assert!(!nova.is_at(r"\\?\hid#vid_1038&pid_2232&mi_04#8&1a2b&0&0000#{4d1e55b2}"));
        assert!(!nova.is_at(r"\\?\hid#vid_046d&pid_2232&mi_03#8&1a2b&0&0000#{4d1e55b2}"));
        let arctis_9 = MODELS.iter().find(|m| m.name == "Arctis 9").unwrap();
        assert!(arctis_9.is_at(r"\\?\hid#vid_1038&pid_12c2#8&1a2b&0&0000#{4d1e55b2}"));
    }

    #[test]
    fn answers_are_read_byte_by_byte() {
        assert_eq!(nova_5(&[0xB0, 3, 0, 85, 0]), Some(On(Some(85))));
        assert_eq!(nova_5(&[0xB0, 2, 0, 0, 0]), Some(Off));
        assert_eq!(nova_5(&[0x45, 3, 0, 85]), None);
        assert_eq!(nova_5(&[0xB0]), None);
        assert_eq!(nova_7(&[0xB0, 0, 64, 3]), Some(On(Some(64))));
        assert_eq!(nova_7_steps(&[0xB0, 0, 3, 3]), Some(On(Some(75))));
        assert_eq!(arctis_9(&[0x20, 0, 0, 0x9A, 0]), Some(On(Some(100))));
        assert_eq!(gamebuds(&[0xB0, 0, 0, 3, 3, 90, 40]), Some(On(Some(40))));
        assert_eq!(gamebuds(&[0xB0, 0, 0, 1, 1, 90, 40]), Some(Off));
        assert_eq!(corsair_void(&[0x64, 0, 0x80 | 52, 0, 1]), Some(On(Some(52))));
        assert_eq!(corsair(&[1, 1, 2, 0, 0xEE, 0x02]), Some(On(Some(75))));
        assert_eq!(cloud_3(&[0x0c, 2, 3, 1, 0, 6, 77]), Some(On(Some(77))));
        assert_eq!(inzone(&[2, 14, 4, 0xFF, 12, 0, 0x96, 0xC3, 0x14, 4, 0x10, 2, 0, 0, 61, 0]), Some(On(Some(61))));
    }

    #[test]
    fn voltage_becomes_a_percentage() {
        assert_eq!(hidpp::<0x08, 0x0a>(&[0x11, 0xff, 0x08, 0x0a, 0x10, 0x04, 1]), Some(On(Some(100))));
        assert_eq!(hidpp::<0x08, 0x0a>(&[0x11, 0xff, 0x08, 0x0a, 0x0E, 0xD8, 1]), Some(On(Some(50))));
        assert_eq!(hidpp::<0x08, 0x0a>(&[0x11, 0xff, 0xff, 0x08, 0x0a, 5]), Some(Off));
        assert_eq!(hidpp::<0x08, 0x0a>(&[0x11, 0xff, 0x06, 0x0d, 0x10, 0x04]), None);
        assert_eq!(along(&[(3000, 0), (4000, 100)], 9000), 100);
    }

    #[test]
    fn sony_question_carries_its_sum() {
        let model = MODELS.iter().find(|m| m.vendor == SONY).unwrap();
        let Talk::Steps([(question, _)]) = model.talk else { panic!() };
        let sum = question[6..13].iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        assert_eq!(question[13], sum);
    }

    #[test]
    fn bridge_answers_find_their_way_back() {
        let sent = frame(&[0x50, 0x23], &[5, 0x10, 0, 4, 0, 7, 1, 88]);
        let reply = payload(&[0x50, 0x23], &sent).unwrap();
        assert_eq!(bridged(reply, 5, 7), Some(Some(88)));
        assert_eq!(bridged(reply, 5, 6), None);
        assert_eq!(bridged(&[5, 0x11, 0, 0], 5, 7), None);
        assert_eq!(bridged(&[5, 0, 1, 0], 5, 7), Some(None));
        assert_eq!(payload(&[0x51], &[0x51, 60, 0, 1]), None);
    }

    /// Alıcı takılı bilgisayarda gerçek cevabı yazar.
    #[test]
    #[ignore]
    fn print_state() {
        let (send, receive) = std::sync::mpsc::channel();
        let headset = Headset::start(move |state| {
            let _ = send.send(state);
        });
        println!("{:?} {:?}", find().map(|f| f.0.name), receive.recv_timeout(Duration::from_secs(3)));
        // Değişmeyen durum yeniden bildirilmez, alıcı da düşmez.
        headset.ask();
        println!("{:?}", receive.recv_timeout(Duration::from_secs(3)));
    }
}
