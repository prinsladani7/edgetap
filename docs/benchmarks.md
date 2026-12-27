# EdgeTap Measured Performance Benchmarks (`v0.22.0`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes (`v0.22.0`)

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `edgetap.exe` | `1,488,384` | `1,453.5 KB` (`1.419 MB`) | Left-sidebar `Reset` button, custom Bootstrap-style dark confirmation modal with scrim backdrop & SDF reset badge, integer `%` readouts everywhere (`1%` slider steps on `StepRatio`/`Deadzone`/`TapDrift`), true black + electric-blue responsive UI (`230ce315e5745f688312d74bfb8ff662cd75b9605b7c9cedb852a1eff781f88e`) |
| `ptp_probe.exe` | `335,872` | `328.0 KB` (`0.320 MB`) | Precision Touchpad feasibility probe (`16/32/48` icons + manifest + `VERSIONINFO`; `cf68ee48740ad7d37e106d582c9b50137379ed292982ff686866eb206c4dc29c`) |
| `Setup.exe` / `Uninstall.exe` | `422,912` | `413.0 KB` (`0.403 MB`) | Full-reset automatic uninstaller (default deletes settings, logs, backups, shortcuts, registry & app files; `45f6a247d9ac05c4f41c99e43a156f3ec489b03fdc95bd588307160050f7c5bd`) |
| `EdgeTap-Setup.exe` | `2,292,228` | `2.19 MB` | Standalone single-file installer (only file in `dist\` root; SHA-256 `0e465345582ff93cb0bfc46dee09093ee0bca88353afde7541a7d26ff494f1d2`, CRC-32 `0xdaabd81a`) |
| `edgetap-0.22.0-x86_64-pc-windows-msvc.zip` | `938,560` | `916.6 KB` | Portable archive (SHA-256 `47fe193d84325ef1a3196115985ce462d0255736f3b76a726aaab3eebeca1349`) |

Latest live idle check (`v0.22.0`, `D:\dm3\EdgeTap\edgetap.exe --background`, `PID 4848`): **`0.30 MB` WS (trimmed)**, **`1.92 MB` private bytes**, **`0.0 ms` CPU delta (5s)**, `7` threads, `163` handles.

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
