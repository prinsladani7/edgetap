# EdgeTap Measured Performance Benchmarks (`v0.27.1`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes (`v0.27.1`)

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `edgetap.exe` | `1,991,168` | `1,944.5 KB` (`1.899 MB`) | `Alt`-safe hotkeys/media keys + `REG_EXPAND_SZ` App Paths + WMI reconnect on `Unavailable` + `Weak` update-init thread (`df747356ed72edfea31af85e8663de6cb29ad80c897d26f1bc043b5e91208861`) |
| `ptp_probe.exe` | `693,248` | `677.0 KB` (`0.661 MB`) | Precision Touchpad feasibility probe (`16`–`256 px` icons + manifest + `VERSIONINFO`; `ecf38b042c7e9668336f05d3892f0ddf8a2582b98c78f8abecf14e815ff4449d`) |
| `Setup.exe` / `Uninstall.exe` | `802,304` | `783.5 KB` (`0.765 MB`) | Smooth double-click auto-setup / reopen launcher + `--preserve-autostart` + `--wizard` + full-reset uninstaller + multi-res `edgetap.ico` (`daac11839c267f4e8030f77104312de2c65cae94e10dac3b12a3e48e299a3135`) |
| `EdgeTap.exe` | `3,540,496` | `3.38 MB` | Primary standalone smooth single-file download (only file in `dist\` root; SHA-256 `6585cde54296f2f798ba391dc7db55a2771bf2f4d47a210ffc48b45d0fce559b`, CRC-32 `0xb3d4f1d9`; identical compat copy published as `EdgeTap-Setup.exe`) |
| `edgetap-0.27.1-x86_64-pc-windows-msvc.zip` | `1,052,437` | `1,027.8 KB` | Portable archive (SHA-256 `c977aba42e7a0badd1191cd121b8cff573bdc77e72b13ea071786fa47d5252c7`) |

Latest live idle check (`v0.27.1`, `C:\Users\prins\AppData\Local\Programs\EdgeTap\edgetap.exe --background`, `PID 12904`): **`0.41 MB` WS (trimmed)**, **`2.03 MB` private bytes**, **`0.0 ms` CPU delta (5s)**, `8` threads, `163` handles.

## Idle Resource Usage: `v0.3.0` → `v0.7.0`

| Metric | `v0.3.0` | `v0.4.0` | `v0.6.0` | `v0.7.0` | Notes |
|---|---:|---:|---:|---:|---|
| Working Set (idle, trimmed) | `15.96 MB` | `5.63 MB` | `0.34 MB` | **`0.35 MB`** | Remained trimmed even after simulated `PBT_APMPOWERSTATUSCHANGE` battery event |
| Private Bytes / Commit (idle) | `2.70 MB` | `1.77 MB` | `1.81 MB` | **`1.83 MB`** | `AUDIOSES.DLL`, `fastprox.dll`, and `dxva2.dll` stay unloaded while idle |
| Idle CPU delta | `0 ms` (5s) | `0 ms` (10s) | `0.0 ms` (10s) | **`0.0 ms` (10s)** | `0.00%` |
| Threads | `12` | `7` | `7` | **`7`** | Event-driven blocking waits only |
| Handles | `237` | `143` | `146` | **`146`** | Rounded OSD HWND created lazily and hidden after `900 ms` |
| Loaded DLLs | `43` | `27` | `28` | **`28`** | Minimal native Win32 footprint |

Optimizations applied in `v0.4.0`–`v0.5.0`:
- Lazy on-demand `CoreAudioVolume` and `WmiBrightness` initialization (avoids loading `AUDIOSES.DLL`, `fastprox.dll`, `wbem*`, and extra COM RPC pools while idle).
- Dynamic `LoadLibraryW("dxva2.dll")` only when `--dxva2` is explicitly passed (`dxva2.dll` removed from static PE imports).
- Explicit `128 KB` stacks on background worker threads and bounded `sync_channel(32)` action queue (now counting dropped jobs in diagnostics).
- `K32EmptyWorkingSet` working-set trim after `AppController::start()`, after tray icon initialization, and after closing the Settings window.
- Settings window and its GDI brushes/pens/fonts are destroyed (`DestroyWindow`) on close instead of kept hidden in memory.
- `opt-level = "z"` in `[profile.release]`.

## Warmed Backend Latency (`v0.7.1` live `--benchmark` run)

- Core Audio `set_scalar` (`n=10`, includes cold first wake): `p50 = 2.46 ms`, `p95/max = 147.98 ms` (`Speakers (Realtek(R) Audio)`)
- WMI `get_current` (`n=5`): `p50 = 5.12 ms`, `max = 12.47 ms` (`DISPLAY\LGD06C3\4&1b1a12c8&1&UID8388688_0`)
- WMI `set_percent` + readback (`n=5`): `p50 = 20.70 ms`, `max = 27.80 ms`
- Pure gesture engine event-flood: `100,000` events in `8.13 ms` (`81.3 ns/event`, throttled to `1,206` emits)

PE import table of `edgetap.exe` (`v0.7.0`, 20 DLLs — `dxva2.dll` absent):
`advapi32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-crt-heap-l1-1-0.dll`, `api-ms-win-crt-locale-l1-1-0.dll`, `api-ms-win-crt-math-l1-1-0.dll`, `api-ms-win-crt-runtime-l1-1-0.dll`, `api-ms-win-crt-stdio-l1-1-0.dll`, `api-ms-win-crt-string-l1-1-0.dll`, `bcryptprimitives.dll`, `combase.dll`, `dwmapi.dll`, `gdi32.dll`, `hid.dll`, `KERNEL32.dll`, `ntdll.dll`, `ole32.dll`, `oleaut32.dll`, `shell32.dll`, `user32.dll`, `VCRUNTIME140.dll`.
