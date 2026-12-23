//! Lightweight Tailscale status and toggle via `tailscale` CLI (replaces `tailscale-ipn.exe`).

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const POLL_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Clone, Default)]
pub struct TailscaleSnapshot {
    pub installed: bool,
    pub running: bool,
    pub ip: String,
}

static CACHE: OnceLock<Mutex<TailscaleSnapshot>> = OnceLock::new();
static WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn cache() -> &'static Mutex<TailscaleSnapshot> {
    CACHE.get_or_init(|| Mutex::new(TailscaleSnapshot::default()))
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

pub fn start_tailscale_watcher() {
    std::thread::spawn(|| {
        let (lock, cv) = wake_signal();
        loop {
            if let Ok(mut pending) = lock.lock() {
                *pending = false;
            }
            let snap = scan_tailscale_blocking();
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

pub fn get_tailscale_snapshot() -> TailscaleSnapshot {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn toggle_tailscale(currently_running: bool) {
    std::thread::spawn(move || {
        let cmd = if currently_running { "down" } else { "up" };
        let _ = Command::new("tailscale")
            .arg(cmd)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        refresh_now();
    });
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\":", key);
    let idx = json.find(&needle)?;
    let rest = json[idx + needle.len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn extract_first_ipv4(json: &str) -> Option<String> {
    let needle = "\"TailscaleIPs\":";
    let idx = json.find(needle)?;
    let rest = json[idx + needle.len()..].trim_start();
    let rest = rest.strip_prefix('[')?;
    let end = rest.find(']')?;
    let arr = &rest[..end];
    for part in arr.split(',') {
        let s = part.trim().trim_matches('"');
        if s.contains('.') && !s.contains(':') {
            return Some(s.to_string());
        }
    }
    None
}

fn scan_tailscale_blocking() -> TailscaleSnapshot {
    let out = match Command::new("tailscale")
        .args(["status", "--json"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => o,
        Err(_) => return TailscaleSnapshot::default(),
    };
    let text = String::from_utf8_lossy(&out.stdout);
    if text.trim().is_empty() {
        return TailscaleSnapshot {
            installed: true,
            running: false,
            ip: String::new(),
        };
    }
    let state = extract_json_string(&text, "BackendState").unwrap_or_else(|| "Unknown".to_string());
    let running = state == "Running";
    let ip = if running {
        extract_first_ipv4(&text).unwrap_or_default()
    } else {
        String::new()
    };
    TailscaleSnapshot {
        installed: true,
        running,
        ip,
    }
}
