//! Lightweight Bluetooth radio status and toggle via WinRT `Windows.Devices.Radios.Radio`.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const POLL_INTERVAL: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
}

#[derive(Clone, Default)]
pub struct BluetoothSnapshot {
    pub available: bool,
    pub on: bool,
    pub devices: Vec<BtDevice>,
}

static CACHE: OnceLock<Mutex<BluetoothSnapshot>> = OnceLock::new();
static WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn cache() -> &'static Mutex<BluetoothSnapshot> {
    CACHE.get_or_init(|| Mutex::new(BluetoothSnapshot::default()))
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

pub fn start_bluetooth_watcher() {
    std::thread::spawn(|| {
        let (lock, cv) = wake_signal();
        loop {
            if let Ok(mut pending) = lock.lock() {
                *pending = false;
            }
            let snap = scan_bluetooth_blocking();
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

pub fn get_bluetooth_snapshot() -> BluetoothSnapshot {
    cache().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn toggle_bluetooth(currently_on: bool) {
    let target = if currently_on { "Off" } else { "On" };
    std::thread::spawn(move || {
        let script = format!(
            "Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
            $asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]; \
            function Await($op, $type) {{ $net = $asTask.MakeGenericMethod($type).Invoke($null, @($op)); $net.Wait(-1) | Out-Null; $net.Result }}; \
            [Windows.Devices.Radios.Radio,Windows.System.Devices,ContentType=WindowsRuntime] | Out-Null; \
            $radios = Await ([Windows.Devices.Radios.Radio]::GetRadiosAsync()) ([System.Collections.Generic.IReadOnlyList[Windows.Devices.Radios.Radio]]); \
            $bt = $radios | Where-Object {{ $_.Kind -eq 'Bluetooth' }} | Select-Object -First 1; \
            if ($bt) {{ Await ($bt.SetStateAsync([Windows.Devices.Radios.RadioState]::{target})) ([Windows.Devices.Radios.RadioAccessStatus]) | Out-Null }}"
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        refresh_now();
    });
}

fn scan_bluetooth_blocking() -> BluetoothSnapshot {
    let script = "\
Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]; \
function Await($op, $type) { $net = $asTask.MakeGenericMethod($type).Invoke($null, @($op)); $net.Wait(-1) | Out-Null; $net.Result }; \
[Windows.Devices.Radios.Radio,Windows.System.Devices,ContentType=WindowsRuntime] | Out-Null; \
$radios = Await ([Windows.Devices.Radios.Radio]::GetRadiosAsync()) ([System.Collections.Generic.IReadOnlyList[Windows.Devices.Radios.Radio]]); \
$bt = $radios | Where-Object { $_.Kind -eq 'Bluetooth' } | Select-Object -First 1; \
if ($bt) { Write-Output ('BT:' + $bt.State) } else { Write-Output 'BT:NONE' }; \
Get-PnpDevice -Class Bluetooth -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -and $_.FriendlyName -notmatch 'Enumerator|RFCOMM|Protocol|Service|Adapter|Generic Access|Generic Attribute|Intel\\(R\\) Wireless Bluetooth|Device Identification|Battery Service' } | ForEach-Object { Write-Output ('DEV:' + ($_.Status -eq 'OK') + '|' + $_.FriendlyName) }";
    let out = match Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => o,
        Err(_) => return BluetoothSnapshot::default(),
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut available = false;
    let mut on = false;
    let mut devices = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("BT:On") {
            available = true;
            on = true;
        } else if l.starts_with("BT:Off") {
            available = true;
            on = false;
        } else if let Some(rest) = l.strip_prefix("DEV:") {
            if let Some((conn_s, name)) = rest.split_once('|') {
                let name = name.trim().to_string();
                if !name.is_empty() && !devices.iter().any(|d: &BtDevice| d.name == name) {
                    devices.push(BtDevice {
                        name,
                        connected: conn_s.eq_ignore_ascii_case("true"),
                    });
                }
            }
        }
    }
    devices.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    BluetoothSnapshot { available, on, devices }
}
