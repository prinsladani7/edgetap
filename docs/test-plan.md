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

Additional automated & live checks run (`v0.25.0`):
- `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test` (`45/45`, incl. all 10 shapes forward & reversed, straight-line/tiny-jitter rejection, and `GestureEngine` center-zone stroke/multi-contact-cancel/disabled integration tests), `cargo build --release --target x86_64-pc-windows-msvc`: **PASS**
- 144-DPI visual inspection (`General`, `Shapes` showing all 10 light-blue miniature glyphs + `Min size 18%` + `Match strictness 72%` + bound actions, `Zones`, `Advanced`, `About`): confirmed 8-page sidebar spacing, zero overlaps/clipping, and integer `%` readouts: **PASS**
- Live `D:\dm3\EdgeTap` upgrade via `EdgeTap.exe --silent --install-dir D:\dm3\EdgeTap` (`DisplayVersion=0.25.0`, user `config.toml` SHA-256 unchanged `07820353...F31`, installed `edgetap.exe` SHA-256 matched `checksums.txt`, `PID 15164`: `0.79 MB` WS trimmed / `1.94 MB` private / `0.0 ms` CPU delta over 5s / `7` threads / `165` handles): **PASS**
- Real human finger drawings of `Circle`/`Square`/`Triangle`/`Z`/`W`/`N`/`M`/`V`/`U`/`S` on a physical laptop touchpad and interactive clicks on the `Shapes` editor dropdowns: **NOT VERIFIED** (synthetic tests verify all 10 patterns forward & reversed through `GestureEngine`).
