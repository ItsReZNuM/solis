//! Kullanıcının kendi eliyle yazdığı servis anahtarları. Dosyaya değil Windows
//! Kimlik Bilgisi Yöneticisi'ne yazılır: Windows onları hesabın parolasıyla
//! şifreler, silmek de oradan veya karttan yapılır.

use crate::lang::tr;
use windows::Win32::Security::Credentials::*;
use windows::core::{HSTRING, PWSTR, Result};

/// Windows'un bir kayda tanıdığı yer.
const LIMIT: usize = 2560;

fn target(name: &str) -> HSTRING {
    // Deneme kopyası gerçek anahtarlara dokunmasın.
    HSTRING::from(format!("{}/{name}", if crate::autostart::testing() || cfg!(test) { "Solis deneme" } else { "Solis" }))
}

pub fn save(name: &str, secret: &str) -> std::result::Result<(), String> {
    if secret.len() > LIMIT {
        return Err(tr("Yazı çok uzun").into());
    }
    let (target, mut bytes) = (target(name), secret.as_bytes().to_vec());
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr().cast_mut()),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }.map_err(|e| e.message())
}

pub fn load(name: &str) -> Option<String> {
    let mut found = std::ptr::null_mut();
    unsafe {
        CredReadW(&target(name), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let blob = &*found;
        let bytes = if blob.CredentialBlobSize == 0 { &[] } else { std::slice::from_raw_parts(blob.CredentialBlob, blob.CredentialBlobSize as usize) };
        let text = String::from_utf8(bytes.to_vec()).ok();
        CredFree(found.cast());
        text
    }
}

pub fn forget(name: &str) -> Result<()> {
    unsafe { CredDeleteW(&target(name), CRED_TYPE_GENERIC, None) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_come_back_and_can_be_forgotten() {
        save("birim testi", "bir\niki şifre").unwrap();
        assert_eq!(load("birim testi").as_deref(), Some("bir\niki şifre"));
        forget("birim testi").unwrap();
        assert_eq!(load("birim testi"), None);
        assert!(save("birim testi", &"x".repeat(LIMIT + 1)).is_err());
    }
}
