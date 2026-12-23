# EdgeTap Measured Performance Benchmarks

All numbers below were measured directly on **Dell Inc. Latitude 5420**, **Windows 11 Pro Build `26320` (x64)**, release profile (`opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, **no UPX packing**), non-elevated.

## Release Binary Size & Dependencies

| Binary | Size (bytes) | Size (KB / MB) | UPX Packed | Network / WebView DLLs |
|---|---:|---:|---|---|
| `edgetap.exe` | `1,198,080` | `1,170.0 KB` (`1.143 MB`) | No | None |
| `ptp_probe.exe` | `323,584` | `316.0 KB` (`0.309 MB`) | No | None |

PE import table of `edgetap.exe`:
`KERNEL32.dll`, `VCRUNTIME140.dll`, `advapi32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-crt-heap-l1-1-0.dll`, `api-ms-win-crt-locale-l1-1-0.dll`, `api-ms-win-crt-math-l1-1-0.dll`, `api-ms-win-crt-runtime-l1-1-0.dll`, `api-ms-win-crt-stdio-l1-1-0.dll`, `api-ms-win-crt-string-l1-1-0.dll`, `bcryptprimitives.dll`, `combase.dll`, `dxva2.dll`, `gdi32.dll`, `hid.dll`, `ntdll.dll`, `ole32.dll`, `oleaut32.dll`, `shell32.dll`, `user32.dll`.

PE import table of `ptp_probe.exe`:
`KERNEL32.dll`, `VCRUNTIME140.dll`, `advapi32.dll`, `api-ms-win-core-synch-l1-2-0.dll`, `api-ms-win-crt-heap-l1-1-0.dll`, `api-ms-win-crt-locale-l1-1-0.dll`, `api-ms-win-crt-math-l1-1-0.dll`, `api-ms-win-crt-runtime-l1-1-0.dll`, `api-ms-win-crt-stdio-l1-1-0.dll`, `api-ms-win-crt-string-l1-1-0.dll`, `bcryptprimitives.dll`, `hid.dll`, `ntdll.dll`, `oleaut32.dll`, `user32.dll`.

## Runtime Resource & Latency Measurements

| Metric | Target | Measured Result | Conditions / Notes |
|---|---|---|---|
| Idle CPU | `< 0.5%` avg (10-min target) | **`0%`** (`0 ms` CPU delta) | **10-second** live idle sample on `edgetap.exe` (10-min run not yet executed) |
| Idle memory (Working Set) | `< 25 MB` private working set | **`15.99 MB`** Working Set / **`2.72 MB`** Private Bytes | Live `edgetap.exe` release process after 2s warmup + 10s idle |
| Pure gesture engine flood | No unbounded queue growth | **`100,000` events in `1.65 ms`** (`16.5 ns/event`, throttled to `1,206` emits) | `edgetap.exe --benchmark` |
| Core Audio `get_scalar` | `< 100 ms` p95 | **`0.98–1.27 ms`** (`981–1,274 µs`) | Cold single reads on `Speakers (Realtek(R) Audio)` |
| Core Audio `set_scalar` (warmed, `n=10`) | `< 100 ms` p95 | **`p50 = 2.12 ms`, `p95 = 2.59 ms`**, `max = 2.59 ms` | Cold first wake from `0.0` was `172.9–180.3 ms` |
| WMI `get_current` (`n=5`) | N/A | **`p50 = 5.12 ms`**, `max = 5.47 ms` | `DISPLAY\LGD06C3\4&1b1a12c8&1&UID8388688_0` |
| WMI `set_percent` + readback (`n=5`) | Lower rate (`8 Hz` default) | **`p50 = 14.62 ms`**, `max = 15.97 ms` | Full `ExecMethod` + `GetCurrentBrightness` readback verification |
