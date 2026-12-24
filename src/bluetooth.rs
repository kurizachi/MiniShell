//! Lightweight native Bluetooth control:
//! - Radio ON/OFF via WinRT `Windows.Devices.Radios.Radio`
//! - Paired device enumeration & service connect/disconnect via `bthprops.cpl` (zero dependencies)

use crate::win32::{wide, GetProcAddress, LoadLibraryW, BOOL, DWORD, HANDLE, SYSTEMTIME};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const POLL_INTERVAL: Duration = Duration::from_secs(20);
const BLUETOOTH_SERVICE_DISABLE: DWORD = 0x00;
const BLUETOOTH_SERVICE_ENABLE: DWORD = 0x01;

#[repr(C)]
#[derive(Clone, Copy)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const fn bt_uuid16(short: u32) -> GUID {
    GUID {
        data1: short,
        data2: 0x0000,
        data3: 0x1000,
        data4: [0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
    }
}

const SERVICE_GUIDS: [GUID; 5] = [
    bt_uuid16(0x110B), // AudioSink (A2DP)
    bt_uuid16(0x111E), // Handsfree (HFP)
    bt_uuid16(0x110A), // AudioSource
    bt_uuid16(0x110C), // AVRemoteControlTarget (AVRCP)
    bt_uuid16(0x110E), // AVRemoteControl (AVRCP)
];

#[repr(C)]
struct BLUETOOTH_FIND_RADIO_PARAMS {
    dw_size: DWORD,
}

#[repr(C)]
struct BLUETOOTH_DEVICE_SEARCH_PARAMS {
    dw_size: DWORD,
    f_return_authenticated: BOOL,
    f_return_remembered: BOOL,
    f_return_unknown: BOOL,
    f_return_connected: BOOL,
    f_issue_inquiry: BOOL,
    c_timeout_multiplier: u8,
    h_radio: HANDLE,
}

#[repr(C)]
struct BLUETOOTH_DEVICE_INFO {
    dw_size: DWORD,
    address: u64,
    ul_class_of_device: u32,
    f_connected: BOOL,
    f_remembered: BOOL,
    f_authenticated: BOOL,
    st_last_seen: SYSTEMTIME,
    st_last_used: SYSTEMTIME,
    sz_name: [u16; 248],
}

impl Default for BLUETOOTH_DEVICE_INFO {
    fn default() -> Self {
        Self {
            dw_size: std::mem::size_of::<Self>() as DWORD,
            address: 0,
            ul_class_of_device: 0,
            f_connected: 0,
            f_remembered: 0,
            f_authenticated: 0,
            st_last_seen: unsafe { std::mem::zeroed() },
            st_last_used: unsafe { std::mem::zeroed() },
            sz_name: [0; 248],
        }
    }
}

extern "system" {
    fn CloseHandle(h_object: HANDLE) -> BOOL;
}

struct BthApi {
    find_first_radio: unsafe extern "system" fn(*const BLUETOOTH_FIND_RADIO_PARAMS, *mut HANDLE) -> HANDLE,
    find_radio_close: unsafe extern "system" fn(HANDLE) -> BOOL,
    find_first_device: unsafe extern "system" fn(*const BLUETOOTH_DEVICE_SEARCH_PARAMS, *mut BLUETOOTH_DEVICE_INFO) -> HANDLE,
    find_next_device: unsafe extern "system" fn(HANDLE, *mut BLUETOOTH_DEVICE_INFO) -> BOOL,
    find_device_close: unsafe extern "system" fn(HANDLE) -> BOOL,
    set_service_state: unsafe extern "system" fn(HANDLE, *const BLUETOOTH_DEVICE_INFO, *const GUID, DWORD) -> DWORD,
    authenticate_device: Option<unsafe extern "system" fn(HANDLE, HANDLE, *mut BLUETOOTH_DEVICE_INFO, *const u16, u32) -> DWORD>,
}

fn load_bth_api() -> Option<&'static BthApi> {
    static API: OnceLock<Option<BthApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let name = wide("bthprops.cpl");
        let h = LoadLibraryW(name.as_ptr());
        if h.is_null() {
            return None;
        }
        let p_fr = GetProcAddress(h, b"BluetoothFindFirstRadio\0".as_ptr());
        let p_rc = GetProcAddress(h, b"BluetoothFindRadioClose\0".as_ptr());
        let p_fd = GetProcAddress(h, b"BluetoothFindFirstDevice\0".as_ptr());
        let p_nd = GetProcAddress(h, b"BluetoothFindNextDevice\0".as_ptr());
        let p_dc = GetProcAddress(h, b"BluetoothFindDeviceClose\0".as_ptr());
        let p_ss = GetProcAddress(h, b"BluetoothSetServiceState\0".as_ptr());
        let p_ad = GetProcAddress(h, b"BluetoothAuthenticateDevice\0".as_ptr());
        if p_fr.is_null() || p_rc.is_null() || p_fd.is_null() || p_nd.is_null() || p_dc.is_null() || p_ss.is_null() {
            return None;
        }
        Some(BthApi {
            find_first_radio: std::mem::transmute(p_fr),
            find_radio_close: std::mem::transmute(p_rc),
            find_first_device: std::mem::transmute(p_fd),
            find_next_device: std::mem::transmute(p_nd),
            find_device_close: std::mem::transmute(p_dc),
            set_service_state: std::mem::transmute(p_ss),
            authenticate_device: if p_ad.is_null() { None } else { Some(std::mem::transmute(p_ad)) },
        })
    })
    .as_ref()
}

fn name_from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

#[derive(Clone)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
    pub paired: bool,
}

#[derive(Clone, Default)]
pub struct BluetoothSnapshot {
    pub available: bool,
    pub on: bool,
    pub scanning: bool,
    pub devices: Vec<BtDevice>,
}

static CACHE: OnceLock<Mutex<BluetoothSnapshot>> = OnceLock::new();
static WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn cache() -> &'static Mutex<BluetoothSnapshot> {
    CACHE.get_or_init(|| Mutex::new(BluetoothSnapshot::default()))
}

fn wake_signal() -> &'static (Mutex<bool>, Condvar) {
    WAKE.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

pub fn refresh_now() {
    let (lock, cv) = wake_signal();
    if let Ok(mut pending) = lock.lock() {
        *pending = true;
        cv.notify_one();
    }
}

pub fn start_bluetooth_watcher() {
    std::thread::spawn(|| {
        let (lock, cv) = wake_signal();
        loop {
            if let Ok(mut pending) = lock.lock() {
                *pending = false;
            }
            let snap = scan_bluetooth_blocking();
            if let Ok(mut guard) = cache().lock() {
                *guard = snap;
            }
            if let Ok(pending) = lock.lock() {
                if !*pending {
                    let _ = cv.wait_timeout(pending, POLL_INTERVAL);
                }
            } else {
                std::thread::sleep(POLL_INTERVAL);
            }
        }
    });
}

pub fn get_bluetooth_snapshot() -> BluetoothSnapshot {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn toggle_bluetooth(currently_on: bool) {
    let target = if currently_on { "Off" } else { "On" };
    std::thread::spawn(move || {
        let script = format!(
            "Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
            $asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]; \
            function Await($op, $type) {{ $net = $asTask.MakeGenericMethod($type).Invoke($null, @($op)); $net.Wait(-1) | Out-Null; $net.Result }}; \
            [Windows.Devices.Radios.Radio,Windows.System.Devices,ContentType=WindowsRuntime] | Out-Null; \
            $radios = Await ([Windows.Devices.Radios.Radio]::GetRadiosAsync()) ([System.Collections.Generic.IReadOnlyList[Windows.Devices.Radios.Radio]]); \
            $bt = $radios | Where-Object {{ $_.Kind -eq 'Bluetooth' }} | Select-Object -First 1; \
            if ($bt) {{ Await ($bt.SetStateAsync([Windows.Devices.Radios.RadioState]::{target})) ([Windows.Devices.Radios.RadioAccessStatus]) | Out-Null }}"
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        refresh_now();
    });
}

pub fn start_scan() {
    if let Ok(mut guard) = cache().lock() {
        if guard.scanning {
            return;
        }
        guard.scanning = true;
    }
    std::thread::spawn(|| {
        let mut found = Vec::new();
        if let Some(api) = load_bth_api() {
            unsafe {
                let rparams = BLUETOOTH_FIND_RADIO_PARAMS {
                    dw_size: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as DWORD,
                };
                let mut h_radio: HANDLE = std::ptr::null_mut();
                let h_find_r = (api.find_first_radio)(&rparams, &mut h_radio);
                if !h_find_r.is_null() {
                    let sp = BLUETOOTH_DEVICE_SEARCH_PARAMS {
                        dw_size: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as DWORD,
                        f_return_authenticated: 1,
                        f_return_remembered: 1,
                        f_return_unknown: 1,
                        f_return_connected: 1,
                        f_issue_inquiry: 1,
                        c_timeout_multiplier: 4,
                        h_radio,
                    };
                    let mut info = BLUETOOTH_DEVICE_INFO::default();
                    let h_find_d = (api.find_first_device)(&sp, &mut info);
                    if !h_find_d.is_null() {
                        loop {
                            let name = name_from_wide(&info.sz_name);
                            if !name.is_empty() && !found.iter().any(|d: &BtDevice| d.name == name) {
                                found.push(BtDevice {
                                    name,
                                    connected: info.f_connected != 0,
                                    paired: info.f_authenticated != 0 || info.f_remembered != 0,
                                });
                            }
                            if (api.find_next_device)(h_find_d, &mut info) == 0 {
                                break;
                            }
                        }
                        let _ = (api.find_device_close)(h_find_d);
                    }
                    let _ = CloseHandle(h_radio);
                    let _ = (api.find_radio_close)(h_find_r);
                }
            }
        }
        found.sort_by_key(|d| (!d.connected, !d.paired, d.name.to_lowercase()));
        if let Ok(mut guard) = cache().lock() {
            guard.scanning = false;
            guard.devices = found;
        }
    });
}

pub fn pair_bt_device(name: String) {
    std::thread::spawn(move || {
        if let Some(api) = load_bth_api() {
            if let Some(auth_fn) = api.authenticate_device {
                unsafe {
                    let rparams = BLUETOOTH_FIND_RADIO_PARAMS {
                        dw_size: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as DWORD,
                    };
                    let mut h_radio: HANDLE = std::ptr::null_mut();
                    let h_find_r = (api.find_first_radio)(&rparams, &mut h_radio);
                    if !h_find_r.is_null() {
                        let sp = BLUETOOTH_DEVICE_SEARCH_PARAMS {
                            dw_size: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as DWORD,
                            f_return_authenticated: 1,
                            f_return_remembered: 1,
                            f_return_unknown: 1,
                            f_return_connected: 1,
                            f_issue_inquiry: 0,
                            c_timeout_multiplier: 0,
                            h_radio,
                        };
                        let mut info = BLUETOOTH_DEVICE_INFO::default();
                        let h_find_d = (api.find_first_device)(&sp, &mut info);
                        if !h_find_d.is_null() {
                            loop {
                                if name_from_wide(&info.sz_name).eq_ignore_ascii_case(&name) {
                                    let _ = auth_fn(std::ptr::null_mut(), h_radio, &mut info, std::ptr::null(), 0);
                                    break;
                                }
                                if (api.find_next_device)(h_find_d, &mut info) == 0 {
                                    break;
                                }
                            }
                            let _ = (api.find_device_close)(h_find_d);
                        }
                        let _ = CloseHandle(h_radio);
                        let _ = (api.find_radio_close)(h_find_r);
                    }
                }
            }
        }
        refresh_now();
    });
}

pub fn toggle_bt_device(name: String, currently_connected: bool) {
    let flag = if currently_connected {
        BLUETOOTH_SERVICE_DISABLE
    } else {
        BLUETOOTH_SERVICE_ENABLE
    };
    std::thread::spawn(move || {
        if let Some(api) = load_bth_api() {
            unsafe {
                let rparams = BLUETOOTH_FIND_RADIO_PARAMS {
                    dw_size: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as DWORD,
                };
                let mut h_radio: HANDLE = std::ptr::null_mut();
                let h_find_r = (api.find_first_radio)(&rparams, &mut h_radio);
                if !h_find_r.is_null() {
                    let sp = BLUETOOTH_DEVICE_SEARCH_PARAMS {
                        dw_size: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as DWORD,
                        f_return_authenticated: 1,
                        f_return_remembered: 1,
                        f_return_unknown: 0,
                        f_return_connected: 1,
                        f_issue_inquiry: 0,
                        c_timeout_multiplier: 0,
                        h_radio,
                    };
                    let mut info = BLUETOOTH_DEVICE_INFO::default();
                    let h_find_d = (api.find_first_device)(&sp, &mut info);
                    if !h_find_d.is_null() {
                        loop {
                            if name_from_wide(&info.sz_name).eq_ignore_ascii_case(&name) {
                                for guid in &SERVICE_GUIDS {
                                    let _ = (api.set_service_state)(h_radio, &info, guid, flag);
                                }
                                break;
                            }
                            if (api.find_next_device)(h_find_d, &mut info) == 0 {
                                break;
                            }
                        }
                        let _ = (api.find_device_close)(h_find_d);
                    }
                    let _ = CloseHandle(h_radio);
                    let _ = (api.find_radio_close)(h_find_r);
                }
            }
        }
        refresh_now();
    });
}

fn scan_bluetooth_blocking() -> BluetoothSnapshot {
    let mut available = false;
    let mut on = false;
    let mut devices = Vec::new();

    if let Some(api) = load_bth_api() {
        unsafe {
            let rparams = BLUETOOTH_FIND_RADIO_PARAMS {
                dw_size: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as DWORD,
            };
            let mut h_radio: HANDLE = std::ptr::null_mut();
            let h_find_r = (api.find_first_radio)(&rparams, &mut h_radio);
            if !h_find_r.is_null() {
                available = true;
                on = true;
                let sp = BLUETOOTH_DEVICE_SEARCH_PARAMS {
                    dw_size: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as DWORD,
                    f_return_authenticated: 1,
                    f_return_remembered: 1,
                    f_return_unknown: 0,
                    f_return_connected: 1,
                    f_issue_inquiry: 0,
                    c_timeout_multiplier: 0,
                    h_radio,
                };
                let mut info = BLUETOOTH_DEVICE_INFO::default();
                let h_find_d = (api.find_first_device)(&sp, &mut info);
                if !h_find_d.is_null() {
                    loop {
                        let name = name_from_wide(&info.sz_name);
                        if !name.is_empty() && !devices.iter().any(|d: &BtDevice| d.name == name) {
                            devices.push(BtDevice {
                                name,
                                connected: info.f_connected != 0,
                                paired: info.f_authenticated != 0 || info.f_remembered != 0,
                            });
                        }
                        if (api.find_next_device)(h_find_d, &mut info) == 0 {
                            break;
                        }
                    }
                    let _ = (api.find_device_close)(h_find_d);
                }
                let _ = CloseHandle(h_radio);
                let _ = (api.find_radio_close)(h_find_r);
            }
        }
    }

    devices.sort_by_key(|d| (!d.connected, !d.paired, d.name.to_lowercase()));
    let scanning = cache().lock().map(|g| g.scanning).unwrap_or(false);
    BluetoothSnapshot { available, on, scanning, devices }
}
