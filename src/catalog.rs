//! Aramanın kaynakları: kurulu uygulamalar ve Windows ayarları. Uygulama
//! listesi ve simgeler ayrı iş parçacığında okunur.

use std::thread;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, Result};

use crate::icon;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    /// `shell:AppsFolder` içindeki kimliği.
    pub id: String,
}

/// COM'u kurulu yeni bir iş parçacığı. Tutamak saklanmaz.
pub fn worker(work: impl FnOnce() + Send + 'static) {
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        work();
    });
}

/// Başlat menüsündeki her şey: masaüstü ve mağaza uygulamaları.
pub fn programs(done: impl FnOnce(Vec<Program>) + Send + 'static) {
    worker(move || match children("shell:AppsFolder") {
        Ok(items) => {
            let mut programs: Vec<Program> = items
                .iter()
                .filter_map(|item| Some(Program { name: name(item, SIGDN_NORMALDISPLAY)?, id: name(item, SIGDN_PARENTRELATIVEPARSING)? }))
                .collect();
            programs.sort_by_cached_key(|p| crate::matching::fold(&p.name));
            programs.dedup_by(|a, b| a.id == b.id);
            done(programs);
        }
        Err(e) => crate::log(&format!("uygulama listesi alınamadı: {e}")),
    });
}

fn children(folder: &str) -> Result<Vec<IShellItem>> {
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder), None)?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut items = Vec::new();
        loop {
            let mut next = [None];
            let mut fetched = 0;
            if list.Next(&mut next, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            items.extend(next.into_iter().flatten());
        }
        Ok(items)
    }
}

/// Mağaza uygulamasının Başlat'taki adı.
pub fn display_name(shell_name: &str) -> Option<String> {
    if !shell_name.starts_with("shell:") {
        return None;
    }
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(shell_name), None) }.ok()?;
    name(&item, SIGDN_NORMALDISPLAY)
}

pub fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let text = item.GetDisplayName(kind).ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        name.filter(|n| !n.is_empty())
    }
}

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// Başlat'taki uygulamanın barda tutulan adı: dosya yolu, dosyası yoksa ya da
/// yanında başka bilgi veriliyorsa `shell:AppsFolder\…`.
pub fn program_of(id: &str) -> String {
    let shell_name = format!("shell:AppsFolder\\{id}");
    let item = unsafe { SHCreateItemFromParsingName(&HSTRING::from(&shell_name), None) }.ok();
    item.and_then(|item| target(&item)).unwrap_or(shell_name)
}

/// Kısayolun açtığı program. Tarayıcının kurduğu uygulamalar gibi aynı dosyayı
/// başka bilgiyle açanların programı sayılmaz.
fn target(item: &IShellItem2) -> Option<String> {
    let read = |key| unsafe {
        let text = item.GetString(key).ok()?;
        let owned = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        owned.filter(|t| !t.is_empty())
    };
    read(&PKEY_Link_Arguments).is_none().then(|| read(&PKEY_Link_TargetParsingPath))?.filter(|path| path.to_lowercase().ends_with(".exe"))
}

/// Programın Başlat'taki kimliği: `program_of`un tersi.
pub fn id_of(program: &str) -> Option<String> {
    let items = children("shell:AppsFolder").ok()?;
    let mine = |item: &&IShellItem| item.cast().ok().and_then(|item| target(&item)).is_some_and(|path| crate::apps::same(&path, program));
    name(items.iter().find(mine)?, SIGDN_PARENTRELATIVEPARSING)
}

/// Verilen kabuk adlarının simgelerini sırayla okur.
pub fn icons(names: Vec<String>, each: impl Fn(String, Option<Pixels>) + Send + 'static) {
    worker(move || {
        for name in names {
            let pixels = icon::shell_pixels(&name, 48);
            each(name, pixels);
        }
    });
}

pub struct Setting {
    pub name: &'static str,
    pub words: &'static str,
    pub uri: &'static str,
}

const fn setting(name: &'static str, words: &'static str, uri: &'static str) -> Setting {
    Setting { name, words, uri }
}

/// Belgelenmiş ms-settings adresleri.
pub const SETTINGS: &[Setting] = &[
    setting("Ayarlar", "settings windows", "ms-settings:"),
    setting("Ekran", "çözünürlük ölçek monitör yenileme hızı display", "ms-settings:display"),
    setting("Gece ışığı", "mavi ışık night light", "ms-settings:nightlight"),
    setting("Ses", "hoparlör mikrofon sound", "ms-settings:sound"),
    setting("Ses düzeyi karıştırıcısı", "uygulama sesi mixer", "ms-settings:apps-volume"),
    setting("Bildirimler", "rahatsız etme notifications", "ms-settings:notifications"),
    setting("Güç ve pil", "uyku ekran kapanma power", "ms-settings:powersleep"),
    setting("Depolama", "disk alanı temizlik storage", "ms-settings:storagesense"),
    setting("Çoklu görev", "yaslama pencere sanal masaüstü multitasking", "ms-settings:multitasking"),
    setting("Pano", "kopyala geçmiş clipboard", "ms-settings:clipboard"),
    setting("Sistem hakkında", "bilgisayar adı sürüm işlemci about", "ms-settings:about"),
    setting("Bluetooth ve cihazlar", "kulaklık eşleştir", "ms-settings:bluetooth"),
    setting("Yazıcılar ve tarayıcılar", "printer", "ms-settings:printers"),
    setting("Fare", "imleç hızı mouse", "ms-settings:mousetouchpad"),
    setting("Dokunmatik yüzey", "touchpad", "ms-settings:devices-touchpad"),
    setting("Klavye ve yazma", "typing keyboard", "ms-settings:typing"),
    setting("Ağ ve internet", "network bağlantı", "ms-settings:network-status"),
    setting("Wi-Fi", "kablosuz wifi internet", "ms-settings:network-wifi"),
    setting("Ethernet", "kablolu ip dns", "ms-settings:network-ethernet"),
    setting("VPN", "", "ms-settings:network-vpn"),
    setting("Mobil etkin nokta", "hotspot internet paylaş", "ms-settings:network-mobilehotspot"),
    setting("Proxy", "vekil", "ms-settings:network-proxy"),
    setting("Kişiselleştirme", "tema personalization", "ms-settings:personalization"),
    setting("Arka plan", "duvar kağıdı wallpaper", "ms-settings:personalization-background"),
    setting("Renkler", "koyu açık mod vurgu colors", "ms-settings:colors"),
    setting("Kilit ekranı", "lock screen", "ms-settings:lockscreen"),
    setting("Yazı tipleri", "font", "ms-settings:fonts"),
    setting("Yüklü uygulamalar", "kaldır sil program ekle apps", "ms-settings:appsfeatures"),
    setting("Varsayılan uygulamalar", "tarayıcı default apps", "ms-settings:defaultapps"),
    setting("Başlangıç uygulamaları", "açılışta startup", "ms-settings:startupapps"),
    setting("Hesap bilgileri", "account kullanıcı", "ms-settings:yourinfo"),
    setting("Oturum açma seçenekleri", "parola pin parmak izi", "ms-settings:signinoptions"),
    setting("Tarih ve saat", "saat dilimi time", "ms-settings:dateandtime"),
    setting("Dil ve bölge", "language klavye düzeni", "ms-settings:regionlanguage"),
    setting("Oyun modu", "game mode", "ms-settings:gaming-gamemode"),
    setting("Erişilebilirlik", "büyüteç metin boyutu accessibility", "ms-settings:easeofaccess-display"),
    setting("Gizlilik ve güvenlik", "izinler privacy", "ms-settings:privacy"),
    setting("Windows Güvenliği", "virüs defender antivirüs security", "ms-settings:windowsdefender"),
    setting("Windows Update", "güncelleme güncelle", "ms-settings:windowsupdate"),
    setting("Kurtarma", "sıfırla format recovery", "ms-settings:recovery"),
];
