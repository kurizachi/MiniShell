//! Reads and manages Windows notifications via `UserNotificationListener`.

use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const POLL_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct NotifItem {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub body: String,
}

static CACHE: OnceLock<Mutex<Vec<NotifItem>>> = OnceLock::new();
static DISMISSED: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
static WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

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

fn cache() -> &'static Mutex<Vec<NotifItem>> {
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

fn dismissed_path() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = std::path::PathBuf::from(base).join("MiniShell");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("dismissed.txt")
}

fn load_dismissed() -> HashSet<u32> {
    let Ok(text) = std::fs::read_to_string(dismissed_path()) else {
        return HashSet::new();
    };
    text.lines().filter_map(|l| l.trim().parse::<u32>().ok()).collect()
}

fn save_dismissed(set: &HashSet<u32>) {
    let mut s = String::new();
    for id in set {
        s.push_str(&id.to_string());
        s.push('\n');
    }
    let _ = std::fs::write(dismissed_path(), s);
}

fn dismissed() -> &'static Mutex<HashSet<u32>> {
    DISMISSED.get_or_init(|| Mutex::new(load_dismissed()))
}

pub fn start_notif_watcher() {
    std::thread::spawn(|| {
        let (lock, cv) = wake_signal();
        loop {
            if let Ok(mut pending) = lock.lock() {
                *pending = false;
            }
            let mut items = fetch_notifications_blocking();
            if let Ok(d) = dismissed().lock() {
                items.retain(|n| !d.contains(&n.id));
            }
            if let Ok(mut guard) = cache().lock() {
                *guard = items;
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

pub fn fetch_notifications() -> Vec<NotifItem> {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn remove_notification(id: u32) {
    if let Ok(mut d) = dismissed().lock() {
        d.insert(id);
        save_dismissed(&d);
    }
    if let Ok(mut guard) = cache().lock() {
        guard.retain(|n| n.id != id);
    }
    std::thread::spawn(move || {
        let script = format!(
            "[Windows.UI.Notifications.Management.UserNotificationListener, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; $l = [Windows.UI.Notifications.Management.UserNotificationListener]::Current; $l.RemoveNotification({})",
            id
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    });
}

pub fn clear_all_notifications() {
    if let Ok(mut guard) = cache().lock() {
        if let Ok(mut d) = dismissed().lock() {
            for n in guard.iter() {
                d.insert(n.id);
            }
            save_dismissed(&d);
        }
        guard.clear();
    }
    std::thread::spawn(|| {
        let script = "[Windows.UI.Notifications.Management.UserNotificationListener, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; [Windows.UI.Notifications.Management.UserNotificationListener]::Current.ClearNotifications()";
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    });
}

const PS_SCRIPT: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]
[Windows.UI.Notifications.Management.UserNotificationListener, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.UI.Notifications.KnownNotificationBindings, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
$l = [Windows.UI.Notifications.Management.UserNotificationListener]::Current
if ($l.GetAccessStatus() -ne 'Allowed') { exit 0 }
$op = $l.GetNotificationsAsync([Windows.UI.Notifications.NotificationKinds]::Toast)
$netTask = $asTaskGeneric.MakeGenericMethod([System.Collections.Generic.IReadOnlyList[Windows.UI.Notifications.UserNotification]]).Invoke($null, @($op))
$netTask.Wait(-1) | Out-Null
$items = $netTask.Result
foreach ($n in $items) {
    $id = $n.Id
    $app = $n.AppInfo.DisplayInfo.DisplayName
    $b = $n.Notification.Visual.GetBinding([Windows.UI.Notifications.KnownNotificationBindings]::ToastGeneric)
    $texts = @()
    if ($b) { foreach ($t in $b.GetTextElements()) { $texts += ($t.Text -replace "[\r\n\t]+", " ") } }
    $title = if ($texts.Count -ge 1) { $texts[0] } else { "" }
    $body  = if ($texts.Count -ge 2) { $texts[1] } else { "" }
    Write-Output "$id`t$app`t$title`t$body"
}
"#;

fn fetch_notifications_blocking() -> Vec<NotifItem> {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", PS_SCRIPT])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(output) = out else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut res = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(4, '\t');
        let id = parts.next().unwrap_or("0").trim().parse::<u32>().unwrap_or(0);
        let app = parts.next().unwrap_or("").trim().to_string();
        let title = parts.next().unwrap_or("").trim().to_string();
        let body = parts.next().unwrap_or("").trim().to_string();
        if !app.is_empty() || !title.is_empty() || !body.is_empty() {
            res.push(NotifItem { id, app, title, body });
        }
    }
    res
}
