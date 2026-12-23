//! Lightweight Wi-Fi status, saved profiles, link speed, and network list via `netsh wlan`.

use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const POLL_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct WifiNet {
    pub ssid: String,
    pub signal: String,
    pub connected: bool,
    pub saved: bool,
}

#[derive(Clone, Default)]
pub struct WifiSnapshot {
    pub nets: Vec<WifiNet>,
    pub rx_mbps: String,
    pub tx_mbps: String,
    pub lan_connected: bool,
    pub lan_name: String,
}

static CACHE: OnceLock<Mutex<WifiSnapshot>> = OnceLock::new();
static WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn cache() -> &'static Mutex<WifiSnapshot> {
    CACHE.get_or_init(|| Mutex::new(WifiSnapshot::default()))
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

pub fn start_wifi_watcher() {
    std::thread::spawn(|| {
        let (lock, cv) = wake_signal();
        loop {
            if let Ok(mut pending) = lock.lock() {
                *pending = false;
            }
            let snap = scan_wifi_blocking();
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

pub fn get_wifi_snapshot() -> WifiSnapshot {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn connect_wifi(ssid: &str) {
    let name = ssid.to_string();
    std::thread::spawn(move || {
        let _ = Command::new("netsh")
            .args(["wlan", "connect", &format!("name={}", name)])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        refresh_now();
    });
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn connect_wifi_with_password(ssid: &str, password: &str) {
    let name = ssid.to_string();
    let pass = password.to_string();
    std::thread::spawn(move || {
        let essid = xml_escape(&name);
        let key = xml_escape(&pass);
        let xml = format!(
            "<?xml version=\"1.0\"?>\n\
<WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\n\
  <name>{essid}</name>\n\
  <SSIDConfig><SSID><name>{essid}</name></SSID></SSIDConfig>\n\
  <connectionType>ESS</connectionType>\n\
  <connectionMode>auto</connectionMode>\n\
  <MSM><security><authEncryption>\n\
    <authentication>WPA2PSK</authentication>\n\
    <encryption>AES</encryption>\n\
    <useOneX>false</useOneX>\n\
  </authEncryption><sharedKey>\n\
    <keyType>passPhrase</keyType>\n\
    <protected>false</protected>\n\
    <keyMaterial>{key}</keyMaterial>\n\
  </sharedKey></security></MSM>\n\
</WLANProfile>"
        );
        let tmp = std::env::temp_dir().join("minishell_wifi_profile.xml");
        if std::fs::write(&tmp, xml).is_ok() {
            let _ = Command::new("netsh")
                .args(["wlan", "add", "profile", &format!("filename={}", tmp.display())])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            let _ = std::fs::remove_file(&tmp);
            let _ = Command::new("netsh")
                .args(["wlan", "connect", &format!("name={}", name)])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            refresh_now();
        }
    });
}

pub fn prompt_and_connect_wifi(ssid: &str, dpi: f32) {
    use crate::theme::*;
    use crate::win32::*;
    use std::cell::RefCell;

    struct PwdState {
        ssid: String,
        pwd: String,
        w: i32,
        h: i32,
        dpi: f32,
        font_title: HFONT,
        font_body: HFONT,
    }
    thread_local! {
        static PWD_STATE: RefCell<Option<PwdState>> = const { RefCell::new(None) };
    }

    fn sc(dpi: f32, v: i32) -> i32 { (v as f32 * dpi).round() as i32 }
    unsafe fn fill_c(hdc: HDC, r: &RECT, c: Rgb) {
        let br = CreateSolidBrush(c.colorref());
        FillRect(hdc, r, br);
        DeleteObject(br as HGDIOBJ);
    }

    unsafe extern "system" fn pwd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
                let hdc = BeginPaint(hwnd, &mut ps);
                PWD_STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        fill_c(hdc, &RECT { left: 0, top: 0, right: st.w, bottom: st.h }, bg_color());
                        fill_c(hdc, &RECT { left: 0, top: 0, right: st.w, bottom: 1 }, border_color());
                        fill_c(hdc, &RECT { left: 0, top: st.h - 1, right: st.w, bottom: st.h }, border_color());
                        fill_c(hdc, &RECT { left: 0, top: 0, right: 1, bottom: st.h }, border_color());
                        fill_c(hdc, &RECT { left: st.w - 1, top: 0, right: st.w, bottom: st.h }, border_color());

                        SetBkMode(hdc, TRANSPARENT);
                        let pad = sc(st.dpi, 14);
                        SelectObject(hdc, st.font_title);
                        SetTextColor(hdc, text_primary().colorref());
                        let title = wide(&format!("Wi-Fi: {}", st.ssid));
                        let mut rt = RECT { left: pad, top: sc(st.dpi, 12), right: st.w - pad, bottom: sc(st.dpi, 34) };
                        DrawTextW(hdc, title.as_ptr(), -1, &mut rt, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

                        let bx = RECT { left: pad, top: sc(st.dpi, 42), right: st.w - pad, bottom: sc(st.dpi, 72) };
                        fill_c(hdc, &bx, item_bg());
                        fill_c(hdc, &RECT { left: bx.left, top: bx.bottom - 1, right: bx.right, bottom: bx.bottom }, accent_color());

                        SelectObject(hdc, st.font_body);
                        if st.pwd.is_empty() {
                            SetTextColor(hdc, text_secondary().colorref());
                            let ph = wide("Password (Enter to connect, Esc to cancel)");
                            let mut rb = RECT { left: bx.left + sc(st.dpi, 8), top: bx.top, right: bx.right - sc(st.dpi, 8), bottom: bx.bottom };
                            DrawTextW(hdc, ph.as_ptr(), -1, &mut rb, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                        } else {
                            SetTextColor(hdc, text_primary().colorref());
                            let dots: String = std::iter::repeat('\u{2022}').take(st.pwd.chars().count()).collect();
                            let dw = wide(&dots);
                            let mut rb = RECT { left: bx.left + sc(st.dpi, 8), top: bx.top, right: bx.right - sc(st.dpi, 8), bottom: bx.bottom };
                            DrawTextW(hdc, dw.as_ptr(), -1, &mut rb, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                        }
                    }
                });
                EndPaint(hwnd, &ps);
                0
            }
            WM_CHAR => {
                let ch = wparam as u32;
                if ch == 0x1B {
                    DestroyWindow(hwnd);
                } else if ch == 0x0D {
                    let submit = PWD_STATE.with(|c| {
                        c.borrow().as_ref().map(|st| (st.ssid.clone(), st.pwd.clone()))
                    });
                    DestroyWindow(hwnd);
                    if let Some((ssid, pwd)) = submit {
                        if !pwd.is_empty() {
                            connect_wifi_with_password(&ssid, &pwd);
                        }
                    }
                } else if ch == 0x08 {
                    PWD_STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() { st.pwd.pop(); }
                    });
                    InvalidateRect(hwnd, std::ptr::null(), FALSE);
                } else if ch >= 0x20 {
                    if let Some(ch_c) = char::from_u32(ch) {
                        PWD_STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                if st.pwd.len() < 128 { st.pwd.push(ch_c); }
                            }
                        });
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                    }
                }
                0
            }
            WM_DESTROY => {
                PWD_STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().take() {
                        if !st.font_title.is_null() { DeleteObject(st.font_title as HGDIOBJ); }
                        if !st.font_body.is_null() { DeleteObject(st.font_body as HGDIOBJ); }
                    }
                });
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("MiniShellWifiPwd");
        static REG: std::sync::Once = std::sync::Once::new();
        REG.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(pwd_proc),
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
        let w = sc(dpi, 320);
        let h = sc(dpi, 92);
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let x = (sw - w) / 2;
        let y = (sh - h) / 2;
        let face = wide("Segoe UI");
        let font_title = CreateFontW(-sc(dpi, 14), 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr());
        let font_body = CreateFontW(-sc(dpi, 12), 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr());
        PWD_STATE.with(|c| {
            *c.borrow_mut() = Some(PwdState { ssid: ssid.to_string(), pwd: String::new(), w, h, dpi, font_title, font_body });
        });
        let title = wide("Wi-Fi Password");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x, y, w, h,
            std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null_mut(),
        );
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }
}

fn scan_wifi_blocking() -> WifiSnapshot {
    // 1. Current connected SSID + Rx/Tx link speed
    let mut connected_ssid = String::new();
    let mut rx_mbps = String::new();
    let mut tx_mbps = String::new();
    if let Ok(out) = Command::new("netsh")
        .args(["wlan", "show", "interfaces"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("SSID") && !trimmed.starts_with("BSSID") && connected_ssid.is_empty() {
                if let Some((_, val)) = trimmed.split_once(':') {
                    connected_ssid = val.trim().to_string();
                }
            } else if trimmed.starts_with("Receive rate") {
                if let Some((_, val)) = trimmed.split_once(':') {
                    rx_mbps = val.trim().to_string();
                }
            } else if trimmed.starts_with("Transmit rate") {
                if let Some((_, val)) = trimmed.split_once(':') {
                    tx_mbps = val.trim().to_string();
                }
            }
        }
    }

    // 2. Saved profiles
    let mut saved: HashSet<String> = HashSet::new();
    if let Ok(out) = Command::new("netsh")
        .args(["wlan", "show", "profiles"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some((_, val)) = line.split_once(':') {
                let name = val.trim();
                if line.contains("User Profile") && !name.is_empty() {
                    saved.insert(name.to_string());
                }
            }
        }
    }

    // 3. Available networks
    let mut nets: Vec<WifiNet> = Vec::new();
    if let Ok(out) = Command::new("netsh")
        .args(["wlan", "show", "networks", "mode=bssid"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        let mut cur_ssid = String::new();
        let mut cur_sig = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("SSID ") {
                if !cur_ssid.is_empty() && !nets.iter().any(|n| n.ssid == cur_ssid) {
                    let is_conn = cur_ssid == connected_ssid;
                    let is_saved = saved.contains(&cur_ssid);
                    nets.push(WifiNet { ssid: cur_ssid.clone(), signal: cur_sig.clone(), connected: is_conn, saved: is_saved });
                }
                cur_ssid = trimmed.split_once(':').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
                cur_sig.clear();
            } else if trimmed.starts_with("Signal") && cur_sig.is_empty() {
                cur_sig = trimmed.split_once(':').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
            }
        }
        if !cur_ssid.is_empty() && !nets.iter().any(|n| n.ssid == cur_ssid) {
            let is_conn = cur_ssid == connected_ssid;
            let is_saved = saved.contains(&cur_ssid);
            nets.push(WifiNet { ssid: cur_ssid, signal: cur_sig, connected: is_conn, saved: is_saved });
        }
    }

    // Also include saved networks that may not be broadcasting right now
    for name in saved {
        if !nets.iter().any(|n| n.ssid == name) {
            let is_conn = name == connected_ssid;
            nets.push(WifiNet { ssid: name, signal: "saved".to_string(), connected: is_conn, saved: true });
        }
    }

    // Order: connected first, then saved, then others alphabetically
    nets.sort_by_key(|n| (!n.connected, !n.saved, n.ssid.to_lowercase()));
    let (lan_connected, lan_name) = detect_lan();
    WifiSnapshot { nets, rx_mbps, tx_mbps, lan_connected, lan_name }
}

fn detect_lan() -> (bool, String) {
    let out = match Command::new("netsh")
        .args(["interface", "show", "interface"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => o,
        Err(_) => return (false, String::new()),
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4 && cols[1].eq_ignore_ascii_case("Connected") && cols[2].eq_ignore_ascii_case("Dedicated") {
            let name = cols[3..].join(" ");
            let low = name.to_lowercase();
            if !low.contains("wi-fi") && !low.contains("wifi") && !low.contains("tailscale") && !low.contains("bluetooth") {
                return (true, name);
            }
        }
    }
    (false, String::new())
}
