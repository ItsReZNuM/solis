//! Ekran kartı ve disk kullanımı, çalışan uygulamalar, diskler ve gecikme.
//! Hepsi yavaş olabilir; arayüz iş parçacığında çağrılmaz.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_BUFFER_OVERFLOW, LUID};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::*;
use windows::core::{HSTRING, PWSTR};

/// Yüzde olarak ekran kartı ve disk. Sayaç yoksa `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub gpu: Option<i32>,
    pub disk: Option<i32>,
}

/// Ekran kartı ve diski kendi iş parçacığında okur.
pub struct Gauges(Sender<bool>);

impl Gauges {
    pub fn start(on_load: impl Fn(Load) + Send + 'static) -> Self {
        let (send, receive) = channel();
        thread::spawn(move || {
            let mut counters = Counters::default();
            let (mut gpu, mut asked) = (None, None::<Instant>);
            while let Ok(first) = receive.recv() {
                let closely = receive.try_iter().fold(first, |a, b| a || b);
                // Yüzde iki okumanın farkından çıkar, ilkinden sonra beklenmez.
                let second = gpu.is_none() && counters.engines_at.is_some();
                if closely || second || asked.is_none_or(|at| at.elapsed() > GPU_AGE) {
                    asked = Some(Instant::now());
                    gpu = counters.gpu();
                }
                on_load(Load { gpu, disk: counters.disk() });
            }
        });
        Self(send)
    }

    /// Cevabı her zaman gelir. `closely`: kullanıcı bakıyor, ekran kartı da hemen okunsun.
    pub fn sample(&self, closely: bool) {
        let _ = self.0.send(closely);
    }
}

/// Çekirdeğin kendi sayaçları. Windows'un başarım sayaçları (PDH) aynı
/// değerleri verir ama yalnızca açık durmaları 6 MB tutar.
#[derive(Default)]
struct Counters {
    /// Ekran kartları ve motor sayıları. Kart çıkınca yeniden okunur.
    adapters: Vec<(LUID, u32)>,
    engines: HashMap<(i32, u32, u32), i64>,
    engines_at: Option<Instant>,
    disks: HashMap<u32, (i64, i64)>,
    /// Takılı diskler ve ne zaman arandıkları.
    known_disks: Vec<u32>,
    disks_at: Option<Instant>,
}

impl Counters {
    /// Görev Yöneticisi gibi en yoğun motorun yüzdesi.
    fn gpu(&mut self) -> Option<i32> {
        if self.adapters.is_empty() {
            self.adapters = adapters();
        }
        let mut now = HashMap::new();
        for (luid, nodes) in &self.adapters {
            for node in 0..*nodes {
                let Some(time) = engine_time(*luid, node) else {
                    self.adapters.clear();
                    self.engines_at = None;
                    return None;
                };
                now.insert((luid.HighPart, luid.LowPart, node), time);
            }
        }
        let before = std::mem::replace(&mut self.engines, now);
        let at = self.engines_at.replace(Instant::now())?;
        // Süreler 100 nanosaniyelik adımlarla sayılır.
        let passed = at.elapsed().as_nanos() as f64 / 100.0;
        let most = self.engines.iter().filter_map(|(key, time)| Some(time - before.get(key)?)).max()?;
        Some(share(most as f64, passed))
    }

    /// En yoğun diskin yüzdesi.
    fn disk(&mut self) -> Option<i32> {
        let now: HashMap<u32, (i64, i64)> = {
            // Olmayan diskleri her seferinde yoklamak, olanı okumaktan pahalı.
            let search = self.disks_at.is_none_or(|at| at.elapsed() > DISKS_AGE);
            let numbers = if search { (0..DISKS).collect() } else { std::mem::take(&mut self.known_disks) };
            if search {
                self.disks_at = Some(Instant::now());
            }
            numbers.into_iter().filter_map(|n| Some((n, disk_times(n)?))).collect()
        };
        self.known_disks = now.keys().copied().collect();
        let before = std::mem::replace(&mut self.disks, now);
        self.disks
            .iter()
            .filter_map(|(n, (idle, at))| {
                let (old_idle, old_at) = before.get(n)?;
                Some(100 - share((idle - old_idle) as f64, (at - old_at) as f64))
            })
            .max()
    }
}

/// Bakılan en büyük disk sırası.
const DISKS: u32 = 16;
/// Yeni takılan disk en geç bu kadar sonra görülür.
const DISKS_AGE: Duration = Duration::from_secs(60);
/// Ekran kartını okumak ötekilerden pahalı; kimse bakmıyorken seyrek okunur.
const GPU_AGE: Duration = Duration::from_secs(11);

fn share(part: f64, whole: f64) -> i32 {
    if whole <= 0.0 { 0 } else { (part / whole * 100.0).round().clamp(0.0, 100.0) as i32 }
}

fn adapters() -> Vec<(LUID, u32)> {
    let mut list = D3DKMT_ENUMADAPTERS::default();
    unsafe {
        if D3DKMTEnumAdapters(&mut list).is_err() {
            return Vec::new();
        }
        list.Adapters[..(list.NumAdapters as usize).min(16)]
            .iter()
            .filter_map(|adapter| {
                let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: adapter.hAdapter });
                let mut query = D3DKMT_QUERYSTATISTICS { Type: D3DKMT_QUERYSTATISTICS_ADAPTER, AdapterLuid: adapter.AdapterLuid, ..Default::default() };
                let nodes = D3DKMTQueryStatistics(&raw mut query).is_ok().then_some(query.QueryResult.AdapterInformation.NodeCount)?;
                // Windows'un yazılımla çizen sanal kartı motorlarını söylemez.
                engine_time(adapter.AdapterLuid, 0).map(|_| (adapter.AdapterLuid, nodes))
            })
            .collect()
    }
}

/// Bir motorun açılıştan beri çalıştığı süre, bütün programların toplamı.
fn engine_time(luid: LUID, node: u32) -> Option<i64> {
    let mut query = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_NODE,
        AdapterLuid: luid,
        Anonymous: D3DKMT_QUERYSTATISTICS_0 { QueryNode: D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: node } },
        ..Default::default()
    };
    unsafe { D3DKMTQueryStatistics(&raw mut query).is_ok().then_some(query.QueryResult.NodeInformation.GlobalInformation.RunningTime) }
}

/// Diskin boşta geçirdiği süre ve ölçüldüğü an.
fn disk_times(number: u32) -> Option<(i64, i64)> {
    unsafe {
        let path = HSTRING::from(format!("\\\\.\\PhysicalDrive{number}"));
        // Sıfır yetkiyle açılır; diske dokunmaz ve yönetici istemez.
        let disk = CreateFileW(&path, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let mut times = DISK_PERFORMANCE::default();
        let read = DeviceIoControl(
            disk,
            IOCTL_DISK_PERFORMANCE,
            None,
            0,
            Some((&raw mut times).cast()),
            size_of::<DISK_PERFORMANCE>() as u32,
            Some(&mut 0),
            None,
        );
        let _ = CloseHandle(disk);
        read.ok().map(|_| (times.IdleTime, times.QueryTime))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub name: String,
    pub path: String,
    pub bytes: u64,
}

/// Aynı programın süreçleri tek satırda, çok bellek kullanan önce. İkinci
/// değer çalışan bütün süreçlerin sayısı.
pub fn processes() -> (Vec<Process>, usize) {
    let mut groups: HashMap<String, Process> = HashMap::new();
    let mut total = 0;
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return (Vec::new(), 0) };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            total += 1;
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                let mut memory = PROCESS_MEMORY_COUNTERS::default();
                let mut buffer = [0u16; 1024];
                let mut len = buffer.len() as u32;
                if GetProcessMemoryInfo(process, &mut memory, size_of::<PROCESS_MEMORY_COUNTERS>() as u32).is_ok()
                    && QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len).is_ok()
                {
                    let path = String::from_utf16_lossy(&buffer[..len as usize]);
                    let group = groups.entry(path.to_lowercase()).or_insert_with(|| Process {
                        name: program_name(&path),
                        path,
                        bytes: 0,
                    });
                    group.bytes += memory.WorkingSetSize as u64;
                }
                let _ = CloseHandle(process);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    let mut list: Vec<Process> = groups.into_values().collect();
    list.sort_by_key(|p| std::cmp::Reverse(p.bytes));
    (list, total)
}

/// Programın kendi yazdığı adı ("Google Chrome"), yoksa dosya adı. Ad
/// programın dosyasında yazar, bir kez okunup saklanır.
pub fn program_name(path: &str) -> String {
    static KNOWN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(name) = known().get(path) {
        return name.clone();
    }
    let name = read_name(path);
    known().insert(path.to_owned(), name.clone());
    name
}

fn read_name(path: &str) -> String {
    let file = path.rsplit('\\').next().unwrap_or(path);
    let plain = || file.strip_suffix(".exe").or(file.strip_suffix(".EXE")).unwrap_or(file).to_owned();
    description(path).filter(|d| !d.trim().is_empty() && d.chars().count() < 40).unwrap_or_else(plain)
}

fn description(path: &str) -> Option<String> {
    unsafe {
        let path = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let query = |name: &str| {
            let (mut at, mut len) = (std::ptr::null_mut(), 0);
            VerQueryValueW(data.as_ptr().cast(), &HSTRING::from(name), &mut at, &mut len).as_bool().then_some((at, len))
        };
        let (at, len) = query("\\VarFileInfo\\Translation")?;
        if len < 4 {
            return None;
        }
        let language = std::slice::from_raw_parts(at.cast::<u16>(), 2);
        let (at, len) = query(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", language[0], language[1]))?;
        let text = std::slice::from_raw_parts(at.cast::<u16>(), len as usize);
        Some(String::from_utf16_lossy(text).trim_end_matches('\0').trim().to_owned())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// "C:\".
    pub root: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
    pub removable: bool,
}

/// Takılı sabit ve çıkarılabilir diskler. Ağ sürücüleri uzun bekletebildiği için yok.
pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| unsafe {
            let root = format!("{}:\\", (b'A' + i) as char);
            let wide = HSTRING::from(root.as_str());
            // 2 çıkarılabilir, 3 sabit.
            let kind = GetDriveTypeW(&wide);
            if !matches!(kind, 2 | 3) {
                return None;
            }
            let (mut free, mut total) = (0, 0);
            GetDiskFreeSpaceExW(&wide, Some(&mut free), Some(&mut total), None).ok()?;
            let mut name = [0u16; 64];
            let _ = GetVolumeInformationW(&wide, Some(&mut name), None, None, None, None);
            let len = name.iter().position(|c| *c == 0).unwrap_or(0);
            let label = String::from_utf16_lossy(&name[..len]);
            (total > 0).then_some(Drive { root, label, total, free, removable: kind == 2 })
        })
        .collect()
}

/// İnternete gidip gelme süresi, milisaniye.
pub fn ping() -> Option<u32> {
    unsafe {
        let handle = IcmpCreateFile().ok()?;
        let data = [0u8; 16];
        // Cevap yapısı, gönderilen veri ve 8 baytlık hata payı.
        let mut reply = [0u64; 16];
        // 1.1.1.1, herkese açık bir ad sunucusu.
        let count = IcmpSendEcho(handle, 0x0101_0101, data.as_ptr().cast(), 16, None, reply.as_mut_ptr().cast(), size_of_val(&reply) as u32, 1500);
        let _ = IcmpCloseHandle(handle);
        let answer = &*reply.as_ptr().cast::<ICMP_ECHO_REPLY>();
        (count > 0 && answer.Status == 0).then_some(answer.RoundTripTime)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    pub address: String,
    pub gateway: String,
    pub dns: String,
    pub hardware: String,
    /// Bit/saniye.
    pub speed: u64,
}

/// İnternete çıkan ağ kartının adresleri.
pub fn adapter() -> Option<Adapter> {
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN, SOCKET_ADDRESS};

    unsafe fn text(address: &SOCKET_ADDRESS) -> Option<String> {
        unsafe {
            let at = address.lpSockaddr;
            if at.is_null() || (*at).sa_family != AF_INET {
                return None;
            }
            let b = (*at.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_un_b;
            Some(format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4))
        }
    }

    unsafe {
        let mut size = 32 * 1024u32;
        let mut buffer = vec![0u64; size as usize / 8];
        let mut read = |buffer: &mut Vec<u64>| {
            GetAdaptersAddresses(AF_INET.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(buffer.as_mut_ptr().cast()), &mut size)
        };
        let mut result = read(&mut buffer);
        // Sanal ağ kartı çok olan bilgisayarda daha büyük yer gerekir.
        if result == ERROR_BUFFER_OVERFLOW.0 {
            buffer = vec![0u64; 32 * 1024];
            result = read(&mut buffer);
        }
        if result != 0 {
            return None;
        }
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let mut best: Option<(u32, Adapter)> = None;
        let mut at = first;
        while !at.is_null() {
            let a = &*at;
            at = a.Next;
            if a.OperStatus != IfOperStatusUp || a.FirstGatewayAddress.is_null() || a.FirstUnicastAddress.is_null() {
                continue;
            }
            // Birden çok kart varsa Windows ölçüsü küçük olanı kullanır.
            if best.as_ref().is_some_and(|(metric, _)| *metric <= a.Ipv4Metric) {
                continue;
            }
            let hardware: Vec<String> =
                a.PhysicalAddress[..a.PhysicalAddressLength.min(8) as usize].iter().map(|b| format!("{b:02X}")).collect();
            best = Some((a.Ipv4Metric, Adapter {
                address: text(&(*a.FirstUnicastAddress).Address).unwrap_or_default(),
                gateway: text(&(*a.FirstGatewayAddress).Address).unwrap_or_default(),
                dns: if a.FirstDnsServerAddress.is_null() { None } else { text(&(*a.FirstDnsServerAddress).Address) }.unwrap_or_default(),
                hardware: hardware.join("-"),
                speed: a.TransmitLinkSpeed,
            }));
        }
        best.map(|(_, adapter)| adapter)
    }
}

/// "1 Gb/sn", "100 Mb/sn".
pub fn link_speed(bits: u64) -> String {
    let mega = bits as f64 / 1e6;
    if mega >= 1000.0 { trf!("{} Gb/sn", crate::lang::decimal(((mega / 100.0).round() / 10.0).to_string())) } else { trf!("{} Mb/sn", format_args!("{mega:.0}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_is_the_share_of_time_spent_working() {
        assert_eq!(share(25.0, 100.0), 25);
        assert_eq!(share(120.0, 100.0), 100);
        assert_eq!(share(0.0, 0.0), 0);
    }

    #[test]
    fn this_computer_has_a_load() {
        let mut counters = Counters::default();
        assert!(counters.disk().is_none() && counters.gpu().is_none());
        thread::sleep(std::time::Duration::from_millis(60));
        assert!(counters.disk().is_some());
        // Ekran kartı olmayan bilgisayarda ölçü de yoktur.
        assert_eq!(counters.gpu().is_some(), !adapters().is_empty());
    }

    #[test]
    fn this_computer_can_be_read() {
        let (list, count) = processes();
        assert!(count > 5 && !list.is_empty() && list[0].bytes >= list[list.len() - 1].bytes);
        assert!(drives().iter().any(|d| d.root == "C:\\" && d.free <= d.total));
    }

    #[test]
    fn link_speeds_are_short() {
        assert_eq!(link_speed(1_000_000_000), "1 Gb/sn");
        assert_eq!(link_speed(2_500_000_000), "2,5 Gb/sn");
        assert_eq!(link_speed(100_000_000), "100 Mb/sn");
    }
}
