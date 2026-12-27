# EdgeTap QA and Acceptance Test Plan

Automated synthetic unit/integration tests cover `G-01` through `G-12` without requiring physical hardware. Hardware-dependent items are tracked strictly as `PASS`, `FAIL`, or `NOT VERIFIED`.

| Test ID | Scenario | Automated Test / Procedure | Status |
|---|---|---|---|
| G-01 | Right edge move up beyond deadzone increases volume monotonically | `tests/gesture_sequences.rs::g01_right_edge_up_increases_volume_monotonically` | **PASS** |
| G-02 | Right edge move down decreases volume & clamps `0..=100` | `tests/gesture_sequences.rs::g02_right_edge_down_decreases_and_clamps_volume` | **PASS** |
| G-03 | Bottom edge move right increases brightness | `tests/gesture_sequences.rs::g03_g04_bottom_edge_horizontal_brightness_and_clamp` | **PASS** |
| G-04 | Bottom edge move left decreases brightness & clamps | `tests/gesture_sequences.rs::g03_g04_bottom_edge_horizontal_brightness_and_clamp` | **PASS** |
| G-05 | Start outside edge then move into edge triggers nothing | `tests/gesture_sequences.rs::g05_start_outside_edge_then_enter_does_not_trigger` | **PASS** |
| G-06 | Small movements under deadzone emit nothing | `tests/gesture_sequences.rs::g06_movements_under_deadzone_emit_nothing` | **PASS** |
| G-07 | Two corner taps, no third: double fires ONLY after triple timeout | `tests/gesture_sequences.rs::g07_double_tap_waits_for_triple_window_then_fires_once` | **PASS** |
| G-08 | Three corner taps in window: ONLY triple fires | `tests/gesture_sequences.rs::g08_triple_tap_fires_only_triple_never_double` | **PASS** |
| G-09 | Two taps in different corners do not combine | `tests/gesture_sequences.rs::g09_two_taps_different_corners_do_not_combine` | **PASS** |
| G-10 | Tap drift or >250ms duration cancels safely | `tests/gesture_sequences.rs::g10_tap_drift_or_long_duration_cancels_safely` | **PASS** |
| G-11 | Second contact cancels active one-finger slide | `tests/gesture_sequences.rs::g11_second_contact_cancels_active_one_finger_slide` | **PASS** |
| G-12 | NaN, negative, too large, unknown action rejected with exact key | `tests/config_validation.rs::g12_rejects_nan_negative_too_large_and_unknown_action` | **PASS** |
| A-01..04 | Safe action policy (shell rejection, explicit exes, URL allowlist, brightness snapping) | `tests/action_policy.rs` | **PASS** |
| H-01 | Core Audio live get/set/readback/restore | `edgetap.exe --verify-roundtrip` (`0.00 -> 0.01 -> 0.00`) | **PASS** |
| H-02 | WMI internal brightness live get/set/readback/restore | `edgetap.exe --verify-roundtrip` (`100% -> 99% -> 100%`) | **PASS** |
| H-03 | Physical finger edge/corner/multi-touch & background focus tests | `ptp_probe.exe --interactive --seconds 30` | **NOT VERIFIED** (requires human finger input) |
| W-01 | Audio endpoint switches while running | Manual: plug/unplug headphones during use | **NOT VERIFIED** (re-resolve logic implemented) |
| W-02 | Internal brightness WMI unsupported | Non-crashing `Unavailable` path implemented; Latitude 5420 panel supports WMI; DXVA2 confirmed unsupported without crash | **PASS (DXVA2)** / WMI-absent host **NOT VERIFIED** |
| W-03 | Suspend/resume while gesture active | Manual: sleep laptop during touch (`WM_POWERBROADCAST` resets state) | **NOT VERIFIED** |
| W-04 | Two app instances started | Live test: instance 2 exited with code `2` while instance 1 stayed alive | **PASS** |
| W-05 | Exit while input active | Live teardown left `0` processes; `HKCU\...\Run\EdgeTap` untouched | **PASS** |
| P-01 | Idle CPU / RAM measurement | Live 10s sample (`v0.7.0`, after `PBT_APMPOWERSTATUSCHANGE`): `0.0 ms` CPU, `0.35 MB` WS (trimmed), `1.83 MB` private bytes | **PASS (10s sample; 10-min run NOT VERIFIED)** |
| P-02 | High-rate pointer / event flood | `edgetap.exe --benchmark` (`v0.7.1`): `100,000` events in `8.13 ms` (`81.3 ns/ev`, `1,206` throttled emits) | **PASS** |
| S-01 | Diagnostics privacy (`excluded_apps`) | Live `--diagnostics` confirmed `excluded_apps_count=1` and excluded exe name NOT present | **PASS** |
| I-01 | Standalone `EdgeTap-Setup.exe` E2E & error guards | Standard, upgrade, apostrophe/space path, custom folder, portable, uninstall, invalid paths, corrupt CRC, ZIP checksums | **PASS** (see release notes) |

Additional automated & live checks run (`v0.27.0`):
- `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test` (`47/47`, incl. new `stress_tests_jitter_wide_touchpad_aspect_and_wrist_skew` covering all 10 shapes under jitter, ±9° wrist skew, and 1.35× wide-touchpad aspect stretch), `cargo build --release --locked --target x86_64-pc-windows-msvc`: **PASS**
- Isolated portable E2E (`dist\EdgeTap.exe --silent --portable --install-dir <tmp>`): **PASS** (exit `0`, `edgetap.ico = 372,526` B 7-size icon, Uninstall registry unchanged `0.26.0 -> 0.26.0`)
- Corrupt CRC rejection on scratched `EdgeTap.exe` copy (flipped 1 byte in overlay payload): **PASS** (exit `1`, zero files extracted)
- 144-DPI visual verification of all 8 pages (`General`, `Sliders`, `Corners`, `Shapes`, `Zones`, `Advanced`, `Privacy`, `About`) + Bootstrap `Reset Shapes` modal + `Esc` dismiss (`MODAL AFTER ESC: 0`): **PASS**
- Live `%LOCALAPPDATA%\Programs\EdgeTap` upgrade via `EdgeTap.exe --silent --preserve-autostart --install-dir <dir>` (`DisplayVersion=0.27.0`, `config.toml` SHA-256 unchanged `006583A1...3D2`, `Run` autostart state preserved, installed `edgetap.exe` SHA-256 matched `checksums.txt`, `PID 9740`: `1.67 MB` WS trimmed / `3.66 MB` settled, `4.75 MB` private, `0.0 ms` CPU delta over 5s): **PASS**
- SmartScreen warning removal for public downloads: **BLOCKED** pending a trusted Authenticode certificate (opt-in `.github/workflows/release.yml` + [signing-guide.md](signing-guide.md) ready; no bypass/evasion attempted).
- Browser `Unconfirmed 980204.crdownload` file suppression: **NOT APPLICABLE** (managed by Chrome during download/Safe Browsing check; verified `Unconfirmed 980204.crdownload` is already gone from `D:\Downloads` after Chrome renamed it to `EdgeTap.exe`).
