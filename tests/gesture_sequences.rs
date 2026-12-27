use edgetap::config::EdgeTapConfig;
use edgetap::events::{
    ContactPhase, ContactSample, CoordinateSpace, Corner, GestureCommand, InputEvent, InputSource,
    PhysicalRect, ResetReason, SystemSnapshot, TapCount,
};
use edgetap::gesture::{GestureEngine, Zone, ZoneMap};

fn snap(vol: f32, bri: f32) -> SystemSnapshot {
    SystemSnapshot {
        volume_percent: Some(vol),
        brightness_percent: Some(bri),
    }
}

fn contact(id: u32, x: f32, y: f32, phase: ContactPhase, count: u8, ts: u64) -> InputEvent {
    InputEvent::Contact(ContactSample {
        source: InputSource::RawInputPtp,
        device_id: Some("test-ptp".to_string()),
        contact_id: id,
        x,
        y,
        coordinate_space: CoordinateSpace::TouchpadNormalized,
        device_rect: Some(PhysicalRect {
            width_mm: 111.2,
            height_mm: 63.3,
        }),
        contact_count: count,
        confidence: true,
        button_pressed: false,
        phase,
        timestamp_ms: ts,
    })
}

fn volumes(cmds: &[GestureCommand]) -> Vec<f32> {
    cmds.iter()
        .filter_map(|c| match c {
            GestureCommand::SetVolumePercent { percent, .. } => Some(*percent),
            _ => None,
        })
        .collect()
}

fn brightnesses(cmds: &[GestureCommand]) -> Vec<f32> {
    cmds.iter()
        .filter_map(|c| match c {
            GestureCommand::SetBrightnessPercent { percent, .. } => Some(*percent),
            _ => None,
        })
        .collect()
}

fn taps(cmds: &[GestureCommand]) -> Vec<(Corner, TapCount)> {
    cmds.iter()
        .filter_map(|c| match c {
            GestureCommand::CornerTap {
                corner, tap_count, ..
            } => Some((*corner, *tap_count)),
            _ => None,
        })
        .collect()
}

#[test]
fn g01_right_edge_up_increases_volume_monotonically() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    // Start in right edge strip (x=0.95, y=0.70 — outside corners).
    assert!(
        volumes(&engine.on_event(contact(0, 0.95, 0.70, ContactPhase::Down, 1, 0), s)).is_empty()
    );

    // Below deadzone (0.03): no action.
    assert!(
        volumes(&engine.on_event(contact(0, 0.95, 0.68, ContactPhase::Move, 1, 100), s)).is_empty()
    );

    // Move upward past deadzone with spacing >= update interval.
    let mut emitted = Vec::new();
    for (i, y) in [0.60, 0.50, 0.40, 0.30].iter().enumerate() {
        let ts = 200 + (i as u64) * 120;
        emitted.extend(volumes(
            &engine.on_event(contact(0, 0.95, *y, ContactPhase::Move, 1, ts), s),
        ));
    }
    assert!(
        emitted.len() >= 3,
        "expected multiple volume steps, got {emitted:?}"
    );
    assert!(
        emitted.windows(2).all(|w| w[1] > w[0]),
        "volume not monotonic: {emitted:?}"
    );
    assert!(*emitted.first().unwrap() > 50.0);
}

#[test]
fn g02_right_edge_down_decreases_and_clamps_volume() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(10.0, 50.0);

    engine.on_event(contact(0, 0.95, 0.25, ContactPhase::Down, 1, 0), s);
    let mut emitted =
        volumes(&engine.on_event(contact(0, 0.95, 0.70, ContactPhase::Move, 1, 150), s));
    emitted.extend(volumes(
        &engine.on_event(contact(0, 0.95, 0.98, ContactPhase::Move, 1, 300), s),
    ));
    assert_eq!(emitted.last().copied(), Some(0.0));

    // Upper clamp check.
    let s_hi = snap(95.0, 50.0);
    engine.on_event(contact(1, 0.95, 0.80, ContactPhase::Down, 1, 500), s_hi);
    let hi = volumes(&engine.on_event(contact(1, 0.95, 0.05, ContactPhase::Move, 1, 650), s_hi));
    assert_eq!(hi.last().copied(), Some(100.0));
}

#[test]
fn g03_g04_left_edge_vertical_brightness_and_clamp() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 40.0);

    // Start in left edge strip (x=0.05, y=0.65 — outside corners); slide UP increases brightness.
    engine.on_event(contact(0, 0.05, 0.65, ContactPhase::Down, 1, 0), s);
    let up = brightnesses(&engine.on_event(contact(0, 0.05, 0.35, ContactPhase::Move, 1, 200), s));
    assert!(!up.is_empty() && up[0] > 40.0);
    engine.on_event(contact(0, 0.05, 0.35, ContactPhase::Up, 1, 250), s);

    // Slide DOWN decreases & clamps at 0.
    let s_low = snap(50.0, 5.0);
    engine.on_event(contact(0, 0.05, 0.30, ContactPhase::Down, 1, 500), s_low);
    let dn =
        brightnesses(&engine.on_event(contact(0, 0.05, 0.78, ContactPhase::Move, 1, 700), s_low));
    assert_eq!(dn.last().copied(), Some(0.0));
}

#[test]
fn bottom_edge_default_emits_horizontal_media_seek_steps() {
    use edgetap::events::EdgeStepKind;

    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    // Bottom edge default is MediaSeek: slide right seeks forward, slide left seeks backward.
    engine.on_event(contact(0, 0.35, 0.95, ContactPhase::Down, 1, 0), s);
    let fwd = engine.on_event(contact(0, 0.56, 0.95, ContactPhase::Move, 1, 100), s);
    let fwd_step = fwd.iter().find_map(|c| match c {
        GestureCommand::StepEdge { kind, steps, .. } => Some((*kind, *steps)),
        _ => None,
    });
    assert_eq!(fwd_step, Some((EdgeStepKind::MediaSeek, 3)));

    // Move back left of start (x: 0.56 -> 0.20 => raw delta = -0.15 => negative seek steps).
    let back = engine.on_event(contact(0, 0.20, 0.95, ContactPhase::Move, 1, 250), s);
    let back_step = back.iter().find_map(|c| match c {
        GestureCommand::StepEdge { kind, steps, .. } => Some((*kind, *steps)),
        _ => None,
    });
    assert!(matches!(back_step, Some((EdgeStepKind::MediaSeek, n)) if n < 0));
}

#[test]
fn g05_start_outside_edge_then_enter_does_not_trigger() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    engine.on_event(contact(0, 0.50, 0.50, ContactPhase::Down, 1, 0), s);
    let a = engine.on_event(contact(0, 0.95, 0.50, ContactPhase::Move, 1, 120), s);
    let b = engine.on_event(contact(0, 0.95, 0.25, ContactPhase::Move, 1, 260), s);
    assert!(volumes(&a).is_empty() && volumes(&b).is_empty());
}

#[test]
fn g06_movements_under_deadzone_emit_nothing() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    engine.on_event(contact(0, 0.95, 0.50, ContactPhase::Down, 1, 0), s);
    assert!(
        volumes(&engine.on_event(contact(0, 0.95, 0.48, ContactPhase::Move, 1, 120), s)).is_empty()
    );
    assert!(
        volumes(&engine.on_event(contact(0, 0.95, 0.52, ContactPhase::Move, 1, 240), s)).is_empty()
    );
    assert!(
        volumes(&engine.on_event(contact(0, 0.95, 0.51, ContactPhase::Up, 1, 300), s)).is_empty()
    );
}

#[test]
fn g07_double_tap_waits_for_triple_window_then_fires_once() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    // Tap 1 in top-left corner
    assert!(taps(&engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 0), s)).is_empty());
    assert!(taps(&engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Up, 1, 60), s)).is_empty());

    // Tap 2 in same corner inside 350ms
    assert!(
        taps(&engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 180), s)).is_empty()
    );
    assert!(taps(&engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Up, 1, 240), s)).is_empty());

    // Before timeout expires (240 + 350 = 590), double MUST NOT fire.
    assert!(taps(&engine.on_tick(589)).is_empty());

    // At deadline, double fires exactly once.
    assert_eq!(
        taps(&engine.on_tick(590)),
        vec![(Corner::TopLeft, TapCount::Double)]
    );
    assert!(taps(&engine.on_tick(900)).is_empty());
    assert_eq!(engine.next_deadline_ms(), None);
}

#[test]
fn g08_triple_tap_fires_only_triple_never_double() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    for (down, up) in [(0, 50), (150, 200), (320, 380)] {
        assert!(
            taps(&engine.on_event(contact(0, 0.95, 0.05, ContactPhase::Down, 1, down), s))
                .is_empty()
        );
        let out = taps(&engine.on_event(contact(0, 0.95, 0.05, ContactPhase::Up, 1, up), s));
        if up == 380 {
            assert_eq!(out, vec![(Corner::TopRight, TapCount::Triple)]);
        } else {
            assert!(out.is_empty());
        }
    }
    // No delayed double tap ever arrives.
    assert!(taps(&engine.on_tick(2000)).is_empty());
}

#[test]
fn g09_two_taps_different_corners_do_not_combine() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 0), s);
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Up, 1, 50), s);
    engine.on_event(contact(0, 0.95, 0.05, ContactPhase::Down, 1, 150), s);
    engine.on_event(contact(0, 0.95, 0.05, ContactPhase::Up, 1, 200), s);
    assert!(taps(&engine.on_tick(1000)).is_empty());
}

#[test]
fn g10_tap_drift_or_long_duration_cancels_safely() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    // Drift beyond 2% diagonal cancels tap 1.
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 0), s);
    engine.on_event(contact(0, 0.12, 0.12, ContactPhase::Move, 1, 40), s);
    engine.on_event(contact(0, 0.12, 0.12, ContactPhase::Up, 1, 60), s);
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 160), s);
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Up, 1, 200), s);
    assert!(taps(&engine.on_tick(1000)).is_empty());

    // Long press (> 250 ms) cancels sequence.
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 1100), s);
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Up, 1, 1140), s);
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 1250), s);
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Up, 1, 1600), s);
    assert!(taps(&engine.on_tick(3000)).is_empty());
}

#[test]
fn g11_second_contact_cancels_active_one_finger_slide() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    engine.on_event(contact(0, 0.95, 0.70, ContactPhase::Down, 1, 0), s);
    assert!(
        !volumes(&engine.on_event(contact(0, 0.95, 0.55, ContactPhase::Move, 1, 150), s))
            .is_empty()
    );

    // Second finger arrives: cancel and do NOT emit further volume writes or restore stale value.
    let cancel_ev = engine.on_event(contact(1, 0.50, 0.50, ContactPhase::Down, 2, 200), s);
    assert!(volumes(&cancel_ev).is_empty());
    let after = engine.on_event(contact(0, 0.95, 0.10, ContactPhase::Move, 1, 400), s);
    assert!(volumes(&after).is_empty());
}

#[test]
fn corner_priority_beats_edge_strips() {
    let zones = ZoneMap::from(&EdgeTapConfig::default().zones);
    assert_eq!(zones.classify(0.95, 0.05), Zone::Corner(Corner::TopRight));
    assert_eq!(
        zones.classify(0.95, 0.95),
        Zone::Corner(Corner::BottomRight)
    );
    assert_eq!(zones.classify(0.05, 0.95), Zone::Corner(Corner::BottomLeft));
    assert_eq!(zones.classify(0.05, 0.05), Zone::Corner(Corner::TopLeft));
    assert_eq!(
        zones.classify(0.95, 0.50),
        Zone::Edge(edgetap::config::Edge::Right)
    );
    assert_eq!(
        zones.classify(0.50, 0.95),
        Zone::Edge(edgetap::config::Edge::Bottom)
    );
    assert_eq!(zones.classify(0.50, 0.50), Zone::Center);
}

#[test]
fn invalid_coordinates_and_mismatched_spaces_are_rejected() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    let nan_sample = ContactSample {
        source: InputSource::RawInputPtp,
        device_id: None,
        contact_id: 0,
        x: f32::NAN,
        y: 0.5,
        coordinate_space: CoordinateSpace::TouchpadNormalized,
        device_rect: None,
        contact_count: 1,
        confidence: true,
        button_pressed: false,
        phase: ContactPhase::Down,
        timestamp_ms: 0,
    };
    assert!(nan_sample.validate().is_err());
    assert!(
        engine
            .on_event(InputEvent::Contact(nan_sample), s)
            .is_empty()
    );

    let oob_sample = ContactSample {
        source: InputSource::RawInputPtp,
        device_id: None,
        contact_id: 0,
        x: 1.5,
        y: 0.5,
        coordinate_space: CoordinateSpace::TouchpadNormalized,
        device_rect: None,
        contact_count: 1,
        confidence: true,
        button_pressed: false,
        phase: ContactPhase::Down,
        timestamp_ms: 10,
    };
    assert!(oob_sample.validate().is_err());

    let forged_screen = ContactSample {
        source: InputSource::MouseHookScreenEdge,
        device_id: None,
        contact_id: 0,
        x: 0.95,
        y: 0.5,
        coordinate_space: CoordinateSpace::TouchpadNormalized,
        device_rect: None,
        contact_count: 1,
        confidence: true,
        button_pressed: false,
        phase: ContactPhase::Down,
        timestamp_ms: 20,
    };
    assert!(forged_screen.validate().is_err());

    // Low-confidence palm contact cancels safely.
    let palm = ContactSample {
        source: InputSource::RawInputPtp,
        device_id: None,
        contact_id: 0,
        x: 0.95,
        y: 0.5,
        coordinate_space: CoordinateSpace::TouchpadNormalized,
        device_rect: None,
        contact_count: 1,
        confidence: false,
        button_pressed: false,
        phase: ContactPhase::Down,
        timestamp_ms: 30,
    };
    assert!(engine.on_event(InputEvent::Contact(palm), s).is_empty());
    assert_eq!(engine.state_name(), "Idle");

    // Reset releases active state without emitting any overwrite command.
    engine.on_event(contact(0, 0.95, 0.70, ContactPhase::Down, 1, 100), s);
    assert!(
        engine
            .on_event(InputEvent::Reset(ResetReason::PowerSuspendOrResume), s)
            .is_empty()
    );
    assert_eq!(engine.state_name(), "Idle");
}

#[test]
fn screen_edge_fallback_respects_flag_and_protects_os_corners() {
    let s = snap(50.0, 50.0);
    let mut disabled = GestureEngine::new(EdgeTapConfig::default(), false);
    let ev = InputEvent::ScreenPointer {
        x: 1915.0,
        y: 500.0,
        screen_width: 1920.0,
        screen_height: 1080.0,
        button_down: true,
        timestamp_ms: 0,
    };
    assert!(disabled.on_event(ev.clone(), s).is_empty());

    let mut enabled = GestureEngine::new(EdgeTapConfig::default(), true);
    enabled.on_event(ev, s);
    let moved = enabled.on_event(
        InputEvent::ScreenPointer {
            x: 1915.0,
            y: 300.0,
            screen_width: 1920.0,
            screen_height: 1080.0,
            button_down: true,
            timestamp_ms: 200,
        },
        s,
    );
    assert!(!volumes(&moved).is_empty());

    // Screen corners (close button / Start button) must return Center.
    let z = ZoneMap::from(&EdgeTapConfig::default().zones);
    assert_eq!(
        z.classify_screen_edge(1915.0, 10.0, 1920.0, 1080.0),
        Zone::Center
    );
    assert_eq!(
        z.classify_screen_edge(5.0, 1070.0, 1920.0, 1080.0),
        Zone::Center
    );
}

#[test]
fn baseline_latch_avoids_cumulative_rounding_drift_and_rate_limits() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    engine.on_event(contact(0, 0.95, 0.60, ContactPhase::Down, 1, 0), s);
    // Flood 200 rapid events within 50ms: update_hz=12 (83ms interval) must throttle heavily.
    let mut count = 0;
    for i in 0..200u64 {
        let y = 0.60 - (i as f32 * 0.002);
        count +=
            volumes(&engine.on_event(contact(0, 0.95, y, ContactPhase::Move, 1, i / 4), s)).len();
    }
    assert!(
        count <= 2,
        "expected rate limiting <=2 writes in 50ms, got {count}"
    );

    // Slide well past deadzone and wait past rate interval -> value increases significantly.
    let peak = volumes(&engine.on_event(contact(0, 0.95, 0.25, ContactPhase::Move, 1, 200), s));
    assert!(
        peak.last().copied().unwrap_or(0.0) >= 70.0,
        "expected >=70%, got {peak:?}"
    );

    // Returning to exact start coordinate after large slide returns to exact baseline 50%.
    let back = volumes(&engine.on_event(contact(0, 0.95, 0.60, ContactPhase::Up, 1, 500), s));
    assert_eq!(back.last().copied(), Some(50.0));
}

#[cfg(windows)]
#[test]
fn latitude_5420_hid_physical_units_decode_correctly() {
    use edgetap::input::ptp::{hid_physical_span_mm, normalize_logical};
    // Exact values observed on Dell Latitude 5420 Synaptics PTP (VID:06CB PID:CE65):
    // X: Log=[0,1336], Phys=[0,1112], Units=0x11 (SI cm), Exp=14 (-2 -> 0.01 cm = 0.1 mm)
    // Y: Log=[0,760],  Phys=[0,633],  Units=0x11 (SI cm), Exp=14 (-2 -> 0.01 cm = 0.1 mm)
    let w = hid_physical_span_mm(0, 1112, 0x11, 14).unwrap();
    let h = hid_physical_span_mm(0, 633, 0x11, 14).unwrap();
    assert!((w - 111.2).abs() < 0.05, "expected 111.2mm, got {w}");
    assert!((h - 63.3).abs() < 0.05, "expected 63.3mm, got {h}");
    assert_eq!(normalize_logical(0, 0, 1336), Some(0.0));
    assert_eq!(normalize_logical(1336, 0, 1336), Some(1.0));
}

#[test]
fn tap_press_expires_at_exact_deadline_without_busy_spin() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);
    // Start a press in TopLeft (default tap_max_duration_ms = 250).
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 100), s);
    assert_eq!(engine.next_deadline_ms(), Some(350));
    // Ticking at exact deadline 350 MUST clear Pressed state and deadline so recv_timeout won't spin.
    assert!(taps(&engine.on_tick(350)).is_empty());
    assert_eq!(engine.next_deadline_ms(), None);
    assert_eq!(engine.state_name(), "Idle");
}

#[test]
fn update_config_applies_new_zones_and_screen_edge_mode_live() {
    let mut cfg = EdgeTapConfig::default();
    let mut engine = GestureEngine::new(cfg.clone(), false);
    let s = snap(50.0, 50.0);

    // At default right_edge_ratio = 0.12, x=0.80 is Center (no volume command).
    engine.on_event(contact(0, 0.80, 0.60, ContactPhase::Down, 1, 0), s);
    assert!(
        volumes(&engine.on_event(contact(0, 0.80, 0.30, ContactPhase::Move, 1, 150), s)).is_empty()
    );
    engine.on_event(contact(0, 0.80, 0.30, ContactPhase::Up, 1, 200), s);

    // Widening right_edge_ratio to 0.25 and reloading config MUST activate x=0.80 live.
    cfg.zones.right_edge_ratio = 0.25;
    engine.update_config(cfg, true);
    engine.on_event(contact(0, 0.80, 0.60, ContactPhase::Down, 1, 300), s);
    assert!(
        !volumes(&engine.on_event(contact(0, 0.80, 0.30, ContactPhase::Move, 1, 450), s))
            .is_empty()
    );
}

#[test]
fn top_and_left_extra_edges_emit_stepped_scroll_tabs_and_seek() {
    use edgetap::config::EdgeAction;
    use edgetap::events::EdgeStepKind;

    let mut cfg = EdgeTapConfig::default();
    cfg.extra_edges.left_action = EdgeAction::ScrollVertical;
    cfg.extra_edges.top_action = EdgeAction::TabSwitch;
    cfg.extra_edges.step_ratio = 0.05;
    let mut engine = GestureEngine::new(cfg, false);
    let s = snap(50.0, 50.0);

    // Top edge swipe right (x: 0.30 -> 0.50, delta=0.20, deadzone=0.03 => eff=0.17 => 3 tab steps).
    engine.on_event(contact(0, 0.30, 0.05, ContactPhase::Down, 1, 0), s);
    let cmds = engine.on_event(contact(0, 0.50, 0.05, ContactPhase::Move, 1, 100), s);
    let step = cmds.iter().find_map(|c| match c {
        GestureCommand::StepEdge { kind, steps, .. } => Some((*kind, *steps)),
        _ => None,
    });
    assert_eq!(step, Some((EdgeStepKind::TabSwitch, 3)));
    engine.on_event(contact(0, 0.50, 0.05, ContactPhase::Up, 1, 150), s);

    // Left edge swipe up (y: 0.60 -> 0.45, delta=0.15, eff=0.12 => 2 scroll notches).
    engine.on_event(contact(1, 0.05, 0.60, ContactPhase::Down, 1, 300), s);
    let scmds = engine.on_event(contact(1, 0.05, 0.45, ContactPhase::Move, 1, 400), s);
    let sstep = scmds.iter().find_map(|c| match c {
        GestureCommand::StepEdge { kind, steps, .. } => Some((*kind, *steps)),
        _ => None,
    });
    assert_eq!(sstep, Some((EdgeStepKind::ScrollVertical, 2)));

    // Reverse scroll back toward start emits negative notch cleanly without drift.
    let back = engine.on_event(contact(1, 0.05, 0.55, ContactPhase::Move, 1, 500), s);
    let bstep = back.iter().find_map(|c| match c {
        GestureCommand::StepEdge { kind, steps, .. } => Some((*kind, *steps)),
        _ => None,
    });
    assert_eq!(bstep, Some((EdgeStepKind::ScrollVertical, -2)));
}

#[cfg(windows)]
#[test]
fn hid_english_inch_and_invalid_units_decode_safely() {
    use edgetap::input::ptp::{hid_physical_span_mm, normalize_logical};
    // English Linear (0x13), exp -2 (0.01 inch), 400 -> 4.00 inches = 101.6 mm.
    let mm = hid_physical_span_mm(0, 400, 0x13, 14).expect("valid inch span");
    assert!((mm - 101.6).abs() < 0.05, "expected 101.6 mm, got {mm}");
    assert_eq!(hid_physical_span_mm(100, 100, 0x11, 14), None);
    assert_eq!(hid_physical_span_mm(0, 100, 0x00, 0), None);
    assert_eq!(normalize_logical(50, 50, 50), None);
}

#[cfg(windows)]
#[test]
fn parallel_mode_5_slot_ptp_ignores_zero_padded_trailing_slots() {
    use edgetap::input::ptp_raw_input::{PtpActiveContact, PtpSlotObservation, decode_ptp_frame};
    use std::collections::HashMap;

    // Matches live Dell Latitude 5420 Synaptics VID=06CB PID=CE65 (5 slots, RID=3).
    let mut active: HashMap<u32, PtpActiveContact> = HashMap::new();
    let mut expected = 0u8;
    let mut seen = 0u8;
    let mut seen_ids = Vec::new();
    let mut out = Vec::new();

    let pad = PtpSlotObservation {
        contact_id: 0,
        x: 0.0,
        y: 0.0,
        tip_down: false,
        confidence: false,
    };

    // Frame 1: 1 finger down (id=0) in slot 0, slots 1..4 are zero-padded garbage (id=0, tip=0).
    let f1 = [
        PtpSlotObservation {
            contact_id: 0,
            x: 0.95,
            y: 0.70,
            tip_down: true,
            confidence: true,
        },
        pad,
        pad,
        pad,
        pad,
    ];
    decode_ptp_frame(
        1,
        &f1,
        false,
        Some("synaptics"),
        None,
        10,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert!(matches!(
        &out[0],
        InputEvent::Contact(c) if c.contact_id == 0 && c.phase == ContactPhase::Down
    ));
    assert_eq!(active.len(), 1);

    // Frame 2: same finger slides up along right edge -> must be Move, NOT Down+Up!
    out.clear();
    let f2 = [
        PtpSlotObservation {
            contact_id: 0,
            x: 0.95,
            y: 0.45,
            tip_down: true,
            confidence: true,
        },
        pad,
        pad,
        pad,
        pad,
    ];
    decode_ptp_frame(
        1,
        &f2,
        false,
        Some("synaptics"),
        None,
        25,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert!(matches!(
        &out[0],
        InputEvent::Contact(c) if c.contact_id == 0 && c.phase == ContactPhase::Move && (c.y - 0.45).abs() < 1e-4
    ));

    // Frame 3: clean lift (ContactCount=1, slot 0 has tip_down=false) -> emits Up(0) once.
    out.clear();
    let f3 = [
        PtpSlotObservation {
            contact_id: 0,
            x: 0.95,
            y: 0.45,
            tip_down: false,
            confidence: true,
        },
        pad,
        pad,
        pad,
        pad,
    ];
    decode_ptp_frame(
        1,
        &f3,
        false,
        Some("synaptics"),
        None,
        40,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert!(matches!(
        &out[0],
        InputEvent::Contact(c) if c.contact_id == 0 && c.phase == ContactPhase::Up
    ));
    assert!(active.is_empty());

    // Frame 4: finger down followed by 0-count idle report (dropped tip-off) -> emits Cancel.
    out.clear();
    decode_ptp_frame(
        1,
        &f1,
        false,
        Some("synaptics"),
        None,
        100,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert_eq!(active.len(), 1);
    out.clear();
    let idle = [pad, pad, pad, pad, pad];
    decode_ptp_frame(
        0,
        &idle,
        false,
        Some("synaptics"),
        None,
        120,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert!(matches!(
        out.as_slice(),
        [InputEvent::Contact(c)] if c.contact_id == 0 && c.phase == ContactPhase::Cancel
    ));
    assert!(active.is_empty());

    // Frame 5: 2-finger frame -> emits FrameSync(2) + Down(0) + Down(1), ignores padding slots 2..4.
    out.clear();
    let two = [
        PtpSlotObservation {
            contact_id: 0,
            x: 0.2,
            y: 0.5,
            tip_down: true,
            confidence: true,
        },
        PtpSlotObservation {
            contact_id: 1,
            x: 0.6,
            y: 0.5,
            tip_down: true,
            confidence: true,
        },
        pad,
        pad,
        pad,
    ];
    decode_ptp_frame(
        2,
        &two,
        false,
        Some("synaptics"),
        None,
        200,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert_eq!(out.len(), 3);
    assert!(matches!(
        out[0],
        InputEvent::FrameSync {
            contact_count: 2,
            ..
        }
    ));
    assert!(active.len() == 2);

    // Frame 6: firmware transitions straight to 1 finger without Up(1) -> emits Move(0) + Cancel(1).
    out.clear();
    decode_ptp_frame(
        1,
        &f2,
        false,
        Some("synaptics"),
        None,
        220,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert!(matches!(
        &out[0],
        InputEvent::Contact(c) if c.contact_id == 0 && c.phase == ContactPhase::Move
    ));
    assert!(matches!(
        &out[1],
        InputEvent::Contact(c) if c.contact_id == 1 && c.phase == ContactPhase::Cancel
    ));
    assert_eq!(active.len(), 1);
}

#[test]
fn natural_finger_roll_within_default_drift_fires_double_tap() {
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let s = snap(50.0, 50.0);

    // 0.03 diagonal drift (~3.8 mm on 111x63 mm pad) must succeed with default 0.04 drift tolerance.
    engine.on_event(contact(0, 0.05, 0.05, ContactPhase::Down, 1, 0), s);
    engine.on_event(contact(0, 0.07, 0.07, ContactPhase::Move, 1, 30), s);
    engine.on_event(contact(0, 0.07, 0.07, ContactPhase::Up, 1, 60), s);

    engine.on_event(contact(0, 0.06, 0.06, ContactPhase::Down, 1, 160), s);
    engine.on_event(contact(0, 0.08, 0.08, ContactPhase::Up, 1, 210), s);

    assert_eq!(
        taps(&engine.on_tick(560)),
        vec![(Corner::TopLeft, TapCount::Double)]
    );
}

#[cfg(windows)]
#[test]
fn decode_ptp_frame_handles_seen_exceeding_expected_without_underflow() {
    use edgetap::input::ptp_raw_input::{PtpActiveContact, PtpSlotObservation, decode_ptp_frame};
    use std::collections::HashMap;

    let mut active: HashMap<u32, PtpActiveContact> = HashMap::new();
    let mut expected = 1u8;
    let mut seen = 3u8; // Corrupted/skewed state must saturate to 0, never panic.
    let mut seen_ids = Vec::new();
    let mut out = Vec::new();
    let slots = [PtpSlotObservation {
        contact_id: 0,
        x: 0.5,
        y: 0.5,
        tip_down: true,
        confidence: true,
    }];
    decode_ptp_frame(
        0,
        &slots,
        false,
        None,
        None,
        10,
        &mut active,
        &mut expected,
        &mut seen,
        &mut seen_ids,
        &mut out,
    );
    assert!(out.is_empty());
}

#[test]
fn drawn_shapes_in_center_emit_shape_drawn_and_respect_cancels() {
    use edgetap::events::ShapeKind;

    let cfg = EdgeTapConfig::default();
    let mut engine = GestureEngine::new(cfg.clone(), false);
    let s = snap(50.0, 50.0);

    // Draw a Z pattern starting in touchpad center (0.28,0.24 -> 0.72,0.24 -> 0.28,0.76 -> 0.72,0.76).
    let z_corners = [(0.28, 0.24), (0.72, 0.24), (0.28, 0.76), (0.72, 0.76)];
    let mut z_pts = Vec::new();
    for w in z_corners.windows(2) {
        for i in 0..6 {
            let t = i as f32 / 6.0;
            z_pts.push((
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            ));
        }
    }
    z_pts.push(*z_corners.last().unwrap());

    let mut ts = 100u64;
    engine.on_event(
        contact(0, z_pts[0].0, z_pts[0].1, ContactPhase::Down, 1, ts),
        s,
    );
    for &(x, y) in &z_pts[1..z_pts.len() - 1] {
        ts += 20;
        engine.on_event(contact(0, x, y, ContactPhase::Move, 1, ts), s);
    }
    ts += 20;
    let last = *z_pts.last().unwrap();
    let cmds = engine.on_event(contact(0, last.0, last.1, ContactPhase::Up, 1, ts), s);
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            GestureCommand::ShapeDrawn {
                shape: ShapeKind::Z,
                ..
            }
        )),
        "expected ShapeDrawn(Z), got {cmds:?}"
    );

    // Second contact cancels in-flight shape stroke cleanly.
    ts = 1000;
    engine.on_event(
        contact(1, z_pts[0].0, z_pts[0].1, ContactPhase::Down, 1, ts),
        s,
    );
    ts += 20;
    engine.on_event(
        contact(1, z_pts[2].0, z_pts[2].1, ContactPhase::Move, 1, ts),
        s,
    );
    ts += 10;
    engine.on_event(
        InputEvent::FrameSync {
            source: InputSource::Synthetic,
            contact_count: 2,
            timestamp_ms: ts,
        },
        s,
    );
    ts += 20;
    let cancelled = engine.on_event(contact(1, last.0, last.1, ContactPhase::Up, 1, ts), s);
    assert!(
        !cancelled
            .iter()
            .any(|c| matches!(c, GestureCommand::ShapeDrawn { .. }))
    );

    // Disabled shape gestures emit nothing.
    let mut dis_cfg = cfg;
    dis_cfg.shapes.enabled = false;
    engine.update_config(dis_cfg, false);
    ts = 2000;
    engine.on_event(
        contact(2, z_pts[0].0, z_pts[0].1, ContactPhase::Down, 1, ts),
        s,
    );
    for &(x, y) in &z_pts[1..z_pts.len() - 1] {
        ts += 20;
        engine.on_event(contact(2, x, y, ContactPhase::Move, 1, ts), s);
    }
    ts += 20;
    let disabled = engine.on_event(contact(2, last.0, last.1, ContactPhase::Up, 1, ts), s);
    assert!(
        !disabled
            .iter()
            .any(|c| matches!(c, GestureCommand::ShapeDrawn { .. }))
    );
}
