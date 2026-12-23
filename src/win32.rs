//! Minimal zero-dependency Win32 FFI bindings for MiniShell.

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;

pub type BOOL = i32;
pub type BYTE = u8;
pub type WORD = u16;
pub type DWORD = u32;
pub type UINT = u32;
pub type INT = i32;
pub type LONG = i32;
pub type COLORREF = u32;
pub type ATOM = u16;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HMODULE = *mut c_void;
pub type HDC = *mut c_void;
pub type HBITMAP = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type HFONT = *mut c_void;
pub type HICON = *mut c_void;
pub type HCURSOR = *mut c_void;
pub type HMENU = *mut c_void;
pub type HGDIOBJ = *mut c_void;
pub type HKL = *mut c_void;

pub type WNDPROC = Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>;
pub type WNDENUMPROC = Option<unsafe extern "system" fn(HWND, LPARAM) -> BOOL>;

pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;

// Window styles
pub const WS_POPUP: DWORD = 0x8000_0000;
pub const WS_VISIBLE: DWORD = 0x1000_0000;
pub const WS_EX_TOPMOST: DWORD = 0x0000_0008;
pub const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
pub const WS_EX_LAYERED: DWORD = 0x0008_0000;
pub const WS_EX_NOACTIVATE: DWORD = 0x0800_0000;

pub const LWA_ALPHA: DWORD = 0x0000_0002;
pub const SWP_NOSIZE: UINT = 0x0001;
pub const SWP_NOZORDER: UINT = 0x0004;
pub const SWP_NOACTIVATE: UINT = 0x0010;

// Class styles
pub const CS_HREDRAW: UINT = 0x0002;
pub const CS_VREDRAW: UINT = 0x0001;

// Window messages
pub const WM_DESTROY: UINT = 0x0002;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_PAINT: UINT = 0x000F;
pub const WM_ERASEBKGND: UINT = 0x0014;
pub const WM_GETICON: UINT = 0x007F;
pub const WM_MOUSEMOVE: UINT = 0x0200;
pub const WM_LBUTTONDOWN: UINT = 0x0201;
pub const WM_LBUTTONUP: UINT = 0x0202;
pub const WM_RBUTTONDOWN: UINT = 0x0204;
pub const WM_RBUTTONUP: UINT = 0x0205;
pub const WM_CONTEXTMENU: UINT = 0x007B;
pub const WM_MOUSELEAVE: UINT = 0x02A3;
pub const WM_TIMER: UINT = 0x0113;
pub const WM_HOTKEY: UINT = 0x0312;
pub const WM_ACTIVATE: UINT = 0x0006;
pub const WM_INPUTLANGCHANGEREQUEST: UINT = 0x0050;

// Hotkey modifiers
pub const MOD_ALT: UINT = 0x0001;
pub const MOD_CONTROL: UINT = 0x0002;
pub const MOD_SHIFT: UINT = 0x0004;
pub const MOD_WIN: UINT = 0x0008;
pub const MOD_NOREPEAT: UINT = 0x4000;

// GetWindow / GetWindowLong
pub const GW_OWNER: UINT = 4;
pub const GWL_STYLE: INT = -16;
pub const GWL_EXSTYLE: INT = -20;
pub const GCLP_HICON: INT = -14;
pub const GCLP_HICONSM: INT = -34;
pub const ICON_SMALL: WPARAM = 0;
pub const ICON_BIG: WPARAM = 1;
pub const ICON_SMALL2: WPARAM = 2;

// AnimateWindow flags
pub const AW_VER_POSITIVE: DWORD = 0x0000_0004;
pub const AW_VER_NEGATIVE: DWORD = 0x0000_0008;
pub const AW_SLIDE: DWORD = 0x0004_0000;
pub const AW_BLEND: DWORD = 0x0008_0000;

// ShowWindow
pub const SW_HIDE: INT = 0;
pub const SW_MAXIMIZE: INT = 3;
pub const SW_MINIMIZE: INT = 6;
pub const SW_RESTORE: INT = 9;
pub const SW_SHOW: INT = 5;

// System metrics
pub const SM_CXSCREEN: INT = 0;
pub const SM_CYSCREEN: INT = 1;

// GDI / DIB
pub const DIB_RGB_COLORS: UINT = 0;
pub const BI_RGB: DWORD = 0;
pub const SRCCOPY: DWORD = 0x00CC_0020;
pub const TRANSPARENT: INT = 1;
pub const CLEARTYPE_QUALITY: DWORD = 5;
pub const DEFAULT_CHARSET: DWORD = 1;
pub const OUT_DEFAULT_PRECIS: DWORD = 0;
pub const CLIP_DEFAULT_PRECIS: DWORD = 0;
pub const DEFAULT_PITCH: DWORD = 0;
pub const FW_NORMAL: INT = 400;
pub const FW_SEMIBOLD: INT = 600;
pub const FW_BOLD: INT = 700;
pub const DT_LEFT: UINT = 0x0000;
pub const DT_CENTER: UINT = 0x0001;
pub const DT_RIGHT: UINT = 0x0002;
pub const DT_VCENTER: UINT = 0x0004;
pub const DT_SINGLELINE: UINT = 0x0020;
pub const DT_END_ELLIPSIS: UINT = 0x8000;
pub const DT_NOPREFIX: UINT = 0x0800;
pub const DI_NORMAL: UINT = 0x0003;

// TrackMouseEvent
pub const TME_LEAVE: DWORD = 0x0000_0002;

// Cursor
pub const IDC_ARROW: *const u16 = 32512 as *const u16;
pub const IDC_HAND: *const u16 = 32649 as *const u16;

// DWM
pub const DWMWA_CLOAKED: DWORD = 14;

// SendMessageTimeout
pub const SMTO_ABORTIFHUNG: UINT = 0x0002;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Default)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: INT,
    pub cbWndExtra: INT,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [BYTE; 32],
}

#[repr(C)]
pub struct BITMAPINFOHEADER {
    pub biSize: DWORD,
    pub biWidth: LONG,
    pub biHeight: LONG,
    pub biPlanes: WORD,
    pub biBitCount: WORD,
    pub biCompression: DWORD,
    pub biSizeImage: DWORD,
    pub biXPelsPerMeter: LONG,
    pub biYPelsPerMeter: LONG,
    pub biClrUsed: DWORD,
    pub biClrImportant: DWORD,
}

#[repr(C)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [DWORD; 1],
}

#[repr(C)]
pub struct TRACKMOUSEEVENT {
    pub cbSize: DWORD,
    pub dwFlags: DWORD,
    pub hwndTrack: HWND,
    pub dwHoverTime: DWORD,
}

#[repr(C)]
#[derive(Default)]
pub struct SYSTEMTIME {
    pub wYear: WORD,
    pub wMonth: WORD,
    pub wDayOfWeek: WORD,
    pub wDay: WORD,
    pub wHour: WORD,
    pub wMinute: WORD,
    pub wSecond: WORD,
    pub wMilliseconds: WORD,
}

#[repr(C)]
#[derive(Default)]
pub struct SYSTEM_POWER_STATUS {
    pub ACLineStatus: BYTE,
    pub BatteryFlag: BYTE,
    pub BatteryLifePercent: BYTE,
    pub SystemStatusFlag: BYTE,
    pub BatteryLifeTime: DWORD,
    pub BatteryFullLifeTime: DWORD,
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HMODULE;
    pub fn LoadLibraryW(lpLibFileName: *const u16) -> HMODULE;
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: *const u8) -> *mut c_void;
    pub fn GetLocalTime(lpSystemTime: *mut SYSTEMTIME);
    pub fn GetCurrentThreadId() -> DWORD;
    pub fn GetSystemPowerStatus(lpSystemPowerStatus: *mut SYSTEM_POWER_STATUS) -> BOOL;
}

pub const SPI_SETWORKAREA: UINT = 0x002F;
pub const SPI_SETMINIMIZEDMETRICS: UINT = 0x002C;
pub const ARW_HIDE: INT = 0x0008;

#[repr(C)]
pub struct MINIMIZEDMETRICS {
    pub cbSize: UINT,
    pub iWidth: INT,
    pub iHorzGap: INT,
    pub iVertGap: INT,
    pub iArrange: INT,
}

pub const WH_KEYBOARD_LL: INT = 13;
pub const WM_CAPTURECHANGED: UINT = 0x0215;
pub const WM_INPUT: UINT = 0x00FF;
pub const WM_KEYDOWN: UINT = 0x0100;
pub const WM_KEYUP: UINT = 0x0101;
pub const WM_CHAR: UINT = 0x0102;
pub const WM_SYSKEYDOWN: UINT = 0x0104;
pub const WM_SYSKEYUP: UINT = 0x0105;

#[repr(C)]
pub struct KBDLLHOOKSTRUCT {
    pub vkCode: DWORD,
    pub scanCode: DWORD,
    pub flags: DWORD,
    pub time: DWORD,
    pub dwExtraInfo: usize,
}

pub type HOOKPROC = Option<unsafe extern "system" fn(INT, WPARAM, LPARAM) -> LRESULT>;

#[link(name = "user32")]
extern "system" {
    pub fn SetWindowsHookExW(idHook: INT, lpfn: HOOKPROC, hmod: HINSTANCE, dwThreadId: DWORD) -> HANDLE;
    pub fn SetCapture(hWnd: HWND) -> HWND;
    pub fn ReleaseCapture() -> BOOL;
    pub fn BringWindowToTop(hWnd: HWND) -> BOOL;
    pub fn AttachThreadInput(idAttach: DWORD, idAttachTo: DWORD, fAttach: BOOL) -> BOOL;
    pub fn UnhookWindowsHookEx(hhk: HANDLE) -> BOOL;
    pub fn CallNextHookEx(hhk: HANDLE, nCode: INT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn SystemParametersInfoW(uiAction: UINT, uiParam: UINT, pvParam: *mut c_void, fWinIni: UINT) -> BOOL;
    pub fn SetProcessDPIAware() -> BOOL;
    pub fn GetSystemMetrics(nIndex: INT) -> INT;
    pub fn GetDpiForWindow(hwnd: HWND) -> UINT;
    pub fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> ATOM;
    pub fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: DWORD,
        x: INT,
        y: INT,
        nWidth: INT,
        nHeight: INT,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *mut c_void,
    ) -> HWND;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn PostQuitMessage(nExitCode: INT);
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(hMenu: HMENU, uFlags: UINT, uIDNewItem: usize, lpNewItem: *const u16) -> BOOL;
    pub fn TrackPopupMenu(hMenu: HMENU, uFlags: UINT, x: INT, y: INT, nReserved: INT, hWnd: HWND, prcRect: *const RECT) -> BOOL;
    pub fn DestroyMenu(hMenu: HMENU) -> BOOL;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: INT) -> BOOL;
    pub fn SetWindowPos(hWnd: HWND, hWndInsertAfter: HWND, X: INT, Y: INT, cx: INT, cy: INT, uFlags: UINT) -> BOOL;
    pub fn SetLayeredWindowAttributes(hwnd: HWND, crKey: COLORREF, bAlpha: BYTE, dwFlags: DWORD) -> BOOL;
    pub fn AnimateWindow(hWnd: HWND, dwTime: DWORD, dwFlags: DWORD) -> BOOL;
    pub fn UpdateWindow(hWnd: HWND) -> BOOL;
    pub fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
    pub fn BeginPaint(hWnd: HWND, lpPaint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hWnd: HWND, lpPaint: *const PAINTSTRUCT) -> BOOL;
    pub fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub fn SetTimer(hWnd: HWND, nIDEvent: usize, uElapse: UINT, lpTimerFunc: Option<unsafe extern "system" fn(HWND, UINT, usize, DWORD)>) -> usize;
    pub fn KillTimer(hWnd: HWND, uIDEvent: usize) -> BOOL;
    pub fn TrackMouseEvent(lpEventTrack: *mut TRACKMOUSEEVENT) -> BOOL;
    pub fn EnumWindows(lpEnumFunc: WNDENUMPROC, lParam: LPARAM) -> BOOL;
    pub fn IsWindowVisible(hWnd: HWND) -> BOOL;
    pub fn IsWindow(hWnd: HWND) -> BOOL;
    pub fn IsIconic(hWnd: HWND) -> BOOL;
    pub fn IsZoomed(hWnd: HWND) -> BOOL;
    pub fn GetWindow(hWnd: HWND, uCmd: UINT) -> HWND;
    pub fn GetWindowLongW(hWnd: HWND, nIndex: INT) -> LONG;
    pub fn GetWindowTextLengthW(hWnd: HWND) -> INT;
    pub fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: INT) -> INT;
    pub fn GetForegroundWindow() -> HWND;
    pub fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut DWORD) -> DWORD;
    pub fn GetKeyboardLayout(idThread: DWORD) -> HKL;
    pub fn GetKeyboardLayoutList(nBuff: INT, lpList: *mut HKL) -> INT;
    pub fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub fn RegisterWindowMessageW(lpString: *const u16) -> UINT;
    pub fn ChangeWindowMessageFilterEx(
        hwnd: HWND,
        message: UINT,
        action: DWORD,
        pChangeFilterStruct: *mut c_void,
    ) -> BOOL;
    pub fn GetClassLongPtrW(hWnd: HWND, nIndex: INT) -> usize;
    pub fn SendMessageTimeoutW(
        hWnd: HWND,
        Msg: UINT,
        wParam: WPARAM,
        lParam: LPARAM,
        fuFlags: UINT,
        uTimeout: UINT,
        lpdwResult: *mut usize,
    ) -> LRESULT;
    pub fn DrawTextW(hdc: HDC, lpchText: *const u16, cchText: INT, lprc: *mut RECT, format: UINT) -> INT;
    pub fn DrawIconEx(
        hdc: HDC,
        xLeft: INT,
        yTop: INT,
        hIcon: HICON,
        cxWidth: INT,
        cyWidth: INT,
        istepIfAniCur: UINT,
        hbrFlickerFreeDraw: HBRUSH,
        diFlags: UINT,
    ) -> BOOL;
    pub fn GetDC(hWnd: HWND) -> HDC;
    pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> INT;
    pub fn FillRect(hDC: HDC, lprc: *const RECT, hbr: HBRUSH) -> INT;
    pub fn keybd_event(bVk: BYTE, bScan: BYTE, dwFlags: DWORD, dwExtraInfo: usize);
    pub fn RegisterHotKey(hWnd: HWND, id: INT, fsModifiers: UINT, vk: UINT) -> BOOL;
    pub fn UnregisterHotKey(hWnd: HWND, id: INT) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn CreateDIBSection(
        hdc: HDC,
        pbmi: *const BITMAPINFO,
        usage: UINT,
        ppvBits: *mut *mut c_void,
        hSection: HANDLE,
        offset: DWORD,
    ) -> HBITMAP;
    pub fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    pub fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    pub fn BitBlt(
        hdc: HDC,
        x: INT,
        y: INT,
        cx: INT,
        cy: INT,
        hdcSrc: HDC,
        x1: INT,
        y1: INT,
        rop: DWORD,
    ) -> BOOL;
    pub fn CreateFontW(
        cHeight: INT,
        cWidth: INT,
        cEscapement: INT,
        cOrientation: INT,
        cWeight: INT,
        bItalic: DWORD,
        bUnderline: DWORD,
        bStrikeOut: DWORD,
        iCharSet: DWORD,
        iOutPrecision: DWORD,
        iClipPrecision: DWORD,
        iQuality: DWORD,
        iPitchAndFamily: DWORD,
        pszFaceName: *const u16,
    ) -> HFONT;
    pub fn SetBkMode(hdc: HDC, mode: INT) -> INT;
    pub fn SetTextColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub fn CreateSolidBrush(color: COLORREF) -> HBRUSH;
    pub fn GetDeviceCaps(hdc: HDC, index: INT) -> INT;
}

pub type TimePeriodFn = unsafe extern "system" fn(uPeriod: UINT) -> UINT;

pub fn time_begin_period(ms: UINT) {
    use std::sync::OnceLock;
    static FN: OnceLock<Option<TimePeriodFn>> = OnceLock::new();
    let f = FN.get_or_init(|| unsafe {
        let h = LoadLibraryW(wide("winmm.dll").as_ptr());
        if h.is_null() { return None; }
        let p = GetProcAddress(h, b"timeBeginPeriod\0".as_ptr());
        if p.is_null() { None } else { Some(std::mem::transmute::<*mut c_void, TimePeriodFn>(p)) }
    });
    if let Some(func) = f { unsafe { func(ms); } }
}

pub fn time_end_period(ms: UINT) {
    use std::sync::OnceLock;
    static FN: OnceLock<Option<TimePeriodFn>> = OnceLock::new();
    let f = FN.get_or_init(|| unsafe {
        let h = LoadLibraryW(wide("winmm.dll").as_ptr());
        if h.is_null() { return None; }
        let p = GetProcAddress(h, b"timeEndPeriod\0".as_ptr());
        if p.is_null() { None } else { Some(std::mem::transmute::<*mut c_void, TimePeriodFn>(p)) }
    });
    if let Some(func) = f { unsafe { func(ms); } }
}

pub type DwmGetWindowAttributeFn = unsafe extern "system" fn(
    hwnd: HWND,
    dwAttribute: DWORD,
    pvAttribute: *mut c_void,
    cbAttribute: DWORD,
) -> i32;

pub const ABM_NEW: DWORD = 0x0000_0000;
pub const ABM_REMOVE: DWORD = 0x0000_0001;
pub const ABM_QUERYPOS: DWORD = 0x0000_0002;
pub const ABM_SETPOS: DWORD = 0x0000_0003;
pub const ABE_TOP: UINT = 1;
pub const ABE_BOTTOM: UINT = 3;

#[repr(C)]
pub struct APPBARDATA {
    pub cbSize: DWORD,
    pub hWnd: HWND,
    pub uCallbackMessage: UINT,
    pub uEdge: UINT,
    pub rc: RECT,
    pub lParam: LPARAM,
}

#[link(name = "shell32")]
extern "system" {
    pub fn SHAppBarMessage(dwMessage: DWORD, pData: *mut APPBARDATA) -> usize;
    pub fn ShellExecuteW(
        hwnd: HWND,
        lpOperation: *const u16,
        lpFile: *const u16,
        lpParameters: *const u16,
        lpDirectory: *const u16,
        nShowCmd: INT,
    ) -> HINSTANCE;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn loword(l: LPARAM) -> i16 {
    (l & 0xFFFF) as i16
}

pub fn hiword(l: LPARAM) -> i16 {
    ((l >> 16) & 0xFFFF) as i16
}
