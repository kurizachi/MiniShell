//! Lightweight Soft Pink / Deep Plum Alt+Tab overlay switcher for MiniShell.

use crate::theme::*;
use crate::win32::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

pub static SW_OPEN_FLAG: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
pub struct SwitchItem {
    pub hwnd: HWND,
    pub title: String,
    pub icon: HICON,
}

struct SwitcherState {
    items: Vec<SwitchItem>,
    selected: usize,
    width: i32,
    height: i32,
    dpi: f32,
    font_title: HFONT,
}

thread_local! {
    static SW_HWND: RefCell<HWND> = const { RefCell::new(std::ptr::null_mut()) };
    static SW_STATE: RefCell<Option<SwitcherState>> = const { RefCell::new(None) };
}

fn s(dpi: f32, v: i32) -> i32 {
    (v as f32 * dpi).round() as i32
}

fn fill_solid(hdc: HDC, r: &RECT, color: Rgb) {
    unsafe {
        let br = CreateSolidBrush(color.colorref());
        FillRect(hdc, r, br);
        DeleteObject(br as HGDIOBJ);
    }
}

pub fn is_open() -> bool {
    SW_HWND.with(|c| !c.borrow().is_null())
}

pub fn show_or_cycle(items: Vec<SwitchItem>, active_hwnd: HWND, reverse: bool, dpi: f32) {
    if items.is_empty() {
        return;
    }
    let existing = SW_HWND.with(|c| *c.borrow());
    if !existing.is_null() {
        SW_STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                let len = st.items.len();
                if len > 0 {
                    st.selected = if reverse {
                        (st.selected + len - 1) % len
                    } else {
                        (st.selected + 1) % len
                    };
                }
            }
        });
        unsafe { InvalidateRect(existing, std::ptr::null(), FALSE); }
        return;
    }

    let count = items.len();
    let cur_idx = items.iter().position(|it| it.hwnd == active_hwnd).unwrap_or(0);
    let initial = if count > 1 {
        if reverse {
            (cur_idx + count - 1) % count
        } else {
            (cur_idx + 1) % count
        }
    } else {
        0
    };
    let row_h = s(dpi, 44);
    let w = s(dpi, 265);
    let h = s(dpi, 16) + (count.min(8) as i32) * row_h;
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let x = (screen_w - w) / 2;
    let y = (screen_h - h) / 2;

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("MiniShellAltTab");
        static REG: std::sync::Once = std::sync::Once::new();
        REG.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(sw_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);
        });

        let face = wide("Segoe UI");
        let font_title = CreateFontW(
            -s(dpi, 14), 0, 0, 0, FW_NORMAL, 0, 0, 0,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr(),
        );
        SW_STATE.with(|c| {
            *c.borrow_mut() = Some(SwitcherState { items, selected: initial, width: w, height: h, dpi, font_title });
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            cls.as_ptr(),
            wide("").as_ptr(),
            WS_POPUP,
            x, y, w, h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        );
        SW_HWND.with(|c| *c.borrow_mut() = hwnd);
        if !hwnd.is_null() {
            SW_OPEN_FLAG.store(true, Ordering::Relaxed);
            SetLayeredWindowAttributes(hwnd, 0, 240, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
        }
    }
}

/// Closes the Alt+Tab overlay without switching windows.
pub fn cancel() {
    let hwnd = SW_HWND.with(|c| *c.borrow());
    if !hwnd.is_null() {
        unsafe { DestroyWindow(hwnd); }
    }
}

/// Closes the Alt+Tab overlay and returns the selected window handle (if any).
pub fn commit() -> Option<HWND> {
    let hwnd = SW_HWND.with(|c| *c.borrow());
    if hwnd.is_null() {
        return None;
    }
    let target = SW_STATE.with(|c| {
        c.borrow().as_ref().and_then(|st| st.items.get(st.selected).map(|it| it.hwnd))
    });
    unsafe { DestroyWindow(hwnd); }
    target
}

unsafe extern "system" fn sw_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
            let hdc = BeginPaint(hwnd, &mut ps);
            SW_STATE.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    fill_solid(hdc, &RECT { left: 0, top: 0, right: st.width, bottom: st.height }, bg_color());
                    fill_solid(hdc, &RECT { left: 0, top: 0, right: st.width, bottom: 1 }, border_color());
                    fill_solid(hdc, &RECT { left: 0, top: st.height - 1, right: st.width, bottom: st.height }, border_color());
                    fill_solid(hdc, &RECT { left: 0, top: 0, right: 1, bottom: st.height }, border_color());
                    fill_solid(hdc, &RECT { left: st.width - 1, top: 0, right: st.width, bottom: st.height }, border_color());

                    SetBkMode(hdc, TRANSPARENT);
                    SelectObject(hdc, st.font_title);
                    let row_h = s(st.dpi, 44);
                    let icon_sz = s(st.dpi, 22);
                    let pad = s(st.dpi, 8);
                    for (i, item) in st.items.iter().take(8).enumerate() {
                        let top = pad + i as i32 * row_h;
                        let rc = RECT { left: pad, top, right: st.width - pad, bottom: top + row_h };
                        if i == st.selected {
                            fill_solid(hdc, &rc, item_active());
                            fill_solid(hdc, &RECT { left: rc.left, top: rc.top, right: rc.left + 3, bottom: rc.bottom }, accent_color());
                        }
                        if !item.icon.is_null() {
                            let ix = rc.left + s(st.dpi, 12);
                            let iy = rc.top + (row_h - icon_sz) / 2;
                            DrawIconEx(hdc, ix, iy, item.icon, icon_sz, icon_sz, 0, std::ptr::null_mut(), DI_NORMAL);
                        }
                        SetTextColor(hdc, if i == st.selected { text_primary().colorref() } else { text_secondary().colorref() });
                        let mut tr = RECT { left: rc.left + s(st.dpi, 44), top: rc.top, right: rc.right - s(st.dpi, 12), bottom: rc.bottom };
                        let tw = wide(&item.title);
                        DrawTextW(hdc, tw.as_ptr(), (tw.len().saturating_sub(1)) as i32, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                    }
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let y = (hiword(lparam) as i16) as i32;
            let changed = SW_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let pad = s(st.dpi, 8);
                    let row_h = s(st.dpi, 44);
                    let max_rows = st.items.len().min(8) as i32;
                    if y >= pad && y < pad + max_rows * row_h {
                        let idx = ((y - pad) / row_h) as usize;
                        if idx != st.selected {
                            st.selected = idx;
                            return true;
                        }
                    }
                }
                false
            });
            if changed {
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            }
            0
        }
        WM_LBUTTONUP => {
            let y = (hiword(lparam) as i16) as i32;
            let target = SW_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let pad = s(st.dpi, 8);
                    let row_h = s(st.dpi, 44);
                    let max_rows = st.items.len().min(8) as i32;
                    if y >= pad && y < pad + max_rows * row_h {
                        let idx = ((y - pad) / row_h) as usize;
                        st.selected = idx;
                        return st.items.get(idx).map(|it| it.hwnd);
                    }
                }
                None
            });
            DestroyWindow(hwnd);
            if let Some(t) = target {
                if IsIconic(t) != 0 {
                    ShowWindow(t, SW_RESTORE);
                } else {
                    ShowWindow(t, SW_SHOW);
                }
                SetForegroundWindow(t);
            }
            0
        }
        WM_DESTROY => {
            SW_STATE.with(|c| {
                if let Some(st) = c.borrow_mut().take() {
                    if !st.font_title.is_null() { DeleteObject(st.font_title as HGDIOBJ); }
                }
            });
            SW_HWND.with(|c| *c.borrow_mut() = std::ptr::null_mut());
            SW_OPEN_FLAG.store(false, Ordering::Relaxed);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
