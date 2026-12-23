# EdgeTap Hardware & Input Feasibility Report

Date: 2026-12-23  
Reference machine: **Dell Inc. Latitude 5420**  
Operating system: **Microsoft Windows 11 Pro Insider Preview (`10.0.26320`, Build `26320`, 64-bit)**  
Privilege level: **Non-elevated standard user (`Elevated: false`)**

## 1. Automated Probe Results (Executed on Hardware)

Command run: `target\x86_64-pc-windows-msvc\release\ptp_probe.exe`

### Raw Input HID Precision Touchpad (`UsagePage 0x0D`, `Usage 0x05`)

- Device found: `\\?\HID#DELL0A20&Col02#5&130dc3c8&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}`
- Vendor / Product / Version: `VID=06CB`, `PID=CE65`, `Ver=261` (Synaptics Precision Touchpad)
- Report layout: `InputReportLen=30`, `FeatureReportLen=257`, `Links=6`, `FingerSlots=5`
- Logical range: `X = [0, 1336]`, `Y = [0, 760]`
- Physical surface dimensions (decoded from SI cm units, exp `-2`): **`111.2 × 63.3 mm`**
- Capabilities: `ConfidenceBit=true`, `ContactCount=true`, `ScanTime=true`, `ClickButton1=true`
- Touchscreen separation: `HID\MELF0410&Col01` reports `UsagePage=0x0D, Usage=0x04` (`VID=1FD2 PID=B005`) and is strictly excluded from touchpad capture.
- Passive `RIDEV_INPUTSINK | RIDEV_DEVNOTIFY` registration: **`REGISTERED OK`** (exit `0`, non-elevated).

### Win32 `WM_POINTER` / `RegisterTouchpadCapable*` API

- `RegisterTouchpadCapableWindow` export: **`true`**
- `RegisterTouchpadCapableThread` export: **`true`**
- `GetPointerTouchpadInfo` export: **`true`**
- `GetPointerDevices` total devices: `2`
- `GetPointerDevices` touchpad entries (`POINTER_DEVICE_TYPE_TOUCH_PAD = 4`): **`1`**
  - `HIDI2C Device (maxContacts=5, ptrRect=0x0..11121x6331)` -> **`111.21 × 63.31 mm`** (matches HID descriptor within 0.01 mm)
- Scoped `WmPointerPtpAdapter` registration: **`REGISTERED OK`**.

### System Control Backends (Executed Roundtrip Tests)

Command run: `target\x86_64-pc-windows-msvc\release\edgetap.exe --verify-roundtrip`

- **Core Audio (`IAudioEndpointVolume`)**:
  - Endpoint: `Speakers (Realtek(R) Audio)`
  - Roundtrip: `0.0000 -> 0.0100 set=Ok(()) readback=Ok(0.010000002) restore=Ok(())` — **`PASS`**
- **Internal Panel Brightness (direct COM `root\WMI`)**:
  - Target: `DISPLAY\LGD06C3\4&1b1a12c8&1&UID8388688_0`, `Active=true`, `101` levels (`0..=100`)
  - Roundtrip: `100% -> 99% readback=Ok(99) (16 ms) restore=Ok(100)` — **`PASS`**
  - Note: First prototype failed with `0x80041002` when hand-formatting the instance key with single quotes; resolved by querying `__RELPATH` directly from `WmiMonitorBrightnessMethods`.
- **Optional External Monitor Brightness (`DXVA2` MCCS/DDC-CI)**:
  - Probe result: `Generic PnP Monitor: external brightness not supported or not validated`
  - Decision: Remains **disabled by default** (`allow_dxva2_external = false`).

## 2. Written Go / No-Go Decision (Input Strategy)

| Input Path | Coordinate Space | Global 1-Finger Background | Decision |
|---|---|---|---|
| `WmPointerPtpAdapter` (`RegisterTouchpadCapableWindow` + `GetPointerTouchpadInfo`) | `TouchpadNormalized` | **NO** (per Microsoft docs: window-scoped, two-finger pans/zooms) | **NO-GO for global 1-finger mode**; kept as explicit scoped adapter only. |
| `RawInputPtpAdapter` (passive `WM_INPUT` `0x0D/0x05` `RIDEV_INPUTSINK`) | `TouchpadNormalized` (`111.2 × 63.3 mm`) | Descriptor & registration verified; physical packet delivery pending human finger test | **CONDITIONAL GO** — default under `ptp_preferred`, pending interactive trace confirmation below. |
| `MouseHookScreenEdgeAdapter` (`WH_MOUSE_LL`) | `ScreenPixels` (display edges) | Yes (display cursor only, never touchpad surface) | **Explicit opt-in Screen-Edge Fallback only**; never auto-enabled unless user sets `allow_screen_edge_auto_fallback = true`. |
| Kernel filter driver | Raw device | N/A | **Out of scope / rejected** for v0.x (signing, stability, uninstall risk). |

## 3. Manual Physical Finger Tests Still Required (NOT VERIFIED)

No physical finger movement was synthesized or claimed during automated testing. Run:

```powershell
.\ptp_probe.exe --interactive --seconds 30
```

and record observations for:

| Scenario | Expected | Status |
|---|---|---|
| One-finger slide along RIGHT edge (up/down) | `RawInputPtp` `Down`/`Move`/`Up` with `x >= 0.88`, `count=1`, `conf=true` | NOT VERIFIED (pending human input) |
| One-finger slide along BOTTOM edge (left/right) | `RawInputPtp` `Down`/`Move`/`Up` with `y >= 0.88`, `count=1`, `conf=true` | NOT VERIFIED (pending human input) |
| Single / double / triple tap in each corner | `RawInputPtp` short `Down`/`Up` within corner box & low drift | NOT VERIFIED (pending human input) |
| Two-finger pan gesture | `contact_count=2`; cancels any active 1-finger gesture | NOT VERIFIED (pending human input) |
| Background delivery while Notepad/browser is focused | `RawInputPtp` continues delivering packets; normal typing/scrolling unaffected | NOT VERIFIED (pending human input) |
| `WM_POINTER` events while another app is focused | Expected: zero or scoped to own window only | NOT VERIFIED (pending human input) |
| Palm contact / accidental activation prevention | Check whether OS AAP suppresses or marks `conf=false` | NOT VERIFIED (pending human input) |

## 4. Known Unsupported / Unverified Cases

- External monitor brightness (DXVA2/MCCS) is unsupported/unvalidated on the tested panel and disabled by default.
- Keyboard backlight control is vendor/OEM-specific and intentionally omitted from v0.2.
- Left-edge brightness is configurable in `config.toml` (`[brightness] edge = "left", axis = "vertical"`), while MVP defaults to bottom-edge horizontal brightness.
- Audio endpoint hot-swap (`W-01`) and sleep/resume during active touch (`W-03`) have automatic recovery code paths, but physical hardware verification remains pending.
