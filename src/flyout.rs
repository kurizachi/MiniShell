//! Lightweight native Win32 popup flyouts for MiniShell (Battery, Calendar, Language, Tray, Notifications).

use crate::audio::{get_volume, list_audio_sessions, set_session_volume, set_volume, toggle_mute, AudioSession};
use crate::bluetooth::{get_bluetooth_snapshot, pair_bt_device, start_scan, toggle_bluetooth, toggle_bt_device, BluetoothSnapshot};
use crate::notif::{clear_all_notifications, fetch_notifications, remove_notification, NotifItem};
use crate::tailscale::{get_tailscale_snapshot, toggle_tailscale, TailscaleSnapshot};
use crate::theme::*;
use crate::tray::{get_tray_icons, is_tray_pinned, notify_tray_click, toggle_tray_pin, TrayIcon};
use crate::wifi::{connect_wifi, get_wifi_snapshot, prompt_and_connect_wifi, WifiSnapshot};
use crate::win32::*;
use std::cell::RefCell;
use std::time::Instant;

const TIMER_ANIM: usize = 7;
const TIMER_TRAY_WATCH: usize = 8;
const TIMER_BT_SCAN: usize = 9;
const ANIM_MS: f32 = 165.0;

#[derive(Clone, Copy, PartialEq)]
pub enum FlyoutKind {
    Battery,
    Calendar,
    Language,
    Tray,
    Notifications,
    Wifi,
    Bluetooth,
    Volume,
    Power,
}

#[derive(Clone)]
struct LangItem {
    hkl: HKL,
    code: &'static str,
    name: &'static str,
    active: bool,
}

struct FlyoutState {
    kind: FlyoutKind,
    width: i32,
    height: i32,
    dpi: f32,
    font_title: HFONT,
    font_body: HFONT,
    font_big: HFONT,
    battery_pct: u8,
    battery_charging: bool,
    battery_secs: DWORD,
    target_hwnd: HWND,
    langs: Vec<LangItem>,
    tray_icons: Vec<TrayIcon>,
    notifs: Vec<NotifItem>,
    wifi: WifiSnapshot,
    tailscale: TailscaleSnapshot,
    bluetooth: BluetoothSnapshot,
    vol_pct: u8,
    vol_muted: bool,
    vol_dragging: bool,
    sessions: Vec<AudioSession>,
    session_drag: Option<usize>,
    update_pending: bool,
    hover_idx: i32,
    anim_start: Instant,
    target_x: i32,
    target_y: i32,
    anim_offset: i32,
    bar_hwnd: HWND,
    tray_keep_open: bool,
}

thread_local! {
    static FLYOUT_HWND: RefCell<HWND> = const { RefCell::new(std::ptr::null_mut()) };
    static FLYOUT_STATE: RefCell<Option<FlyoutState>> = const { RefCell::new(None) };
    static LAST_CLOSED: RefCell<Option<(FlyoutKind, Instant)>> = const { RefCell::new(None) };
}

fn s(dpi: f32, v: i32) -> i32 {
    (v as f32 * dpi).round() as i32
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap(y) { 29 } else { 28 },
        _ => 30,
    }
}

fn weekday_mon0(y: i32, m: i32, d: i32) -> i32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d) % 7;
    (sun0 + 6) % 7
}

fn month_name(m: i32) -> &'static str {
    match m {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "",
    }
}

fn lang_info(hkl: HKL) -> (&'static str, &'static str) {
    let lang_id = (hkl as usize) & 0xFFFF;
    match lang_id & 0x03FF {
        0x09 => ("ENG", "English (United States)"),
        0x22 => ("UKR", "Ukrainian"),
        0x19 => ("RUS", "Russian"),
        0x1D => ("SWE", "Swedish (Sweden)"),
        0x07 => ("DEU", "German"),
        0x0C => ("FRA", "French"),
        0x0A => ("ESP", "Spanish"),
        0x15 => ("POL", "Polish"),
        _ => ("ENG", "Other"),
    }
}

fn is_update_pending() -> bool {
    type HKEY = *mut std::ffi::c_void;
    const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002usize as HKEY;
    const KEY_READ: u32 = 0x20019;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(hKey: HKEY, lpSubKey: *const u16, ulOptions: u32, samDesired: u32, phkResult: *mut HKEY) -> i32;
        fn RegCloseKey(hKey: HKEY) -> i32;
    }
    unsafe {
        for sub in [
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
        ] {
            let mut hk: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(sub).as_ptr(), 0, KEY_READ, &mut hk) == 0 {
                RegCloseKey(hk);
                return true;
            }
        }
        false
    }
}

fn power_items(update_pending: bool) -> Vec<(i32, &'static str)> {
    let mut v = vec![(0, "Sleep"), (1, "Restart")];
    if update_pending {
        v.push((2, "Update and restart"));
    }
    v.push((3, "Shut down"));
    if update_pending {
        v.push((4, "Update and shut down"));
    }
    v.push((5, "Sign out"));
    v
}

fn fill_solid(hdc: HDC, r: &RECT, color: Rgb) {
    unsafe {
        let br = CreateSolidBrush(color.colorref());
        FillRect(hdc, r, br);
        DeleteObject(br as HGDIOBJ);
    }
}

unsafe fn paint_flyout(hdc: HDC, st: &FlyoutState) {
    let full = RECT { left: 0, top: 0, right: st.width, bottom: st.height };
    fill_solid(hdc, &full, bg_color());

    let b = border_color();
    fill_solid(hdc, &RECT { left: 0, top: 0, right: st.width, bottom: 1 }, b);
    fill_solid(hdc, &RECT { left: 0, top: st.height - 1, right: st.width, bottom: st.height }, b);
    fill_solid(hdc, &RECT { left: 0, top: 0, right: 1, bottom: st.height }, b);
    fill_solid(hdc, &RECT { left: st.width - 1, top: 0, right: st.width, bottom: st.height }, b);

    SetBkMode(hdc, TRANSPARENT);
    let pad = s(st.dpi, 14);

    match st.kind {
        FlyoutKind::Battery => {
            SelectObject(hdc, st.font_big);
            SetTextColor(hdc, text_primary().colorref());
            let pct_txt = wide(&format!("{}%", st.battery_pct));
            let mut r_pct = RECT { left: pad, top: pad, right: st.width - pad, bottom: pad + s(st.dpi, 36) };
            DrawTextW(hdc, pct_txt.as_ptr(), -1, &mut r_pct, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            SelectObject(hdc, st.font_body);
            SetTextColor(hdc, text_secondary().colorref());
            let status_str = if st.battery_charging {
                if st.battery_pct >= 99 { "Fully charged (plugged in)".to_string() } else { "Charging (plugged in)".to_string() }
            } else if st.battery_secs > 0 && st.battery_secs != u32::MAX {
                let hrs = st.battery_secs / 3600;
                let mins = (st.battery_secs % 3600) / 60;
                format!("On battery • {}h {:02}m left", hrs, mins)
            } else {
                "On battery".to_string()
            };
            let st_w = wide(&status_str);
            let mut r_st = RECT { left: pad, top: r_pct.bottom + s(st.dpi, 2), right: st.width - pad, bottom: r_pct.bottom + s(st.dpi, 22) };
            DrawTextW(hdc, st_w.as_ptr(), -1, &mut r_st, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            let bar_top = r_st.bottom + s(st.dpi, 12);
            let bar_h = s(st.dpi, 8);
            let bar_w = st.width - pad * 2;
            fill_solid(hdc, &RECT { left: pad, top: bar_top, right: pad + bar_w, bottom: bar_top + bar_h }, item_bg());
            let fw = ((bar_w as f32) * (st.battery_pct as f32 / 100.0)).round() as i32;
            if fw > 0 {
                fill_solid(hdc, &RECT { left: pad, top: bar_top, right: pad + fw, bottom: bar_top + bar_h }, accent_color());
            }

            // Per-app audio sessions
            if !st.sessions.is_empty() {
                let div_y = s(st.dpi, 84);
                fill_solid(hdc, &RECT { left: 1, top: div_y, right: st.width - 1, bottom: div_y + 1 }, border_color());
                let s_row_h = s(st.dpi, 42);
                let s_bar_h = s(st.dpi, 6);
                for (i, sess) in st.sessions.iter().take(6).enumerate() {
                    let top = div_y + 4 + i as i32 * s_row_h;
                    SelectObject(hdc, st.font_body);
                    SetTextColor(hdc, if sess.muted { text_secondary().colorref() } else { text_primary().colorref() });
                    let mut rn = RECT { left: pad, top, right: st.width - pad - s(st.dpi, 40), bottom: top + s(st.dpi, 20) };
                    let nw = wide(&sess.name);
                    DrawTextW(hdc, nw.as_ptr(), -1, &mut rn, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                    SetTextColor(hdc, text_secondary().colorref());
                    let mut rp = RECT { left: st.width - pad - s(st.dpi, 38), top, right: st.width - pad, bottom: top + s(st.dpi, 20) };
                    let pw = wide(&format!("{}%", if sess.muted { 0 } else { sess.vol_pct }));
                    DrawTextW(hdc, pw.as_ptr(), -1, &mut rp, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                    let sb_top = top + s(st.dpi, 24);
                    fill_solid(hdc, &RECT { left: pad, top: sb_top, right: pad + bar_w, bottom: sb_top + s_bar_h }, item_bg());
                    let spct = if sess.muted { 0 } else { sess.vol_pct };
                    let sfw = ((bar_w as f32) * (spct as f32 / 100.0)).round() as i32;
                    if sfw > 0 {
                        fill_solid(hdc, &RECT { left: pad, top: sb_top, right: pad + sfw, bottom: sb_top + s_bar_h }, accent_color());
                    }
                }
            }
        }
        FlyoutKind::Calendar => {
            let mut lt = SYSTEMTIME::default();
            GetLocalTime(&mut lt);
            let y = lt.wYear as i32;
            let m = lt.wMonth as i32;
            let d_today = lt.wDay as i32;

            SelectObject(hdc, st.font_title);
            SetTextColor(hdc, accent_color().colorref());
            let hdr = wide(&format!("{} {}", month_name(m), y));
            let mut r_hdr = RECT { left: pad, top: pad - s(st.dpi, 2), right: st.width - pad, bottom: pad + s(st.dpi, 24) };
            DrawTextW(hdc, hdr.as_ptr(), -1, &mut r_hdr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            let cell_w = (st.width - pad * 2) / 7;
            let cell_h = s(st.dpi, 24);
            let days_top = r_hdr.bottom + s(st.dpi, 6);
            SelectObject(hdc, st.font_body);
            SetTextColor(hdc, text_secondary().colorref());
            let labels = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
            for (i, lbl) in labels.iter().enumerate() {
                let mut rl = RECT {
                    left: pad + i as i32 * cell_w,
                    top: days_top,
                    right: pad + (i as i32 + 1) * cell_w,
                    bottom: days_top + cell_h,
                };
                let lw = wide(lbl);
                DrawTextW(hdc, lw.as_ptr(), -1, &mut rl, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }

            let first = weekday_mon0(y, m, 1);
            let total = days_in_month(y, m);
            let grid_top = days_top + cell_h + s(st.dpi, 2);
            for day in 1..=total {
                let idx = first + (day - 1);
                let col = idx % 7;
                let row = idx / 7;
                let mut rc = RECT {
                    left: pad + col * cell_w,
                    top: grid_top + row * cell_h,
                    right: pad + (col + 1) * cell_w,
                    bottom: grid_top + (row + 1) * cell_h,
                };
                if day == d_today {
                    fill_solid(hdc, &rc, accent_color());
                    SetTextColor(hdc, bg_color().colorref());
                } else {
                    SetTextColor(hdc, text_primary().colorref());
                }
                let dw = wide(&day.to_string());
                DrawTextW(hdc, dw.as_ptr(), -1, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
        }
        FlyoutKind::Language => {
            let row_h = s(st.dpi, 40);
            let pad_y = 1;
            for (i, item) in st.langs.iter().enumerate() {
                let top = pad_y + i as i32 * row_h;
                let row_r = RECT { left: 1, top, right: st.width - 1, bottom: top + row_h };
                if item.active {
                    fill_solid(hdc, &row_r, item_active());
                    fill_solid(hdc, &RECT { left: 1, top, right: 4, bottom: top + row_h }, accent_color());
                } else if st.hover_idx == i as i32 {
                    fill_solid(hdc, &row_r, item_hover());
                }
                SelectObject(hdc, st.font_title);
                SetTextColor(hdc, if item.active { accent_color().colorref() } else { text_primary().colorref() });
                let mut r_code = RECT { left: s(st.dpi, 14), top, right: s(st.dpi, 58), bottom: top + row_h };
                let cw = wide(item.code);
                DrawTextW(hdc, cw.as_ptr(), -1, &mut r_code, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, if item.active { text_primary().colorref() } else { text_secondary().colorref() });
                let mut r_name = RECT { left: s(st.dpi, 60), top, right: st.width - s(st.dpi, 10), bottom: top + row_h };
                let nw = wide(item.name);
                DrawTextW(hdc, nw.as_ptr(), -1, &mut r_name, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
        }
        FlyoutKind::Tray => {
            if st.tray_icons.is_empty() {
                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, text_secondary().colorref());
                let msg = wide("Tray active (no icons yet)");
                let mut r_msg = RECT { left: pad, top: pad, right: st.width - pad, bottom: st.height - pad };
                DrawTextW(hdc, msg.as_ptr(), -1, &mut r_msg, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            } else {
                let row_h = s(st.dpi, 34);
                let icon_sz = s(st.dpi, 18);
                for (i, item) in st.tray_icons.iter().enumerate() {
                    let top = 1 + i as i32 * row_h;
                    let rc = RECT { left: 1, top, right: st.width - 1, bottom: top + row_h };
                    if st.hover_idx == i as i32 {
                        fill_solid(hdc, &rc, item_hover());
                    }
                    if !item.icon.is_null() {
                        let ix = s(st.dpi, 10);
                        let iy = top + (row_h - icon_sz) / 2;
                        DrawIconEx(hdc, ix, iy, item.icon, icon_sz, icon_sz, 0, std::ptr::null_mut(), DI_NORMAL);
                    }
                    let label = if !item.tip.is_empty() { item.tip.as_str() } else { "Tray app" };
                    SelectObject(hdc, st.font_body);
                    SetTextColor(hdc, text_primary().colorref());
                    let pinned = is_tray_pinned(&item.tip);
                    let mut tr = RECT { left: s(st.dpi, 36), top, right: st.width - s(st.dpi, 54), bottom: top + row_h };
                    let lw = wide(label);
                    DrawTextW(hdc, lw.as_ptr(), -1, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                    SetTextColor(hdc, if pinned { accent_color().colorref() } else { text_secondary().colorref() });
                    let mut pr = RECT { left: st.width - s(st.dpi, 50), top, right: st.width - s(st.dpi, 8), bottom: top + row_h };
                    let pw = wide(if pinned { "Pinned" } else { "Pin" });
                    DrawTextW(hdc, pw.as_ptr(), -1, &mut pr, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                }
            }
        }
        FlyoutKind::Wifi => {
            let ts_h = if st.tailscale.installed { s(st.dpi, 38) } else { 0 };
            let net_bottom = st.height - 1 - ts_h;
            if st.wifi.nets.is_empty() {
                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, text_secondary().colorref());
                let msg = wide("No Wi-Fi networks");
                let mut r_msg = RECT { left: pad, top: pad, right: st.width - pad, bottom: net_bottom };
                DrawTextW(hdc, msg.as_ptr(), -1, &mut r_msg, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            } else {
                // Header showing LAN status and/or live Wi-Fi link speed (Rx / Tx Mbps)
                let hdr_h = s(st.dpi, 28);
                let hdr_text = if st.wifi.lan_connected {
                    format!("LAN · {}  (Connected)", st.wifi.lan_name)
                } else if !st.wifi.rx_mbps.is_empty() || !st.wifi.tx_mbps.is_empty() {
                    format!("↓ {} Mbps   ↑ {} Mbps", st.wifi.rx_mbps, st.wifi.tx_mbps)
                } else {
                    String::new()
                };
                if !hdr_text.is_empty() {
                    SelectObject(hdc, st.font_body);
                    SetTextColor(hdc, if st.wifi.lan_connected { accent_color().colorref() } else { text_secondary().colorref() });
                    let mut r_hdr = RECT { left: s(st.dpi, 14), top: 1, right: st.width - s(st.dpi, 12), bottom: 1 + hdr_h };
                    let hw = wide(&hdr_text);
                    DrawTextW(hdc, hw.as_ptr(), -1, &mut r_hdr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    fill_solid(hdc, &RECT { left: 1, top: hdr_h, right: st.width - 1, bottom: hdr_h + 1 }, border_color());
                }
                let start_y = 1 + hdr_h;
                let row_h = s(st.dpi, 34);
                for (i, w) in st.wifi.nets.iter().take(7).enumerate() {
                    let top = start_y + i as i32 * row_h;
                    let rc = RECT { left: 1, top, right: st.width - 1, bottom: top + row_h };
                    if w.connected {
                        fill_solid(hdc, &rc, item_active());
                        fill_solid(hdc, &RECT { left: 1, top, right: 4, bottom: top + row_h }, accent_color());
                    } else if st.hover_idx == i as i32 {
                        fill_solid(hdc, &rc, item_hover());
                    }
                    SelectObject(hdc, st.font_body);
                    SetTextColor(
                        hdc,
                        if w.connected { accent_color().colorref() } else if w.saved { text_primary().colorref() } else { text_secondary().colorref() },
                    );
                    let mut r_ssid = RECT { left: s(st.dpi, 14), top, right: st.width - s(st.dpi, 58), bottom: top + row_h };
                    let sw = wide(&w.ssid);
                    DrawTextW(hdc, sw.as_ptr(), -1, &mut r_ssid, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                    SetTextColor(hdc, text_secondary().colorref());
                    let mut r_sig = RECT { left: st.width - s(st.dpi, 56), top, right: st.width - s(st.dpi, 10), bottom: top + row_h };
                    let sgw = wide(&w.signal);
                    DrawTextW(hdc, sgw.as_ptr(), -1, &mut r_sig, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
            }
            if st.tailscale.installed {
                let ts_top = net_bottom;
                fill_solid(hdc, &RECT { left: 1, top: ts_top, right: st.width - 1, bottom: ts_top + 1 }, border_color());
                let rc = RECT { left: 1, top: ts_top + 1, right: st.width - 1, bottom: st.height - 1 };
                if st.hover_idx == 100 {
                    fill_solid(hdc, &rc, item_hover());
                } else if st.tailscale.running {
                    fill_solid(hdc, &rc, item_active());
                    fill_solid(hdc, &RECT { left: 1, top: ts_top + 1, right: 4, bottom: st.height - 1 }, accent_color());
                }
                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, if st.tailscale.running { accent_color().colorref() } else { text_primary().colorref() });
                let label = if st.tailscale.running && !st.tailscale.ip.is_empty() {
                    format!("Tailscale · {}", st.tailscale.ip)
                } else if st.tailscale.running {
                    "Tailscale".to_string()
                } else {
                    "Tailscale (Off)".to_string()
                };
                let mut r_lbl = RECT { left: s(st.dpi, 14), top: ts_top + 1, right: st.width - s(st.dpi, 58), bottom: st.height - 1 };
                let lw = wide(&label);
                DrawTextW(hdc, lw.as_ptr(), -1, &mut r_lbl, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                SetTextColor(hdc, if st.tailscale.running { accent_color().colorref() } else { text_secondary().colorref() });
                let stxt = wide(if st.tailscale.running { "ON" } else { "OFF" });
                let mut r_st = RECT { left: st.width - s(st.dpi, 56), top: ts_top + 1, right: st.width - s(st.dpi, 10), bottom: st.height - 1 };
                DrawTextW(hdc, stxt.as_ptr(), -1, &mut r_st, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
        }
        FlyoutKind::Bluetooth => {
            let hdr_h = s(st.dpi, 32);
            let ftr_h = s(st.dpi, 32);
            SelectObject(hdc, st.font_title);
            SetTextColor(hdc, text_primary().colorref());
            let mut r_hdr = RECT { left: s(st.dpi, 14), top: 1, right: st.width - s(st.dpi, 62), bottom: 1 + hdr_h };
            let hw = wide("Bluetooth");
            DrawTextW(hdc, hw.as_ptr(), -1, &mut r_hdr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            SelectObject(hdc, st.font_body);
            SetTextColor(hdc, if st.bluetooth.on { accent_color().colorref() } else { text_secondary().colorref() });
            let mut r_tgl = RECT { left: st.width - s(st.dpi, 58), top: 1, right: st.width - s(st.dpi, 10), bottom: 1 + hdr_h };
            let tw = wide(if st.bluetooth.on { "ON" } else { "OFF" });
            DrawTextW(hdc, tw.as_ptr(), -1, &mut r_tgl, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            fill_solid(hdc, &RECT { left: 1, top: hdr_h, right: st.width - 1, bottom: hdr_h + 1 }, border_color());

            let body_top = 1 + hdr_h;
            let body_bot = st.height - 1 - ftr_h;
            if st.bluetooth.devices.is_empty() {
                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, text_secondary().colorref());
                let mut r_msg = RECT { left: pad, top: body_top, right: st.width - pad, bottom: body_bot };
                let mw = wide("No paired devices");
                DrawTextW(hdc, mw.as_ptr(), -1, &mut r_msg, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            } else {
                let row_h = s(st.dpi, 34);
                for (i, d) in st.bluetooth.devices.iter().take(7).enumerate() {
                    let top = body_top + i as i32 * row_h;
                    let rc = RECT { left: 1, top, right: st.width - 1, bottom: top + row_h };
                    if d.connected {
                        fill_solid(hdc, &rc, item_active());
                        fill_solid(hdc, &RECT { left: 1, top, right: 4, bottom: top + row_h }, accent_color());
                    }
                    SelectObject(hdc, st.font_body);
                    SetTextColor(hdc, if d.connected { accent_color().colorref() } else { text_primary().colorref() });
                    let mut r_name = RECT { left: s(st.dpi, 14), top, right: st.width - s(st.dpi, 78), bottom: top + row_h };
                    let nw = wide(&d.name);
                    DrawTextW(hdc, nw.as_ptr(), -1, &mut r_name, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                    SetTextColor(hdc, text_secondary().colorref());
                    let mut r_st = RECT { left: st.width - s(st.dpi, 76), top, right: st.width - s(st.dpi, 10), bottom: top + row_h };
                    let sw = wide(if d.connected { "Connected" } else if d.paired { "Paired" } else { "Pair" });
                    DrawTextW(hdc, sw.as_ptr(), -1, &mut r_st, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                }
            }

            fill_solid(hdc, &RECT { left: 1, top: body_bot, right: st.width - 1, bottom: body_bot + 1 }, border_color());
            SelectObject(hdc, st.font_body);
            SetTextColor(hdc, text_secondary().colorref());
            let mut r_ftr = RECT { left: 1, top: body_bot + 1, right: st.width - 1, bottom: st.height - 1 };
            let fw = wide(if st.bluetooth.scanning { "Scanning…" } else { "Scan for devices…" });
            DrawTextW(hdc, fw.as_ptr(), -1, &mut r_ftr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        FlyoutKind::Volume => {
            SelectObject(hdc, st.font_big);
            SetTextColor(hdc, if st.vol_muted { text_secondary().colorref() } else { text_primary().colorref() });
            let label = if st.vol_muted { "Muted".to_string() } else { format!("{}%", st.vol_pct) };
            let mut r_lbl = RECT { left: pad, top: pad, right: st.width - pad - s(st.dpi, 44), bottom: pad + s(st.dpi, 36) };
            let lw = wide(&label);
            DrawTextW(hdc, lw.as_ptr(), -1, &mut r_lbl, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            // Mute button on the right
            let btn_w = s(st.dpi, 54);
            let btn_h = s(st.dpi, 26);
            let btn_r = RECT {
                left: st.width - pad - btn_w,
                top: pad + s(st.dpi, 5),
                right: st.width - pad,
                bottom: pad + s(st.dpi, 5) + btn_h,
            };
            fill_solid(hdc, &btn_r, if st.vol_muted { close_hover() } else { item_bg() });
            SelectObject(hdc, st.font_body);
            SetTextColor(hdc, text_primary().colorref());
            let mtxt = wide(if st.vol_muted { "Unmute" } else { "Mute" });
            let mut mr = btn_r;
            DrawTextW(hdc, mtxt.as_ptr(), -1, &mut mr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

            // Interactive slider bar
            let bar_top = pad + s(st.dpi, 48);
            let bar_h = s(st.dpi, 10);
            let bar_w = st.width - pad * 2;
            fill_solid(hdc, &RECT { left: pad, top: bar_top, right: pad + bar_w, bottom: bar_top + bar_h }, item_bg());
            let shown_pct = if st.vol_muted { 0 } else { st.vol_pct };
            let fw = ((bar_w as f32) * (shown_pct as f32 / 100.0)).round() as i32;
            if fw > 0 {
                fill_solid(hdc, &RECT { left: pad, top: bar_top, right: pad + fw, bottom: bar_top + bar_h }, accent_color());
            }

            // Per-app audio sessions
            if !st.sessions.is_empty() {
                let div_y = s(st.dpi, 84);
                fill_solid(hdc, &RECT { left: 1, top: div_y, right: st.width - 1, bottom: div_y + 1 }, border_color());
                let s_row_h = s(st.dpi, 42);
                let s_bar_h = s(st.dpi, 6);
                for (i, sess) in st.sessions.iter().take(6).enumerate() {
                    let top = div_y + 4 + i as i32 * s_row_h;
                    SelectObject(hdc, st.font_body);
                    SetTextColor(hdc, if sess.muted { text_secondary().colorref() } else { text_primary().colorref() });
                    let mut rn = RECT { left: pad, top, right: st.width - pad - s(st.dpi, 40), bottom: top + s(st.dpi, 20) };
                    let nw = wide(&sess.name);
                    DrawTextW(hdc, nw.as_ptr(), -1, &mut rn, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                    SetTextColor(hdc, text_secondary().colorref());
                    let mut rp = RECT { left: st.width - pad - s(st.dpi, 38), top, right: st.width - pad, bottom: top + s(st.dpi, 20) };
                    let pw = wide(&format!("{}%", if sess.muted { 0 } else { sess.vol_pct }));
                    DrawTextW(hdc, pw.as_ptr(), -1, &mut rp, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                    let sb_top = top + s(st.dpi, 24);
                    fill_solid(hdc, &RECT { left: pad, top: sb_top, right: pad + bar_w, bottom: sb_top + s_bar_h }, item_bg());
                    let spct = if sess.muted { 0 } else { sess.vol_pct };
                    let sfw = ((bar_w as f32) * (spct as f32 / 100.0)).round() as i32;
                    if sfw > 0 {
                        fill_solid(hdc, &RECT { left: pad, top: sb_top, right: pad + sfw, bottom: sb_top + s_bar_h }, accent_color());
                    }
                }
            }
        }
        FlyoutKind::Power => {
            let items = power_items(st.update_pending);
            let row_h = s(st.dpi, 36);
            for (i, (id, label)) in items.iter().enumerate() {
                let top = 1 + i as i32 * row_h;
                let rc = RECT { left: 1, top, right: st.width - 1, bottom: top + row_h };
                if st.hover_idx == i as i32 {
                    fill_solid(hdc, &rc, if *id == 3 || *id == 4 { close_hover() } else { item_hover() });
                }
                if *id == 5 {
                    fill_solid(hdc, &RECT { left: s(st.dpi, 12), top, right: st.width - s(st.dpi, 12), bottom: top + 1 }, border_color());
                }
                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, text_primary().colorref());
                let mut tr = RECT { left: s(st.dpi, 14), top, right: st.width - s(st.dpi, 12), bottom: top + row_h };
                let lw = wide(label);
                DrawTextW(hdc, lw.as_ptr(), -1, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
        }
        FlyoutKind::Notifications => {
            if st.notifs.is_empty() {
                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, text_secondary().colorref());
                let msg = wide("No notifications");
                let mut r_msg = RECT { left: pad, top: pad, right: st.width - pad, bottom: st.height - pad };
                DrawTextW(hdc, msg.as_ptr(), -1, &mut r_msg, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            } else {
                // Header with "Clear all" button on right
                let hdr_h = s(st.dpi, 28);
                SelectObject(hdc, st.font_body);
                SetTextColor(hdc, text_secondary().colorref());
                let mut r_cnt = RECT { left: pad, top: 1, right: st.width - s(st.dpi, 80), bottom: 1 + hdr_h };
                let cnt_w = wide(&format!("Notifications ({})", st.notifs.len()));
                DrawTextW(hdc, cnt_w.as_ptr(), -1, &mut r_cnt, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                SetTextColor(hdc, accent_color().colorref());
                let mut r_clr = RECT { left: st.width - s(st.dpi, 76), top: 1, right: st.width - pad, bottom: 1 + hdr_h };
                let clr_w = wide("Clear all");
                DrawTextW(hdc, clr_w.as_ptr(), -1, &mut r_clr, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                fill_solid(hdc, &RECT { left: 1, top: hdr_h, right: st.width - 1, bottom: hdr_h + 1 }, border_color());

                let start_y = 1 + hdr_h;
                let row_h = s(st.dpi, 54);
                for (i, n) in st.notifs.iter().take(6).enumerate() {
                    let top = start_y + i as i32 * row_h;
                    if i > 0 {
                        fill_solid(hdc, &RECT { left: pad, top, right: st.width - pad, bottom: top + 1 }, border_color());
                    }
                    SelectObject(hdc, st.font_title);
                    SetTextColor(hdc, accent_color().colorref());
                    let header = if !n.app.is_empty() { &n.app } else { "Notification" };
                    let mut r_app = RECT { left: pad, top: top + s(st.dpi, 4), right: st.width - s(st.dpi, 36), bottom: top + s(st.dpi, 28) };
                    let hw = wide(header);
                    DrawTextW(hdc, hw.as_ptr(), -1, &mut r_app, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                    // Dismiss × button on top-right of each notification
                    SelectObject(hdc, st.font_title);
                    SetTextColor(hdc, text_secondary().colorref());
                    let mut rx = RECT { left: st.width - s(st.dpi, 32), top: top + s(st.dpi, 4), right: st.width - s(st.dpi, 6), bottom: top + s(st.dpi, 26) };
                    let xw = wide("\u{00D7}");
                    DrawTextW(hdc, xw.as_ptr(), -1, &mut rx, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                    SelectObject(hdc, st.font_body);
                    SetTextColor(hdc, text_primary().colorref());
                    let line = if !n.title.is_empty() && !n.body.is_empty() {
                        format!("{} — {}", n.title, n.body)
                    } else if !n.title.is_empty() {
                        n.title.clone()
                    } else {
                        n.body.clone()
                    };
                    let mut r_body = RECT { left: pad, top: top + s(st.dpi, 27), right: st.width - pad, bottom: top + row_h - s(st.dpi, 4) };
                    let bw = wide(&line);
                    DrawTextW(hdc, bw.as_ptr(), -1, &mut r_body, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                }
            }
        }
    }
}

unsafe extern "system" fn flyout_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
            let hdc = BeginPaint(hwnd, &mut ps);
            FLYOUT_STATE.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    extern "system" {
                        fn CreateCompatibleBitmap(hdc: HDC, cx: i32, cy: i32) -> HBITMAP;
                    }
                    let mem_dc = CreateCompatibleDC(hdc);
                    let mem_bmp = CreateCompatibleBitmap(hdc, st.width, st.height);
                    if !mem_dc.is_null() && !mem_bmp.is_null() {
                        let old_bmp = SelectObject(mem_dc, mem_bmp as HGDIOBJ);
                        paint_flyout(mem_dc, st);
                        BitBlt(hdc, 0, 0, st.width, st.height, mem_dc, 0, 0, SRCCOPY);
                        SelectObject(mem_dc, old_bmp);
                        DeleteObject(mem_bmp as HGDIOBJ);
                        DeleteDC(mem_dc);
                    } else {
                        if !mem_bmp.is_null() {
                            DeleteObject(mem_bmp as HGDIOBJ);
                        }
                        if !mem_dc.is_null() {
                            DeleteDC(mem_dc);
                        }
                        paint_flyout(hdc, st);
                    }
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_LBUTTONDOWN => {
            let x = loword(lparam) as i32;
            let y = hiword(lparam) as i32;
            let updated = FLYOUT_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if st.kind == FlyoutKind::Volume {
                        let pad = s(st.dpi, 14);
                        let btn_left = st.width - pad - s(st.dpi, 54);
                        if y >= pad && y <= pad + s(st.dpi, 36) && x >= btn_left && x <= st.width - pad {
                            st.vol_muted = toggle_mute();
                            return true;
                        }
                        let bar_top = pad + s(st.dpi, 38);
                        if y >= bar_top && y <= bar_top + s(st.dpi, 30) {
                            let bar_w = (st.width - pad * 2).max(1);
                            let pct = (((x - pad) as f32 / bar_w as f32) * 100.0).clamp(0.0, 100.0).round() as u8;
                            st.vol_pct = pct;
                            st.vol_muted = false;
                            st.vol_dragging = true;
                            SetCapture(hwnd);
                            set_volume(pct);
                            return true;
                        }
                        if !st.sessions.is_empty() {
                            let div_y = s(st.dpi, 84);
                            let s_row_h = s(st.dpi, 42);
                            if y >= div_y + 4 {
                                let idx = ((y - (div_y + 4)) / s_row_h) as usize;
                                if idx < st.sessions.len().min(6) {
                                    let bar_w = (st.width - pad * 2).max(1);
                                    let pct = (((x - pad) as f32 / bar_w as f32) * 100.0).clamp(0.0, 100.0).round() as u8;
                                    let pid = st.sessions[idx].pid;
                                    st.sessions[idx].vol_pct = pct;
                                    st.sessions[idx].muted = false;
                                    st.session_drag = Some(idx);
                                    SetCapture(hwnd);
                                    set_session_volume(pid, pct);
                                    return true;
                                }
                            }
                        }
                    }
                }
                false
            });
            if updated {
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = loword(lparam) as i32;
            let y = hiword(lparam) as i32;
            let changed = FLYOUT_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if st.kind == FlyoutKind::Volume && st.session_drag.is_some() {
                        let idx = st.session_drag.unwrap();
                        if idx < st.sessions.len() {
                            let pad = s(st.dpi, 14);
                            let bar_w = (st.width - pad * 2).max(1);
                            let pct = (((x - pad) as f32 / bar_w as f32) * 100.0).clamp(0.0, 100.0).round() as u8;
                            if pct != st.sessions[idx].vol_pct {
                                let pid = st.sessions[idx].pid;
                                st.sessions[idx].vol_pct = pct;
                                st.sessions[idx].muted = false;
                                set_session_volume(pid, pct);
                                return true;
                            }
                        }
                        return false;
                    }
                    if st.kind == FlyoutKind::Volume && st.vol_dragging {
                        let pad = s(st.dpi, 14);
                        let bar_w = (st.width - pad * 2).max(1);
                        let pct = (((x - pad) as f32 / bar_w as f32) * 100.0).clamp(0.0, 100.0).round() as u8;
                        if pct != st.vol_pct {
                            st.vol_pct = pct;
                            st.vol_muted = false;
                            set_volume(pct);
                            return true;
                        }
                        return false;
                    }
                    let idx = if st.kind == FlyoutKind::Language {
                        let pad_y = 1;
                        let row_h = s(st.dpi, 40);
                        if y >= pad_y && y < pad_y + st.langs.len() as i32 * row_h {
                            (y - pad_y) / row_h
                        } else {
                            -1
                        }
                    } else if st.kind == FlyoutKind::Tray && !st.tray_icons.is_empty() {
                        let row_h = s(st.dpi, 34);
                        if y >= 1 && y < 1 + st.tray_icons.len() as i32 * row_h {
                            (y - 1) / row_h
                        } else {
                            -1
                        }
                    } else if st.kind == FlyoutKind::Power {
                        let count = power_items(st.update_pending).len() as i32;
                        let row_h = s(st.dpi, 36);
                        if y >= 1 && y < 1 + count * row_h {
                            (y - 1) / row_h
                        } else {
                            -1
                        }
                    } else if st.kind == FlyoutKind::Wifi {
                        let ts_h = if st.tailscale.installed { s(st.dpi, 38) } else { 0 };
                        let net_bottom = st.height - 1 - ts_h;
                        if st.tailscale.installed && y >= net_bottom && y < st.height - 1 {
                            100
                        } else if !st.wifi.nets.is_empty() {
                            let start_y = 1 + s(st.dpi, 28);
                            let row_h = s(st.dpi, 34);
                            let max_rows = st.wifi.nets.len().min(7) as i32;
                            if y >= start_y && y < start_y + max_rows * row_h {
                                (y - start_y) / row_h
                            } else {
                                -1
                            }
                        } else {
                            -1
                        }
                    } else {
                        -1
                    };
                    if idx != st.hover_idx {
                        st.hover_idx = idx;
                        return true;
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
            let x = loword(lparam) as i32;
            let y = hiword(lparam) as i32;
            enum ClickAct { Lang(HWND, HKL, HWND), Tray(TrayIcon), TrayPin(String, HWND), Wifi(String, bool, f32), TailscaleToggle(bool), BluetoothToggle(bool), BtDeviceToggle(String, bool), BtPair(String), BtScan, OpenBluetooth(i32, i32, f32, HWND), ClearNotifs, DismissNotif(u32), OpenNotif(u32, String, HWND), Power(i32) }
            let pick = FLYOUT_STATE.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let st = borrow.as_mut()?;
                if st.kind == FlyoutKind::Volume {
                    st.vol_dragging = false;
                    st.session_drag = None;
                    ReleaseCapture();
                    return None;
                }
                if st.kind == FlyoutKind::Power {
                    let items = power_items(st.update_pending);
                    let row_h = s(st.dpi, 36);
                    if y >= 1 {
                        let idx = ((y - 1) / row_h) as usize;
                        if let Some(&(id, _)) = items.get(idx) {
                            return Some(ClickAct::Power(id));
                        }
                    }
                    return None;
                }
                if st.kind == FlyoutKind::Notifications && !st.notifs.is_empty() {
                    let hdr_h = s(st.dpi, 28);
                    if y <= 1 + hdr_h && x >= st.width - s(st.dpi, 80) {
                        st.notifs.clear();
                        return Some(ClickAct::ClearNotifs);
                    }
                    let start_y = 1 + hdr_h;
                    let row_h = s(st.dpi, 54);
                    if y >= start_y {
                        let idx = ((y - start_y) / row_h) as usize;
                        if idx < st.notifs.len() {
                            if x >= st.width - s(st.dpi, 36) {
                                let id = st.notifs.remove(idx).id;
                                return Some(ClickAct::DismissNotif(id));
                            } else {
                                let n = st.notifs.remove(idx);
                                let app = if !n.app.is_empty() { n.app } else { n.title };
                                return Some(ClickAct::OpenNotif(n.id, app, st.bar_hwnd));
                            }
                        }
                    }
                    return None;
                }
                if st.kind == FlyoutKind::Language {
                    let pad_y = 1;
                    let row_h = s(st.dpi, 40);
                    if y >= pad_y {
                        let idx = ((y - pad_y) / row_h) as usize;
                        return st.langs.get(idx).map(|it| ClickAct::Lang(st.target_hwnd, it.hkl, st.bar_hwnd));
                    }
                } else if st.kind == FlyoutKind::Tray && !st.tray_icons.is_empty() {
                    let row_h = s(st.dpi, 34);
                    if y >= 1 {
                        let idx = ((y - 1) / row_h) as usize;
                        if let Some(it) = st.tray_icons.get(idx) {
                            if x >= st.width - s(st.dpi, 54) {
                                return Some(ClickAct::TrayPin(it.tip.clone(), st.bar_hwnd));
                            }
                            return Some(ClickAct::Tray(it.clone()));
                        }
                    }
                } else if st.kind == FlyoutKind::Bluetooth {
                    let hdr_h = s(st.dpi, 32);
                    let ftr_h = s(st.dpi, 32);
                    if y <= 1 + hdr_h && x >= st.width - s(st.dpi, 60) {
                        return Some(ClickAct::BluetoothToggle(st.bluetooth.on));
                    }
                    if y >= st.height - 1 - ftr_h {
                        st.bluetooth.scanning = true;
                        return Some(ClickAct::BtScan);
                    }
                    if y > 1 + hdr_h && !st.bluetooth.devices.is_empty() {
                        let row_h = s(st.dpi, 34);
                        let idx = ((y - (1 + hdr_h)) / row_h) as usize;
                        if let Some(d) = st.bluetooth.devices.get_mut(idx) {
                            let name = d.name.clone();
                            if !d.paired {
                                return Some(ClickAct::BtPair(name));
                            }
                            let was_conn = d.connected;
                            d.connected = !was_conn;
                            return Some(ClickAct::BtDeviceToggle(name, was_conn));
                        }
                    }
                    return None;
                } else if st.kind == FlyoutKind::Wifi {
                    let ts_h = if st.tailscale.installed { s(st.dpi, 38) } else { 0 };
                    let net_bottom = st.height - 1 - ts_h;
                    if st.tailscale.installed && y >= net_bottom && y < st.height - 1 {
                        return Some(ClickAct::TailscaleToggle(st.tailscale.running));
                    }
                    if !st.wifi.nets.is_empty() {
                        let start_y = 1 + s(st.dpi, 28);
                        let row_h = s(st.dpi, 34);
                        if y >= start_y && y < net_bottom {
                            let idx = ((y - start_y) / row_h) as usize;
                            return st.wifi.nets.get(idx).map(|w| ClickAct::Wifi(w.ssid.clone(), w.saved, st.dpi));
                        }
                    }
                }
                None
            });
            if let Some(act) = pick {
                match act {
                    ClickAct::Lang(target, hkl, bar_hwnd) => {
                        if !target.is_null() && IsWindow(target) != FALSE {
                            SetForegroundWindow(target);
                            PostMessageW(target, WM_INPUTLANGCHANGEREQUEST, 0, hkl as LPARAM);
                        }
                        if !bar_hwnd.is_null() {
                            PostMessageW(bar_hwnd, WM_TIMER, 1, 0);
                        }
                    }
                    ClickAct::Tray(item) => {
                        notify_tray_click(&item, false);
                    }
                    ClickAct::TrayPin(tip, bar_hwnd) => {
                        toggle_tray_pin(&tip);
                        if !bar_hwnd.is_null() {
                            InvalidateRect(bar_hwnd, std::ptr::null(), FALSE);
                        }
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::Wifi(ssid, saved, dpi) => {
                        if saved {
                            connect_wifi(&ssid);
                        } else {
                            DestroyWindow(hwnd);
                            prompt_and_connect_wifi(&ssid, dpi);
                            return 0;
                        }
                    }
                    ClickAct::TailscaleToggle(running) => {
                        toggle_tailscale(running);
                        FLYOUT_STATE.with(|cell| {
                            if let Some(st) = cell.borrow_mut().as_mut() {
                                st.tailscale.running = !running;
                            }
                        });
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::BluetoothToggle(on) => {
                        toggle_bluetooth(on);
                        FLYOUT_STATE.with(|cell| {
                            if let Some(st) = cell.borrow_mut().as_mut() {
                                st.bluetooth.on = !on;
                            }
                        });
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::BtDeviceToggle(name, was_conn) => {
                        toggle_bt_device(name, was_conn);
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::BtPair(name) => {
                        pair_bt_device(name);
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::BtScan => {
                        start_scan();
                        SetTimer(hwnd, TIMER_BT_SCAN, 400, None);
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::OpenBluetooth(ar, ay, dpi, bar_hwnd) => {
                        DestroyWindow(hwnd);
                        toggle_flyout(FlyoutKind::Bluetooth, ar, ay, false, dpi, bar_hwnd);
                        return 0;
                    }
                    ClickAct::ClearNotifs => {
                        clear_all_notifications();
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::DismissNotif(id) => {
                        remove_notification(id);
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                        return 0;
                    }
                    ClickAct::OpenNotif(id, app, bar_hwnd) => {
                        remove_notification(id);
                        let needle = app.to_lowercase();
                        if !needle.is_empty() {
                            let tasks = crate::tasks::enumerate_tasks(bar_hwnd);
                            if let Some(t) = tasks.into_iter().find(|t| t.title.to_lowercase().contains(&needle)) {
                                if IsIconic(t.hwnd) != FALSE {
                                    ShowWindow(t.hwnd, SW_RESTORE);
                                }
                                SetForegroundWindow(t.hwnd);
                            }
                        }
                    }
                    ClickAct::Power(idx) => {
                        let run = |exe: &str, args: &str| {
                            let op = wide("open");
                            let e = wide(exe);
                            let a = wide(args);
                            ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), e.as_ptr(), a.as_ptr(), std::ptr::null(), SW_SHOW);
                        };
                        match idx {
                            0 => run("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0"),
                            1 => run("shutdown.exe", "/r /t 0"),
                            2 => { run("usoclient.exe", "StartInstall"); run("shutdown.exe", "/r /t 2"); }
                            3 => run("shutdown.exe", "/s /t 0"),
                            4 => { run("usoclient.exe", "StartInstall"); run("shutdown.exe", "/s /t 2"); }
                            5 => run("shutdown.exe", "/l"),
                            _ => {}
                        }
                    }
                }
                DestroyWindow(hwnd);
            }
            0
        }
        WM_RBUTTONUP => {
            let y = hiword(lparam) as i32;
            let pick = FLYOUT_STATE.with(|cell| {
                let borrow = cell.borrow();
                let st = borrow.as_ref()?;
                if st.kind == FlyoutKind::Tray && !st.tray_icons.is_empty() {
                    let row_h = s(st.dpi, 34);
                    if y >= 1 {
                        let idx = ((y - 1) / row_h) as usize;
                        return st.tray_icons.get(idx).cloned();
                    }
                }
                None
            });
            if let Some(item) = pick {
                FLYOUT_STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.tray_keep_open = true;
                    }
                });
                SetTimer(hwnd, TIMER_TRAY_WATCH, 80, None);
                notify_tray_click(&item, true);
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) == 0 {
                let keep = FLYOUT_STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if st.tray_keep_open {
                            st.tray_keep_open = false;
                            return true;
                        }
                    }
                    false
                });
                if keep {
                    return 0;
                }
                let kind = FLYOUT_STATE.with(|c| c.borrow().as_ref().map(|s| s.kind));
                if let Some(k) = kind {
                    LAST_CLOSED.with(|c| *c.borrow_mut() = Some((k, Instant::now())));
                }
                DestroyWindow(hwnd);
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_BT_SCAN {
                let snap = get_bluetooth_snapshot();
                let mut done = false;
                let mut new_h = 0;
                let mut cur_w = 0;
                FLYOUT_STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if st.kind == FlyoutKind::Bluetooth {
                            st.bluetooth = snap.clone();
                            let hdr_h = s(st.dpi, 32);
                            let ftr_h = s(st.dpi, 32);
                            let body_h = if snap.devices.is_empty() {
                                s(st.dpi, 54)
                            } else {
                                (snap.devices.len().min(7) as i32) * s(st.dpi, 34)
                            };
                            new_h = 2 + hdr_h + body_h + ftr_h;
                            cur_w = st.width;
                            st.height = new_h;
                        } else {
                            done = true;
                        }
                    } else {
                        done = true;
                    }
                });
                if new_h > 0 && cur_w > 0 {
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, cur_w, new_h, 0x0002 | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
                if done {
                    KillTimer(hwnd, TIMER_BT_SCAN);
                }
                return 0;
            }
            if wparam == TIMER_TRAY_WATCH {
                extern "system" {
                    fn GetAsyncKeyState(v_key: i32) -> i16;
                }
                let lbtn = (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0;
                let esc = (GetAsyncKeyState(0x1B) as u16 & 0x8000) != 0;
                if lbtn || esc {
                    KillTimer(hwnd, TIMER_TRAY_WATCH);
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            if wparam == TIMER_ANIM {
                let done = FLYOUT_STATE.with(|cell| {
                    if let Some(st) = cell.borrow().as_ref() {
                        let elapsed = st.anim_start.elapsed().as_secs_f32() * 1000.0;
                        let t = (elapsed / ANIM_MS).clamp(0.0, 1.0);
                        let ease = 1.0 - (1.0 - t).powi(5);
                        let alpha = (ease * 238.0).round() as BYTE;
                        let cur_y = st.target_y + ((1.0 - ease) * st.anim_offset as f32).round() as i32;
                        SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
                        let after = if !st.bar_hwnd.is_null() { st.bar_hwnd } else { std::ptr::null_mut() };
                        let z_flag = if !st.bar_hwnd.is_null() { 0 } else { SWP_NOZORDER };
                        SetWindowPos(hwnd, after, st.target_x, cur_y, 0, 0, SWP_NOSIZE | z_flag | SWP_NOACTIVATE);
                        return t >= 1.0;
                    }
                    true
                });
                if done {
                    KillTimer(hwnd, TIMER_ANIM);
                    time_end_period(1);
                }
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_ANIM);
            time_end_period(1);
            FLYOUT_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().take() {
                    if !st.font_title.is_null() { DeleteObject(st.font_title as HGDIOBJ); }
                    if !st.font_body.is_null() { DeleteObject(st.font_body as HGDIOBJ); }
                    if !st.font_big.is_null() { DeleteObject(st.font_big as HGDIOBJ); }
                }
            });
            FLYOUT_HWND.with(|cell| {
                *cell.borrow_mut() = std::ptr::null_mut();
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn toggle_flyout(kind: FlyoutKind, anchor_right: i32, anchor_y: i32, bottom: bool, dpi: f32, bar_hwnd: HWND) {
    let existing = FLYOUT_HWND.with(|c| *c.borrow());
    let same_kind = FLYOUT_STATE.with(|c| c.borrow().as_ref().map(|st| st.kind == kind).unwrap_or(false));
    if !existing.is_null() {
        unsafe { DestroyWindow(existing); }
        if same_kind {
            return;
        }
    } else {
        let just_closed = LAST_CLOSED.with(|c| {
            c.borrow()
                .map(|(k, t)| k == kind && t.elapsed().as_millis() < 250)
                .unwrap_or(false)
        });
        if just_closed {
            LAST_CLOSED.with(|c| *c.borrow_mut() = None);
            return;
        }
    }

    let target_hwnd = unsafe { GetForegroundWindow() };
    let mut langs = Vec::new();
    if kind == FlyoutKind::Language {
        unsafe {
            let tid = if !target_hwnd.is_null() {
                GetWindowThreadProcessId(target_hwnd, std::ptr::null_mut())
            } else {
                0
            };
            let cur_hkl = GetKeyboardLayout(tid);
            let count = GetKeyboardLayoutList(0, std::ptr::null_mut());
            if count > 0 {
                let mut list: Vec<HKL> = vec![std::ptr::null_mut(); count as usize];
                let got = GetKeyboardLayoutList(count, list.as_mut_ptr());
                for i in 0..got as usize {
                    let hkl = list[i];
                    let (code, name) = lang_info(hkl);
                    langs.push(LangItem {
                        hkl,
                        code,
                        name,
                        active: hkl == cur_hkl,
                    });
                }
            }
        }
    }
    let tray_icons = if kind == FlyoutKind::Tray { get_tray_icons() } else { Vec::new() };
    let notifs = if kind == FlyoutKind::Notifications {
        crate::notif::refresh_now();
        fetch_notifications()
    } else {
        Vec::new()
    };
    let wifi = if kind == FlyoutKind::Wifi {
        crate::wifi::refresh_now();
        get_wifi_snapshot()
    } else {
        WifiSnapshot::default()
    };
    let tailscale = if kind == FlyoutKind::Wifi {
        crate::tailscale::refresh_now();
        get_tailscale_snapshot()
    } else {
        TailscaleSnapshot::default()
    };
    let bluetooth = if kind == FlyoutKind::Wifi || kind == FlyoutKind::Bluetooth {
        crate::bluetooth::refresh_now();
        get_bluetooth_snapshot()
    } else {
        BluetoothSnapshot::default()
    };
    let (vol_pct, vol_muted) = if kind == FlyoutKind::Volume { get_volume() } else { (0, false) };
    let sessions = if kind == FlyoutKind::Volume { list_audio_sessions() } else { Vec::new() };
    let update_pending = if kind == FlyoutKind::Power { is_update_pending() } else { false };

    let (w, h) = match kind {
        FlyoutKind::Battery => (s(dpi, 220), s(dpi, 110)),
        FlyoutKind::Calendar => (s(dpi, 252), s(dpi, 228)),
        FlyoutKind::Language => {
            let rows = langs.len().max(1) as i32;
            (s(dpi, 240), 2 + rows * s(dpi, 40))
        }
        FlyoutKind::Tray => {
            if tray_icons.is_empty() {
                (s(dpi, 220), s(dpi, 56))
            } else {
                let rows = tray_icons.len() as i32;
                (s(dpi, 260), 2 + rows * s(dpi, 34))
            }
        }
        FlyoutKind::Wifi => {
            let ts_h = if tailscale.installed { s(dpi, 38) } else { 0 };
            if wifi.nets.is_empty() {
                (s(dpi, 240), s(dpi, 56) + ts_h)
            } else {
                let rows = wifi.nets.len().min(7) as i32;
                (s(dpi, 260), 2 + s(dpi, 28) + rows * s(dpi, 34) + ts_h)
            }
        }
        FlyoutKind::Bluetooth => {
            let hdr_h = s(dpi, 32);
            let ftr_h = s(dpi, 32);
            let body_h = if bluetooth.devices.is_empty() {
                s(dpi, 54)
            } else {
                (bluetooth.devices.len().min(7) as i32) * s(dpi, 34)
            };
            (s(dpi, 260), 2 + hdr_h + body_h + ftr_h)
        }
        FlyoutKind::Volume => {
            let extra = if sessions.is_empty() {
                0
            } else {
                6 + (sessions.len().min(6) as i32) * s(dpi, 42)
            };
            (s(dpi, 240), s(dpi, 88) + extra)
        }
        FlyoutKind::Power => {
            let rows = power_items(update_pending).len() as i32;
            (s(dpi, 200), 2 + rows * s(dpi, 36))
        }
        FlyoutKind::Notifications => {
            if notifs.is_empty() {
                (s(dpi, 280), s(dpi, 68))
            } else {
                let rows = notifs.len().min(6) as i32;
                (s(dpi, 310), 2 + s(dpi, 28) + rows * s(dpi, 54))
            }
        }
    };
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let x = (anchor_right - w).clamp(s(dpi, 6), (screen_w - w - s(dpi, 6)).max(0));
    let y = if bottom { anchor_y - h } else { anchor_y };

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("MiniShellFlyout");
        static REGISTERED: std::sync::Once = std::sync::Once::new();
        REGISTERED.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(flyout_proc),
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
        let font_title = CreateFontW(-s(dpi, 15), 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr());
        let font_body = CreateFontW(-s(dpi, 12), 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr());
        let font_big = CreateFontW(-s(dpi, 26), 0, 0, 0, FW_BOLD, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr());

        let mut pwr = SYSTEM_POWER_STATUS::default();
        let (pct, charging, secs) = if GetSystemPowerStatus(&mut pwr) != 0 {
            (if pwr.BatteryLifePercent <= 100 { pwr.BatteryLifePercent } else { 100 }, pwr.ACLineStatus == 1, pwr.BatteryLifeTime)
        } else {
            (100, true, u32::MAX)
        };

        let anim_offset = if bottom { s(dpi, 48) } else { -s(dpi, 48) };
        FLYOUT_STATE.with(|c| {
            *c.borrow_mut() = Some(FlyoutState {
                kind,
                width: w,
                height: h,
                dpi,
                font_title,
                font_body,
                font_big,
                battery_pct: pct,
                battery_charging: charging,
                battery_secs: secs,
                target_hwnd,
                langs,
                tray_icons,
                notifs,
                wifi,
                tailscale,
                bluetooth,
                vol_pct,
                vol_muted,
                vol_dragging: false,
                sessions,
                session_drag: None,
                update_pending,
                hover_idx: -1,
                anim_start: Instant::now(),
                target_x: x,
                target_y: y,
                anim_offset,
                bar_hwnd,
                tray_keep_open: false,
            });
        });

        let title = wide("MiniShellFlyout");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x,
            y + anim_offset,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        );
        FLYOUT_HWND.with(|c| *c.borrow_mut() = hwnd);
        if !hwnd.is_null() {
            SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOW);
            if !bar_hwnd.is_null() {
                SetWindowPos(hwnd, bar_hwnd, x, y + anim_offset, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            }
            SetForegroundWindow(hwnd);
            InvalidateRect(hwnd, std::ptr::null(), FALSE);
            UpdateWindow(hwnd);
            time_begin_period(1);
            if kind == FlyoutKind::Bluetooth {
                SetTimer(hwnd, TIMER_BT_SCAN, 800, None);
            }
            SetTimer(hwnd, TIMER_ANIM, 8, None);
        }
    }
}

// --- Lightweight non-activating Volume OSD overlay (auto-hides after 1.4s) ---

const TIMER_OSD_HIDE: usize = 9;

struct OsdState {
    pct: u8,
    muted: bool,
    is_brightness: bool,
    width: i32,
    height: i32,
    dpi: f32,
    font_num: HFONT,
    font_ico: HFONT,
}

thread_local! {
    static OSD_HWND: RefCell<HWND> = const { RefCell::new(std::ptr::null_mut()) };
    static OSD_STATE: RefCell<Option<OsdState>> = const { RefCell::new(None) };
}

unsafe extern "system" fn osd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
            let hdc = BeginPaint(hwnd, &mut ps);
            OSD_STATE.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    let full = RECT { left: 0, top: 0, right: st.width, bottom: st.height };
                    fill_solid(hdc, &full, bg_color());
                    fill_solid(hdc, &RECT { left: 0, top: 0, right: st.width, bottom: 1 }, border_color());
                    fill_solid(hdc, &RECT { left: 0, top: st.height - 1, right: st.width, bottom: st.height }, border_color());
                    fill_solid(hdc, &RECT { left: 0, top: 0, right: 1, bottom: st.height }, border_color());
                    fill_solid(hdc, &RECT { left: st.width - 1, top: 0, right: st.width, bottom: st.height }, border_color());

                    SetBkMode(hdc, TRANSPARENT);
                    let pad = s(st.dpi, 12);
                    // Icon
                    SelectObject(hdc, st.font_ico);
                    SetTextColor(hdc, if !st.is_brightness && (st.muted || st.pct == 0) { text_secondary().colorref() } else { accent_color().colorref() });
                    let glyph = if st.is_brightness {
                        "\u{E706}" // Brightness sun icon
                    } else if st.muted || st.pct == 0 {
                        "\u{E74F}"
                    } else if st.pct <= 33 {
                        "\u{E993}"
                    } else if st.pct <= 66 {
                        "\u{E994}"
                    } else {
                        "\u{E995}"
                    };
                    let gw = wide(glyph);
                    let mut ri = RECT { left: pad, top: 0, right: pad + s(st.dpi, 26), bottom: st.height };
                    DrawTextW(hdc, gw.as_ptr(), -1, &mut ri, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                    // Bar
                    let bar_left = ri.right + s(st.dpi, 8);
                    let num_w = s(st.dpi, 42);
                    let bar_right = st.width - pad - num_w;
                    let bar_h = s(st.dpi, 6);
                    let bar_top = (st.height - bar_h) / 2;
                    let bar_w = (bar_right - bar_left).max(1);
                    fill_solid(hdc, &RECT { left: bar_left, top: bar_top, right: bar_right, bottom: bar_top + bar_h }, item_bg());
                    let shown = if !st.is_brightness && st.muted { 0 } else { st.pct };
                    let fw = ((bar_w as f32) * (shown as f32 / 100.0)).round() as i32;
                    if fw > 0 {
                        fill_solid(hdc, &RECT { left: bar_left, top: bar_top, right: bar_left + fw, bottom: bar_top + bar_h }, accent_color());
                    }

                    // Percentage / Mute text
                    SelectObject(hdc, st.font_num);
                    SetTextColor(hdc, text_primary().colorref());
                    let txt = if !st.is_brightness && st.muted { "Mute".to_string() } else { format!("{}%", st.pct) };
                    let tw = wide(&txt);
                    let mut rn = RECT { left: bar_right + s(st.dpi, 4), top: 0, right: st.width - pad, bottom: st.height };
                    DrawTextW(hdc, tw.as_ptr(), -1, &mut rn, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_OSD_HIDE {
                KillTimer(hwnd, TIMER_OSD_HIDE);
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_OSD_HIDE);
            OSD_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().take() {
                    if !st.font_num.is_null() { DeleteObject(st.font_num as HGDIOBJ); }
                    if !st.font_ico.is_null() { DeleteObject(st.font_ico as HGDIOBJ); }
                }
            });
            OSD_HWND.with(|c| *c.borrow_mut() = std::ptr::null_mut());
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn show_volume_osd(pct: u8, muted: bool, dpi: f32, bar_hwnd: HWND) {
    show_osd_inner(pct, muted, false, dpi, bar_hwnd);
}

pub fn show_brightness_osd(pct: u8, dpi: f32, bar_hwnd: HWND) {
    show_osd_inner(pct, false, true, dpi, bar_hwnd);
}

fn show_osd_inner(pct: u8, muted: bool, is_brightness: bool, dpi: f32, _bar_hwnd: HWND) {
    let existing = OSD_HWND.with(|c| *c.borrow());
    if !existing.is_null() {
        OSD_STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.pct = pct;
                st.muted = muted;
                st.is_brightness = is_brightness;
            }
        });
        unsafe {
            InvalidateRect(existing, std::ptr::null(), FALSE);
            UpdateWindow(existing);
            SetTimer(existing, TIMER_OSD_HIDE, 1400, None);
        }
        return;
    }

    let w = s(dpi, 220);
    let h = s(dpi, 42);
    let x = s(dpi, 16);
    let y = s(dpi, 50);

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("MiniShellVolOSD");
        static REGISTERED: std::sync::Once = std::sync::Once::new();
        REGISTERED.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(osd_proc),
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
        let mdl2 = wide("Segoe MDL2 Assets");
        let font_num = CreateFontW(-s(dpi, 13), 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr());
        let font_ico = CreateFontW(-s(dpi, 16), 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, mdl2.as_ptr());

        OSD_STATE.with(|c| {
            *c.borrow_mut() = Some(OsdState { pct, muted, is_brightness, width: w, height: h, dpi, font_num, font_ico });
        });

        let title = wide("MiniShellVolOSD");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        );
        OSD_HWND.with(|c| *c.borrow_mut() = hwnd);
        if !hwnd.is_null() {
            SetLayeredWindowAttributes(hwnd, 0, 238, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOW);
            SetTimer(hwnd, TIMER_OSD_HIDE, 1400, None);
        }
    }
}
