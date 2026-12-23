# EdgeTap Measured Performance Benchmarks (`v0.5.1`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes (`v0.5.1`)

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `edgetap.exe` | `1,178,112` | `1,150.5 KB` (`1.124 MB`) | Main native Win32 tray utility (no static `dxva2.dll`, `16/32/48` icons + manifest + `VERSIONINFO`) |
| `ptp_probe.exe` | `329,728` | `322.0 KB` (`0.314 MB`) | Precision Touchpad feasibility probe (`16/32/48` icons + manifest + `VERSIONINFO`) |
| `Setup.exe` / `Uninstall.exe` | `417,792` | `408.0 KB` (`0.398 MB`) | Clean stub without overlay payload (`16/32/48` icons + manifest + `VERSIONINFO`) |
| `EdgeTap-Setup.exe` | `~1.88 MB` | Exact bytes in release checksums | Standalone single-file installer (CRC-32 overlay, Standard + Portable modes; only file in `dist\` root) |

## Idle Resource Usage: `v0.3.0` vs `v0.4.0` vs `v0.5.0` vs `v0.5.1`

| Metric | `v0.3.0` | `v0.4.0` | `v0.5.0` | `v0.5.1` | Notes |
|---|---:|---:|---:|---:|---|
| Working Set (idle, trimmed) | `15.96 MB` | `5.63 MB` | `12.37 MB` | **`0.35 MB`** | Post-tray `K32EmptyWorkingSet` trims cold pages (`T+3s = 0.27 MB`, `T+13s = 0.35 MB`; rises temporarily while interacting with Settings/COM) |
| Private Bytes / Commit (idle) | `2.70 MB` | `1.77 MB` | `1.90 MB` | **`1.82 MB`** | Per-edge lazy init ensures normal typing/mousing never wakes `AUDIOSES.DLL` or `fastprox.dll` |
| Idle CPU delta | `0 ms` (5s) | `0 ms` (10s) | `0.0 ms` (10s) | **`0.0 ms` (10s)** | `0.00%` (fixed `TapResolver::tick` `>=` 1 ms deadline micro-spin) |
| Threads | `12` | `7` | `4` | **`7`** | Event-driven blocking waits (no polling loops) |
| Handles | `237` | `143` | `140` | **`146`** | Bounded queues, clean GDI/COM teardown |
| Loaded DLLs | `43` | `27` | `31` | **`28`** | `AUDIOSES.DLL`, `fastprox.dll`, `dxva2.dll` remain unloaded while idle |

Optimizations applied in `v0.4.0`–`v0.5.0`:
- Lazy on-demand `CoreAudioVolume` and `WmiBrightness` initialization (avoids loading `AUDIOSES.DLL`, `fastprox.dll`, `wbem*`, and extra COM RPC pools while idle).
- Dynamic `LoadLibraryW("dxva2.dll")` only when `--dxva2` is explicitly passed (`dxva2.dll` removed from static PE imports).
- Explicit `128 KB` stacks on background worker threads and bounded `sync_channel(32)` action queue (now counting dropped jobs in diagnostics).
- `K32EmptyWorkingSet` working-set trim after `AppController::start()`, after tray icon initialization, and after closing the Settings window.
- Settings window and its GDI brushes/pens/fonts are destroyed (`DestroyWindow`) on close instead of kept hidden in memory.
- `opt-level = "z"` in `[profile.release]`.

## Warmed Backend Latency (`v0.2.0` / `v0.5.1` hardware measurements)

- Core Audio `get_scalar`: `0.89–1.27 ms` (`Speakers (Realtek(R) Audio)`; `1,215 us` in `v0.5.1` `--verify-roundtrip`)
- Core Audio `set_scalar` (warmed, `n=10`): `p50 = 2.12 ms`, `p95 = 2.59 ms` (cold first wake from `0.0`: `168.3–180.3 ms`; `170,465 us` in `v0.5.1`)
- WMI `get_current` (`n=5`): `p50 = 5.12 ms`, `max = 5.47 ms` (`DISPLAY\LGD06C3\4&1b1a12c8&1&UID8388688_0`; `6 ms` in `v0.5.1`)
- WMI `set_percent` + readback (`n=5`): `p50 = 14.62 ms`, `max = 15.97 ms` (`18 ms` in `v0.5.1` `0% -> 1% -> restore=Ok(0)` after `4 x 25 ms` async settle retry)
- Pure gesture engine event-flood: `100,000` events in `1.65 ms` (`16.5 ns/event`, throttled to `1,206` emits)

PE import table of `edgetap.exe` (`v0.5.1`, 20 DLLs — `dxva2.dll` absent):
`advapi32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-crt-heap-l1-1-0.dll`, `api-ms-win-crt-locale-l1-1-0.dll`, `api-ms-win-crt-math-l1-1-0.dll`, `api-ms-win-crt-runtime-l1-1-0.dll`, `api-ms-win-crt-stdio-l1-1-0.dll`, `api-ms-win-crt-string-l1-1-0.dll`, `bcryptprimitives.dll`, `combase.dll`, `dwmapi.dll`, `gdi32.dll`, `hid.dll`, `KERNEL32.dll`, `ntdll.dll`, `ole32.dll`, `oleaut32.dll`, `shell32.dll`, `user32.dll`, `VCRUNTIME140.dll`.
