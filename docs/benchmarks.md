# EdgeTap Measured Performance Benchmarks (`v0.4.0`)

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "z"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary & Installer Sizes

| Artifact | Size (bytes) | Size (KB / MB) | Notes |
|---|---:|---:|---|
| `EdgeTap-Setup.exe` | `1,813,354` | `1,770.9 KB` (`1.729 MB`) | Standalone single-file installer (CRC-32 overlay, Standard + Portable modes) |
| `edgetap.exe` | `1,135,104` | `1,108.5 KB` (`1.083 MB`) | Main native Win32 tray utility (no static `dxva2.dll`) |
| `ptp_probe.exe` | `311,808` | `304.5 KB` (`0.297 MB`) | Precision Touchpad feasibility probe |
| `Setup.exe` / `Uninstall.exe` | `331,264` | `323.5 KB` (`0.316 MB`) | Clean stub without overlay payload |
| `edgetap-0.4.0-x86_64-pc-windows-msvc.zip` | `765,189` | `747.3 KB` (`0.730 MB`) | Portable ZIP archive |

## Idle Resource Optimization: Before (`v0.3.0`) vs After (`v0.4.0`)

| Metric | `v0.3.0` (Before) | `v0.4.0` (After) | Change |
|---|---:|---:|---|
| Working Set (idle) | `15.96 MB` | **`5.63 MB`** | **-64.7%** |
| Private Bytes / Commit (idle) | `2.70 MB` | **`1.77 MB`** | **-34.4%** |
| Idle CPU delta | `0 ms` (5s) | **`0 ms` (10s)** | `0.00%` |
| Threads | `12` | **`7`** | **-41.7%** |
| Handles | `237` | **`143`** | **-39.7%** |
| Loaded DLLs | `43` | **`27`** | **-37.2%** (`AUDIOSES.DLL`, `fastprox.dll`, `dxva2.dll` absent while idle) |

Optimizations applied in `v0.4.0`:
- Lazy on-demand `CoreAudioVolume` and `WmiBrightness` initialization (avoids loading `AUDIOSES.DLL`, `fastprox.dll`, `wbem*`, and extra COM RPC pools while idle).
- Dynamic `LoadLibraryW("dxva2.dll")` only when `--dxva2` is explicitly passed (`dxva2.dll` removed from static PE imports).
- Explicit `128 KB` stacks on background worker threads and bounded `sync_channel(32)` action queue.
- `K32EmptyWorkingSet` working-set trim after startup and after closing the Settings window.
- Settings window is destroyed (`DestroyWindow`) on close instead of kept hidden in memory.
- `opt-level = "z"` in `[profile.release]`.

## Warmed Backend Latency (`v0.2.0` hardware measurement)

- Core Audio `get_scalar`: `0.98–1.27 ms` (`Speakers (Realtek(R) Audio)`)
- Core Audio `set_scalar` (warmed, `n=10`): `p50 = 2.12 ms`, `p95 = 2.59 ms` (cold first wake from `0.0`: `172.9–180.3 ms`)
- WMI `get_current` (`n=5`): `p50 = 5.12 ms`, `max = 5.47 ms` (`DISPLAY\LGD06C3\4&1b1a12c8&1&UID8388688_0`)
- WMI `set_percent` + readback (`n=5`): `p50 = 14.62 ms`, `max = 15.97 ms`
- Pure gesture engine event-flood: `100,000` events in `1.65 ms` (`16.5 ns/event`, throttled to `1,206` emits)

PE import table of `edgetap.exe` (`v0.4.0`):
`KERNEL32.dll`, `VCRUNTIME140.dll`, `advapi32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-crt-heap-l1-1-0.dll`, `api-ms-win-crt-locale-l1-1-0.dll`, `api-ms-win-crt-math-l1-1-0.dll`, `api-ms-win-crt-runtime-l1-1-0.dll`, `api-ms-win-crt-stdio-l1-1-0.dll`, `api-ms-win-crt-string-l1-1-0.dll`, `bcryptprimitives.dll`, `combase.dll`, `gdi32.dll`, `hid.dll`, `ntdll.dll`, `ole32.dll`, `oleaut32.dll`, `shell32.dll`, `user32.dll`.
