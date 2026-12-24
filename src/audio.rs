//! Zero-dependency Windows Core Audio master volume & mute control via COM (`IAudioEndpointVolume`).

use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xBCDE0395,
    data2: 0xE52F,
    data3: 0x467C,
    data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};
const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xA95664D2,
    data2: 0x9614,
    data3: 0x4F35,
    data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};
const IID_IAUDIO_ENDPOINT_VOLUME: GUID = GUID {
    data1: 0x5CDF2C82,
    data2: 0x841E,
    data3: 0x4546,
    data4: [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
};

const CLSCTX_ALL: u32 = 23;
const E_RENDER: i32 = 0;
const E_MULTIMEDIA: i32 = 1;
const COINIT_APARTMENTTHREADED: u32 = 0x2;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> i32;
    fn CoCreateInstance(
        rclsid: *const GUID,
        pUnkOuter: *mut c_void,
        dwClsContext: u32,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32;
}

unsafe fn com_vtbl(obj: *mut c_void) -> *const *const c_void {
    *(obj as *const *const *const c_void)
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*com_vtbl(obj).add(2));
        f(obj);
    }
}

unsafe fn with_endpoint_volume<T, F: FnOnce(*mut c_void) -> T>(f: F) -> Option<T> {
    let _ = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);

    let mut enumerator: *mut c_void = std::ptr::null_mut();
    let hr = CoCreateInstance(
        &CLSID_MM_DEVICE_ENUMERATOR,
        std::ptr::null_mut(),
        CLSCTX_ALL,
        &IID_IMM_DEVICE_ENUMERATOR,
        &mut enumerator,
    );
    if hr < 0 || enumerator.is_null() {
        return None;
    }

    // IMMDeviceEnumerator::GetDefaultAudioEndpoint (vtbl index 4)
    let get_default: extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 =
        std::mem::transmute(*com_vtbl(enumerator).add(4));
    let mut device: *mut c_void = std::ptr::null_mut();
    let hr = get_default(enumerator, E_RENDER, E_MULTIMEDIA, &mut device);
    if hr < 0 || device.is_null() {
        release(enumerator);
        return None;
    }

    // IMMDevice::Activate (vtbl index 3)
    let activate: extern "system" fn(*mut c_void, *const GUID, u32, *mut c_void, *mut *mut c_void) -> i32 =
        std::mem::transmute(*com_vtbl(device).add(3));
    let mut vol: *mut c_void = std::ptr::null_mut();
    let hr = activate(device, &IID_IAUDIO_ENDPOINT_VOLUME, CLSCTX_ALL, std::ptr::null_mut(), &mut vol);
    if hr < 0 || vol.is_null() {
        release(device);
        release(enumerator);
        return None;
    }

    let result = f(vol);
    release(vol);
    release(device);
    release(enumerator);
    Some(result)
}

/// Returns `(volume_percent_0_to_100, is_muted)`.
pub fn get_volume() -> (u8, bool) {
    unsafe {
        with_endpoint_volume(|vol| {
            // GetMasterVolumeLevelScalar (vtbl index 9)
            let get_scalar: extern "system" fn(*mut c_void, *mut f32) -> i32 =
                std::mem::transmute(*com_vtbl(vol).add(9));
            let mut level = 0.0f32;
            let _ = get_scalar(vol, &mut level);

            // GetMute (vtbl index 15)
            let get_mute: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(*com_vtbl(vol).add(15));
            let mut muted = 0i32;
            let _ = get_mute(vol, &mut muted);

            ((level.clamp(0.0, 1.0) * 100.0).round() as u8, muted != 0)
        })
        .unwrap_or((0, false))
    }
}

pub fn set_volume(pct: u8) {
    let scalar = (pct.min(100) as f32) / 100.0;
    unsafe {
        let _ = with_endpoint_volume(|vol| {
            // SetMasterVolumeLevelScalar (vtbl index 7)
            let set_scalar: extern "system" fn(*mut c_void, f32, *const GUID) -> i32 =
                std::mem::transmute(*com_vtbl(vol).add(7));
            let _ = set_scalar(vol, scalar, std::ptr::null());
        });
    }
}

pub fn toggle_mute() -> bool {
    unsafe {
        with_endpoint_volume(|vol| {
            let get_mute: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(*com_vtbl(vol).add(15));
            let set_mute: extern "system" fn(*mut c_void, i32, *const GUID) -> i32 =
                std::mem::transmute(*com_vtbl(vol).add(14));
            let mut muted = 0i32;
            let _ = get_mute(vol, &mut muted);
            let new_mute = if muted != 0 { 0 } else { 1 };
            let _ = set_mute(vol, new_mute, std::ptr::null());
            new_mute != 0
        })
        .unwrap_or(false)
    }
}

// --- Per-application audio sessions (IAudioSessionManager2 / ISimpleAudioVolume) ---

const IID_IAUDIO_SESSION_MANAGER2: GUID = GUID {
    data1: 0x77AA99A0,
    data2: 0x1BD6,
    data3: 0x484F,
    data4: [0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F],
};
const IID_IAUDIO_SESSION_CONTROL2: GUID = GUID {
    data1: 0xBFB7FF88,
    data2: 0x7239,
    data3: 0x4FC9,
    data4: [0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D],
};
const IID_ISIMPLE_AUDIO_VOLUME: GUID = GUID {
    data1: 0x87CE5498,
    data2: 0x68D6,
    data3: 0x44E5,
    data4: [0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8],
};

#[derive(Clone)]
pub struct AudioSession {
    pub pid: u32,
    pub name: String,
    pub vol_pct: u8,
    pub muted: bool,
}

extern "system" {
    fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(hProcess: *mut c_void, dwFlags: u32, lpExeName: *mut u16, lpdwSize: *mut u32) -> i32;
    fn CloseHandle(hObject: *mut c_void) -> i32;
}

fn process_name(pid: u32) -> String {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return format!("App ({pid})");
        }
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 || len == 0 {
            return format!("App ({pid})");
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let file = full.rsplit('\\').next().unwrap_or(&full);
        file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file).to_string()
    }
}

unsafe fn with_session_enumerator<T, F: FnOnce(*mut c_void) -> T>(f: F) -> Option<T> {
    let _ = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
    let mut enumerator: *mut c_void = std::ptr::null_mut();
    let hr = CoCreateInstance(
        &CLSID_MM_DEVICE_ENUMERATOR,
        std::ptr::null_mut(),
        CLSCTX_ALL,
        &IID_IMM_DEVICE_ENUMERATOR,
        &mut enumerator,
    );
    if hr < 0 || enumerator.is_null() {
        return None;
    }
    let get_default: extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 =
        std::mem::transmute(*com_vtbl(enumerator).add(4));
    let mut device: *mut c_void = std::ptr::null_mut();
    let hr = get_default(enumerator, E_RENDER, E_MULTIMEDIA, &mut device);
    release(enumerator);
    if hr < 0 || device.is_null() {
        return None;
    }
    let activate: extern "system" fn(*mut c_void, *const GUID, u32, *mut c_void, *mut *mut c_void) -> i32 =
        std::mem::transmute(*com_vtbl(device).add(3));
    let mut mgr: *mut c_void = std::ptr::null_mut();
    let hr = activate(device, &IID_IAUDIO_SESSION_MANAGER2, CLSCTX_ALL, std::ptr::null_mut(), &mut mgr);
    release(device);
    if hr < 0 || mgr.is_null() {
        return None;
    }
    // IAudioSessionManager2::GetSessionEnumerator (vtbl index 5)
    let get_enum: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
        std::mem::transmute(*com_vtbl(mgr).add(5));
    let mut se: *mut c_void = std::ptr::null_mut();
    let hr = get_enum(mgr, &mut se);
    release(mgr);
    if hr < 0 || se.is_null() {
        return None;
    }
    let res = f(se);
    release(se);
    Some(res)
}

unsafe fn query_interface(obj: *mut c_void, iid: *const GUID) -> *mut c_void {
    let qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        std::mem::transmute(*com_vtbl(obj).add(0));
    let mut out: *mut c_void = std::ptr::null_mut();
    if qi(obj, iid, &mut out) >= 0 {
        out
    } else {
        std::ptr::null_mut()
    }
}

pub fn list_audio_sessions() -> Vec<AudioSession> {
    let mut out = Vec::new();
    unsafe {
        let _ = with_session_enumerator(|se| {
            let get_count: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(*com_vtbl(se).add(3));
            let get_session: extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
                std::mem::transmute(*com_vtbl(se).add(4));
            let mut count = 0i32;
            if get_count(se, &mut count) < 0 {
                return;
            }
            for i in 0..count {
                let mut ctl: *mut c_void = std::ptr::null_mut();
                if get_session(se, i, &mut ctl) < 0 || ctl.is_null() {
                    continue;
                }
                let ctl2 = query_interface(ctl, &IID_IAUDIO_SESSION_CONTROL2);
                let sav = query_interface(ctl, &IID_ISIMPLE_AUDIO_VOLUME);
                release(ctl);
                if ctl2.is_null() || sav.is_null() {
                    release(ctl2);
                    release(sav);
                    continue;
                }
                // IAudioSessionControl2::GetProcessId (vtbl index 14)
                let get_pid: extern "system" fn(*mut c_void, *mut u32) -> i32 =
                    std::mem::transmute(*com_vtbl(ctl2).add(14));
                let mut pid = 0u32;
                let ok_pid = get_pid(ctl2, &mut pid) >= 0;
                release(ctl2);
                if !ok_pid || pid == 0 || out.iter().any(|s: &AudioSession| s.pid == pid) {
                    release(sav);
                    continue;
                }
                // ISimpleAudioVolume::GetMasterVolume (4), GetMute (6)
                let get_vol: extern "system" fn(*mut c_void, *mut f32) -> i32 =
                    std::mem::transmute(*com_vtbl(sav).add(4));
                let get_mute: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                    std::mem::transmute(*com_vtbl(sav).add(6));
                let mut level = 1.0f32;
                let mut muted = 0i32;
                let _ = get_vol(sav, &mut level);
                let _ = get_mute(sav, &mut muted);
                release(sav);
                out.push(AudioSession {
                    pid,
                    name: process_name(pid),
                    vol_pct: (level.clamp(0.0, 1.0) * 100.0).round() as u8,
                    muted: muted != 0,
                });
            }
        });
    }
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

pub fn set_session_volume(target_pid: u32, pct: u8) {
    let scalar = (pct.min(100) as f32) / 100.0;
    unsafe {
        let _ = with_session_enumerator(|se| {
            let get_count: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(*com_vtbl(se).add(3));
            let get_session: extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
                std::mem::transmute(*com_vtbl(se).add(4));
            let mut count = 0i32;
            if get_count(se, &mut count) < 0 {
                return;
            }
            for i in 0..count {
                let mut ctl: *mut c_void = std::ptr::null_mut();
                if get_session(se, i, &mut ctl) < 0 || ctl.is_null() {
                    continue;
                }
                let ctl2 = query_interface(ctl, &IID_IAUDIO_SESSION_CONTROL2);
                let sav = query_interface(ctl, &IID_ISIMPLE_AUDIO_VOLUME);
                release(ctl);
                if !ctl2.is_null() && !sav.is_null() {
                    let get_pid: extern "system" fn(*mut c_void, *mut u32) -> i32 =
                        std::mem::transmute(*com_vtbl(ctl2).add(14));
                    let mut pid = 0u32;
                    if get_pid(ctl2, &mut pid) >= 0 && pid == target_pid {
                        let set_vol: extern "system" fn(*mut c_void, f32, *const GUID) -> i32 =
                            std::mem::transmute(*com_vtbl(sav).add(3));
                        let _ = set_vol(sav, scalar, std::ptr::null());
                    }
                }
                release(ctl2);
                release(sav);
            }
        });
    }
}
