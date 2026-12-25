//! Windows'un kendi tuttuğu "hangi uygulama kaç kez açıldı" sayıları
//! (UserAssist). Yalnızca okunur ve yalnızca arama ızgarasını sıralar.

use std::collections::HashMap;

use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::core::{PWSTR, w};

pub fn read() -> HashMap<String, u32> {
    let mut habits = HashMap::new();
    let path = w!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\\Count"
    );
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return habits;
        }
        // Üst sınır, beklenmedik bir hatada sonsuza dönmesin diye.
        for index in 0..10_000 {
            let mut name = [0u16; 1024];
            let mut name_len = name.len() as u32;
            let mut data = [0u8; 128];
            let mut data_len = data.len() as u32;
            let result = RegEnumValueW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if result == ERROR_NO_MORE_ITEMS {
                break;
            }
            // Oturum özeti gibi büyük kayıtlar sığmaz, bize de gerekmez.
            if result != ERROR_SUCCESS {
                continue;
            }
            if let Some(count) = count(&data[..data_len as usize]) {
                habits.insert(rot13(&String::from_utf16_lossy(&name[..name_len as usize])), count);
            }
        }
        let _ = RegCloseKey(key);
    }
    habits
}

/// Kaydın 4. baytından başlayan sayı açılış sayısıdır.
fn count(data: &[u8]) -> Option<u32> {
    data.get(4..8).map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])).filter(|n| *n > 0)
}

fn rot13(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='z' => ((c as u8 - b'a' + 13) % 26 + b'a') as char,
            'A'..='Z' => ((c as u8 - b'A' + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_counts_are_decoded() {
        assert_eq!(rot13("Zvpebfbsg.JvaqbjfPnyphyngbe_8jrxlo3q8oojr!Ncc"), "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App");
        assert_eq!(count(&[0, 0, 0, 0, 7, 0, 0, 0, 1]), Some(7));
        assert_eq!(count(&[0, 0]), None);
    }
}
