//! Dizüstü bilgisayarın kendi ekranının parlaklığı. Bu ekranlar monitörler gibi
//! DDC/CI konuşmaz, Windows onları WMI üzerinden ayarlatır.

use windows::Win32::System::Com::*;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, HSTRING, PCWSTR, Result};

/// Cevap vermeyen bir sürücü parlaklık işlerini sonsuza kadar bekletmesin.
const PATIENCE: i32 = 2000;

pub struct Backlight(IWbemServices);

impl Backlight {
    pub fn connect() -> Result<Self> {
        Self::open("root\\wmi")
    }

    fn open(namespace: &str) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let none = BSTR::new();
            let services = locator.ConnectServer(&namespace.into(), &none, &none, &none, WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &none, None)?;
            // WMI işi kullanıcının yetkisiyle yapar, buna izin verilmesi gerekir.
            CoSetProxyBlanket(&services, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
            Ok(Self(services))
        }
    }

    /// Masaüstü bilgisayarda böyle bir ekran yoktur, `None` döner.
    pub fn read(&self) -> Option<f32> {
        let screen = self.first("SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE").ok()??;
        let percent = u32::try_from(&value(&screen, "CurrentBrightness").ok()?).ok()?;
        Some(percent.min(100) as f32 / 100.0)
    }

    pub fn set(&self, to: f32) -> Result<()> {
        let Some(screen) = self.first("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE")? else { return Ok(()) };
        let path = BSTR::try_from(&value(&screen, "__PATH")?)?;
        let percent = (to.clamp(0.0, 1.0) * 100.0).round() as u8;
        self.call(&path, "WmiMonitorBrightnessMethods", "WmiSetBrightness", &[("Timeout", 0i32.into()), ("Brightness", percent.into())]).map(|_| ())
    }

    fn first(&self, query: &str) -> Result<Option<IWbemClassObject>> {
        unsafe {
            let found = self.0.ExecQuery(&"WQL".into(), &query.into(), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
            let (mut one, mut count) = ([None], 0);
            found.Next(PATIENCE, &mut one, &mut count).ok()?;
            Ok(one[0].take())
        }
    }

    /// `path` bir nesnenin ya da sınıfın kendisinin adresi. Dönen, işin sonuçları.
    fn call(&self, path: &BSTR, class: &str, method: &str, inputs: &[(&str, VARIANT)]) -> Result<Option<IWbemClassObject>> {
        unsafe {
            let (mut kind, mut asks, mut gives, mut result) = (None, None, None, None);
            self.0.GetObject(&class.into(), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut kind), None)?;
            let kind: IWbemClassObject = kind.ok_or_else(windows::core::Error::empty)?;
            kind.GetMethod(&HSTRING::from(method), 0, &mut asks, &mut gives)?;
            let order = asks.ok_or_else(windows::core::Error::empty)?.SpawnInstance(0)?;
            for (name, input) in inputs {
                order.Put(&HSTRING::from(*name), 0, input, 0)?;
            }
            self.0.ExecMethod(path, &method.into(), WBEM_GENERIC_FLAG_TYPE(0), None, &order, Some(&mut result), None)?;
            Ok(result)
        }
    }
}

fn value(object: &IWbemClassObject, name: &str) -> Result<VARIANT> {
    let mut value = VARIANT::default();
    unsafe { object.Get(&HSTRING::from(name), 0, &mut value, None, None)? };
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parlaklığı değiştirmeden aynı yolu dener: sorgu ve girdili bir iş.
    #[test]
    #[ignore = "bu bilgisayarın WMI'sine bağlanır"]
    fn wmi_answers_queries_and_runs_methods() {
        let screens = Backlight::connect().unwrap();
        println!("dizüstü ekranı: {:?}", screens.read());
        let system = Backlight::open("root\\cimv2").unwrap();
        let found = system.first("SELECT Caption FROM Win32_OperatingSystem").unwrap().unwrap();
        assert!(String::from_utf16_lossy(&BSTR::try_from(&value(&found, "Caption").unwrap()).unwrap()).contains("Windows"));
        let inputs = [("hDefKey", (0x8000_0002u32 as i32).into()), ("sSubKeyName", "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion".into()), ("sValueName", "ProductName".into())];
        let result = system.call(&"StdRegProv".into(), "StdRegProv", "GetStringValue", &inputs).unwrap().unwrap();
        assert!(String::from_utf16_lossy(&BSTR::try_from(&value(&result, "sValue").unwrap()).unwrap()).contains("Windows"));
    }
}
