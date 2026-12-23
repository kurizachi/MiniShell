//! Detects whether any app is actively using the microphone via Windows ConsentStore registry.

use crate::win32::wide;

type HKEY = *mut std::ffi::c_void;
const HKEY_CURRENT_USER: HKEY = 0x8000_0001usize as HKEY;
const KEY_READ: u32 = 0x20019;
const ERROR_SUCCESS: i32 = 0;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(hKey: HKEY, lpSubKey: *const u16, ulOptions: u32, samDesired: u32, phkResult: *mut HKEY) -> i32;
    fn RegEnumKeyExW(
        hKey: HKEY,
        dwIndex: u32,
        lpName: *mut u16,
        lpcchName: *mut u32,
        lpReserved: *mut u32,
        lpClass: *mut u16,
        lpcchClass: *mut u32,
        lpftLastWriteTime: *mut std::ffi::c_void,
    ) -> i32;
    fn RegQueryValueExW(
        hKey: HKEY,
        lpValueName: *const u16,
        lpReserved: *mut u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    fn RegCloseKey(hKey: HKEY) -> i32;
}

unsafe fn query_u64(hkey: HKEY, name: &[u16]) -> Option<u64> {
    let mut val: u64 = 0;
    let mut sz: u32 = 8;
    let mut ty: u32 = 0;
    let rc = RegQueryValueExW(
        hkey,
        name.as_ptr(),
        std::ptr::null_mut(),
        &mut ty,
        &mut val as *mut u64 as *mut u8,
        &mut sz,
    );
    if rc == ERROR_SUCCESS && sz == 8 {
        Some(val)
    } else {
        None
    }
}

unsafe fn check_store_key(subkey: &str, name_start: &[u16], name_stop: &[u16]) -> bool {
    let mut root: HKEY = std::ptr::null_mut();
    let sk = wide(subkey);
    if RegOpenKeyExW(HKEY_CURRENT_USER, sk.as_ptr(), 0, KEY_READ, &mut root) != ERROR_SUCCESS {
        return false;
    }

    let mut active = false;
    let mut idx: u32 = 0;
    let mut name_buf = [0u16; 260];
    loop {
        let mut name_len = name_buf.len() as u32;
        let rc = RegEnumKeyExW(
            root,
            idx,
            name_buf.as_mut_ptr(),
            &mut name_len,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if rc != ERROR_SUCCESS {
            break;
        }
        idx += 1;
        let mut child: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, name_buf.as_ptr(), 0, KEY_READ, &mut child) == ERROR_SUCCESS {
            let start = query_u64(child, name_start).unwrap_or(0);
            let stop = query_u64(child, name_stop).unwrap_or(1);
            RegCloseKey(child);
            if start > 0 && stop == 0 {
                active = true;
                break;
            }
        }
    }
    RegCloseKey(root);
    active
}

pub fn is_mic_in_use() -> bool {
    let name_start = wide("LastUsedTimeStart");
    let name_stop = wide("LastUsedTimeStop");
    unsafe {
        if check_store_key(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone",
            &name_start,
            &name_stop,
        ) {
            return true;
        }
        check_store_key(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged",
            &name_start,
            &name_stop,
        )
    }
}
