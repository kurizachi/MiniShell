//! Native Windows system tray server (`Shell_TrayWnd` + `TrayNotifyWnd` + `WM_COPYDATA`).
//! Receives NIM_ADD / NIM_MODIFY / NIM_DELETE when running as the primary shell (without explorer.exe).

#![allow(non_snake_case)]

use crate::win32::*;
use std::cell::RefCell;
use std::ffi::c_void;

pub const WM_COPYDATA: UINT = 0x004A;
const NIM_ADD: DWORD = 0;
const NIM_MODIFY: DWORD = 1;
const NIM_DELETE: DWORD = 2;

const NIF_MESSAGE: UINT = 0x01;
const NIF_ICON: UINT = 0x02;
const NIF_TIP: UINT = 0x04;

const WS_CHILD: DWORD = 0x4000_0000;

#[repr(C)]
struct COPYDATASTRUCT {
    dwData: usize,
    cbData: DWORD,
    lpData: *mut c_void,
}

#[repr(C)]
struct NOTIFYICONDATA_WIRE {
    cbSize: DWORD,
    hWnd: DWORD, // 32-bit wire handle in SHELLTRAYDATA (Win32/Win64 compatible)
    uID: UINT,
    uFlags: UINT,
    uCallbackMessage: UINT,
    hIcon: DWORD, // 32-bit wire handle in SHELLTRAYDATA
    szTip: [u16; 128],
}

#[repr(C)]
struct SHELLTRAYDATA {
    dwHz: DWORD,
    dwMessage: DWORD,
    nid: NOTIFYICONDATA_WIRE,
}

#[derive(Clone)]
pub struct TrayIcon {
    pub hwnd: HWND,
    pub uid: UINT,
    pub callback_msg: UINT,
    pub icon: HICON,
    pub tip: String,
}

thread_local! {
    static TRAY_ICONS: RefCell<Vec<TrayIcon>> = const { RefCell::new(Vec::new()) };
    static TRAY_HWND: RefCell<HWND> = const { RefCell::new(std::ptr::null_mut()) };
}

fn pinned_key(tip: &str) -> String {
    let base = tip.split('·').next().unwrap_or(tip).split(" - ").next().unwrap_or(tip);
    base.trim().to_lowercase()
}

fn pinned_file() -> Option<std::path::PathBuf> {
    std::env::var_os("USERPROFILE").map(|p| {
        std::path::PathBuf::from(p).join(".config").join("minishell").join("pinned_tray.txt")
    })
}

fn load_pinned_keys() -> Vec<String> {
    let Some(path) = pinned_file() else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .collect()
}

fn save_pinned_keys(keys: &[String]) {
    if let Some(path) = pinned_file() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, keys.join("\n"));
    }
}

pub fn is_tray_pinned(tip: &str) -> bool {
    let k = pinned_key(tip);
    if k.is_empty() {
        return false;
    }
    load_pinned_keys().iter().any(|x| x == &k)
}

pub fn toggle_tray_pin(tip: &str) {
    let k = pinned_key(tip);
    if k.is_empty() {
        return;
    }
    let mut keys = load_pinned_keys();
    if let Some(pos) = keys.iter().position(|x| x == &k) {
        keys.remove(pos);
    } else {
        keys.push(k);
    }
    save_pinned_keys(&keys);
}

pub fn get_pinned_tray_icons() -> Vec<TrayIcon> {
    let keys = load_pinned_keys();
    if keys.is_empty() {
        return Vec::new();
    }
    get_tray_icons()
        .into_iter()
        .filter(|it| {
            let k = pinned_key(&it.tip);
            !k.is_empty() && keys.iter().any(|p| p == &k)
        })
        .collect()
}

pub fn get_tray_icons() -> Vec<TrayIcon> {
    TRAY_ICONS.with(|c| {
        let mut icons = c.borrow_mut();
        icons.retain(|i| i.hwnd.is_null() || unsafe { IsWindow(i.hwnd) != 0 });
        icons.clone()
    })
}

pub fn notify_tray_click(item: &TrayIcon, right_click: bool) {
    if item.tip.contains("Windows Security") {
        let op = wide("open");
        let uri = wide("windowsdefender:");
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), uri.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOW);
        }
        return;
    }
    if !item.hwnd.is_null() && item.callback_msg != 0 {
        unsafe {
            SetForegroundWindow(item.hwnd);
            if right_click {
                PostMessageW(item.hwnd, item.callback_msg, item.uid as WPARAM, WM_RBUTTONDOWN as LPARAM);
                PostMessageW(item.hwnd, item.callback_msg, item.uid as WPARAM, WM_RBUTTONUP as LPARAM);
                PostMessageW(item.hwnd, item.callback_msg, item.uid as WPARAM, WM_CONTEXTMENU as LPARAM);
            } else {
                PostMessageW(item.hwnd, item.callback_msg, item.uid as WPARAM, WM_LBUTTONDOWN as LPARAM);
                PostMessageW(item.hwnd, item.callback_msg, item.uid as WPARAM, WM_LBUTTONUP as LPARAM);
            }
        }
    }
}

fn utf16_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

unsafe extern "system" fn tray_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA && lparam != 0 {
        let cds = &*(lparam as *const COPYDATASTRUCT);
        if cds.dwData == 1 && !cds.lpData.is_null() && (cds.cbData as usize) >= 32 {
            let std_data = &*(cds.lpData as *const SHELLTRAYDATA);
            let nid = &std_data.nid;
            let owner = nid.hWnd as usize as HWND;
            let uid = nid.uID;
            let flags = nid.uFlags;
            let icon = nid.hIcon as usize as HICON;
            let tip = if (flags & NIF_TIP) != 0 && (cds.cbData as usize) >= 32 + 128 {
                utf16_to_string(&nid.szTip)
            } else {
                String::new()
            };

            TRAY_ICONS.with(|cell| {
                let mut icons = cell.borrow_mut();
                match std_data.dwMessage {
                    NIM_ADD => {
                        if let Some(existing) = icons.iter_mut().find(|i| i.hwnd == owner && i.uid == uid) {
                            if (flags & NIF_MESSAGE) != 0 { existing.callback_msg = nid.uCallbackMessage; }
                            if (flags & NIF_ICON) != 0 && !icon.is_null() { existing.icon = icon; }
                            if (flags & NIF_TIP) != 0 { existing.tip = tip; }
                        } else {
                            icons.push(TrayIcon {
                                hwnd: owner,
                                uid,
                                callback_msg: if (flags & NIF_MESSAGE) != 0 { nid.uCallbackMessage } else { 0 },
                                icon: if (flags & NIF_ICON) != 0 { icon } else { std::ptr::null_mut() },
                                tip,
                            });
                        }
                    }
                    NIM_MODIFY => {
                        if let Some(existing) = icons.iter_mut().find(|i| i.hwnd == owner && i.uid == uid) {
                            if (flags & NIF_MESSAGE) != 0 { existing.callback_msg = nid.uCallbackMessage; }
                            if (flags & NIF_ICON) != 0 && !icon.is_null() { existing.icon = icon; }
                            if (flags & NIF_TIP) != 0 { existing.tip = tip; }
                        } else if !owner.is_null() {
                            // Upsert: apps like Windows Security send NIM_MODIFY after a shell restart
                            icons.push(TrayIcon {
                                hwnd: owner,
                                uid,
                                callback_msg: if (flags & NIF_MESSAGE) != 0 { nid.uCallbackMessage } else { 0 },
                                icon: if (flags & NIF_ICON) != 0 { icon } else { std::ptr::null_mut() },
                                tip,
                            });
                        }
                    }
                    NIM_DELETE => {
                        icons.retain(|i| !(i.hwnd == owner && i.uid == uid));
                    }
                    _ => {}
                }
            });
            return 1;
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn broadcast_taskbar_created() {
    unsafe {
        let msg_name = wide("TaskbarCreated");
        let msg = RegisterWindowMessageW(msg_name.as_ptr());
        if msg != 0 {
            PostMessageW(0xFFFF as HWND, msg, 0, 0); // HWND_BROADCAST
        }
    }
}

/// Registers the `Shell_TrayWnd -> TrayNotifyWnd -> SysPager` hierarchy.
/// When `broadcast_created` is true (e.g. `--shell`), broadcasts `TaskbarCreated`.
pub fn init_tray_server(broadcast_created: bool) {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls_tray = wide("Shell_TrayWnd");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls_tray.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let cls_notify = wide("TrayNotifyWnd");
        let wc_n = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(DefWindowProcW),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls_notify.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc_n);

        let cls_pager = wide("SysPager");
        let wc_p = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(DefWindowProcW),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls_pager.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc_p);

        let empty = wide("");
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls_tray.as_ptr(),
            empty.as_ptr(),
            WS_POPUP,
            0, 0, 0, 0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        );
        if !hwnd.is_null() {
            // Allow Medium-integrity apps (Steam, Tailscale, MiniSpotlight, etc.)
            // to send WM_COPYDATA even if MiniShell is running elevated.
            const MSGFLT_ALLOW: DWORD = 1;
            ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, std::ptr::null_mut());

            let notify = CreateWindowExW(
                0,
                cls_notify.as_ptr(),
                empty.as_ptr(),
                WS_CHILD,
                0, 0, 0, 0,
                hwnd,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null_mut(),
            );
            if !notify.is_null() {
                CreateWindowExW(
                    0,
                    cls_pager.as_ptr(),
                    empty.as_ptr(),
                    WS_CHILD,
                    0, 0, 0, 0,
                    notify,
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null_mut(),
                );
            }
        }
        TRAY_HWND.with(|c| *c.borrow_mut() = hwnd);

        if broadcast_created {
            broadcast_taskbar_created();
        }
    }
}
