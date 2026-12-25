//! Kapatma ve uyku komutlarının istediği süreç yetkisi.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{PCWSTR, Result};

pub fn shutdown() -> Result<()> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
        let mut privileges = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        privileges.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        let result = LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut privileges.Privileges[0].Luid)
            .and_then(|()| AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None));
        let _ = CloseHandle(token);
        result
    }
}
