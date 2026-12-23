# EdgeTap Functional & Non-Functional Requirements

Working name: **EdgeTap** (Touchpad Edge Customizer)  
Target OS: **Windows 11 x64 (`x86_64-pc-windows-msvc`)**  
Reference hardware inspected: **Dell Latitude 5420**, Windows 11 Pro Build `26320`, Synaptics Precision Touchpad (`VID_06CB&PID_CE65`, `HID\DELL0A20&COL02`), LG internal display (`DISPLAY\LGD06C3`).

## Naming Discipline

- **touchpad / trackpad**: the built-in laptop capacitive surface.
- **mouse pad**: the desk mat (never used for software concepts).
- **mouse hook**: Win32 `WH_MOUSE_LL`, which observes **display screen coordinates** (`ScreenPixels`) only — never physical touchpad surface coordinates.

## Core Functional Requirements

| ID | Requirement | Acceptance Criterion |
|---|---|---|
| FR-01 | Configurable right-edge vertical slide | On a verified touchpad adapter, contact starting in the right edge strip moving up increases master volume and down decreases it (clamped to `[min, max]`, no action before deadzone). |
| FR-02 | Configurable bottom-edge horizontal slide | On a supported internal laptop panel, contact starting in the bottom edge strip moving right increases brightness and left decreases it (clamped to supported WMI levels). Optional left-edge vertical brightness is configurable. |
| FR-03 | Corner double/triple tap actions | Any of the four physical corners dispatches exactly one configured action for exact tap count. Double-tap MUST wait until the third-tap window closes; double and triple never both fire for the same sequence. |
| FR-04 | Enable/disable and pause | Tray menu immediately disables or pauses gesture dispatching, resets active state, and leaves no hooks or threads stuck. |
| FR-05 | Normal input safety | Default capture is strictly observe-only; no event is swallowed or rewritten. Normal typing, cursor movement, clicking, scrolling, and native Windows touchpad gestures remain intact. |
| FR-06 | Unsupported hardware reporting | No crash or fake success. Unsupported touchpad APIs, missing WMI brightness, invalid config keys, or missing executables surface clear status messages and leave system state unchanged. |

## Non-Functional Requirements

- Native Rust + Win32/COM (`windows` crate). Zero Electron, Tauri, WebView, or always-open web UI.
- Zero async runtime bloat (dedicated worker threads + bounded channels only).
- Non-elevated execution (standard user). No kernel driver, no unsigned driver, no firmware patching.
- Zero networking, telemetry, analytics, ads, or cloud accounts.
- Safe action registry: explicit enum variants, explicit executable path + args array, `http`/`https` URL allowlist, named hotkey preset allowlist. Zero arbitrary shell string execution (`cmd.exe` / PowerShell never invoked as a shell).
- Strict coordinate-space tagging: `TouchpadNormalized`, `TouchpadPhysical`, or `ScreenPixels` travels with every event. Screen pixels are NEVER presented as physical touchpad coordinates.
- Event-driven idle behavior (no tight polling loops, no idle disk writes).
- Config and logs stored under `%LOCALAPPDATA%\EdgeTap` with atomic config writes and backup.
- Per-user autostart via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EdgeTap`, opt-in only.
