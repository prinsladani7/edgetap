# EdgeTap Measured Performance Benchmarks (`v0.27.0`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes (`v0.27.0`)

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `edgetap.exe` | `1,985,024` | `1,938.5 KB` (`1.893 MB`) | Native-DPI squircle logo in sidebar/titlebar/tray + 7-size `16`–`256 px` `edgetap.ico` + 10 drawn shape gestures + `--preserve-autostart` updater (`cf9c62df80ebf1053b5ad0aaf89322f74b19a707d4de9a3f8515bc6e9f7c4791`) |
| `ptp_probe.exe` | `693,248` | `677.0 KB` (`0.661 MB`) | Precision Touchpad feasibility probe (`16`–`256 px` icons + manifest + `VERSIONINFO`; `2db8bd0288ab5ab98703ac7888abd5036a45fafb7e04ba30d7026a79f82963d2`) |
| `Setup.exe` / `Uninstall.exe` | `802,304` | `783.5 KB` (`0.765 MB`) | Smooth double-click auto-setup / reopen launcher + `--preserve-autostart` + `--wizard` + full-reset uninstaller + multi-res `edgetap.ico` (`01bf3213544ba0455c8cd1695dc6b9119394d262d0e4631c5a9e6f1d02d21bfc`) |
| `EdgeTap.exe` | `3,533,283` | `3.37 MB` | Primary standalone smooth single-file download (only file in `dist\` root; SHA-256 `790e8f04825297d7ee272e36697bb545debe0232065fa10d7b25ab308d07a89b`, CRC-32 `0xaa631100`; identical compat copy published as `EdgeTap-Setup.exe`) |
| `edgetap-0.27.0-x86_64-pc-windows-msvc.zip` | `1,048,892` | `1,024.3 KB` | Portable archive (SHA-256 `c42e41658cd595a589a59ff058aeccebead4dddd923c3281acd38e5bd3c5554b`) |

Latest live idle check (`v0.27.0`, `C:\Users\prins\AppData\Local\Programs\EdgeTap\edgetap.exe`, `PID 9740`, after opening/closing all 8 Settings pages + `Reset` modal): **`1.67 MB` WS (trimmed immediately after close)** / **`3.66 MB` WS settled**, **`4.75 MB` private bytes**, **`0.0 ms` CPU delta (5s and 3s)**, `10` threads, `325` handles (pure `--background` cold start prior to opening Settings measured `0.82 MB` WS / `1.91 MB` private on `v0.26.0` and `0.35 MB` WS / `1.83 MB` private on `v0.7.0`).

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
