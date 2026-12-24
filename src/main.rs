//! MiniShell â€” lightweight native Win32 taskbar/shell prototype in zero-dependency Rust.
//! Runs alongside explorer.exe by default (top bar); pass `--bottom` to anchor at the bottom.

#![windows_subsystem = "windows"]

mod audio;
mod bluetooth;
mod flyout;
mod mic;
mod notif;
mod switcher;
mod tailscale;
mod tasks;
mod theme;
mod touchpad;
mod tray;
mod wallpaper;
mod wifi;
mod win32;

use flyout::{toggle_flyout, FlyoutKind};

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use tasks::{active_keyboard_lang, enumerate_tasks, TaskItem};
use theme::*;
use win32::*;

const TIMER_REFRESH: usize = 1;
const REFRESH_MS: UINT = 150;
const WS_COUNT: usize = 4;
const HK_WS_BASE: i32 = 100;       // 100..103 -> switch to ws 1..4
const HK_MOVE_BASE: i32 = 200;     // 200..203 -> move active window to ws 1..4
const HK_SNIP: i32 = 300;          // Win+Shift+S -> SnippingTool.exe
const HK_VOL_UP: i32 = 301;        // Fn Volume Up
const HK_VOL_DOWN: i32 = 302;      // Fn Volume Down
const HK_VOL_MUTE: i32 = 303;      // Fn Volume Mute
const HK_TAB_PREV: i32 = 310;      // Win+Alt+Left -> focus prev tab
const HK_TAB_NEXT: i32 = 311;      // Win+Alt+Right -> focus next tab
const HK_TAB_MOVE_L: i32 = 312;    // Win+Shift+Left -> swap tab left
const HK_TAB_MOVE_R: i32 = 313;    // Win+Shift+Right -> swap tab right
const HK_WS_PREV: i32 = 314;       // Win+Alt+Up -> prev workspace
const HK_WS_NEXT: i32 = 315;       // Win+Alt+Down -> next workspace
const HK_WS_MOVE_PREV: i32 = 316;  // Win+Shift+Up -> move active tab to prev ws & follow
const HK_WS_MOVE_NEXT: i32 = 317;  // Win+Shift+Down -> move active tab to next ws & follow
const HK_FILE_MGR: i32 = 318;      // Win+E -> file manager (config.ini / rustyfiles / explorer)
const HK_SHOW_DESKTOP: i32 = 319;  // Win+D -> Show Desktop toggle
const WM_BRIGHTNESS_CHANGED: UINT = 0x8000 + 10;
const WM_OPEN_SPOTLIGHT: UINT = 0x8000 + 11;
const WM_ALTTAB_STEP: UINT = 0x8000 + 12;
const WM_ALTTAB_COMMIT: UINT = 0x8000 + 13;
const WM_ALTTAB_CANCEL: UINT = 0x8000 + 14;

static mut WIN_DOWN: bool = false;
static mut WIN_COMBO: bool = false;
static mut ALT_DOWN: bool = false;
static mut SHIFT_DOWN: bool = false;
static mut KB_HOOK: HANDLE = std::ptr::null_mut();
static mut BAR_HWND_GLOBAL: HWND = std::ptr::null_mut();

unsafe extern "system" fn win_key_hook(code: INT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let msg = wparam as UINT;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        // Track Shift state for Alt+Shift+Tab
        if kb.vkCode == 0xA0 || kb.vkCode == 0xA1 || kb.vkCode == 0x10 {
            SHIFT_DOWN = is_down;
        }
        // Track Alt state for custom Alt+Tab overlay
        if kb.vkCode == 0xA4 || kb.vkCode == 0xA5 || kb.vkCode == 0x12 {
            if is_down {
                ALT_DOWN = true;
            } else if is_up {
                ALT_DOWN = false;
                if !BAR_HWND_GLOBAL.is_null() {
                    PostMessageW(BAR_HWND_GLOBAL, WM_ALTTAB_COMMIT, 0, 0);
                }
            }
        }
        // Intercept Alt+Tab / Alt+Shift+Tab
        if is_down && ALT_DOWN && kb.vkCode == 0x09 && !BAR_HWND_GLOBAL.is_null() {
            PostMessageW(BAR_HWND_GLOBAL, WM_ALTTAB_STEP, if SHIFT_DOWN { 1 } else { 0 }, 0);
            return 1;
        }
        // Intercept Win+Tab (stays open until Enter, Esc, or click)
        if is_down && WIN_DOWN && kb.vkCode == 0x09 && !BAR_HWND_GLOBAL.is_null() {
            WIN_COMBO = true;
            PostMessageW(BAR_HWND_GLOBAL, WM_ALTTAB_STEP, if SHIFT_DOWN { 1 } else { 0 }, 0);
            return 1;
        }
        // Intercept Arrow keys, Enter, and Esc while the Alt+Tab overlay is open
        if is_down && switcher::SW_OPEN_FLAG.load(std::sync::atomic::Ordering::Relaxed) && !BAR_HWND_GLOBAL.is_null() {
            match kb.vkCode {
                0x26 | 0x25 => { PostMessageW(BAR_HWND_GLOBAL, WM_ALTTAB_STEP, 1, 0); return 1; }
                0x28 | 0x27 => { PostMessageW(BAR_HWND_GLOBAL, WM_ALTTAB_STEP, 0, 0); return 1; }
                0x0D => { PostMessageW(BAR_HWND_GLOBAL, WM_ALTTAB_COMMIT, 0, 0); return 1; }
                0x1B => { PostMessageW(BAR_HWND_GLOBAL, WM_ALTTAB_CANCEL, 0, 0); return 1; }
                _ => {}
            }
        }
        if kb.vkCode == 0x5B || kb.vkCode == 0x5C {
            if is_down {
                if !WIN_DOWN {
                    WIN_DOWN = true;
                    WIN_COMBO = false;
                }
            } else if is_up {
                let solo = WIN_DOWN && !WIN_COMBO;
                WIN_DOWN = false;
                WIN_COMBO = false;
                if solo && !BAR_HWND_GLOBAL.is_null() {
                    PostMessageW(BAR_HWND_GLOBAL, WM_OPEN_SPOTLIGHT, 0, 0);
                }
            }
        } else if is_down && WIN_DOWN {
            WIN_COMBO = true;
        }
    }
    CallNextHookEx(KB_HOOK, code, wparam, lparam)
}

#[derive(Clone, Copy, PartialEq)]
enum HitTarget {
    None,
    Start,
    Workspace(usize),
    Task(usize),
    TaskClose(usize),
    PinnedTray(usize),
    Chevron,
    Mic,
    Battery,
    Wifi,
    Bluetooth,
    Nfc,
    Volume,
    Lang,
    Clock,
    ActionCenter,
}

struct AppState {
    hwnd: HWND,
    width: i32,
    height: i32,
    dpi: f32,
    bottom: bool,
    current_ws: usize,
    ws_map: HashMap<usize, usize>, // hwnd as usize -> workspace index
    ws_order: [Vec<usize>; WS_COUNT], // stable tab order per workspace
    ws_last_active: [HWND; WS_COUNT], // last focused window per workspace
    hidden_windows: HashSet<usize>,   // soft-minimized windows hidden via SW_HIDE
    desktop_saved: Vec<HWND>,
    tasks: Vec<TaskItem>,
    task_rects: Vec<RECT>,
    ws_rects: [RECT; WS_COUNT],
    start_rect: RECT,
    chevron_rect: RECT,
    pinned_tray_rects: Vec<(RECT, tray::TrayIcon)>,
    mic_rect: RECT,
    bat_rect: RECT,
    wifi_rect: RECT,
    bt_rect: RECT,
    nfc_enabled: bool,
    nfc_rect: RECT,
    nfc_active: bool,
    vol_rect: RECT,
    lang_rect: RECT,
    clock_rect: RECT,
    ac_rect: RECT,
    hover: HitTarget,
    tracking_mouse: bool,
    drag_idx: Option<usize>,
    drag_start_x: i32,
    drag_cur_x: i32,
    drag_grab_off: i32,
    drag_moved: bool,
    hotkeys_mode: &'static str,
    font_main: HFONT,
    font_bold: HFONT,
    font_small: HFONT,
    font_icons: HFONT,
    font_bat: HFONT,
    font_chev: HFONT,
    mem_dc: HDC,
    mem_bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u32,
    lang: &'static str,
    clock: String,
    battery_pct: u8,
    battery_charging: bool,
    mic_in_use: bool,
    vol_pct: u8,
    vol_muted: bool,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

impl AppState {
    fn s(&self, v: i32) -> i32 {
        (v as f32 * self.dpi).round() as i32
    }

    fn init_gdi(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        let raw_dpi = unsafe { GetDpiForWindow(hwnd) };
        if raw_dpi >= 96 {
            self.dpi = raw_dpi as f32 / 96.0;
        }
        let face = wide("Segoe UI");
        unsafe {
            self.font_main = CreateFontW(
                -self.s(13), 0, 0, 0, FW_NORMAL, 0, 0, 0,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr(),
            );
            self.font_bold = CreateFontW(
                -self.s(13), 0, 0, 0, FW_SEMIBOLD, 0, 0, 0,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr(),
            );
            self.font_small = CreateFontW(
                -self.s(11), 0, 0, 0, FW_NORMAL, 0, 0, 0,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY, DEFAULT_PITCH, face.as_ptr(),
            );
            let mdl2 = wide("Segoe MDL2 Assets");
            self.font_icons = CreateFontW(
                -self.s(16), 0, 0, 0, FW_NORMAL, 0, 0, 0,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY, DEFAULT_PITCH, mdl2.as_ptr(),
            );
            self.font_bat = CreateFontW(
                -self.s(26), 0, 0, 0, FW_NORMAL, 0, 0, 0,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY, DEFAULT_PITCH, mdl2.as_ptr(),
            );
            self.font_chev = CreateFontW(
                -self.s(11), 0, 0, 0, FW_NORMAL, 0, 0, 0,
                DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY, DEFAULT_PITCH, mdl2.as_ptr(),
            );

            let screen_dc = GetDC(hwnd);
            self.mem_dc = CreateCompatibleDC(screen_dc);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as DWORD,
                    biWidth: self.width,
                    biHeight: -self.height, // top-down DIB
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
            self.mem_bmp = CreateDIBSection(
                screen_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            self.bits = bits as *mut u32;
            self.old_bmp = SelectObject(self.mem_dc, self.mem_bmp);
            ReleaseDC(hwnd, screen_dc);
        }
        self.refresh();
    }

    fn hidden_path() -> std::path::PathBuf {
        let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
        let dir = std::path::PathBuf::from(base).join("MiniShell");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("hidden.txt")
    }

    fn save_hidden(&self) {
        let mut s = String::new();
        for h in &self.hidden_windows {
            s.push_str(&h.to_string());
            s.push('\n');
        }
        let _ = std::fs::write(Self::hidden_path(), s);
    }

    fn recover_stale_hidden() {
        let path = Self::hidden_path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            for line in text.lines() {
                if let Ok(val) = line.trim().parse::<usize>() {
                    let h = val as HWND;
                    unsafe {
                        if IsWindow(h) != 0 {
                            ShowWindow(h, SW_SHOW);
                        }
                    }
                }
            }
            let _ = std::fs::remove_file(&path);
        }
    }

    fn soft_minimize(&mut self, h: HWND) {
        unsafe { ShowWindow(h, SW_HIDE); }
        self.hidden_windows.insert(h as usize);
        self.save_hidden();
    }

    fn soft_restore(&mut self, h: HWND) {
        self.hidden_windows.remove(&(h as usize));
        self.save_hidden();
        unsafe {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            } else {
                ShowWindow(h, SW_SHOW);
            }
            let fg = GetForegroundWindow();
            let cur_tid = GetCurrentThreadId();
            let fg_tid = if !fg.is_null() { GetWindowThreadProcessId(fg, std::ptr::null_mut()) } else { 0 };
            let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
            BringWindowToTop(h);
            SetForegroundWindow(h);
            if attached {
                AttachThreadInput(cur_tid, fg_tid, 0);
            }
        }
    }

    fn prune_ws_map(&mut self) {
        self.ws_map.retain(|&h, _| unsafe { IsWindow(h as HWND) != 0 });
        self.hidden_windows.retain(|&h| unsafe { IsWindow(h as HWND) != 0 });
        for list in &mut self.ws_order {
            list.retain(|&h| self.ws_map.contains_key(&h));
        }
        for h in &mut self.ws_last_active {
            if !h.is_null() && unsafe { IsWindow(*h) == 0 } {
                *h = std::ptr::null_mut();
            }
        }
    }

    fn ws_has_windows(&self, ws: usize) -> bool {
        self.ws_map.values().any(|&w| w == ws)
    }

    fn switch_workspace(&mut self, target: usize) {
        if target >= WS_COUNT || target == self.current_ws {
            return;
        }
        let fresh = enumerate_tasks(self.hwnd);
        for t in &fresh {
            let h = t.hwnd as usize;
            let ws = *self.ws_map.entry(h).or_insert(self.current_ws);
            if !self.ws_order[ws].contains(&h) {
                self.ws_order[ws].push(h);
            }
        }
        self.prune_ws_map();

        let prev = self.current_ws;
        // Remember which window was active on the workspace we're leaving
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_null() && fg != self.hwnd && self.ws_map.get(&(fg as usize)).copied() == Some(prev) {
            self.ws_last_active[prev] = fg;
        }
        self.current_ws = target;

        let mut to_hide = Vec::new();
        let mut to_show = Vec::new();
        for (&h, &ws) in &self.ws_map {
            if ws == prev {
                to_hide.push(h as HWND);
            } else if ws == target {
                to_show.push(h as HWND);
            }
        }
        unsafe {
            for h in to_hide {
                if IsWindow(h) != 0 {
                    ShowWindow(h, SW_HIDE);
                }
            }
            for h in &to_show {
                if IsWindow(*h) != 0 {
                    ShowWindow(*h, SW_SHOW);
                }
            }
            // Restore focus to the exact window that was last active on `target`
            let restore = self.ws_last_active[target];
            if !restore.is_null() && IsWindow(restore) != 0 && self.ws_map.get(&(restore as usize)).copied() == Some(target) {
                SetForegroundWindow(restore);
            } else if let Some(&first) = self.ws_order[target].first() {
                if IsWindow(first as HWND) != 0 {
                    SetForegroundWindow(first as HWND);
                }
            }
        }
        self.tasks.clear();
        self.refresh();
    }

    fn move_active_to_workspace(&mut self, target: usize) {
        if target >= WS_COUNT {
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() || fg == self.hwnd {
            return;
        }
        // Only move tracked/normal top-level windows
        self.ws_map.insert(fg as usize, target);
        if target != self.current_ws {
            unsafe {
                ShowWindow(fg, SW_HIDE);
            }
            self.tasks.retain(|t| t.hwnd != fg);
        }
        self.refresh();
    }

    fn focus_relative_tab(&mut self, delta: isize) {
        let len = self.tasks.len();
        if len <= 1 {
            return;
        }
        let cur_idx = self.tasks.iter().position(|t| t.active).unwrap_or(0) as isize;
        let next_idx = (cur_idx + delta).rem_euclid(len as isize) as usize;
        let target = self.tasks[next_idx].hwnd;
        self.soft_restore(target);
        unsafe {
            SetForegroundWindow(target);
        }
        let cur = self.current_ws;
        self.ws_last_active[cur] = target;
        for (i, t) in self.tasks.iter_mut().enumerate() {
            t.active = i == next_idx;
            if i == next_idx { t.minimized = false; }
        }
    }

    fn move_active_tab_order(&mut self, delta: isize) {
        let len = self.tasks.len();
        if len <= 1 {
            return;
        }
        let Some(from) = self.tasks.iter().position(|t| t.active) else {
            return;
        };
        let to = (from as isize + delta).clamp(0, len as isize - 1) as usize;
        if to == from {
            return;
        }
        let cur = self.current_ws;
        let h_from = self.tasks[from].hwnd as usize;
        let h_to = self.tasks[to].hwnd as usize;
        if let (Some(pf), Some(pt)) = (
            self.ws_order[cur].iter().position(|&h| h == h_from),
            self.ws_order[cur].iter().position(|&h| h == h_to),
        ) {
            self.ws_order[cur].swap(pf, pt);
        }
        self.tasks.swap(from, to);
    }

    fn move_active_to_workspace_follow(&mut self, delta: isize) {
        let target = (self.current_ws as isize + delta).rem_euclid(WS_COUNT as isize) as usize;
        if target == self.current_ws {
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() || fg == self.hwnd {
            return;
        }
        self.move_active_to_workspace(target);
        self.switch_workspace(target);
    }

    fn toggle_show_desktop(&mut self) {
        let any_open = self.tasks.iter().any(|t| !self.hidden_windows.contains(&(t.hwnd as usize)) && unsafe { IsIconic(t.hwnd) == 0 });
        if any_open {
            self.desktop_saved.clear();
            let to_hide: Vec<HWND> = self.tasks.iter()
                .filter(|t| !self.hidden_windows.contains(&(t.hwnd as usize)) && unsafe { IsIconic(t.hwnd) == 0 })
                .map(|t| t.hwnd)
                .collect();
            for h in to_hide {
                self.desktop_saved.push(h);
                self.soft_minimize(h);
            }
        } else {
            let saved = std::mem::take(&mut self.desktop_saved);
            let cur = self.current_ws;
            let restore_focus = self.ws_last_active[cur];
            for h in saved {
                if unsafe { IsWindow(h) != 0 } {
                    self.soft_restore(h);
                }
            }
            if !restore_focus.is_null() && unsafe { IsWindow(restore_focus) != 0 } {
                unsafe { SetForegroundWindow(restore_focus); }
            }
        }
        self.refresh();
    }

    fn restore_all_windows(&mut self) {
        let mut handles: Vec<HWND> = self.ws_map.keys().map(|&h| h as HWND).collect();
        for &h in &self.hidden_windows {
            handles.push(h as HWND);
        }
        self.hidden_windows.clear();
        let _ = std::fs::remove_file(Self::hidden_path());
        unsafe {
            for h in handles {
                if IsWindow(h) != 0 {
                    ShowWindow(h, SW_SHOW);
                }
            }
        }
    }

    fn refresh(&mut self) {
        self.prune_ws_map();
        let cur = self.current_ws;
        let fresh = enumerate_tasks(self.hwnd);
        let mut any_active = false;
        for t in &fresh {
            let h = t.hwnd as usize;
            let ws = *self.ws_map.entry(h).or_insert(cur);
            if !self.ws_order[ws].contains(&h) {
                self.ws_order[ws].push(h);
            }
            if ws == cur && t.active {
                self.ws_last_active[cur] = t.hwnd;
                any_active = true;
            }
        }
        // Keep last active window highlighted while a MiniShell flyout/bar has focus
        let fallback_active = if !any_active { self.ws_last_active[cur] } else { std::ptr::null_mut() };
        // Rebuild task list strictly in the saved `ws_order[cur]` order (keeping soft-hidden windows!)
        let mut updated: Vec<TaskItem> = Vec::with_capacity(self.ws_order[cur].len());
        let mut to_auto_hide: Vec<HWND> = Vec::new();
        for &h in &self.ws_order[cur] {
            if let Some(f) = fresh.iter().find(|t| t.hwnd as usize == h) {
                let is_soft_hidden = self.hidden_windows.contains(&h);
                if f.minimized && !is_soft_hidden {
                    to_auto_hide.push(f.hwnd);
                }
                updated.push(TaskItem {
                    hwnd: f.hwnd,
                    title: f.title.clone(),
                    icon: f.icon,
                    active: !is_soft_hidden && !f.minimized && (f.active || (!fallback_active.is_null() && f.hwnd == fallback_active)),
                    minimized: f.minimized || is_soft_hidden,
                });
            } else if self.hidden_windows.contains(&h) && unsafe { IsWindow(h as HWND) != 0 } {
                let prev_title = self.tasks.iter().find(|t| t.hwnd as usize == h).map(|t| t.title.clone()).unwrap_or_default();
                let prev_icon = self.tasks.iter().find(|t| t.hwnd as usize == h).map(|t| t.icon).unwrap_or(std::ptr::null_mut());
                updated.push(TaskItem {
                    hwnd: h as HWND,
                    title: prev_title,
                    icon: prev_icon,
                    active: false,
                    minimized: true,
                });
            }
        }
        self.tasks = updated;
        for h in to_auto_hide {
            self.soft_minimize(h);
        }
        self.lang = active_keyboard_lang();
        let mut st = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut st) };
        let (h12, ampm) = match st.wHour {
            0 => (12, "AM"),
            1..=11 => (st.wHour, "AM"),
            12 => (12, "PM"),
            _ => (st.wHour - 12, "PM"),
        };
        self.clock = format!("{}:{:02} {}", h12, st.wMinute, ampm);
        let mut pwr = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut pwr) != 0 } {
            self.battery_charging = pwr.ACLineStatus == 1;
            self.battery_pct = if pwr.BatteryLifePercent <= 100 {
                pwr.BatteryLifePercent
            } else {
                100
            };
        } else {
            self.battery_charging = true;
            self.battery_pct = 100;
        }
        self.mic_in_use = mic::is_mic_in_use();
        let (vp, vm) = audio::get_volume();
        self.vol_pct = vp;
        self.vol_muted = vm;
        self.layout();
    }

    fn layout(&mut self) {
        let pad_x = 0; // Flush to the very left edge
        let pad_y = 0; // Full-height hit areas â€” zero dead zones above/below buttons
        let start_w = self.s(40);
        let ws_w = self.s(28);

        self.start_rect = RECT {
            left: pad_x,
            top: pad_y,
            right: pad_x + start_w,
            bottom: self.height,
        };

        let mut wx = self.start_rect.right + self.s(6);
        for i in 0..WS_COUNT {
            self.ws_rects[i] = RECT {
                left: wx,
                top: pad_y,
                right: wx + ws_w,
                bottom: self.height,
            };
            wx += ws_w;
        }

        // Right tray layout (full height, zero dead zones, flush to right edge)
        let icon_w = self.s(28);
        self.ac_rect = RECT {
            left: self.width - self.s(34),
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        self.clock_rect = RECT {
            left: self.ac_rect.left - self.s(66),
            top: 0,
            right: self.ac_rect.left - self.s(2),
            bottom: self.height,
        };
        self.lang_rect = RECT {
            left: self.clock_rect.left - self.s(36),
            top: 0,
            right: self.clock_rect.left,
            bottom: self.height,
        };
        let mut gx = self.lang_rect.left - self.s(2);
        self.vol_rect = RECT { left: gx - icon_w, top: 0, right: gx, bottom: self.height };
        gx -= icon_w;
        self.wifi_rect = RECT { left: gx - icon_w, top: 0, right: gx, bottom: self.height };
        gx -= icon_w;
        self.bt_rect = RECT { left: gx - icon_w, top: 0, right: gx, bottom: self.height };
        gx -= icon_w;
        if self.nfc_enabled {
            self.nfc_rect = RECT { left: gx - icon_w, top: 0, right: gx, bottom: self.height };
            gx -= icon_w;
        } else {
            self.nfc_rect = RECT::default();
        }
        self.bat_rect = RECT { left: gx - self.s(32), top: 0, right: gx, bottom: self.height };
        gx -= self.s(32);
        if self.mic_in_use {
            self.mic_rect = RECT { left: gx - icon_w, top: 0, right: gx, bottom: self.height };
            gx -= icon_w;
        } else {
            self.mic_rect = RECT::default();
        }
        self.chevron_rect = RECT { left: gx - icon_w + self.s(4), top: 0, right: gx, bottom: self.height };
        gx = self.chevron_rect.left;
        self.pinned_tray_rects.clear();
        let pinned = tray::get_pinned_tray_icons();
        for item in pinned.into_iter().rev() {
            let r = RECT { left: gx - icon_w + self.s(4), top: 0, right: gx, bottom: self.height };
            gx = r.left;
            self.pinned_tray_rects.push((r, item));
        }
        self.pinned_tray_rects.reverse();

        self.task_rects.clear();
        let avail_left = wx + self.s(6);
        let avail_right = gx - self.s(6);
        let avail_w = (avail_right - avail_left).max(0);
        let count = self.tasks.len();
        if count > 0 && avail_w > 0 {
            let max_w = self.s(196);
            let item_w = (avail_w / count as i32).clamp(self.s(40), max_w);
            let mut x = avail_left;
            for _ in 0..count {
                self.task_rects.push(RECT {
                    left: x,
                    top: pad_y,
                    right: x + item_w,
                    bottom: self.height,
                });
                x += item_w;
            }
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> HitTarget {
        if pt_in_rect(&self.start_rect, x, y) {
            return HitTarget::Start;
        }
        for i in 0..WS_COUNT {
            if pt_in_rect(&self.ws_rects[i], x, y) {
                return HitTarget::Workspace(i);
            }
        }
        if pt_in_rect(&self.ac_rect, x, y) {
            return HitTarget::ActionCenter;
        }
        if pt_in_rect(&self.clock_rect, x, y) {
            return HitTarget::Clock;
        }
        if pt_in_rect(&self.lang_rect, x, y) {
            return HitTarget::Lang;
        }
        if pt_in_rect(&self.vol_rect, x, y) {
            return HitTarget::Volume;
        }
        if pt_in_rect(&self.wifi_rect, x, y) {
            return HitTarget::Wifi;
        }
        if pt_in_rect(&self.bt_rect, x, y) {
            return HitTarget::Bluetooth;
        }
        if self.nfc_enabled && pt_in_rect(&self.nfc_rect, x, y) {
            return HitTarget::Nfc;
        }
        if pt_in_rect(&self.bat_rect, x, y) {
            return HitTarget::Battery;
        }
        if self.mic_in_use && pt_in_rect(&self.mic_rect, x, y) {
            return HitTarget::Mic;
        }
        if pt_in_rect(&self.chevron_rect, x, y) {
            return HitTarget::Chevron;
        }
        for (i, (r, _)) in self.pinned_tray_rects.iter().enumerate() {
            if pt_in_rect(r, x, y) {
                return HitTarget::PinnedTray(i);
            }
        }
        for (i, r) in self.task_rects.iter().enumerate() {
            if pt_in_rect(r, x, y) {
                let bw = self.s(26);
                if (r.right - r.left) >= self.s(80) {
                    let close_left = r.right - bw;
                    let cx = (close_left + r.right) / 2;
                    let cy = (r.top + r.bottom) / 2;
                    let rad = self.s(14) / 2;
                    let dx = x - cx;
                    let dy = y - cy;
                    if dx * dx + dy * dy <= rad * rad {
                        return HitTarget::TaskClose(i);
                    }
                }
                return HitTarget::Task(i);
            }
        }
        HitTarget::None
    }

    fn fill_rect(&mut self, r: &RECT, color: Rgb) {
        if self.bits.is_null() {
            return;
        }
        let px = color.bgra();
        let x0 = r.left.max(0);
        let y0 = r.top.max(0);
        let x1 = r.right.min(self.width);
        let y1 = r.bottom.min(self.height);
        unsafe {
            for y in y0..y1 {
                let row = self.bits.add((y * self.width) as usize);
                for x in x0..x1 {
                    *row.add(x as usize) = px;
                }
            }
        }
    }

    fn draw_dot(&mut self, cx: f32, cy: f32, radius: f32, color: Rgb) {
        if self.bits.is_null() {
            return;
        }
        let x0 = (cx - radius - 1.5).floor() as i32;
        let x1 = (cx + radius + 1.5).ceil() as i32;
        let y0 = (cy - radius - 1.5).floor() as i32;
        let y1 = (cy + radius + 1.5).ceil() as i32;
        let cr = color.r as f32;
        let cg = color.g as f32;
        let cb = color.b as f32;
        unsafe {
            for y in y0.max(0)..y1.min(self.height) {
                let py = y as f32 + 0.5 - cy;
                let row = self.bits.add((y * self.width) as usize);
                for x in x0.max(0)..x1.min(self.width) {
                    let px = x as f32 + 0.5 - cx;
                    let d = (px * px + py * py).sqrt() - radius;
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let dst = *row.add(x as usize);
                    if cov >= 0.999 {
                        *row.add(x as usize) = color.bgra();
                    } else {
                        let dr = ((dst >> 16) & 0xFF) as f32;
                        let dg = ((dst >> 8) & 0xFF) as f32;
                        let db = (dst & 0xFF) as f32;
                        let r = (dr + (cr - dr) * cov).round() as u32;
                        let g = (dg + (cg - dg) * cov).round() as u32;
                        let b = (db + (cb - db) * cov).round() as u32;
                        *row.add(x as usize) = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                    }
                }
            }
        }
    }

    fn draw_close_x(&mut self, cx: f32, cy: f32, half: f32, color: Rgb) {
        if self.bits.is_null() {
            return;
        }
        let thickness = (0.72 * self.dpi).max(0.65);
        let x0 = (cx - half - thickness - 1.5).floor() as i32;
        let x1 = (cx + half + thickness + 1.5).ceil() as i32;
        let y0 = (cy - half - thickness - 1.5).floor() as i32;
        let y1 = (cy + half + thickness + 1.5).ceil() as i32;
        let cr = color.r as f32;
        let cg = color.g as f32;
        let cb = color.b as f32;
        unsafe {
            for y in y0.max(0)..y1.min(self.height) {
                let py = y as f32 + 0.5 - cy;
                let row = self.bits.add((y * self.width) as usize);
                for x in x0.max(0)..x1.min(self.width) {
                    let px = x as f32 + 0.5 - cx;
                    // Distance to diagonal y = x and y = -x clipped to square [-half, half]
                    let t1 = ((px + py) * 0.5).clamp(-half, half);
                    let d1 = ((px - t1).powi(2) + (py - t1).powi(2)).sqrt() - thickness;
                    let t2 = ((px - py) * 0.5).clamp(-half, half);
                    let d2 = ((px - t2).powi(2) + (py + t2).powi(2)).sqrt() - thickness;
                    let d = d1.min(d2);
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let dst = *row.add(x as usize);
                    if cov >= 0.999 {
                        *row.add(x as usize) = color.bgra();
                    } else {
                        let dr = ((dst >> 16) & 0xFF) as f32;
                        let dg = ((dst >> 8) & 0xFF) as f32;
                        let db = (dst & 0xFF) as f32;
                        let inv = 1.0 - cov;
                        let nr = (cr * cov + dr * inv).round() as u32;
                        let ng = (cg * cov + dg * inv).round() as u32;
                        let nb = (cb * cov + db * inv).round() as u32;
                        *row.add(x as usize) = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
                    }
                }
            }
        }
    }

    fn draw_win10_logo(&mut self, r: &RECT, color: Rgb) {
        if self.bits.is_null() {
            return;
        }
        let cx = (r.left + r.right) as f32 * 0.5;
        let cy = (r.top + r.bottom) as f32 * 0.5;
        let sz = self.s(18) as f32; // overall logo width/height
        let x0 = cx - sz * 0.5;
        let x1 = cx + sz * 0.5;
        let gap = (sz * 0.09).max(1.5);
        let split_x = x0 + sz * 0.42;

        // Perspective top/bottom edges (narrower on left, taller on right)
        let top_y = |x: f32| {
            let t = ((x - x0) / sz).clamp(0.0, 1.0);
            (cy - sz * 0.34) - t * (sz * 0.14)
        };
        let bot_y = |x: f32| {
            let t = ((x - x0) / sz).clamp(0.0, 1.0);
            (cy + sz * 0.34) + t * (sz * 0.14)
        };

        let ix0 = x0.floor() as i32 - 1;
        let ix1 = x1.ceil() as i32 + 1;
        let iy0 = (cy - sz * 0.6).floor() as i32;
        let iy1 = (cy + sz * 0.6).ceil() as i32;

        let cr = color.r as f32;
        let cg = color.g as f32;
        let cb = color.b as f32;

        unsafe {
            for y in iy0.max(0)..iy1.min(self.height) {
                let py = y as f32 + 0.5;
                let row = self.bits.add((y * self.width) as usize);
                for x in ix0.max(0)..ix1.min(self.width) {
                    let px = x as f32 + 0.5;
                    if px < x0 || px > x1 {
                        continue;
                    }
                    // Vertical gap between left & right panes
                    if (px - split_x).abs() < gap * 0.5 {
                        continue;
                    }
                    // Horizontal gap at midline
                    if (py - cy).abs() < gap * 0.5 {
                        continue;
                    }
                    let ty = top_y(px);
                    let by = bot_y(px);
                    let d_top = py - ty;
                    let d_bot = by - py;
                    let d_left = px - x0;
                    let d_right = x1 - px;
                    let dist = d_top.min(d_bot).min(d_left).min(d_right);
                    let cov = (dist + 0.5).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let dst = *row.add(x as usize);
                    if cov >= 0.999 {
                        *row.add(x as usize) = color.bgra();
                    } else {
                        let dr = ((dst >> 16) & 0xFF) as f32;
                        let dg = ((dst >> 8) & 0xFF) as f32;
                        let db = (dst & 0xFF) as f32;
                        let inv = 1.0 - cov;
                        let nr = (cr * cov + dr * inv).round() as u32;
                        let ng = (cg * cov + dg * inv).round() as u32;
                        let nb = (cb * cov + db * inv).round() as u32;
                        *row.add(x as usize) = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
                    }
                }
            }
        }
    }

    fn fill_rounded_rect(&mut self, r: &RECT, radius: f32, color: Rgb) {
        if self.bits.is_null() {
            return;
        }
        let x0 = r.left.max(0);
        let y0 = r.top.max(0);
        let x1 = r.right.min(self.width);
        let y1 = r.bottom.min(self.height);
        let cx = (r.left + r.right) as f32 * 0.5;
        let cy = (r.top + r.bottom) as f32 * 0.5;
        let hx = (r.right - r.left) as f32 * 0.5;
        let hy = (r.bottom - r.top) as f32 * 0.5;
        let rad = radius.min(hx).min(hy).max(0.0);
        let cr = color.r as f32;
        let cg = color.g as f32;
        let cb = color.b as f32;

        unsafe {
            for y in y0..y1 {
                let py = y as f32 + 0.5;
                let dy = (py - cy).abs() - (hy - rad);
                let row = self.bits.add((y * self.width) as usize);
                for x in x0..x1 {
                    let px = x as f32 + 0.5;
                    let dx = (px - cx).abs() - (hx - rad);
                    let dist = if dx > 0.0 && dy > 0.0 {
                        (dx * dx + dy * dy).sqrt() - rad
                    } else {
                        dx.max(dy) - rad
                    };
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let dst = *row.add(x as usize);
                    if cov >= 0.999 {
                        *row.add(x as usize) = color.bgra();
                    } else {
                        let dr = ((dst >> 16) & 0xFF) as f32;
                        let dg = ((dst >> 8) & 0xFF) as f32;
                        let db = (dst & 0xFF) as f32;
                        let inv = 1.0 - cov;
                        let nr = (cr * cov + dr * inv).round() as u32;
                        let ng = (cg * cov + dg * inv).round() as u32;
                        let nb = (cb * cov + db * inv).round() as u32;
                        *row.add(x as usize) = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
                    }
                }
            }
        }
    }

    fn paint(&mut self, hdc: HDC) {
        // Background
        let full = RECT { left: 0, top: 0, right: self.width, bottom: self.height };
        self.fill_rect(&full, bg_color());

        // Border line (bottom when anchored top, top when anchored bottom)
        let border_rect = if self.bottom {
            RECT { left: 0, top: 0, right: self.width, bottom: 1 }
        } else {
            RECT { left: 0, top: self.height - 1, right: self.width, bottom: self.height }
        };
        self.fill_rect(&border_rect, border_color());

        let r_btn = 0.0f32;
        let _ = self.chevron_rect;

        // Start button (clean flat Win10 perspective logo â€” matching tab item_bg() fill)
        let sr = self.start_rect;
        let start_bg = if self.hover == HitTarget::Start { item_hover() } else { item_bg() };
        self.fill_rounded_rect(&sr, r_btn, start_bg);
        let win_color = if self.hover == HitTarget::Start { accent_color() } else { Rgb::new(255, 255, 255) };
        self.draw_win10_logo(&sr, win_color);

        // Workspace pills (1..4)
        for i in 0..WS_COUNT {
            let wr = self.ws_rects[i];
            let is_cur = i == self.current_ws;
            let has_win = self.ws_has_windows(i);
            let is_hover = self.hover == HitTarget::Workspace(i);
            let bg = if is_cur {
                accent_color()
            } else if is_hover {
                item_active()
            } else if has_win {
                item_hover()
            } else {
                item_bg()
            };
            self.fill_rounded_rect(&wr, r_btn, bg);
            if !is_cur && has_win {
                let dot_w = self.s(8);
                let dot_h = 2;
                let dl = wr.left + ((wr.right - wr.left) - dot_w) / 2;
                let dot = RECT {
                    left: dl,
                    top: wr.bottom - dot_h - self.s(2),
                    right: dl + dot_w,
                    bottom: wr.bottom - self.s(2),
                };
                self.fill_rounded_rect(&dot, 1.0, accent_soft());
            }
        }

        // Task buttons (draw non-dragged first, then dragged tab floating on top)
        let count = self.tasks.len().min(self.task_rects.len());
        let dragged = self.drag_idx;
        for i in 0..count {
            if dragged == Some(i) {
                continue;
            }
            let r = self.task_rects[i];
            let active = self.tasks[i].active;
            let hovered = matches!(
                self.hover,
                HitTarget::Task(j) | HitTarget::TaskClose(j) if j == i
            );
            let bg = if active {
                item_active()
            } else if hovered {
                item_hover()
            } else {
                item_bg()
            };
            self.fill_rounded_rect(&r, r_btn, bg);
            if active || !self.tasks[i].minimized {
                let ind_w = if active { self.s(22) } else { self.s(10) };
                let ind_h = self.s(2).max(2);
                let ind_left = r.left + ((r.right - r.left) - ind_w) / 2;
                let ind = RECT {
                    left: ind_left,
                    top: r.bottom - ind_h - self.s(2),
                    right: ind_left + ind_w,
                    bottom: r.bottom - self.s(2),
                };
                self.fill_rounded_rect(&ind, 1.0, if active { accent_color() } else { accent_soft() });
            }
        }
        // Floating dragged tab background (flat style matching the rest of the bar â€” no harsh border)
        if let Some(di) = dragged {
            if di < count {
                let base = self.task_rects[di];
                let w = base.right - base.left;
                let left = if self.drag_moved {
                    (self.drag_cur_x - self.drag_grab_off).clamp(0, (self.width - w).max(0))
                } else {
                    base.left
                };
                let dr = RECT { left, top: base.top, right: left + w, bottom: base.bottom };
                self.fill_rect(&dr, item_active());
                let ind_w = self.s(22);
                let ind_h = self.s(2).max(2);
                let ind_left = dr.left + (w - ind_w) / 2;
                let ind = RECT { left: ind_left, top: dr.bottom - ind_h, right: ind_left + ind_w, bottom: dr.bottom };
                self.fill_rect(&ind, accent_color());
            }
        }

        unsafe {
            SetBkMode(self.mem_dc, TRANSPARENT);
            SelectObject(self.mem_dc, self.font_bold);

            // Workspace numbers
            for i in 0..WS_COUNT {
                let mut wr = self.ws_rects[i];
                let is_cur = i == self.current_ws;
                let has_win = self.ws_has_windows(i);
                SetTextColor(
                    self.mem_dc,
                    if is_cur {
                        bg_color().colorref()
                    } else if has_win {
                        text_primary().colorref()
                    } else {
                        text_secondary().colorref()
                    },
                );
                let num = wide(&(i + 1).to_string());
                DrawTextW(
                    self.mem_dc,
                    num.as_ptr(),
                    -1,
                    &mut wr,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }

            // Tasks icons + titles
            SelectObject(self.mem_dc, self.font_main);
            let icon_sz = self.s(16);
            for i in 0..count {
                let r = if dragged == Some(i) {
                    let base = self.task_rects[i];
                    let w = base.right - base.left;
                    let left = if self.drag_moved {
                    (self.drag_cur_x - self.drag_grab_off).clamp(0, (self.width - w).max(0))
                } else {
                    base.left
                };
                    RECT { left, top: base.top, right: left + w, bottom: base.bottom }
                } else {
                    self.task_rects[i]
                };
                let task = &self.tasks[i];
                let mut tx_left = r.left + self.s(10);
                if !task.icon.is_null() {
                    let iy = r.top + (r.bottom - r.top - icon_sz) / 2;
                    DrawIconEx(
                        self.mem_dc,
                        tx_left,
                        iy,
                        task.icon,
                        icon_sz,
                        icon_sz,
                        0,
                        std::ptr::null_mut(),
                        DI_NORMAL,
                    );
                    tx_left += icon_sz + self.s(8);
                }
                SetTextColor(
                    self.mem_dc,
                    if task.active { text_primary().colorref() } else { text_secondary().colorref() },
                );
                let bw = self.s(26);
                let show_close = (r.right - r.left) >= self.s(80);
                let text_right = if show_close { r.right - bw - self.s(2) } else { r.right - self.s(8) };
                let mut tr = RECT {
                    left: tx_left,
                    top: r.top,
                    right: text_right,
                    bottom: r.bottom - self.s(1),
                };
                if tr.right > tr.left {
                    let w = wide(&task.title);
                    DrawTextW(
                        self.mem_dc,
                        w.as_ptr(),
                        -1,
                        &mut tr,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
                if show_close {
                    let close_r = RECT { left: r.right - bw, top: r.top, right: r.right, bottom: r.bottom };
                    if self.hover == HitTarget::TaskClose(i) {
                        // Draw small circular close highlight centered on the Ã—
                        let dia = self.s(14);
                        let cx = (close_r.left + close_r.right) / 2;
                        let cy = (close_r.top + close_r.bottom) / 2;
                        let circle_r = RECT {
                            left: cx - dia / 2,
                            top: cy - dia / 2,
                            right: cx - dia / 2 + dia,
                            bottom: cy - dia / 2 + dia,
                        };
                        self.fill_rounded_rect(&circle_r, dia as f32 * 0.5, close_hover());
                    }
                    let x_col = if self.hover == HitTarget::TaskClose(i) { text_primary() } else { text_secondary() };
                    let cx = (close_r.left + close_r.right) as f32 * 0.5;
                    let cy = (close_r.top + close_r.bottom) as f32 * 0.5;
                    self.draw_close_x(cx, cy, 2.6 * self.dpi, x_col);
                    SelectObject(self.mem_dc, self.font_main);
                }
            }

            // Right tray (layered native Windows Segoe MDL2 Assets glyphs, matching stock taskbar):
            // ^  [Battery]  [Wi-Fi]  [Volume]  ENG  5:18 PM  [ActionCenter]  Ã—
            let white = Rgb::new(255, 255, 255).colorref();
            let dim = Rgb::new(112, 100, 110).colorref();
            let draw_glyph = |dc: HDC, r: &mut RECT, ch: &str, col: COLORREF| {
                SetTextColor(dc, col);
                let gw = wide(ch);
                DrawTextW(dc, gw.as_ptr(), -1, r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            };

            // Hover highlights for right tray items (flat Win10 style)
            for (target, r) in [
                (HitTarget::Chevron, self.chevron_rect),
                (HitTarget::Mic, self.mic_rect),
                (HitTarget::Battery, self.bat_rect),
                (HitTarget::Wifi, self.wifi_rect),
                (HitTarget::Bluetooth, self.bt_rect),
                (HitTarget::Nfc, self.nfc_rect),
                (HitTarget::Volume, self.vol_rect),
                (HitTarget::Lang, self.lang_rect),
                (HitTarget::Clock, self.clock_rect),
                (HitTarget::ActionCenter, self.ac_rect),
            ] {
                if self.hover == target {
                    self.fill_rect(&r, item_hover());
                }
            }

            // Action Center icon (right of clock) + notification count badge
            SelectObject(self.mem_dc, self.font_icons);
            let mut ac_r = self.ac_rect;
            draw_glyph(self.mem_dc, &mut ac_r, "\u{E91C}", white);
            let ncount = notif::fetch_notifications().len();
            if ncount > 0 {
                // Smooth anti-aliased round accent dot in top-right corner
                let cx = ac_r.right as f32 - 7.5 * self.dpi;
                let cy = ac_r.top as f32 + 8.5 * self.dpi;
                let r = 2.6 * self.dpi;
                self.draw_dot(cx, cy, r, accent_color());
            }

            // Clock
            let mut dt_r = self.clock_rect;
            SelectObject(self.mem_dc, self.font_main);
            SetTextColor(self.mem_dc, white);
            let dtw = wide(&self.clock);
            DrawTextW(
                self.mem_dc,
                dtw.as_ptr(),
                -1,
                &mut dt_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Language (ENG/UKR/RUS)
            let mut lang_r = self.lang_rect;
            SelectObject(self.mem_dc, self.font_main);
            SetTextColor(self.mem_dc, white);
            let lw = wide(self.lang);
            DrawTextW(
                self.mem_dc,
                lw.as_ptr(),
                -1,
                &mut lang_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Native layered MDL2 glyphs: Volume, Wi-Fi, Battery, Chevron v
            SelectObject(self.mem_dc, self.font_icons);

            // Volume (native dynamic MDL2 glyph: mute / 1 / 2 / 3 bars)
            let mut vr = self.vol_rect;
            if self.vol_muted || self.vol_pct == 0 {
                draw_glyph(self.mem_dc, &mut vr, "\u{E74F}", white);
            } else {
                let active_glyph = if self.vol_pct <= 33 {
                    "\u{E993}"
                } else if self.vol_pct <= 66 {
                    "\u{E994}"
                } else {
                    "\u{E995}"
                };
                draw_glyph(self.mem_dc, &mut vr, "\u{E995}", dim);
                draw_glyph(self.mem_dc, &mut vr, active_glyph, white);
            }

            // Bluetooth icon (white when ON, dim when OFF)
            let mut btr = self.bt_rect;
            let bt_snap = bluetooth::get_bluetooth_snapshot();
            draw_glyph(self.mem_dc, &mut btr, "\u{E702}", if bt_snap.on { white } else { dim });

            // NFC Drop toggle icon (opt-in via config.ini: nfc = true)
            if self.nfc_enabled {
                let mut nfcr = self.nfc_rect;
                let nfc_col = if self.nfc_active { Rgb::new(10, 132, 255).colorref() } else { dim };
                draw_glyph(self.mem_dc, &mut nfcr, "\u{E72D}", nfc_col);
            }

            // Network icon: Ethernet/LAN glyph when LAN is connected, else Wi-Fi signal bars
            let mut wr = self.wifi_rect;
            wr.bottom -= self.s(3);
            let wifi_snap = wifi::get_wifi_snapshot();
            if wifi_snap.lan_connected {
                draw_glyph(self.mem_dc, &mut wr, "\u{E839}", white);
            } else {
                draw_glyph(self.mem_dc, &mut wr, "\u{E701}", dim);
                if let Some(conn) = wifi_snap.nets.iter().find(|n| n.connected) {
                    let pct: u32 = conn.signal.trim().trim_end_matches('%').parse().unwrap_or(100);
                    let active_glyph = if pct >= 75 {
                        "\u{E701}"
                    } else if pct >= 50 {
                        "\u{E874}"
                    } else if pct >= 25 {
                        "\u{E873}"
                    } else {
                        "\u{E872}"
                    };
                    draw_glyph(self.mem_dc, &mut wr, active_glyph, white);
                }
            }

            // Battery (native charging glyph)
            let bat_ch = if self.battery_charging {
                if self.battery_pct >= 95 { "\u{EBB5}" } else { "\u{E83E}" }
            } else if self.battery_pct >= 95 {
                "\u{E83F}"
            } else if self.battery_pct >= 75 {
                "\u{E859}"
            } else if self.battery_pct >= 50 {
                "\u{E855}"
            } else {
                "\u{E852}"
            };
            SelectObject(self.mem_dc, self.font_bat);
            let mut br = self.bat_rect;
            br.bottom -= self.s(2);
            draw_glyph(self.mem_dc, &mut br, bat_ch, white);
            SelectObject(self.mem_dc, self.font_icons);

            // Active microphone indicator (shown only when an app is recording)
            if self.mic_in_use {
                let mut mr = self.mic_rect;
                draw_glyph(self.mem_dc, &mut mr, "\u{E720}", white);
            }

            // Tray chevron v (smaller font_chev, opens downward since bar is anchored at top)
            SelectObject(self.mem_dc, self.font_chev);
            let mut ch_r = self.chevron_rect;
            ch_r.top += self.s(1);
            draw_glyph(self.mem_dc, &mut ch_r, if self.bottom { "\u{E70E}" } else { "\u{E70D}" }, white);
            SelectObject(self.mem_dc, self.font_icons);

            // Pinned tray icons (left of chevron)
            let p_ico_sz = self.s(16);
            for i in 0..self.pinned_tray_rects.len() {
                let (r, icon) = (self.pinned_tray_rects[i].0, self.pinned_tray_rects[i].1.icon);
                if self.hover == HitTarget::PinnedTray(i) {
                    self.fill_rect(&r, item_hover());
                }
                if !icon.is_null() {
                    let ix = r.left + (r.right - r.left - p_ico_sz) / 2;
                    let iy = r.top + (r.bottom - r.top - p_ico_sz) / 2;
                    DrawIconEx(self.mem_dc, ix, iy, icon, p_ico_sz, p_ico_sz, 0, std::ptr::null_mut(), DI_NORMAL);
                }
            }

            BitBlt(hdc, 0, 0, self.width, self.height, self.mem_dc, 0, 0, SRCCOPY);
        }
    }

    fn cleanup(&mut self) {
        unsafe {
            if !self.mem_dc.is_null() {
                if !self.old_bmp.is_null() {
                    SelectObject(self.mem_dc, self.old_bmp);
                }
                if !self.mem_bmp.is_null() {
                    DeleteObject(self.mem_bmp);
                }
                DeleteDC(self.mem_dc);
            }
            if !self.font_main.is_null() {
                DeleteObject(self.font_main);
            }
            if !self.font_bold.is_null() {
                DeleteObject(self.font_bold);
            }
            if !self.font_small.is_null() {
                DeleteObject(self.font_small);
            }
            if !self.font_icons.is_null() {
                DeleteObject(self.font_icons);
            }
            if !self.font_bat.is_null() {
                DeleteObject(self.font_bat);
            }
            if !self.font_chev.is_null() {
                DeleteObject(self.font_chev);
            }
        }
    }
}

fn pt_in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn shell_open(target: &str) {
    let op = wide("open");
    let t = wide(target);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            t.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOW,
        );
    }
}

fn start_brightness_watcher(target_hwnd: usize) {
    #[repr(C)]
    struct DisplayBrightness {
        display_policy: u8,
        ac_brightness: u8,
        dc_brightness: u8,
    }
    extern "system" {
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *mut c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: HANDLE,
        ) -> HANDLE;
        fn DeviceIoControl(
            h_device: HANDLE,
            dw_io_control_code: u32,
            lp_in_buffer: *mut c_void,
            n_in_buffer_size: u32,
            lp_out_buffer: *mut c_void,
            n_out_buffer_size: u32,
            lp_bytes_returned: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> BOOL;
    }
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;
    const INVALID_HANDLE: HANDLE = (-1isize) as HANDLE;

    std::thread::spawn(move || {
        let path = wide("\\\\.\\LCD");
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h.is_null() || h == INVALID_HANDLE {
            return;
        }
        let mut last: Option<u8> = None;
        loop {
            let mut db = DisplayBrightness {
                display_policy: 0,
                ac_brightness: 0,
                dc_brightness: 0,
            };
            let mut ret: u32 = 0;
            let ok = unsafe {
                DeviceIoControl(
                    h,
                    IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
                    std::ptr::null_mut(),
                    0,
                    &mut db as *mut _ as *mut c_void,
                    std::mem::size_of::<DisplayBrightness>() as u32,
                    &mut ret,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 {
                // ucDisplayPolicy == 1 -> AC, 2 -> DC; otherwise pick whichever matches current power
                let pct = if db.display_policy == 2 {
                    db.dc_brightness
                } else {
                    db.ac_brightness
                }
                .min(100);
                if let Some(prev) = last {
                    if prev != pct {
                        unsafe {
                            PostMessageW(target_hwnd as HWND, WM_BRIGHTNESS_CHANGED, pct as WPARAM, 0);
                        }
                    }
                }
                last = Some(pct);
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

fn read_config_value(key: &str) -> Option<String> {
    let path = std::env::var_os("USERPROFILE")
        .map(|p| std::path::PathBuf::from(p).join(".config").join("minishell").join("config.ini"))?;
    let content = std::fs::read_to_string(path).ok()?;
    for raw in content.lines() {
        let line = raw.split('#').next().unwrap_or("").split(';').next().unwrap_or("").trim();
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                let val = v.trim().trim_matches('"');
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn resolve_file_manager() -> String {
    if let Some(cfg) = read_config_value("file_manager") {
        if std::path::Path::new(&cfg).exists() {
            return cfg;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sib = dir.join("rustyfiles.exe");
            if sib.exists() {
                return sib.to_string_lossy().into_owned();
            }
        }
    }
    "explorer.exe".to_string()
}

fn resolve_spotlight_exe() -> Option<String> {
    if let Some(cfg) = read_config_value("spotlight") {
        if std::path::Path::new(&cfg).exists() {
            return Some(cfg);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sib = dir.join("mini-spotlight.exe");
            if sib.exists() {
                return Some(sib.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn open_mini_spotlight() {
    // Direct registered message â€” zero synthetic Alt+Space, zero system menu conflicts.
    static MSG_ID: std::sync::OnceLock<UINT> = std::sync::OnceLock::new();
    let msg = *MSG_ID.get_or_init(|| unsafe {
        RegisterWindowMessageW(wide("MiniSpotlightToggle").as_ptr())
    });
    if msg != 0 {
        unsafe {
            PostMessageW(0xFFFF as HWND, msg, 0, 0);
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
            let hdc = BeginPaint(hwnd, &mut ps);
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.paint(hdc);
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_REFRESH {
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.refresh();
                    }
                });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (loword(lparam) as i16) as i32;
            let y = (hiword(lparam) as i16) as i32;
            let started_drag = STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if let HitTarget::Task(i) = st.hit_test(x, y) {
                        st.drag_idx = Some(i);
                        st.drag_start_x = x;
                        st.drag_cur_x = x;
                        st.drag_grab_off = st.task_rects.get(i).map(|r| x - r.left).unwrap_or(0);
                        st.drag_moved = false;
                        return true;
                    } else {
                        st.drag_idx = None;
                        st.drag_moved = false;
                    }
                }
                false
            });
            if started_drag {
                SetCapture(hwnd);
            }
            InvalidateRect(hwnd, std::ptr::null(), FALSE);
            0
        }
        WM_MOUSEMOVE => {
            let x = (loword(lparam) as i16) as i32;
            let y = (hiword(lparam) as i16) as i32;
            let changed = STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if !st.tracking_mouse {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as DWORD,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut tme);
                        st.tracking_mouse = true;
                    }
                    // Handle drag-and-drop tab reordering (smooth floating tab follows cursor)
                    if let Some(from) = st.drag_idx {
                        st.drag_cur_x = x;
                        if (x - st.drag_start_x).abs() > st.s(6) || st.drag_moved {
                            st.drag_moved = true;
                            for (to, r) in st.task_rects.iter().enumerate() {
                                if x >= r.left && x < r.right && to != from {
                                    let cur = st.current_ws;
                                    if from < st.tasks.len() && to < st.tasks.len() {
                                        let h_from = st.tasks[from].hwnd as usize;
                                        let h_to = st.tasks[to].hwnd as usize;
                                        if let (Some(pf), Some(pt)) = (
                                            st.ws_order[cur].iter().position(|&h| h == h_from),
                                            st.ws_order[cur].iter().position(|&h| h == h_to),
                                        ) {
                                            st.ws_order[cur].swap(pf, pt);
                                        }
                                        st.tasks.swap(from, to);
                                        st.drag_idx = Some(to);
                                        st.hover = HitTarget::Task(to);
                                        break;
                                    }
                                }
                            }
                            return true;
                        }
                    }
                    let target = st.hit_test(x, y);
                    if target != st.hover {
                        st.hover = target;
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
        WM_MOUSELEAVE => {
            let changed = STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.tracking_mouse = false;
                    if st.drag_idx.is_none() {
                        st.hover = HitTarget::None;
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
        WM_CAPTURECHANGED => {
            let changed = STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if st.drag_idx.is_some() || st.drag_moved {
                        st.drag_idx = None;
                        st.drag_moved = false;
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
        WM_OPEN_SPOTLIGHT => {
            open_mini_spotlight();
            0
        }
        WM_ALTTAB_STEP => {
            let reverse = wparam != 0;
            let (items, dpi) = STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    let list: Vec<switcher::SwitchItem> = st.tasks.iter()
                        .map(|t| switcher::SwitchItem { hwnd: t.hwnd, title: t.title.clone(), icon: t.icon })
                        .collect();
                    (list, st.dpi)
                } else {
                    (Vec::new(), 1.0)
                }
            });
            switcher::show_or_cycle(items, GetForegroundWindow(), reverse, dpi);
            0
        }
        WM_ALTTAB_CANCEL => {
            switcher::cancel();
            0
        }
        WM_ALTTAB_COMMIT => {
            if switcher::is_open() {
                if let Some(target) = switcher::commit() {
                    STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.soft_restore(target);
                            let cur = st.current_ws;
                            st.ws_last_active[cur] = target;
                            for t in &mut st.tasks {
                                t.active = t.hwnd == target;
                                if t.hwnd == target { t.minimized = false; }
                            }
                        }
                    });
                    InvalidateRect(hwnd, std::ptr::null(), FALSE);
                }
            }
            0
        }
        WM_INPUT if msg == touchpad::wm_input_msg() => {
            if let Some(g) = touchpad::handle_input(lparam) {
                match g {
                    touchpad::TouchGesture::ThreeUp => {
                        STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.toggle_show_desktop(); } });
                    }
                    touchpad::TouchGesture::ThreeDown => {
                        let fg = GetForegroundWindow();
                        if !fg.is_null() && fg != hwnd && IsIconic(fg) == FALSE {
                            ShowWindow(fg, SW_MINIMIZE);
                        }
                    }
                    touchpad::TouchGesture::ThreeLeft => {
                        STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.focus_relative_tab(-1); } });
                    }
                    touchpad::TouchGesture::ThreeRight => {
                        STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.focus_relative_tab(1); } });
                    }
                    touchpad::TouchGesture::FourLeft => {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                let target = (st.current_ws as isize - 1).rem_euclid(WS_COUNT as isize) as usize;
                                st.switch_workspace(target);
                            }
                        });
                    }
                    touchpad::TouchGesture::FourRight => {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                let target = (st.current_ws as isize + 1).rem_euclid(WS_COUNT as isize) as usize;
                                st.switch_workspace(target);
                            }
                        });
                    }
                    touchpad::TouchGesture::FourUp => {
                        if switcher::is_open() {
                            if let Some(target) = switcher::commit() {
                                STATE.with(|c| {
                                    if let Some(st) = c.borrow_mut().as_mut() {
                                        st.soft_restore(target);
                                        let cur = st.current_ws;
                                        st.ws_last_active[cur] = target;
                                        for t in &mut st.tasks {
                                            t.active = t.hwnd == target;
                                            if t.hwnd == target { t.minimized = false; }
                                        }
                                    }
                                });
                            }
                        } else {
                            let (items, dpi) = STATE.with(|c| {
                                if let Some(st) = c.borrow().as_ref() {
                                    let list: Vec<switcher::SwitchItem> = st.tasks.iter()
                                        .map(|t| switcher::SwitchItem { hwnd: t.hwnd, title: t.title.clone(), icon: t.icon })
                                        .collect();
                                    (list, st.dpi)
                                } else {
                                    (Vec::new(), 1.0)
                                }
                            });
                            switcher::show_or_cycle(items, GetForegroundWindow(), false, dpi);
                        }
                    }
                    touchpad::TouchGesture::FourDown => {
                        switcher::cancel();
                    }
                }
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            }
            0
        }
        WM_BRIGHTNESS_CHANGED => {
            let pct = (wparam as u8).min(100);
            let dpi = STATE.with(|c| c.borrow().as_ref().map(|s| s.dpi).unwrap_or(1.0));
            flyout::show_brightness_osd(pct, dpi, hwnd);
            0
        }
        WM_HOTKEY => {
            let id = wparam as i32;
            if id == HK_SNIP {
                let op = wide("open");
                let exe = wide("snippingtool.exe");
                let args = wide("/clip");
                ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), exe.as_ptr(), args.as_ptr(), std::ptr::null(), SW_SHOW);
            } else if id == HK_FILE_MGR {
                shell_open(&resolve_file_manager());
            } else if id == HK_SHOW_DESKTOP {
                STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.toggle_show_desktop(); } });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_VOL_UP {
                let (pct, _) = audio::get_volume();
                let next = pct.saturating_add(2).min(100);
                audio::set_volume(next);
                let dpi = STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() { st.vol_pct = next; st.vol_muted = false; st.dpi } else { 1.0 }
                });
                flyout::show_volume_osd(next, false, dpi, hwnd);
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_VOL_DOWN {
                let (pct, _) = audio::get_volume();
                let next = pct.saturating_sub(2);
                audio::set_volume(next);
                let dpi = STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() { st.vol_pct = next; st.vol_muted = false; st.dpi } else { 1.0 }
                });
                flyout::show_volume_osd(next, false, dpi, hwnd);
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_VOL_MUTE {
                let muted = audio::toggle_mute();
                let (pct, dpi) = STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() { st.vol_muted = muted; (st.vol_pct, st.dpi) } else { (0, 1.0) }
                });
                flyout::show_volume_osd(pct, muted, dpi, hwnd);
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_TAB_PREV {
                STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.focus_relative_tab(-1); } });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_TAB_NEXT {
                STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.focus_relative_tab(1); } });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_TAB_MOVE_L {
                STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.move_active_tab_order(-1); } });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_TAB_MOVE_R {
                STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.move_active_tab_order(1); } });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_WS_PREV {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        let target = (st.current_ws as isize - 1).rem_euclid(WS_COUNT as isize) as usize;
                        st.switch_workspace(target);
                    }
                });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_WS_NEXT {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        let target = (st.current_ws as isize + 1).rem_euclid(WS_COUNT as isize) as usize;
                        st.switch_workspace(target);
                    }
                });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_WS_MOVE_PREV {
                STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.move_active_to_workspace_follow(-1); } });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if id == HK_WS_MOVE_NEXT {
                STATE.with(|c| { if let Some(st) = c.borrow_mut().as_mut() { st.move_active_to_workspace_follow(1); } });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if (HK_WS_BASE..HK_WS_BASE + WS_COUNT as i32).contains(&id) {
                let ws = (id - HK_WS_BASE) as usize;
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.switch_workspace(ws);
                    }
                });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            } else if (HK_MOVE_BASE..HK_MOVE_BASE + WS_COUNT as i32).contains(&id) {
                let ws = (id - HK_MOVE_BASE) as usize;
                STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.move_active_to_workspace(ws);
                    }
                });
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
            }
            0
        }
        WM_RBUTTONUP => {
            let x = loword(lparam) as i32;
            let y = hiword(lparam) as i32;
            let target = STATE.with(|c| {
                c.borrow().as_ref().map(|st| st.hit_test(x, y)).unwrap_or(HitTarget::None)
            });
            match target {
                HitTarget::Start => {
                    let info = STATE.with(|c| {
                        c.borrow().as_ref().map(|st| (st.start_rect.right + st.s(160), st.height, st.bottom, st.dpi))
                    });
                    if let Some((ar, h, bottom, dpi)) = info {
                        let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                        toggle_flyout(FlyoutKind::Power, ar, anchor_y, bottom, dpi, hwnd);
                    }
                }
                HitTarget::Nfc => {
                    use std::os::windows::process::CommandExt;
                    let fm = resolve_file_manager();
                    if !fm.eq_ignore_ascii_case("explorer.exe") {
                        let _ = std::process::Command::new(&fm)
                            .creation_flags(0x0800_0000)
                            .spawn();
                    } else {
                        #[repr(C)]
                        struct OPENFILENAMEW {
                            l_struct_size: u32,
                            hwnd_owner: HWND,
                            h_instance: *mut c_void,
                            lpstr_filter: *const u16,
                            lpstr_custom_filter: *mut u16,
                            n_max_cust_filter: u32,
                            n_filter_index: u32,
                            lpstr_file: *mut u16,
                            n_max_file: u32,
                            lpstr_file_title: *mut u16,
                            n_max_file_title: u32,
                            lpstr_initial_dir: *const u16,
                            lpstr_title: *const u16,
                            flags: u32,
                            n_file_offset: u16,
                            n_file_extension: u16,
                            lpstr_def_ext: *const u16,
                            l_cust_data: isize,
                            lpfn_hook: *const c_void,
                            lp_template_name: *const u16,
                            pv_reserved: *mut c_void,
                            dw_reserved: u32,
                            flags_ex: u32,
                        }
                        #[link(name = "comdlg32")]
                        extern "system" {
                            fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
                        }
                        let mut buf = vec![0u16; 1024];
                        let filter: Vec<u16> = "All Files\0*.*\0\0".encode_utf16().collect();
                        let title: Vec<u16> = "Send file via NFC Drop\0".encode_utf16().collect();
                        let mut ofn = OPENFILENAMEW {
                            l_struct_size: std::mem::size_of::<OPENFILENAMEW>() as u32,
                            hwnd_owner: hwnd,
                            h_instance: std::ptr::null_mut(),
                            lpstr_filter: filter.as_ptr(),
                            lpstr_custom_filter: std::ptr::null_mut(),
                            n_max_cust_filter: 0,
                            n_filter_index: 1,
                            lpstr_file: buf.as_mut_ptr(),
                            n_max_file: buf.len() as u32,
                            lpstr_file_title: std::ptr::null_mut(),
                            n_max_file_title: 0,
                            lpstr_initial_dir: std::ptr::null(),
                            lpstr_title: title.as_ptr(),
                            flags: 0x0000_0800 | 0x0000_1000 | 0x0008_0000,
                            n_file_offset: 0,
                            n_file_extension: 0,
                            lpstr_def_ext: std::ptr::null(),
                            l_cust_data: 0,
                            lpfn_hook: std::ptr::null(),
                            lp_template_name: std::ptr::null(),
                            pv_reserved: std::ptr::null_mut(),
                            dw_reserved: 0,
                            flags_ex: 0,
                        };
                        if GetOpenFileNameW(&mut ofn) != 0 {
                            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                            let picked = String::from_utf16_lossy(&buf[..end]);
                            let cli = r"C:\Users\kurizachi\.gemini\antigravity\scratch\ntag5-cli\target\release\ntag5-cli.exe";
                            let _ = std::process::Command::new("taskkill")
                                .args(["/F", "/IM", "ntag5-cli.exe"])
                                .creation_flags(0x0800_0000)
                                .output();
                            let _ = std::process::Command::new(cli)
                                .args(["share", &picked, "180"])
                                .creation_flags(0x0800_0000)
                                .spawn();
                            STATE.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.nfc_active = true;
                                }
                            });
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                        }
                    }
                }
                HitTarget::Volume => {
                    let muted = audio::toggle_mute();
                    let (pct, dpi) = STATE.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() { st.vol_muted = muted; (st.vol_pct, st.dpi) } else { (0, 1.0) }
                    });
                    flyout::show_volume_osd(pct, muted, dpi, hwnd);
                    InvalidateRect(hwnd, std::ptr::null(), FALSE);
                }
                _ => {}
            }
            0
        }
        WM_LBUTTONUP => {
            let (had_drag, was_drag) = STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    let hd = st.drag_idx.is_some();
                    let d = st.drag_moved;
                    st.drag_idx = None;
                    st.drag_moved = false;
                    return (hd, d);
                }
                (false, false)
            });
            if had_drag {
                ReleaseCapture();
            }
            if was_drag {
                InvalidateRect(hwnd, std::ptr::null(), FALSE);
                return 0;
            }
            let x = loword(lparam) as i32;
            let y = hiword(lparam) as i32;
            let action = STATE.with(|cell| {
                let borrow = cell.borrow();
                let st = borrow.as_ref()?;
                match st.hit_test(x, y) {
                    HitTarget::Task(i) | HitTarget::TaskClose(i) => {
                        let ht = st.hit_test(x, y);
                        st.tasks.get(i).map(|t| (ht, t.hwnd, t.active))
                    }
                    HitTarget::None => None,
                    other => Some((other, std::ptr::null_mut(), false)),
                }
            });
            if let Some((target, target_hwnd, was_active)) = action {
                match target {
                    HitTarget::Start => open_mini_spotlight(),
                    HitTarget::PinnedTray(i) => {
                        let item = STATE.with(|c| {
                            c.borrow().as_ref().and_then(|st| st.pinned_tray_rects.get(i).map(|(_, it)| it.clone()))
                        });
                        if let Some(it) = item {
                            tray::notify_tray_click(&it, false);
                        }
                    }
                    HitTarget::Chevron => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.chevron_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Tray, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                    HitTarget::Mic => shell_open("ms-settings:privacy-microphone"),
                    HitTarget::Battery => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.bat_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Battery, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                    HitTarget::Bluetooth => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.bt_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Bluetooth, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                    HitTarget::Nfc => {
                        use std::os::windows::process::CommandExt;
                        let cli = r"C:\Users\kurizachi\.gemini\antigravity\scratch\ntag5-cli\target\release\ntag5-cli.exe";
                        let mut active = false;
                        STATE.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.nfc_active = !st.nfc_active;
                                active = st.nfc_active;
                            }
                        });
                        if active {
                            let _ = std::process::Command::new(cli)
                                .args(["drop", "300"])
                                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                                .spawn();
                        } else {
                            let _ = std::process::Command::new("taskkill")
                                .args(["/F", "/IM", "ntag5-cli.exe"])
                                .creation_flags(0x0800_0000)
                                .spawn();
                        }
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    HitTarget::Wifi => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.wifi_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Wifi, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                HitTarget::Volume => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.vol_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Volume, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                    HitTarget::Lang => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.lang_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Language, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                    HitTarget::Clock => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.clock_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Calendar, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                    HitTarget::ActionCenter => {
                        let info = STATE.with(|c| {
                            c.borrow().as_ref().map(|st| (st.ac_rect.right, st.height, st.bottom, st.dpi))
                        });
                        if let Some((ar, h, bottom, dpi)) = info {
                            let anchor_y = if bottom { GetSystemMetrics(SM_CYSCREEN) - h } else { h };
                            toggle_flyout(FlyoutKind::Notifications, ar, anchor_y, bottom, dpi, hwnd);
                        }
                    }
                    HitTarget::Workspace(i) => {
                        STATE.with(|cell| {
                            if let Some(st) = cell.borrow_mut().as_mut() {
                                st.switch_workspace(i);
                            }
                        });
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                    }
                    HitTarget::TaskClose(_) => {
                        PostMessageW(target_hwnd, WM_CLOSE, 0, 0);
                        STATE.with(|cell| {
                            if let Some(st) = cell.borrow_mut().as_mut() { st.refresh(); }
                        });
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                    }
                    HitTarget::Task(_) => {
                        let is_soft_hidden = STATE.with(|c| c.borrow().as_ref().map(|st| st.hidden_windows.contains(&(target_hwnd as usize))).unwrap_or(false));
                        if is_soft_hidden || IsIconic(target_hwnd) != 0 {
                            STATE.with(|cell| {
                                if let Some(st) = cell.borrow_mut().as_mut() {
                                    st.soft_restore(target_hwnd);
                                    let cur = st.current_ws;
                                    st.ws_last_active[cur] = target_hwnd;
                                    for t in &mut st.tasks {
                                        t.active = t.hwnd == target_hwnd;
                                        if t.hwnd == target_hwnd { t.minimized = false; }
                                    }
                                }
                            });
                        } else if was_active {
                            STATE.with(|cell| {
                                if let Some(st) = cell.borrow_mut().as_mut() {
                                    st.soft_minimize(target_hwnd);
                                    st.refresh();
                                }
                            });
                        } else {
                            SetForegroundWindow(target_hwnd);
                            STATE.with(|cell| {
                                if let Some(st) = cell.borrow_mut().as_mut() {
                                    let cur = st.current_ws;
                                    st.ws_last_active[cur] = target_hwnd;
                                    for t in &mut st.tasks {
                                        t.active = t.hwnd == target_hwnd;
                                    }
                                }
                            });
                        }
                        InvalidateRect(hwnd, std::ptr::null(), FALSE);
                    }
                    HitTarget::None => {}
                }
            }
            0
        }
        WM_DESTROY => {
            if !KB_HOOK.is_null() {
                UnhookWindowsHookEx(KB_HOOK);
                KB_HOOK = std::ptr::null_mut();
            }
            KillTimer(hwnd, TIMER_REFRESH);
            // Restore full screen work area on clean exit
            let mut full_rc = RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            };
            SystemParametersInfoW(SPI_SETWORKAREA, 0, &mut full_rc as *mut _ as *mut c_void, 0);
            for i in 0..WS_COUNT as i32 {
                UnregisterHotKey(hwnd, HK_WS_BASE + i);
                UnregisterHotKey(hwnd, HK_MOVE_BASE + i);
            }
            UnregisterHotKey(hwnd, HK_SNIP);
            UnregisterHotKey(hwnd, HK_VOL_UP);
            UnregisterHotKey(hwnd, HK_VOL_DOWN);
            UnregisterHotKey(hwnd, HK_VOL_MUTE);
            UnregisterHotKey(hwnd, HK_TAB_PREV);
            UnregisterHotKey(hwnd, HK_TAB_NEXT);
            UnregisterHotKey(hwnd, HK_TAB_MOVE_L);
            UnregisterHotKey(hwnd, HK_TAB_MOVE_R);
            UnregisterHotKey(hwnd, HK_WS_PREV);
            UnregisterHotKey(hwnd, HK_WS_NEXT);
            UnregisterHotKey(hwnd, HK_WS_MOVE_PREV);
            UnregisterHotKey(hwnd, HK_WS_MOVE_NEXT);
            UnregisterHotKey(hwnd, HK_FILE_MGR);
            UnregisterHotKey(hwnd, HK_SHOW_DESKTOP);
            STATE.with(|cell| {
                if let Some(mut st) = cell.borrow_mut().take() {
                    st.restore_all_windows();
                    st.cleanup();
                }
            });
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let bottom = std::env::args().any(|a| a == "--bottom");
    let as_shell = std::env::args().any(|a| a == "--shell");
    unsafe {
        SetProcessDPIAware();
        AppState::recover_stale_hidden();
        tray::init_tray_server(as_shell);
        notif::start_notif_watcher();
        wifi::start_wifi_watcher();
        bluetooth::start_bluetooth_watcher();
        if read_config_value("tailscale").is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1") {
            tailscale::start_tailscale_watcher();
        }
        let hinst = GetModuleHandleW(std::ptr::null());
        let class_name = wide("MiniShellBar");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        // Compute DPI before creating the bar so height matches scaled fonts/icons
        let probe_dc = GetDC(std::ptr::null_mut());
        let dpi_x = if !probe_dc.is_null() {
            let d = GetDeviceCaps(probe_dc, 88); // LOGPIXELSX
            ReleaseDC(std::ptr::null_mut(), probe_dc);
            if d >= 96 { d as f32 / 96.0 } else { 1.0 }
        } else {
            1.0
        };
        let bar_h = (36.0 * dpi_x).round() as i32;
        let y = if bottom { screen_h - bar_h } else { 0 };

        let state = AppState {
            hwnd: std::ptr::null_mut(),
            width: screen_w,
            height: bar_h,
            dpi: dpi_x,
            bottom,
            current_ws: 0,
            ws_map: HashMap::new(),
            ws_order: std::array::from_fn(|_| Vec::new()),
            ws_last_active: [std::ptr::null_mut(); WS_COUNT],
            hidden_windows: HashSet::new(),
            desktop_saved: Vec::new(),
            tasks: Vec::new(),
            task_rects: Vec::new(),
            ws_rects: [RECT::default(); WS_COUNT],
            start_rect: RECT::default(),
            chevron_rect: RECT::default(),
            pinned_tray_rects: Vec::new(),
            mic_rect: RECT::default(),
            bat_rect: RECT::default(),
            wifi_rect: RECT::default(),
            bt_rect: RECT::default(),
            nfc_enabled: read_config_value("nfc").map(|v| v.eq_ignore_ascii_case("true")).unwrap_or(false),
            nfc_rect: RECT::default(),
            nfc_active: false,
            vol_rect: RECT::default(),
            lang_rect: RECT::default(),
            clock_rect: RECT::default(),
            ac_rect: RECT::default(),
            hover: HitTarget::None,
            tracking_mouse: false,
            drag_idx: None,
            drag_start_x: 0,
            drag_cur_x: 0,
            drag_grab_off: 0,
            drag_moved: false,
            hotkeys_mode: "Win",
            font_main: std::ptr::null_mut(),
            font_bold: std::ptr::null_mut(),
            font_small: std::ptr::null_mut(),
            font_icons: std::ptr::null_mut(),
            font_bat: std::ptr::null_mut(),
            font_chev: std::ptr::null_mut(),
            mem_dc: std::ptr::null_mut(),
            mem_bmp: std::ptr::null_mut(),
            old_bmp: std::ptr::null_mut(),
            bits: std::ptr::null_mut(),
            lang: "ENG",
            clock: String::new(),
            battery_pct: 100,
            battery_charging: true,
            mic_in_use: false,
            vol_pct: 100,
            vol_muted: false,
        };
        STATE.with(|cell| *cell.borrow_mut() = Some(state));

        let title = wide("MiniShell");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            0,
            y,
            screen_w,
            bar_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            return;
        }

        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().as_mut() {
                st.init_gdi(hwnd);
            }
        });
        touchpad::register(hwnd);
        // Register workspace hotkeys: try Win+1..4 first; fallback to Alt+1..4 if explorer.exe holds them.
        let mut alt_fallback = false;
        for i in 0..WS_COUNT {
            let vk = (b'1' + i as u8) as UINT;
            if RegisterHotKey(hwnd, HK_WS_BASE + i as i32, MOD_WIN | MOD_NOREPEAT, vk) == 0 {
                RegisterHotKey(hwnd, HK_WS_BASE + i as i32, MOD_ALT | MOD_NOREPEAT, vk);
                alt_fallback = true;
            }
            if RegisterHotKey(hwnd, HK_MOVE_BASE + i as i32, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, vk) == 0 {
                RegisterHotKey(hwnd, HK_MOVE_BASE + i as i32, MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, vk);
            }
        }
        if alt_fallback {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.hotkeys_mode = "Alt";
                }
            });
        }
        RegisterHotKey(hwnd, HK_SNIP, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, b'S' as UINT);
        RegisterHotKey(hwnd, HK_VOL_UP, 0, 0xAF);   // VK_VOLUME_UP
        RegisterHotKey(hwnd, HK_VOL_DOWN, 0, 0xAE); // VK_VOLUME_DOWN
        RegisterHotKey(hwnd, HK_VOL_MUTE, MOD_NOREPEAT, 0xAD); // VK_VOLUME_MUTE
        RegisterHotKey(hwnd, HK_TAB_PREV, MOD_WIN | MOD_ALT | MOD_NOREPEAT, 0x25); // Win+Alt+Left
        RegisterHotKey(hwnd, HK_TAB_NEXT, MOD_WIN | MOD_ALT | MOD_NOREPEAT, 0x27); // Win+Alt+Right
        RegisterHotKey(hwnd, HK_TAB_MOVE_L, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 0x25);
        RegisterHotKey(hwnd, HK_TAB_MOVE_R, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 0x27);
        RegisterHotKey(hwnd, HK_WS_PREV, MOD_WIN | MOD_ALT | MOD_NOREPEAT, 0x26);       // Win+Alt+Up
        RegisterHotKey(hwnd, HK_WS_NEXT, MOD_WIN | MOD_ALT | MOD_NOREPEAT, 0x28);       // Win+Alt+Down
        RegisterHotKey(hwnd, HK_WS_MOVE_PREV, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 0x26); // Win+Shift+Up
        RegisterHotKey(hwnd, HK_WS_MOVE_NEXT, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, 0x28); // Win+Shift+Down
        RegisterHotKey(hwnd, HK_FILE_MGR, MOD_WIN | MOD_NOREPEAT, b'E' as UINT);          // Win+E -> Rustyfiles
        RegisterHotKey(hwnd, HK_SHOW_DESKTOP, MOD_WIN | MOD_NOREPEAT, b'D' as UINT);      // Win+D -> Show Desktop
        if as_shell {
            wallpaper::init_wallpaper(screen_w, screen_h);
            BAR_HWND_GLOBAL = hwnd;
            KB_HOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(win_key_hook), hinst, 0);
            // Auto-launch MiniSpotlight since explorer.exe isn't running HKCU\...\Run
            if let Some(sp) = resolve_spotlight_exe() {
                shell_open(&sp);
            }
        }
        start_brightness_watcher(hwnd as usize);
        SetTimer(hwnd, TIMER_REFRESH, REFRESH_MS, None);
        // Hide native minimized titlebar stubs (same flag explorer.exe uses)
        let mut mm = MINIMIZEDMETRICS {
            cbSize: std::mem::size_of::<MINIMIZEDMETRICS>() as UINT,
            iWidth: 154,
            iHorzGap: 0,
            iVertGap: 0,
            iArrange: ARW_HIDE,
        };
        SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, mm.cbSize, &mut mm as *mut _ as *mut c_void, 0x02);
        // Reserve screen edge via SPI_SETWORKAREA (works without explorer.exe)
        let mut work_rc = if bottom {
            RECT { left: 0, top: 0, right: screen_w, bottom: screen_h - bar_h }
        } else {
            RECT { left: 0, top: bar_h, right: screen_w, bottom: screen_h }
        };
        SystemParametersInfoW(SPI_SETWORKAREA, 0, &mut work_rc as *mut _ as *mut c_void, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
