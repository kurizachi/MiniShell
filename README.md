# MiniShell

Ultra-lightweight native Win32 desktop shell and taskbar replacement written in **zero-dependency Rust**, designed to replace `explorer.exe` on Windows 10 / 11 with a minimal memory footprint (~40 MB WS) and instant responsiveness.

## Features

- **Zero external crates** — pure Rust + direct Win32/COM/GDI+ bindings, compiles to a single compact `.exe`.
- **Workspaces & animated tab bar** — 4 virtual workspaces with drag-and-drop tab reordering, smooth tab width animations, SDF anti-aliased close buttons, and active/minimized states.
- **Custom `Alt+Tab` & `Win+Tab` switcher** — keyboard (arrows, Tab, Enter, Esc) and mouse selection overlay.
- **Native Precision Touchpad gestures** — raw HID (`WM_INPUT` + `hid.dll`) 3-finger and 4-finger swipe gestures.
- **System flyouts & OSD** — Start/Power menu (Sleep, Restart, Shutdown, Restart/Shutdown with pending Windows Updates), Volume (Core Audio COM) & Brightness OSD, Wi-Fi manager (`netsh` + password prompt), Battery status, Calendar, Keyboard layout switcher, System Tray host (`Shell_TrayWnd`), and Windows Notifications.
- **Wallpaper renderer** — renders the configured Windows desktop wallpaper via `gdiplus.dll` when running without `explorer.exe`.
- **Shared theme config** — `%USERPROFILE%\.config\minishell\theme.ini` with 6 built-in presets (`soft-pink`, `nord`, `catppuccin-mocha`, `dracula`, `tokyo-night`, `gruvbox-dark`) and per-color `#RRGGBB` overrides.

## Keyboard Shortcuts & Touchpad Gestures

| Input | Action |
| :--- | :--- |
| `Win` (tap) | Toggle [MiniSpotlight](https://github.com/kurizachi/MiniSpotlight) |
| `Win + 1..4` | Switch workspace 1–4 |
| `Win + Shift + 1..4` | Move active window to workspace 1–4 |
| `Win + Alt + Up / Down` | Previous / next workspace |
| `Win + Shift + Up / Down` | Move active window to previous / next workspace |
| `Win + Alt + Left / Right` | Focus previous / next tab |
| `Win + Shift + Left / Right` | Reorder active tab left / right |
| `Alt + Tab` / `Win + Tab` | Window switcher overlay |
| `Win + D` | Toggle Show Desktop |
| `Win + E` | Open configured file manager (falls back to `explorer.exe`) |
| `Win + Shift + S` | Open Snipping Tool (`/clip`) |
| 3-finger swipe Up / Down | Toggle Show Desktop |
| 3-finger swipe Left / Right | Switch active tab |
| 4-finger swipe Left / Right | Switch workspace |
| 4-finger swipe Up / Down | Open / cancel window switcher |

## Configuration

- **Theme**: `%USERPROFILE%\.config\minishell\theme.ini`
  ```ini
  theme = soft-pink
  # Built-in presets: soft-pink, nord, catppuccin-mocha, dracula, tokyo-night, gruvbox-dark
  ```
- **Companion apps** (optional): `%USERPROFILE%\.config\minishell\config.ini`
  ```ini
  file_manager = C:\path\to\rustyfiles.exe
  spotlight = C:\path\to\mini-spotlight.exe
  ```
  If omitted, MiniShell checks for sibling executables next to `mini-shell.exe` and falls back to `explorer.exe` for `Win + E`.

## Building & Installing

```powershell
cargo build --release
```

The standalone binary is produced at `target/release/mini-shell.exe`.

- Run alongside `explorer.exe`: `mini-shell.exe` (or `mini-shell.exe --bottom`)
- Install as the default Windows shell (elevated PowerShell): `.\install-shell.ps1`
- Restore stock `explorer.exe` (elevated PowerShell): `.\restore-explorer.ps1`

## Project Structure

```text
src/
├── main.rs       # Shell entry point, taskbar, workspaces, hotkeys, keyboard hook
├── flyout.rs     # Power, Wi-Fi, Volume, Battery, Calendar, Language, Tray & Notif flyouts + OSD
├── switcher.rs   # Custom Alt+Tab / Win+Tab overlay
├── touchpad.rs   # Windows Precision Touchpad HID gesture recognizer
├── wallpaper.rs  # GDI+ desktop wallpaper host window
├── tray.rs       # Shell_TrayWnd system tray icon host
├── tasks.rs      # Window enumeration, DWM cloak filtering, icon extraction
├── audio.rs      # Core Audio (IAudioEndpointVolume) COM client
├── mic.rs        # Active microphone indicator
├── wifi.rs       # Background Wi-Fi scanner & WPA2 profile connector
├── notif.rs      # Windows UserNotificationListener bridge
├── theme.rs      # Shared theme.ini parser, presets & color helpers
└── win32.rs      # Minimal Win32/COM FFI bindings
```

## License

[MIT](LICENSE)
