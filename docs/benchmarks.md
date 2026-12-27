# EdgeTap Measured Performance Benchmarks (`v0.26.0`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes (`v0.26.0`)

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `edgetap.exe` | `1,985,024` | `1,938.5 KB` (`1.893 MB`) | Native-DPI squircle logo in sidebar/titlebar/tray + 7-size `16`–`256 px` `edgetap.ico` + 10 drawn shape gestures + light-blue 8-page UI (`8730bdd1f2e5cd9ddecdbacf006728c7c5ac61e3f932c94fa067a202132421d3`) |
| `ptp_probe.exe` | `693,248` | `677.0 KB` (`0.661 MB`) | Precision Touchpad feasibility probe (`16`–`256 px` icons + manifest + `VERSIONINFO`; `562fda4f51d3aeff9d6ec8bc315a03ee09b5fd8cdcdd0945241f5651acbfcda0`) |
| `Setup.exe` / `Uninstall.exe` | `802,304` | `783.5 KB` (`0.765 MB`) | Smooth double-click auto-setup / reopen launcher + `--wizard` + full-reset uninstaller + multi-res `edgetap.ico` (`fea61bbd0424342be9ccd61a29df0a6e9bf23b9d914d4d7674d79c78987a3aa5`) |
| `EdgeTap.exe` | `3,530,055` | `3.37 MB` | Primary standalone smooth single-file download (only file in `dist\` root; SHA-256 `0c30289ac0a9c04179f05fc313b9c6454109d5e0be5bc5f0480a32dd76d7a565`, CRC-32 `0x6b4b2c08`; identical compat copy published as `EdgeTap-Setup.exe`) |
| `edgetap-0.26.0-x86_64-pc-windows-msvc.zip` | `1,047,430` | `1,022.9 KB` | Portable archive (SHA-256 `188d0b809916835d7f5cdfa9875638b7be9983d19d14c296d006fbb83a505403`) |

Latest live idle check (`v0.26.0`, `D:\dm3\EdgeTap\edgetap.exe --background`, `PID 9224`): **`0.82 MB` WS (trimmed)**, **`1.91 MB` private bytes**, **`0.0 ms` CPU delta (5s)**, `7` threads, `165` handles.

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
