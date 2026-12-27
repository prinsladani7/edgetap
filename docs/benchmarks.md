# EdgeTap Measured Performance Benchmarks (`v0.25.0`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes (`v0.25.0`)

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `edgetap.exe` | `1,981,952` | `1,935.5 KB` (`1.890 MB`) | Pure-Rust 10-shape gesture recognizer (`Circle`, `Square`, `Triangle`, `Z`, `W`, `N`, `M`, `V`, `U`, `S`) + 8-page light-blue UI with `Shapes` glyphs + 7-size SDF squircle icon (`30cbca990e88c8c2f8a43ca76bed0ad5bc4aa038a4571146e2b51e76af2db4c4`) |
| `ptp_probe.exe` | `693,248` | `677.0 KB` (`0.661 MB`) | Precision Touchpad feasibility probe (`16`–`256 px` icons + manifest + `VERSIONINFO`; `c158c724ea6892f8485b871a590523ef03c8e0ffd7c8fe7ade8cb38f66c10acb`) |
| `Setup.exe` / `Uninstall.exe` | `798,208` | `779.5 KB` (`0.761 MB`) | Smooth double-click auto-setup / reopen launcher + `--wizard` + full-reset uninstaller (`ca1f76f7599ed0f92f859faa02f3bc363ed5f39b1f847beb93760926a0e3cd6b`) |
| `EdgeTap.exe` | `3,521,048` | `3.36 MB` | Primary standalone smooth single-file download (only file in `dist\` root; SHA-256 `b3aab6a2cfdf49b97fe7c8cbdc8e6f7d3d49f474fb695e5f0ab5439e24ef69c1`, CRC-32 `0xbdfb25b`; identical compat copy published as `EdgeTap-Setup.exe`) |
| `edgetap-0.25.0-x86_64-pc-windows-msvc.zip` | `1,043,820` | `1,019.4 KB` | Portable archive (SHA-256 `e1b68fda89f013601bdb5283a94f5c770a77071edaba3e14493753ce0e94a8fc`) |

Latest live idle check (`v0.25.0`, `D:\dm3\EdgeTap\edgetap.exe --background`, `PID 15164`): **`0.79 MB` WS (trimmed)**, **`1.94 MB` private bytes**, **`0.0 ms` CPU delta (5s)**, `7` threads, `165` handles.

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
