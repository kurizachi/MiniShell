//! Lightweight desktop wallpaper window for MiniShell (renders the current Windows wallpaper
//! behind all windows when explorer.exe is not running). Uses built-in `gdiplus.dll`.

use crate::theme::bg_color;
use crate::win32::*;
use std::cell::RefCell;
use std::ffi::c_void;

const SPI_GETDESKWALLPAPER: UINT = 0x0073;
const HWND_BOTTOM: HWND = 1isize as HWND;
const SWP_NOMOVE: UINT = 0x0002;
const SWP_NOACTIVATE_WP: UINT = 0x0010;

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: BOOL,
    suppress_external_codecs: BOOL,
}

type GdiplusStartupFn = unsafe extern "system" fn(*mut usize, *const GdiplusStartupInput, *mut c_void) -> i32;
type GdiplusShutdownFn = unsafe extern "system" fn(usize);
type GdipCreateFromHDCFn = unsafe extern "system" fn(HDC, *mut *mut c_void) -> i32;
type GdipDeleteGraphicsFn = unsafe extern "system" fn(*mut c_void) -> i32;
type GdipLoadImageFromFileFn = unsafe extern "system" fn(*const u16, *mut *mut c_void) -> i32;
type GdipDisposeImageFn = unsafe extern "system" fn(*mut c_void) -> i32;
type GdipGetImageDimFn = unsafe extern "system" fn(*mut c_void, *mut u32) -> i32;
type GdipSetInterpolationModeFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;
type GdipDrawImageRectRectIFn = unsafe extern "system" fn(
    *mut c_void, *mut c_void, i32, i32, i32, i32, i32, i32, i32, i32, i32, *mut c_void, *mut c_void, *mut c_void,
) -> i32;

thread_local! {
    static WP_BMP: RefCell<HBITMAP> = const { RefCell::new(std::ptr::null_mut()) };
    static WP_SIZE: RefCell<(i32, i32)> = const { RefCell::new((0, 0)) };
}

fn current_wallpaper_path() -> Option<String> {
    let mut buf = [0u16; 512];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as UINT,
            buf.as_mut_ptr() as *mut c_void,
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..end]);
    if !path.is_empty() && std::path::Path::new(&path).exists() {
        Some(path)
    } else {
        None
    }
}

fn load_wallpaper_bitmap(hwnd: HWND, screen_w: i32, screen_h: i32) -> HBITMAP {
    let Some(path) = current_wallpaper_path() else {
        return std::ptr::null_mut();
    };
    unsafe {
        let gp = LoadLibraryW(wide("gdiplus.dll").as_ptr());
        if gp.is_null() {
            return std::ptr::null_mut();
        }
        macro_rules! load_fn {
            ($name:expr, $ty:ty) => {{
                let p = GetProcAddress(gp, $name.as_ptr());
                if p.is_null() { return std::ptr::null_mut(); }
                std::mem::transmute::<*mut c_void, $ty>(p)
            }};
        }
        let gdiplus_startup = load_fn!(b"GdiplusStartup\0", GdiplusStartupFn);
        let gdiplus_shutdown = load_fn!(b"GdiplusShutdown\0", GdiplusShutdownFn);
        let create_from_hdc = load_fn!(b"GdipCreateFromHDC\0", GdipCreateFromHDCFn);
        let delete_graphics = load_fn!(b"GdipDeleteGraphics\0", GdipDeleteGraphicsFn);
        let load_img = load_fn!(b"GdipLoadImageFromFile\0", GdipLoadImageFromFileFn);
        let dispose_img = load_fn!(b"GdipDisposeImage\0", GdipDisposeImageFn);
        let get_w = load_fn!(b"GdipGetImageWidth\0", GdipGetImageDimFn);
        let get_h = load_fn!(b"GdipGetImageHeight\0", GdipGetImageDimFn);
        let set_interp = load_fn!(b"GdipSetInterpolationMode\0", GdipSetInterpolationModeFn);
        let draw_rect = load_fn!(b"GdipDrawImageRectRectI\0", GdipDrawImageRectRectIFn);

        let mut token: usize = 0;
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: std::ptr::null_mut(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        if gdiplus_startup(&mut token, &input, std::ptr::null_mut()) != 0 {
            return std::ptr::null_mut();
        }
        let mut img: *mut c_void = std::ptr::null_mut();
        let wpath = wide(&path);
        if load_img(wpath.as_ptr(), &mut img) != 0 || img.is_null() {
            gdiplus_shutdown(token);
            return std::ptr::null_mut();
        }
        let mut iw: u32 = 0;
        let mut ih: u32 = 0;
        let _ = get_w(img, &mut iw);
        let _ = get_h(img, &mut ih);
        if iw == 0 || ih == 0 {
            dispose_img(img);
            gdiplus_shutdown(token);
            return std::ptr::null_mut();
        }

        let dst_ratio = screen_w as f32 / screen_h.max(1) as f32;
        let src_ratio = iw as f32 / ih as f32;
        let (sx, sy, sw, sh) = if src_ratio > dst_ratio {
            let new_w = (ih as f32 * dst_ratio).round() as i32;
            ((iw as i32 - new_w) / 2, 0, new_w, ih as i32)
        } else {
            let new_h = (iw as f32 / dst_ratio).round() as i32;
            (0, (ih as i32 - new_h) / 2, iw as i32, new_h)
        };

        let sdc = GetDC(hwnd);
        let mdc = CreateCompatibleDC(sdc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as DWORD,
                biWidth: screen_w,
                biHeight: -screen_h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [0],
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(sdc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if !hbmp.is_null() {
            let old = SelectObject(mdc, hbmp as HGDIOBJ);

            let mut g: *mut c_void = std::ptr::null_mut();
            if create_from_hdc(mdc, &mut g) == 0 && !g.is_null() {
                let _ = set_interp(g, 7); // HighQualityBicubic
                let _ = draw_rect(
                    g, img,
                    0, 0, screen_w, screen_h,
                    sx, sy, sw, sh,
                    2, // UnitPixel
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                delete_graphics(g);
            }

            SelectObject(mdc, old);
        }
        DeleteDC(mdc);
        ReleaseDC(hwnd, sdc);
        dispose_img(img);
        gdiplus_shutdown(token);
        hbmp
    }
}

unsafe extern "system" fn wp_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
            let hdc = BeginPaint(hwnd, &mut ps);
            let (w, h) = WP_SIZE.with(|c| *c.borrow());
            let bmp = WP_BMP.with(|c| *c.borrow());
            if !bmp.is_null() {
                let mdc = CreateCompatibleDC(hdc);
                let old = SelectObject(mdc, bmp as HGDIOBJ);
                BitBlt(hdc, 0, 0, w, h, mdc, 0, 0, SRCCOPY);
                SelectObject(mdc, old);
                DeleteDC(mdc);
            } else {
                let br = CreateSolidBrush(bg_color().colorref());
                let rc = RECT { left: 0, top: 0, right: w, bottom: h };
                FillRect(hdc, &rc, br);
                DeleteObject(br as HGDIOBJ);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn init_wallpaper(screen_w: i32, screen_h: i32) {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("MiniShellWallpaper");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(wp_wnd_proc),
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

        let title = wide("");
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            0, 0, screen_w, screen_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        );
        if !hwnd.is_null() {
            WP_SIZE.with(|c| *c.borrow_mut() = (screen_w, screen_h));
            let bmp = load_wallpaper_bitmap(hwnd, screen_w, screen_h);
            WP_BMP.with(|c| *c.borrow_mut() = bmp);
            SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, screen_w, screen_h, SWP_NOMOVE | SWP_NOACTIVATE_WP);
            InvalidateRect(hwnd, std::ptr::null(), FALSE);
            UpdateWindow(hwnd);
        }
    }
}
