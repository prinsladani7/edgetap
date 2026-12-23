# EdgeTap Measured Performance Benchmarks (`v0.5.0`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes (`v0.5.0`)

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `edgetap.exe` | `1,158,144` | `1,131.0 KB` (`1.104 MB`) | Main native Win32 tray utility (no static `dxva2.dll`, embedded icon + manifest + `VERSIONINFO`) |
| `ptp_probe.exe` | `320,000` | `312.5 KB` (`0.305 MB`) | Precision Touchpad feasibility probe (embedded icon + manifest + `VERSIONINFO`) |
| `Setup.exe` / `Uninstall.exe` | `400,896` | `391.5 KB` (`0.382 MB`) | Clean stub without overlay payload (embedded icon + manifest + `VERSIONINFO`) |
| `EdgeTap-Setup.exe` | `~1.8 MB` | Exact bytes in release checksums | Standalone single-file installer (CRC-32 overlay, Standard + Portable modes; only file in `dist\` root) |

## Idle Resource Usage: `v0.3.0` vs `v0.4.0` vs `v0.5.0`

| Metric | `v0.3.0` | `v0.4.0` | `v0.5.0` | Notes |
|---|---:|---:|---:|---|
| Working Set (idle) | `15.96 MB` | `5.63 MB` | **`12.37 MB`** | Shared read-only UI DLL code pages (`comctl32.dll` v6, `uxtheme.dll`, `dwmapi.dll`, `MSCTF.dll`, `SHCORE.dll`, etc.) |
| Private Bytes / Commit (idle) | `2.70 MB` | `1.77 MB` | **`1.90 MB`** | **+0.13 MB** vs `v0.4.0` for Common Controls v6 + Per-Monitor DPI V2 + DWM dark caption |
| Idle CPU delta | `0 ms` (5s) | `0 ms` (10s) | **`0.0 ms` (10s)** | `0.00%` |
| Threads | `12` | `7` | **`4`** | **-42.9%** vs `v0.4.0` |
| Handles | `237` | `143` | **`140`** | **-2.1%** vs `v0.4.0` |
| Loaded DLLs | `43` | `27` | **`31`** | `AUDIOSES.DLL`, `fastprox.dll`, `dxva2.dll` remain absent while idle |

Optimizations applied in `v0.4.0`–`v0.5.0`:
- Lazy on-demand `CoreAudioVolume` and `WmiBrightness` initialization (avoids loading `AUDIOSES.DLL`, `fastprox.dll`, `wbem*`, and extra COM RPC pools while idle).
- Dynamic `LoadLibraryW("dxva2.dll")` only when `--dxva2` is explicitly passed (`dxva2.dll` removed from static PE imports).
- Explicit `128 KB` stacks on background worker threads and bounded `sync_channel(32)` action queue (now counting dropped jobs in diagnostics).
- `K32EmptyWorkingSet` working-set trim after `AppController::start()`, after tray icon initialization, and after closing the Settings window.
- Settings window and its GDI brushes/pens/fonts are destroyed (`DestroyWindow`) on close instead of kept hidden in memory.
- `opt-level = "z"` in `[profile.release]`.

## Warmed Backend Latency (`v0.2.0` / `v0.5.0` hardware measurements)

- Core Audio `get_scalar`: `0.89–1.27 ms` (`Speakers (Realtek(R) Audio)`; `887 us` in `v0.5.0` `--verify-roundtrip`)
- Core Audio `set_scalar` (warmed, `n=10`): `p50 = 2.12 ms`, `p95 = 2.59 ms` (cold first wake from `0.0`: `168.3–180.3 ms`; `168,302 us` in `v0.5.0`)
- WMI `get_current` (`n=5`): `p50 = 5.12 ms`, `max = 5.47 ms` (`DISPLAY\LGD06C3\4&1b1a12c8&1&UID8388688_0`; `5 ms` in `v0.5.0`)
- WMI `set_percent` + readback (`n=5`): `p50 = 14.62 ms`, `max = 15.97 ms` (`14 ms` in `v0.5.0` `0% -> 1% -> 0%`)
- Pure gesture engine event-flood: `100,000` events in `1.65 ms` (`16.5 ns/event`, throttled to `1,206` emits)

PE import table of `edgetap.exe` (`v0.5.0`, 20 DLLs — `dxva2.dll` absent):
`advapi32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-crt-heap-l1-1-0.dll`, `api-ms-win-crt-locale-l1-1-0.dll`, `api-ms-win-crt-math-l1-1-0.dll`, `api-ms-win-crt-runtime-l1-1-0.dll`, `api-ms-win-crt-stdio-l1-1-0.dll`, `api-ms-win-crt-string-l1-1-0.dll`, `bcryptprimitives.dll`, `combase.dll`, `dwmapi.dll`, `gdi32.dll`, `hid.dll`, `KERNEL32.dll`, `ntdll.dll`, `ole32.dll`, `oleaut32.dll`, `shell32.dll`, `user32.dll`, `VCRUNTIME140.dll`.
