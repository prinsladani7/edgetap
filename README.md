# EdgeTap — Touchpad Edge Customizer for Windows 11

**EdgeTap** is a lightweight, native **Rust + Win32/COM** background utility for Windows 11 (`x86_64-pc-windows-msvc`) that maps physical laptop **touchpad** edge slides and corner double/triple taps to system controls and safe custom actions.

- **No Electron, no Tauri, no WebView, no always-open web UI.**
- **No kernel driver, no Administrator rights required, no account, no tracking or telemetry.**
- **Optional GitHub update checks only:** only queries `api.github.com/repos/prinsladani7/edgetap/releases` when **Look for new versions** is enabled (switch off in **About** for zero network access); downloads verify **SHA-256** via Windows `bcrypt.dll` before launching.
- **Honest input-source semantics:** screen cursor coordinates (`ScreenPixels`) are never disguised as physical touchpad coordinates (`TouchpadNormalized`).

## Quick Download (One File — Like `smooth`)

[**Download `EdgeTap.exe`** (`v0.27.1`, ~`3.4 MB` — Windows 11 x64)](https://github.com/prinsladani7/edgetap/releases/download/v0.27.1/EdgeTap.exe)

1. Click **`EdgeTap.exe`** above — it downloads straight to your **Downloads** folder with a rounded light-blue EdgeTap icon (**no ZIP, no PowerShell, no admin prompt**).
2. **Double-click `EdgeTap.exe`** — it **automatically sets up EdgeTap at default settings** (Start Menu, Desktop shortcut, Installed Apps, zero wizard clicks) and opens **EdgeTap Settings** right away.
3. **Double-click `EdgeTap.exe` again anytime** — it **opens (or focuses) EdgeTap Settings** immediately without resetting or re-installing your customized settings.

> **Download & SmartScreen note:**
> - While downloading in Chrome/Edge, the browser briefly shows a temporary `Unconfirmed XXXXXX.crdownload` file until its safety check finishes and renames it to `EdgeTap.exe` (press **`F5`** in File Explorer if a stale `.crdownload` icon stays visible).
> - Because `EdgeTap.exe` is currently **unsigned** (no trusted Authenticode code-signing certificate yet), Windows may show **"Windows protected your PC"**. After verifying the SHA-256 checksum on the [releases page](https://github.com/prinsladani7/edgetap/releases/tag/v0.27.1), click **`More info` → `Run anyway`**. See [docs/signing-guide.md](docs/signing-guide.md) to enable automatic CI signing with Microsoft Artifact Signing, free SignPath Foundation OSS signing, or a `.pfx` certificate.

## Features

| Gesture | Physical Touchpad Zone | Action |
|---|---|---|
| **Hold Modifier Gate** | Zero-polling `GetAsyncKeyState` | Hold **`Alt`** (default; configurable to `Ctrl`, `Shift`, or `None / Always Active`) to activate edge slides and corner taps cleanly without disrupting normal cursor use. |
| **Volume** | Right edge strip (`12%` default) | Vertical slide up/down adjusts master volume (Core Audio `IAudioEndpointVolume`), driving the **real Windows 11 bottom-center Volume slider flyout** (`VK_VOLUME_UP`/`DOWN`, exact `2%` steps) when `use_system_osd` is enabled. |
| **Brightness** | Left edge strip (`12%` default) | Vertical slide up/down adjusts internal panel brightness (direct COM `root\WMI`), triggering the **real Windows 11 bottom-center native Brightness slider bar** via `ImmersiveShell` COM (`ShowFlyout(3, 0)`, verified on Windows 11 Build `26320`; falls back to a matching Win11-style pill if unavailable). |
| **Video Seek (Bottom Edge)** | Bottom edge strip (`12%` default) | Horizontal slide right/left skips forward/backward in **YouTube, VLC, Netflix, Media Player, and any player accepting Left/Right arrow keys** — safely lifts a held `Alt` activation key atomically so browsers never trigger Back/Forward history navigation. |
| **Extra Edges (`Left` / `Top` / `Bottom`)** | Configurable in **Sliders** (`Top` off by default) | Map independently to **Video Seek**, **Vertical/Horizontal Scroll**, **Switch Tabs** (`Ctrl+Tab`/`Ctrl+Shift+Tab`), **Volume**, or **Brightness**. |
| **Corner Actions** | Any of the four corners (`18% × 18%` default) | Double-tap or triple-tap dispatches Speaker Mute, **Microphone Mute** (`eCapture`), **Lock PC** (`LockWorkStation`), Media Play/Pause, safe app launch, allowlisted URLs, or **21 Windows 11 hotkey presets** (`Win+Tab`, `Win+V`, `Win+.`, tab controls, virtual desktops, zoom, snip, etc.). |
| **Drawn Shape Gestures** | Touchpad center (`Alt` + draw) | Draw **`Circle`**, **`Square`**, **`Triangle`**, **`Z`**, **`W`**, **`N`**, **`M`**, **`V`**, **`U`**, or **`S`** anywhere on the touchpad center to trigger any app, website, shortcut, mute, or lock action. Configure in the new **Shapes** tab (raw stroke paths are never logged or saved). |
| **Global Pause Hotkey** | System-wide (`RegisterHotKey`) | Toggle pause/resume from anywhere (`Ctrl+Alt+P` or `Ctrl+Alt+Shift+E`, opt-in). |
| **Smart Auto-Pause** | Zero-polling foreground check | Optional auto-pause in fullscreen games/videos/presentations (`SHQueryUserNotificationState`: `QUNS_RUNNING_D3D_FULL_SCREEN`, `QUNS_BUSY`, `QUNS_PRESENTATION_MODE`) and per-app `excluded_apps` list in `config.toml` (never logs titles/process names). |
| **Floating OSD Pill** | Click-through native Win32/GDI | Only shown as a fallback slider bar for **Volume** / **Brightness** (when native Windows 11 flyouts are unavailable); **zero popup text messages** when apps, websites, or shortcuts trigger. |

### Native System Tray & Settings UI

Right-click the **EdgeTap** tray icon to:
- View the **exact active input mode** and backend availability (`Touchpad mode available (RawInput PTP)` vs `Touchpad scoped mode (WM_POINTER)` vs `Screen-edge fallback active (display edges)` vs `Disabled`)
- Toggle **Enabled**, **Pause Gestures**, **Speaker Mute**, or **Microphone Mute** (with instant OSD cue)
- Switch **Input Mode**
- Open the **true-black & light-blue 8-page native Win32 EdgeTap App Window** (`940×660` minimum, responsive layout, **Minimize / Maximize / Restore / resize** + Win11 Snap Layouts, Per-Monitor DPI V2, offscreen double-buffering, analytic SDF anti-aliasing, 60 fps sliding navigation pill & controls with `0%` idle CPU, left-sidebar `Reset` with Bootstrap-style dark modal, integer `%` readouts everywhere, and instant auto-save):
  - **General:** live `EdgeTap active` & `Pause` toggles, **Trigger key** segmented pill (`Alt` / `Ctrl` / `Shift` / `Off`), **Windows slider bar** toggle, **Start with Windows**, **Turn on at launch**, **Step aside for games** (fullscreen auto-pause), and **Show tray tips**.
  - **Sliders:** Volume (Right edge) & Brightness (Left edge) cards with edge/direction segmented pills, Flip toggles, Speed/Min/Max %, plus **Other edges** (**Bottom edge: Video Seek** for YouTube/VLC by default, plus optional Left/Top edges).
  - **Corners:** aligned dark list of all 8 corner tap shortcuts with friendly labels (`Open: Spotify`, `Open: Brave`, etc.). **`Pick an app:`** enumerates **all** Start Menu & Microsoft Store/MSIX apps via `shell:AppsFolder` lazily, plus **`Other app...`**. Bare domains like `youtube.com` automatically become `https://youtube.com`.
  - **Shapes:** bind all 10 drawn shapes (`Circle`, `Square`, `Triangle`, `Z`, `W`, `N`, `M`, `V`, `U`, `S`) with miniature light-blue pattern previews, `Min size` & `Match strictness` integer `%` sliders, and the same easy app/shortcut/website picker.
  - **Zones:** large glowing live Touchpad Map preview with Left, Top, Right, Bottom, Corner W, and Corner H percentage boxes.
  - **Advanced:** Input Mode, Global Pause Key, Brightness backend & Hz rates, DXVA2 probe, auto fallback, Deadzone/Tap/Gap/Drift/Debounce/Palm rejection, ignored apps, extra link types, Diagnostics, Config file, Folder, and **Reset all**.
  - **Privacy:** plain-English **What stays here** & **What goes online** disclosure, **`Keep local error logs`** toggle (`app.enable_logging`), **`Open folder`**, and **`Open report`**.
  - **About:** live **GitHub Releases update checker & SHA-256 verified installer** (`Look again` / `Update now` / `Install now`), **`Look for new versions`** toggle (`app.check_updates`), MIT license notice, **GitHub releases**, **Quit**, and **Uninstall EdgeTap**.
- Edit `%LOCALAPPDATA%\EdgeTap\config.toml` directly
- **Run Diagnostics** (exports privacy-safe report markdown)
- Toggle **Start with Windows** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EdgeTap`, opt-in only)
- **Exit** cleanly (releases raw input registration, hooks, workers, COM apartments, and tray icon)

## Supported Target

- **OS:** Windows 11 x64 (`x86_64-pc-windows-msvc`)
- **Hardware verified (automated probes):** Dell Latitude 5420, Windows 11 Pro Build `26320`, Synaptics Precision Touchpad (`VID:06CB PID:CE65`, `111.2 × 63.3 mm`), LG internal display (`DISPLAY\LGD06C3`, 101 WMI brightness levels).

See [docs/compatibility.md](docs/compatibility.md) for the full hardware feasibility probe and which interactive finger tests still require human confirmation.

## Quick Start (Single-File `EdgeTap.exe` — Recommended)

1. Download and double-click **`EdgeTap.exe`** (standalone single-file app — **no ZIP extraction, no PowerShell, no Administrator/UAC required**, embedded `asInvoker` + `PerMonitorV2` + Common Controls v6 manifest, smooth 7-size `16`–`256 px` squircle icon, and `VERSIONINFO`).
2. On first double-click, EdgeTap **automatically installs with default settings** (Start Menu, Desktop shortcut, Installed Apps) and launches **EdgeTap Settings** immediately — no wizard screens to click through.
3. On any future double-click of `EdgeTap.exe`, it **opens or focuses EdgeTap Settings** right away (or upgrades silently while preserving `%LOCALAPPDATA%\EdgeTap\config.toml` if you downloaded a newer version).
4. Want a custom install folder or **Portable mode**? Run `EdgeTap.exe --wizard` or use the silent CLI flags below.
5. To uninstall (from **About > Uninstall...**, **Windows Settings > Apps > Installed apps > EdgeTap > Uninstall**, or `Uninstall.exe`), EdgeTap stops running processes, **automatically resets every setting and deletes all data, logs, backups, shortcuts, autostart entries, and app files** (uncheck the reset box in the Uninstall dialog or pass `--keep-settings` to keep `config.toml`).

A portable ZIP (`edgetap-0.27.1-x86_64-pc-windows-msvc.zip`), legacy-updater alias (`EdgeTap-Setup.exe`), and `.sha256` files are published on the GitHub Release page alongside `EdgeTap.exe` (locally, `dist\` keeps only `EdgeTap.exe` at top level).

### Optional Feasibility Probe (Recommended First)

Run the interactive probe to verify live physical touchpad contact delivery (including when another app is focused):
```powershell
.\ptp_probe.exe --interactive --seconds 30
```

### Silent Setup / Uninstall Flags

```powershell
.\EdgeTap-Setup.exe --silent [--portable] [--install-dir <path>] [--no-desktop-shortcut] [--no-start-menu] [--no-register-app] [--autostart] [--launch]
.\Uninstall.exe --uninstall --silent [--keep-settings]
```

### Useful CLI Flags

```powershell
.\edgetap.exe --probe-backends      # Read-only PTP, WM_POINTER, Core Audio, WMI check
.\edgetap.exe --verify-roundtrip    # Live Core Audio & WMI write + readback + restore
.\edgetap.exe --diagnostics         # Export & print diagnostic markdown report
.\edgetap.exe --benchmark           # Gesture engine flood + backend latency benchmark
.\edgetap.exe --config <path>       # Use a custom TOML config file
.\edgetap.exe --uninstall-autostart # Remove HKCU Run\EdgeTap entry only
```

## Configuration (`%LOCALAPPDATA%\EdgeTap\config.toml`)

See [config/default.toml](config/default.toml). Safe action types: `none`, `toggle_mute`, `toggle_mic_mute`, `lock_screen`, `media_play_pause`, `launch_app` (explicit `exe` + `args` array; shell hosts and script extensions rejected; resolves `System32`, `PATH`, and Windows App Paths), `open_url` (`http`/`https` plus configured allowlist), and `run_hotkey` (fixed allowlist of 21 presets). Arbitrary shell strings are rejected.

## Build from Source

```powershell
rustup target add x86_64-pc-windows-msvc
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked --target x86_64-pc-windows-msvc
```

Outputs:
- `target\x86_64-pc-windows-msvc\release\Setup.exe` (`408 KB` clean installer/uninstaller stub with embedded `16/32/48` icons, manifest & `VERSIONINFO`)
- `target\x86_64-pc-windows-msvc\release\edgetap.exe` (`1.19 MB` stripped, `opt-level = "z"`, no UPX)
- `target\x86_64-pc-windows-msvc\release\ptp_probe.exe` (`322 KB` stripped, no UPX)
- Run `.\scripts\package.ps1; .\scripts\build-installer.ps1` to generate `dist\EdgeTap-Setup.exe` (only file at `dist\` top level; ZIP and checksums go to `dist\release-assets\`).

## Documentation

- [docs/requirements.md](docs/requirements.md) — Functional & non-functional requirements and naming rules
- [docs/architecture.md](docs/architecture.md) — Layered architecture & thread/COM invariants
- [docs/compatibility.md](docs/compatibility.md) — Feasibility probe evidence & Go/No-Go decision
- [docs/test-plan.md](docs/test-plan.md) — QA matrix (`G-01`..`G-12`, `W-01`..`W-05`, `P-01`..`P-02`)
- [docs/benchmarks.md](docs/benchmarks.md) — Measured size, idle CPU/RAM, latency, and PE imports
- [docs/privacy-and-security.md](docs/privacy-and-security.md) — Privacy guarantees & action security policy
- [docs/signing-guide.md](docs/signing-guide.md) — Authenticode signing & SmartScreen notes
- [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) — Minimal crate licenses

## License

MIT — see [LICENSE](LICENSE).
