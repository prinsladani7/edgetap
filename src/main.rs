#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("EdgeTap targets Windows 11 (x86_64-pc-windows-msvc).");
}

#[cfg(windows)]
fn main() {
    use std::path::PathBuf;
    use std::sync::Arc;

    use edgetap::app::{AppController, SingleInstanceGuard, set_autostart_enabled};
    use edgetap::config::EdgeTapConfig;

    let args: Vec<String> = std::env::args().collect();
    let is_cli = args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--probe-backends"
                | "--diagnostics"
                | "--verify-roundtrip"
                | "--benchmark"
                | "--uninstall-autostart"
                | "--help"
                | "-h"
                | "--version"
        )
    });

    if is_cli {
        attach_parent_console_if_available();
    }

    if args.iter().any(|a| a == "--version") {
        println!("EdgeTap {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "EdgeTap {} — Native Windows 11 Touchpad Edge Customizer",
            env!("CARGO_PKG_VERSION")
        );
        println!("Flags:");
        println!("  --config <path>        Use custom TOML config file");
        println!(
            "  --probe-backends       Probe PTP, WM_POINTER, Core Audio, WMI brightness (read-only)"
        );
        println!(
            "  --verify-roundtrip     Test Core Audio & WMI brightness write+readback+restore"
        );
        println!("  --diagnostics          Write diagnostic report markdown and print summary");
        println!("  --background           Start minimized to the system tray");
        println!("  --uninstall-autostart  Remove HKCU Run\\EdgeTap entry");
        return;
    }

    if args.iter().any(|a| a == "--uninstall-autostart") {
        match set_autostart_enabled(false, &PathBuf::new()) {
            Ok(()) => {
                println!("Removed HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\EdgeTap")
            }
            Err(e) => {
                eprintln!("Failed to remove autostart entry: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let config_path = match args.iter().position(|a| a == "--config") {
        Some(idx) => match args.get(idx + 1) {
            Some(val) if !val.starts_with('-') => PathBuf::from(val),
            _ => {
                eprintln!("Missing or invalid path after --config");
                std::process::exit(1);
            }
        },
        None => EdgeTapConfig::default_config_path(),
    };

    if args.iter().any(|a| a == "--probe-backends") {
        run_backend_probe(false);
        return;
    }

    if args.iter().any(|a| a == "--verify-roundtrip") {
        run_backend_probe(true);
        return;
    }

    if args.iter().any(|a| a == "--benchmark") {
        run_benchmarks();
        return;
    }

    if args.iter().any(|a| a == "--diagnostics") {
        let ctrl = match AppController::start(config_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("EdgeTap init failed: {e}");
                std::process::exit(1);
            }
        };
        let include_dxva2 = args.iter().any(|a| a == "--dxva2");
        let diag_res = ctrl.export_diagnostics(include_dxva2);
        if let Ok(mut inner) = Arc::try_unwrap(ctrl) {
            inner.shutdown();
        }
        match diag_res {
            Ok(path) => {
                println!("Diagnostic report saved: {}", path.display());
                if let Ok(md) = std::fs::read_to_string(&path) {
                    println!("{md}");
                }
            }
            Err(e) => {
                eprintln!("Diagnostics export failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let _guard = match SingleInstanceGuard::acquire() {
        Ok(g) => g,
        Err(msg) => {
            // Focus the already-running EdgeTap app window instead of showing an error popup.
            if !args.iter().any(|a| a == "--background") && edgetap::tray::focus_existing_instance()
            {
                return;
            }
            if !args.iter().any(|a| a == "--background") {
                show_already_running_notice(&msg);
            }
            std::process::exit(0);
        }
    };

    let controller = match AppController::start(config_path) {
        Ok(c) => c,
        Err(e) => {
            show_error_notice(&e);
            std::process::exit(1);
        }
    };

    let open_window_on_start = !args.iter().any(|a| a == "--background");
    let loop_res = edgetap::tray::run_tray_loop(Arc::clone(&controller), open_window_on_start);
    if let Ok(mut inner) = Arc::try_unwrap(controller) {
        inner.shutdown();
    }
    if let Err(e) = loop_res {
        show_error_notice(&e);
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run_backend_probe(write_roundtrip: bool) {
    use edgetap::actions::brightness::{BrightnessControl, WmiBrightness};
    use edgetap::actions::volume::{CoreAudioVolume, VolumeControl};
    use edgetap::input::ptp_raw_input::discover_ptp_devices;
    use edgetap::input::ptp_wm_pointer::probe_wm_pointer_support;
    use std::time::Instant;

    println!("=== EdgeTap Backend Probe (roundtrip={write_roundtrip}) ===");
    let raw_devs = discover_ptp_devices();
    println!("RawInput PTP (0x0D/0x05) count: {}", raw_devs.len());
    for d in &raw_devs {
        println!(
            "  VID:{:04X} PID:{:04X} slots={} rect={:?} conf={}",
            d.vendor_id, d.product_id, d.finger_slots, d.physical_rect, d.has_confidence_bit
        );
    }
    let wm = probe_wm_pointer_support();
    println!(
        "WM_POINTER exports: regWin={} regThread={} getInfo={} touchpads={}",
        wm.has_register_window,
        wm.has_register_thread,
        wm.has_get_pointer_touchpad_info,
        wm.touchpad_devices.len()
    );

    println!("\n-- Core Audio --");
    match CoreAudioVolume::new() {
        Ok(vol) => {
            let name = vol.endpoint_name().unwrap_or_else(|e| format!("err:{e}"));
            let t0 = Instant::now();
            let orig = vol.get_scalar();
            let read_us = t0.elapsed().as_micros();
            let muted = vol.is_muted();
            println!("  Endpoint: {name}");
            println!("  Scalar: {orig:?} (read latency: {read_us} us), Muted: {muted:?}");
            if write_roundtrip {
                if let Ok(orig_val) = orig {
                    let test_val = if orig_val > 0.90 {
                        orig_val - 0.01
                    } else {
                        orig_val + 0.01
                    };
                    let tw = Instant::now();
                    let set_res = vol.set_scalar(test_val);
                    let write_us = tw.elapsed().as_micros();
                    let after = vol.get_scalar();
                    let restore = vol.set_scalar(orig_val);
                    println!(
                        "  Roundtrip: {orig_val:.4} -> {test_val:.4} set={set_res:?} ({write_us} us) readback={after:?} restore={restore:?}"
                    );
                }
            }
        }
        Err(e) => println!("  Unavailable: {e}"),
    }

    println!("\n-- WMI Internal Brightness --");
    match WmiBrightness::new() {
        Ok(bri) => {
            let caps = bri.capabilities();
            println!("  Caps: {caps:?}");
            let t0 = Instant::now();
            let orig = bri.get_current();
            let read_ms = t0.elapsed().as_millis();
            println!("  CurrentBrightness: {orig:?} (read latency: {read_ms} ms)");
            if write_roundtrip {
                if let Ok(orig_val) = orig {
                    let target = if orig_val >= 99 {
                        orig_val - 1
                    } else {
                        orig_val + 1
                    };
                    let tw = Instant::now();
                    let rb = bri.set_percent(target);
                    let write_ms = tw.elapsed().as_millis();
                    let restore = bri.set_percent(orig_val);
                    println!(
                        "  Roundtrip: {orig_val}% -> {target}% readback={rb:?} ({write_ms} ms) restore={restore:?}"
                    );
                }
            }
        }
        Err(e) => println!("  Unavailable: {e}"),
    }
}

#[cfg(windows)]
fn run_benchmarks() {
    use edgetap::actions::brightness::{BrightnessControl, WmiBrightness};
    use edgetap::actions::volume::{CoreAudioVolume, VolumeControl};
    use edgetap::config::EdgeTapConfig;
    use edgetap::events::{
        ContactPhase, ContactSample, CoordinateSpace, InputEvent, InputSource, SystemSnapshot,
    };
    use edgetap::gesture::GestureEngine;
    use std::time::Instant;

    println!("=== EdgeTap Performance Benchmark ===");
    // 1. Pure gesture engine event-flood throughput (100,000 events)
    let mut engine = GestureEngine::new(EdgeTapConfig::default(), false);
    let snap = SystemSnapshot {
        volume_percent: Some(50.0),
        brightness_percent: Some(50.0),
    };
    let n = 100_000usize;
    let t0 = Instant::now();
    let mut emitted = 0usize;
    emitted += engine
        .on_event(
            InputEvent::Contact(ContactSample {
                source: InputSource::RawInputPtp,
                device_id: None,
                contact_id: 0,
                x: 0.95,
                y: 0.80,
                coordinate_space: CoordinateSpace::TouchpadNormalized,
                device_rect: None,
                contact_count: 1,
                confidence: true,
                button_pressed: false,
                phase: ContactPhase::Down,
                timestamp_ms: 0,
            }),
            snap,
        )
        .len();
    for i in 1..n {
        let y = 0.80 - ((i % 600) as f32 * 0.001);
        emitted += engine
            .on_event(
                InputEvent::Contact(ContactSample {
                    source: InputSource::RawInputPtp,
                    device_id: None,
                    contact_id: 0,
                    x: 0.95,
                    y,
                    coordinate_space: CoordinateSpace::TouchpadNormalized,
                    device_rect: None,
                    contact_count: 1,
                    confidence: true,
                    button_pressed: false,
                    phase: ContactPhase::Move,
                    timestamp_ms: i as u64,
                }),
                snap,
            )
            .len();
    }
    let dt = t0.elapsed();
    let ns_per_ev = dt.as_nanos() as f64 / n as f64;
    println!(
        "Engine flood: {n} events in {:.2} ms ({ns_per_ev:.1} ns/event, throttled emits={emitted})",
        dt.as_secs_f64() * 1000.0
    );

    // 2. Warmed-up Core Audio latency (read + write + restore, 10 samples)
    if let Ok(vol) = CoreAudioVolume::new() {
        if let Ok(orig) = vol.get_scalar() {
            let mut set_us = Vec::new();
            for i in 0..10 {
                let target = if i % 2 == 0 {
                    orig
                } else if orig > 0.90 {
                    orig - 0.01
                } else {
                    orig + 0.01
                };
                let s = Instant::now();
                if vol.set_scalar(target).is_ok() {
                    set_us.push(s.elapsed().as_micros());
                }
            }
            let _ = vol.set_scalar(orig);
            set_us.sort_unstable();
            if !set_us.is_empty() {
                let p50 = set_us[set_us.len() / 2];
                let p95 = set_us[(set_us.len() - 1).min((set_us.len() * 95) / 100)];
                println!(
                    "Core Audio set_scalar (warmed, n={}): p50={p50} us, p95={p95} us, max={} us",
                    set_us.len(),
                    set_us[set_us.len() - 1]
                );
            }
        }
    }

    // 3. Warmed-up WMI brightness read + write + restore latency (5 samples)
    if let Ok(bri) = WmiBrightness::new() {
        if let Ok(orig) = bri.get_current() {
            let mut read_ms = Vec::new();
            let mut set_ms = Vec::new();
            for _ in 0..5 {
                let sr = Instant::now();
                if bri.get_current().is_ok() {
                    read_ms.push(sr.elapsed().as_secs_f64() * 1000.0);
                }
                let target = if orig >= 99 { orig - 1 } else { orig + 1 };
                let sw = Instant::now();
                if bri.set_percent(target).is_ok() {
                    set_ms.push(sw.elapsed().as_secs_f64() * 1000.0);
                }
            }
            let _ = bri.set_percent(orig);
            read_ms.sort_by(|a, b| a.total_cmp(b));
            set_ms.sort_by(|a, b| a.total_cmp(b));
            if !read_ms.is_empty() {
                println!(
                    "WMI get_current (n={}): p50={:.2} ms, max={:.2} ms",
                    read_ms.len(),
                    read_ms[read_ms.len() / 2],
                    read_ms[read_ms.len() - 1]
                );
            }
            if !set_ms.is_empty() {
                println!(
                    "WMI set_percent+readback (n={}): p50={:.2} ms, max={:.2} ms",
                    set_ms.len(),
                    set_ms[set_ms.len() / 2],
                    set_ms[set_ms.len() - 1]
                );
            }
        }
    }
}

#[cfg(windows)]
fn attach_parent_console_if_available() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[cfg(windows)]
fn show_already_running_notice(msg: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;
    let t: Vec<u16> = "EdgeTap\0".encode_utf16().collect();
    let b: Vec<u16> = msg.encode_utf16().chain(Some(0)).collect();
    let _ = unsafe {
        MessageBoxW(
            None,
            PCWSTR(b.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        )
    };
}

#[cfg(windows)]
fn show_error_notice(msg: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;
    let t: Vec<u16> = "EdgeTap Error\0".encode_utf16().collect();
    let b: Vec<u16> = msg.encode_utf16().chain(Some(0)).collect();
    let _ = unsafe {
        MessageBoxW(
            None,
            PCWSTR(b.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONERROR,
        )
    };
}
