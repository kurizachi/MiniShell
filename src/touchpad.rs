//! Native Windows Precision Touchpad 3/4-finger swipe gesture detector via Raw Input (`WM_INPUT`)
//! and dynamic `hid.dll` loading (zero extra crates, zero MinGW `.a` dependency).

use crate::win32::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::time::{Duration, Instant};

const WM_INPUT: UINT = 0x00FF;
const RID_INPUT: UINT = 0x1000_0003;
const RIDEV_INPUTSINK: DWORD = 0x0000_0100;
const RIM_TYPEHID: DWORD = 2;

const HID_USAGE_PAGE_DIGITIZER: u16 = 0x0D;
const HID_USAGE_DIGITIZER_TOUCH_PAD: u16 = 0x05;
const HID_USAGE_DIGITIZER_CONTACT_COUNT: u16 = 0x54;
const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
const HID_USAGE_GENERIC_X: u16 = 0x30;
const HID_USAGE_GENERIC_Y: u16 = 0x31;

const HIDP_INPUT: u32 = 0;
const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;

#[repr(C)]
struct RAWINPUTDEVICE {
    us_usage_page: u16,
    us_usage: u16,
    dw_flags: DWORD,
    hwnd_target: HWND,
}

#[repr(C)]
struct RAWINPUTHEADER {
    dw_type: DWORD,
    dw_size: DWORD,
    h_device: HANDLE,
    w_param: WPARAM,
}

#[repr(C)]
struct RAWHID {
    dw_size_hid: DWORD,
    dw_count: DWORD,
    b_raw_data: [u8; 1],
}

#[repr(C)]
struct HIDP_CAPS {
    usage: u16,
    usage_page: u16,
    input_report_byte_length: u16,
    output_report_byte_length: u16,
    feature_report_byte_length: u16,
    reserved: [u16; 17],
    number_link_collection_nodes: u16,
    number_input_button_caps: u16,
    number_input_value_caps: u16,
    number_input_data_indices: u16,
    number_output_button_caps: u16,
    number_output_value_caps: u16,
    number_output_data_indices: u16,
    number_feature_button_caps: u16,
    number_feature_value_caps: u16,
    number_feature_data_indices: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HIDP_VALUE_CAPS_RANGE {
    usage_min: u16,
    usage_max: u16,
    string_min: u16,
    string_max: u16,
    designator_min: u16,
    designator_max: u16,
    data_index_min: u16,
    data_index_max: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HIDP_VALUE_CAPS {
    usage_page: u16,
    report_id: u8,
    is_alias: u8,
    bit_field: u16,
    link_collection: u16,
    link_usage: u16,
    link_usage_page: u16,
    is_range: u8,
    is_string_range: u8,
    is_designator_range: u8,
    is_absolute: u8,
    has_null: u8,
    reserved: u8,
    bit_size: u16,
    report_count: u16,
    reserved2: [u16; 5],
    units_exp: u32,
    units: u32,
    logical_min: i32,
    logical_max: i32,
    physical_min: i32,
    physical_max: i32,
    u: HIDP_VALUE_CAPS_RANGE,
}

type FnGetRawInputData = unsafe extern "system" fn(HANDLE, UINT, *mut c_void, *mut UINT, UINT) -> UINT;
type FnGetRawInputDeviceInfoW = unsafe extern "system" fn(HANDLE, UINT, *mut c_void, *mut UINT) -> UINT;
type FnRegisterRawInputDevices = unsafe extern "system" fn(*const RAWINPUTDEVICE, UINT, UINT) -> BOOL;
type FnHidPGetCaps = unsafe extern "system" fn(*mut c_void, *mut HIDP_CAPS) -> i32;
type FnHidPGetValueCaps = unsafe extern "system" fn(u32, *mut HIDP_VALUE_CAPS, *mut u16, *mut c_void) -> i32;
type FnHidPGetUsageValue = unsafe extern "system" fn(u32, u16, u16, u16, *mut u32, *mut c_void, *mut u8, u32) -> i32;

struct HidApi {
    get_raw_input_data: FnGetRawInputData,
    get_raw_input_device_info: FnGetRawInputDeviceInfoW,
    hidp_get_caps: FnHidPGetCaps,
    hidp_get_value_caps: FnHidPGetValueCaps,
    hidp_get_usage_value: FnHidPGetUsageValue,
}

struct TouchState {
    api: Option<HidApi>,
    active_fingers: u32,
    start_x: i32,
    start_y: i32,
    last_x: i32,
    last_y: i32,
    max_x: i32,
    max_y: i32,
    gesture_fired: bool,
    last_fire: Instant,
    cached_dev: HANDLE,
    preparsed: Vec<u8>,
    x_link: u16,
    y_link: u16,
    cc_link: u16,
}

#[derive(Clone, Copy, Debug)]
pub enum TouchGesture {
    ThreeUp,
    ThreeDown,
    ThreeLeft,
    ThreeRight,
    FourUp,
    FourDown,
    FourLeft,
    FourRight,
}

thread_local! {
    static STATE: RefCell<Option<TouchState>> = const { RefCell::new(None) };
}

pub fn register(hwnd: HWND) {
    unsafe {
        let user32 = LoadLibraryW(wide("user32.dll").as_ptr());
        let hid = LoadLibraryW(wide("hid.dll").as_ptr());
        if user32.is_null() || hid.is_null() {
            return;
        }
        let reg_fn = GetProcAddress(user32, b"RegisterRawInputDevices\0".as_ptr());
        let get_data = GetProcAddress(user32, b"GetRawInputData\0".as_ptr());
        let get_info = GetProcAddress(user32, b"GetRawInputDeviceInfoW\0".as_ptr());
        let get_caps = GetProcAddress(hid, b"HidP_GetCaps\0".as_ptr());
        let get_vcaps = GetProcAddress(hid, b"HidP_GetValueCaps\0".as_ptr());
        let get_val = GetProcAddress(hid, b"HidP_GetUsageValue\0".as_ptr());
        if reg_fn.is_null() || get_data.is_null() || get_info.is_null()
            || get_caps.is_null() || get_vcaps.is_null() || get_val.is_null()
        {
            return;
        }

        let reg: FnRegisterRawInputDevices = std::mem::transmute(reg_fn);
        let dev = RAWINPUTDEVICE {
            us_usage_page: HID_USAGE_PAGE_DIGITIZER,
            us_usage: HID_USAGE_DIGITIZER_TOUCH_PAD,
            dw_flags: RIDEV_INPUTSINK,
            hwnd_target: hwnd,
        };
        let _ = reg(&dev, 1, std::mem::size_of::<RAWINPUTDEVICE>() as UINT);

        STATE.with(|c| {
            *c.borrow_mut() = Some(TouchState {
                api: Some(HidApi {
                    get_raw_input_data: std::mem::transmute(get_data),
                    get_raw_input_device_info: std::mem::transmute(get_info),
                    hidp_get_caps: std::mem::transmute(get_caps),
                    hidp_get_value_caps: std::mem::transmute(get_vcaps),
                    hidp_get_usage_value: std::mem::transmute(get_val),
                }),
                active_fingers: 0,
                start_x: 0,
                start_y: 0,
                last_x: 0,
                last_y: 0,
                max_x: 1000,
                max_y: 1000,
                gesture_fired: false,
                last_fire: Instant::now() - Duration::from_secs(10),
                cached_dev: std::ptr::null_mut(),
                preparsed: Vec::new(),
                x_link: 0,
                y_link: 0,
                cc_link: 0,
            });
        });
    }
}

pub fn handle_input(lparam: LPARAM) -> Option<TouchGesture> {
    let hraw = lparam as HANDLE;
    STATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let st = guard.as_mut()?;
        let api = st.api.as_ref()?;
        unsafe {
            let mut size: UINT = 0;
            let hdr_sz = std::mem::size_of::<RAWINPUTHEADER>() as UINT;
            if (api.get_raw_input_data)(hraw, RID_INPUT, std::ptr::null_mut(), &mut size, hdr_sz) != 0 || size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            if (api.get_raw_input_data)(hraw, RID_INPUT, buf.as_mut_ptr() as *mut c_void, &mut size, hdr_sz) != size {
                return None;
            }
            let header = &*(buf.as_ptr() as *const RAWINPUTHEADER);
            if header.dw_type != RIM_TYPEHID {
                return None;
            }
            let hid_ptr = buf.as_ptr().add(std::mem::size_of::<RAWINPUTHEADER>()) as *const RAWHID;
            let dw_size = (*hid_ptr).dw_size_hid;
            let dw_count = (*hid_ptr).dw_count;
            if dw_size == 0 || dw_count == 0 {
                return None;
            }

            // Refresh preparsed data cache when device changes
            if st.cached_dev != header.h_device || st.preparsed.is_empty() {
                let mut pp_size: UINT = 0;
                const RIDI_PREPARSEDDATA: UINT = 0x2000_0005;
                (api.get_raw_input_device_info)(header.h_device, RIDI_PREPARSEDDATA, std::ptr::null_mut(), &mut pp_size);
                if pp_size == 0 {
                    return None;
                }
                st.preparsed.resize(pp_size as usize, 0);
                if (api.get_raw_input_device_info)(
                    header.h_device,
                    RIDI_PREPARSEDDATA,
                    st.preparsed.as_mut_ptr() as *mut c_void,
                    &mut pp_size,
                ) == UINT::MAX
                {
                    st.preparsed.clear();
                    return None;
                }
                st.cached_dev = header.h_device;

                let mut caps = std::mem::zeroed::<HIDP_CAPS>();
                if (api.hidp_get_caps)(st.preparsed.as_mut_ptr() as *mut c_void, &mut caps) != HIDP_STATUS_SUCCESS {
                    return None;
                }
                let mut vlen = caps.number_input_value_caps;
                if vlen > 0 {
                    let mut vcaps = vec![std::mem::zeroed::<HIDP_VALUE_CAPS>(); vlen as usize];
                    if (api.hidp_get_value_caps)(
                        HIDP_INPUT,
                        vcaps.as_mut_ptr(),
                        &mut vlen,
                        st.preparsed.as_mut_ptr() as *mut c_void,
                    ) == HIDP_STATUS_SUCCESS
                    {
                        st.x_link = 0;
                        st.y_link = 0;
                        st.cc_link = 0;
                        for vc in &vcaps[..vlen as usize] {
                            let u = vc.u.usage_min;
                            if vc.usage_page == HID_USAGE_PAGE_DIGITIZER && u == HID_USAGE_DIGITIZER_CONTACT_COUNT {
                                st.cc_link = vc.link_collection;
                            } else if vc.usage_page == HID_USAGE_PAGE_GENERIC && u == HID_USAGE_GENERIC_X && st.x_link == 0 {
                                st.x_link = vc.link_collection;
                                if vc.logical_max > 0 { st.max_x = vc.logical_max; }
                            } else if vc.usage_page == HID_USAGE_PAGE_GENERIC && u == HID_USAGE_GENERIC_Y && st.y_link == 0 {
                                st.y_link = vc.link_collection;
                                if vc.logical_max > 0 { st.max_y = vc.logical_max; }
                            }
                        }
                    }
                }
            }

            let raw_report = (*hid_ptr).b_raw_data.as_ptr() as *mut u8;
            let mut cc: u32 = 0;
            let mut x: u32 = 0;
            let mut y: u32 = 0;
            if (api.hidp_get_usage_value)(
                HIDP_INPUT,
                HID_USAGE_PAGE_DIGITIZER,
                st.cc_link,
                HID_USAGE_DIGITIZER_CONTACT_COUNT,
                &mut cc,
                st.preparsed.as_mut_ptr() as *mut c_void,
                raw_report,
                dw_size,
            ) != HIDP_STATUS_SUCCESS
            {
                return None;
            }
            let _ = (api.hidp_get_usage_value)(
                HIDP_INPUT,
                HID_USAGE_PAGE_GENERIC,
                st.x_link,
                HID_USAGE_GENERIC_X,
                &mut x,
                st.preparsed.as_mut_ptr() as *mut c_void,
                raw_report,
                dw_size,
            );
            let _ = (api.hidp_get_usage_value)(
                HIDP_INPUT,
                HID_USAGE_PAGE_GENERIC,
                st.y_link,
                HID_USAGE_GENERIC_Y,
                &mut y,
                st.preparsed.as_mut_ptr() as *mut c_void,
                raw_report,
                dw_size,
            );

            let xi = x as i32;
            let yi = y as i32;
            if cc < 3 {
                st.active_fingers = 0;
                st.gesture_fired = false;
                return None;
            }

            if st.active_fingers != cc {
                st.active_fingers = cc;
                st.start_x = xi;
                st.start_y = yi;
                st.last_x = xi;
                st.last_y = yi;
                st.gesture_fired = false;
                return None;
            }

            st.last_x = xi;
            st.last_y = yi;
            if st.gesture_fired || st.last_fire.elapsed() < Duration::from_millis(320) {
                return None;
            }

            let dx = st.last_x - st.start_x;
            let dy = st.last_y - st.start_y;
            let tx = (st.max_x / 8).max(40);
            let ty = (st.max_y / 8).max(40);
            if dx.abs() < tx && dy.abs() < ty {
                return None;
            }

            st.gesture_fired = true;
            st.last_fire = Instant::now();
            let g = if dy.abs() > dx.abs() {
                if dy < 0 {
                    if cc >= 4 { TouchGesture::FourUp } else { TouchGesture::ThreeUp }
                } else if cc >= 4 { TouchGesture::FourDown } else { TouchGesture::ThreeDown }
            } else if dx < 0 {
                if cc >= 4 { TouchGesture::FourLeft } else { TouchGesture::ThreeLeft }
            } else if cc >= 4 { TouchGesture::FourRight } else { TouchGesture::ThreeRight };
            Some(g)
        }
    })
}

pub fn wm_input_msg() -> UINT {
    WM_INPUT
}
