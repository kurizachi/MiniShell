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
