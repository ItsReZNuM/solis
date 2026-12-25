//! USB alıcılı SteelSeries kulaklık (Arctis Nova 5): açık mı, şarjı kaç?
//!
//! Bluetooth olmadığı için Windows bu kulaklığın şarjını bilmez. Alıcıya kendi
//! HID kanalından durumu sorulur, açılıp kapanınca alıcı kendisi haber verir.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HidD_FreePreparsedData, HidD_GetHidGuid, HidD_GetPreparsedData, HidP_GetCaps, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{Error, HSTRING, PCWSTR, Result};

/// Nova 5 ve 5X alıcıları, denetim kanalıyla.
const RECEIVERS: [&str; 2] = ["vid_1038&pid_2232&mi_03", "vid_1038&pid_2253&mi_03"];
/// Durum sorusu ve cevabın ilk baytı.
const STATUS: u8 = 0xB0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub on: bool,
    pub battery: u8,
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
                    if let Some(path) = find()
                        && let Err(e) = listen(&path, ask, &changed)
                    {
                        crate::log(&format!("kulaklık alıcısı dinlenemiyor: {e}"));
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

/// Alıcının denetim kanalının yolu.
fn find() -> Option<HSTRING> {
    unsafe {
        let hid = HidD_GetHidGuid();
        let mut length = 0;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut length, &hid, PCWSTR::null(), flags) != CR_SUCCESS {
            return None;
        }
        let mut list = vec![0u16; length as usize];
        if CM_Get_Device_Interface_ListW(&hid, PCWSTR::null(), &mut list, flags) != CR_SUCCESS {
            return None;
        }
        list.split(|c| *c == 0)
            .map(String::from_utf16_lossy)
            .find(|path| RECEIVERS.iter().any(|receiver| path.to_lowercase().contains(receiver)))
            .map(HSTRING::from)
    }
}

/// Alıcı çıkarılana kadar dinler.
fn listen(path: &HSTRING, ask: Signal, changed: &impl Fn(Option<State>)) -> Result<()> {
    unsafe {
        let device = File(CreateFileW(
            path,
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            None,
        )?);
        let length = question_length(&device);
        let read = File(CreateEventW(None, true, false, None)?);
        let mut last = None;
        let mut asked = Instant::now();
        question(&device, length)?;
        loop {
            let mut answer = [0u8; 256];
            let mut pending = OVERLAPPED { hEvent: read.0, ..Default::default() };
            started(ReadFile(device.0, Some(&mut answer), None, Some(&mut pending)))?;
            // Okuma sürerken "şimdi sor" gelebilir.
            while WaitForMultipleObjects(&[read.0, ask.0], false, INFINITE) != WAIT_OBJECT_0 {
                if let Err(e) = question(&device, length) {
                    let mut size = 0;
                    let _ = CancelIoEx(device.0, Some(&pending));
                    let _ = GetOverlappedResult(device.0, &pending, &mut size, true);
                    return Err(e);
                }
                asked = Instant::now();
            }
            let mut size = 0;
            GetOverlappedResult(device.0, &pending, &mut size, true)?;
            match parse(&answer[..size as usize]) {
                Some(state) if last != Some(state) => {
                    last = Some(state);
                    changed(last);
                }
                Some(_) => {}
                // Başka bir haber: kulaklık açılmış, kapanmış ya da takılmış olabilir.
                None if asked.elapsed() > Duration::from_secs(1) => {
                    asked = Instant::now();
                    question(&device, length)?;
                }
                None => {}
            }
        }
    }
}

/// `ERROR_IO_PENDING` hata değil, iş sürüyor demektir.
fn started(result: Result<()>) -> Result<()> {
    result.or_else(|e| if e.code() == Error::from(ERROR_IO_PENDING).code() { Ok(()) } else { Err(e) })
}

/// Windows soruyu ancak cihazın bildirdiği tam boyda kabul eder.
fn question_length(device: &File) -> usize {
    let mut caps = HIDP_CAPS::default();
    unsafe {
        let mut data = PHIDP_PREPARSED_DATA::default();
        if HidD_GetPreparsedData(device.0, &mut data) != 0 {
            let _ = HidP_GetCaps(data, &mut caps);
            let _ = HidD_FreePreparsedData(data);
        }
    }
    (caps.OutputReportByteLength as usize).max(2)
}

fn question(device: &File, length: usize) -> Result<()> {
    let mut text = vec![0u8; length];
    text[1] = STATUS;
    unsafe {
        let done = File(CreateEventW(None, true, false, None)?);
        let mut pending = OVERLAPPED { hEvent: done.0, ..Default::default() };
        started(WriteFile(device.0, Some(&text), None, Some(&mut pending)))?;
        let mut size = 0;
        GetOverlappedResult(device.0, &pending, &mut size, true)
    }
}

/// Windows cevabın başına rapor numarasını (0) ekler.
fn parse(answer: &[u8]) -> Option<State> {
    let data = answer.strip_prefix(&[0, STATUS])?;
    let [link, _, battery, ..] = *data else { return None };
    Some(State { on: link != 2, battery: battery.min(100) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_byte_by_byte() {
        assert_eq!(parse(&[0, STATUS, 3, 0, 85, 0, 0]), Some(State { on: true, battery: 85 }));
        assert_eq!(parse(&[0, STATUS, 2, 0, 0, 0, 0]).map(|s| s.on), Some(false));
        assert_eq!(parse(&[0, 0x45, 3, 0, 85, 0]), None);
        assert_eq!(parse(&[0, STATUS]), None);
    }

    /// Alıcı takılı bilgisayarda gerçek cevabı yazar.
    #[test]
    #[ignore]
    fn print_state() {
        let (send, receive) = std::sync::mpsc::channel();
        let _headset = Headset::start(move |state| {
            let _ = send.send(state);
        });
        println!("{:?} {:?}", find(), receive.recv_timeout(Duration::from_secs(3)));
    }
}
