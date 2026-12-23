//! Taskbar window enumeration, icon extraction, and keyboard layout detection.

use crate::win32::*;
use std::ffi::c_void;

pub struct TaskItem {
    pub hwnd: HWND,
    pub title: String,
    pub icon: HICON,
    pub active: bool,
    pub minimized: bool,
}

struct EnumCtx {
    self_hwnd: HWND,
    fg_hwnd: HWND,
    tasks: Vec<TaskItem>,
}

fn is_dwm_cloaked(hwnd: HWND) -> bool {
    use std::sync::OnceLock;
    static FN: OnceLock<Option<DwmGetWindowAttributeFn>> = OnceLock::new();
    let func = FN.get_or_init(|| unsafe {
        let dll = wide("dwmapi.dll");
        let h = LoadLibraryW(dll.as_ptr());
        if h.is_null() {
            return None;
        }
        let proc = GetProcAddress(h, b"DwmGetWindowAttribute\0".as_ptr());
        if proc.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, DwmGetWindowAttributeFn>(proc))
        }
    });
    if let Some(f) = func {
        let mut cloaked: DWORD = 0;
        let hr = unsafe {
            f(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut _ as *mut c_void,
                std::mem::size_of::<DWORD>() as DWORD,
            )
        };
        hr == 0 && cloaked != 0
    } else {
        false
    }
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut EnumCtx);
    if hwnd == ctx.self_hwnd {
        return TRUE;
    }
    if IsWindowVisible(hwnd) == 0 {
        return TRUE;
    }
    // Skip owned windows (dialogs/popups belonging to a main window)
    if !GetWindow(hwnd, GW_OWNER).is_null() {
        return TRUE;
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD;
    if (ex_style & WS_EX_TOOLWINDOW) != 0 {
        return TRUE;
    }
    // Skip DWM-cloaked UWP/background windows
    if is_dwm_cloaked(hwnd) {
        return TRUE;
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return TRUE;
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
    if copied <= 0 {
        return TRUE;
    }
    let title = String::from_utf16_lossy(&buf[..copied as usize]);
    if title == "Program Manager" || title == "Windows Input Experience" {
        return TRUE;
    }
    let icon = get_window_icon(hwnd);
    let active = hwnd == ctx.fg_hwnd;
    let minimized = IsIconic(hwnd) != 0;
    ctx.tasks.push(TaskItem {
        hwnd,
        title,
        icon,
        active,
        minimized,
    });
    TRUE
}

fn get_window_icon(hwnd: HWND) -> HICON {
    unsafe {
        let mut res: usize = 0;
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            ICON_SMALL2,
            0,
            SMTO_ABORTIFHUNG,
            30,
            &mut res,
        );
        if res != 0 {
            return res as HICON;
        }
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            ICON_SMALL,
            0,
            SMTO_ABORTIFHUNG,
            30,
            &mut res,
        );
        if res != 0 {
            return res as HICON;
        }
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            ICON_BIG,
            0,
            SMTO_ABORTIFHUNG,
            30,
            &mut res,
        );
        if res != 0 {
            return res as HICON;
        }
        let cls_sm = GetClassLongPtrW(hwnd, GCLP_HICONSM);
        if cls_sm != 0 {
            return cls_sm as HICON;
        }
        GetClassLongPtrW(hwnd, GCLP_HICON) as HICON
    }
}

pub fn enumerate_tasks(self_hwnd: HWND) -> Vec<TaskItem> {
    let fg_hwnd = unsafe { GetForegroundWindow() };
    let mut ctx = EnumCtx {
        self_hwnd,
        fg_hwnd,
        tasks: Vec::with_capacity(16),
    };
    unsafe {
        EnumWindows(Some(enum_proc), &mut ctx as *mut _ as LPARAM);
    }
    ctx.tasks
}

pub fn active_keyboard_lang() -> &'static str {
    unsafe {
        let fg = GetForegroundWindow();
        let tid = if !fg.is_null() {
            GetWindowThreadProcessId(fg, std::ptr::null_mut())
        } else {
            0
        };
        let hkl = GetKeyboardLayout(tid);
        let lang_id = (hkl as usize) & 0xFFFF;
        match lang_id & 0x03FF {
            0x09 => "ENG",
            0x22 => "UKR",
            0x19 => "RUS",
            0x1D => "SWE",
            0x07 => "DEU",
            0x0C => "FRA",
            0x0A => "ESP",
            0x15 => "POL",
            _ => "ENG",
        }
    }
}
