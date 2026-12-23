# Privacy and Security Policy — EdgeTap

## Privacy Guarantees

- **Zero network access**: EdgeTap contains no HTTP client, socket code, analytics, crash-upload, telemetry, update checker, cloud account, or advertising SDK.
- **No keystroke or window-title logging**: EdgeTap does not install a keyboard hook (`WH_KEYBOARD_LL`), does not capture typed text, and does not log foreground window titles or app content.
- **No persistent raw touch paths**: Touchpad coordinates are processed strictly in memory and discarded after gesture evaluation. Only high-level diagnostic summaries (e.g. `Corner tap dispatched: TopLeft Double`, capability probe metadata, config validation keys, and technical error classes) are written locally.
- **Local storage only**: Configuration, rotated logs (1 MiB cap), and user-triggered diagnostic exports stay strictly under `%LOCALAPPDATA%\EdgeTap`.

## Security Model

- **Standard user (non-elevated)**: EdgeTap does not request Administrator privileges for normal volume, internal brightness, tray UI, or per-user autostart features.
- **No kernel driver**: EdgeTap uses documented user-mode Win32/COM APIs only (`RegisterRawInputDevices` with `RIDEV_INPUTSINK`, `HidP_*`, `RegisterTouchpadCapableWindow`, `GetPointerTouchpadInfo`, Core Audio `IAudioEndpointVolume`, direct COM WMI `root\WMI`, and optional `WH_MOUSE_LL` for explicit screen-edge fallback).
- **Observe-only capture**: Default capture never swallows (`RIDEV_NOLEGACY` is never set) or modifies input streams. `WH_MOUSE_LL` always invokes `CallNextHookEx`.
- **Safe action registry (no arbitrary shell strings)**:
  - `launch_app` accepts an explicit executable path + `args` array passed directly to `CreateProcessW` via `std::process::Command` (never concatenated into `cmd.exe` or PowerShell).
  - Shell/script hosts (`cmd.exe`, `powershell.exe`, `pwsh.exe`, `wscript.exe`, `cscript.exe`, `mshta.exe`, `bash.exe`, `sh.exe`) and script extensions (`.bat`, `.cmd`, `.ps1`, `.vbs`, `.js`, `.hta`, `.jse`, `.wsf`) are rejected by validation and execution policy.
  - `open_url` permits only `http`, `https`, and any explicitly configured valid scheme allowlist tokens.
  - `run_hotkey` permits only a fixed allowlist of 10 named presets; arbitrary key injection is disallowed.
- **Config & path hardening**:
  - Atomic writes via temp file + `sync_all()` + `.bak` backup + `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
  - Symlinks and NTFS reparse points are rejected for config, log, and diagnostic paths.
  - Validation rejects `NaN`, infinite, negative, out-of-range ratios, overlapping corner boxes, unsafe update rates, and unknown action types without overwriting the user's file.
- **Single-instance isolation**: User-scoped named mutex (`Local\EdgeTap_SingleInstance_<username>`).
- **Per-user autostart only**: Optional `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EdgeTap` entry — written only when enabled by the user and removed cleanly on uninstall.
