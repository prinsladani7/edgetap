//! EdgeTap Task 02 Feasibility Probe (`ptp_probe.exe`)
//!
//! Tests BOTH:
//! 1. `RegisterTouchpadCapableWindow` + `WM_POINTER` + `GetPointerTouchpadInfo`
//! 2. Passive Win32 Raw Input HID (`UsagePage 0x0D`, `Usage 0x05`, `RIDEV_INPUTSINK`)
//!
//! Non-interactive mode runs automated OS/API/device/registration checks without claiming
//! fabricated physical finger traces. Pass `--interactive` to collect real finger traces
//! (one-finger move, single/double/triple corner taps, two-finger pan, background focus).

#[cfg(not(windows))]
fn main() {
    eprintln!("ptp_probe is supported on Windows 11 only.");
}

#[cfg(windows)]
fn main() {
    use std::io::Write;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use edgetap::events::{InputEvent, InputSource};
    use edgetap::input::adapter::InputAdapter;
    use edgetap::input::ptp_raw_input::{RawInputPtpAdapter, discover_ptp_devices};
    use edgetap::input::ptp_wm_pointer::{WmPointerPtpAdapter, probe_wm_pointer_support};

    let args: Vec<String> = std::env::args().collect();
    let interactive = args.iter().any(|a| a == "--interactive");
    let duration_secs: u64 = args
        .windows(2)
        .find(|w| w[0] == "--seconds")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(20);

    println!("=== EdgeTap Precision Touchpad Feasibility Probe ===");
    println!("Version: {}", env!("CARGO_PKG_VERSION"));
    println!("Elevated: {}", edgetap::diagnostics::is_process_elevated());
    println!();

    println!("[1/3] RawInput HID Precision Touchpad Enumeration (0x0D/0x05):");
    let raw_devs = discover_ptp_devices();
    if raw_devs.is_empty() {
        println!("  RESULT: NONE found.");
    } else {
        for (idx, d) in raw_devs.iter().enumerate() {
            println!(
                "  Device #{idx}: VID={:04X} PID={:04X} Ver={} Usage=0x{:02X}/0x{:02X}",
                d.vendor_id, d.product_id, d.version_number, d.usage_page, d.usage
            );
            println!(
                "    InputReportLen={} FeatureReportLen={} Links={} FingerSlots={}",
                d.input_report_len, d.feature_report_len, d.link_collection_count, d.finger_slots
            );
            println!(
                "    LogicalX={:?} LogicalY={:?} PhysicalRect={:?}",
                d.logical_x, d.logical_y, d.physical_rect
            );
            println!(
                "    ConfidenceBit={} ContactCount={} ScanTime={} ClickButton1={}",
                d.has_confidence_bit, d.has_contact_count, d.has_scan_time, d.has_button_1
            );
            println!("    Path={}", d.device_path);
        }
    }

    println!();
    println!("[2/3] Win32 WM_POINTER / RegisterTouchpadCapable* API Probe:");
    let wm_probe = probe_wm_pointer_support();
    println!(
        "  RegisterTouchpadCapableWindow : {}",
        wm_probe.has_register_window
    );
    println!(
        "  RegisterTouchpadCapableThread : {}",
        wm_probe.has_register_thread
    );
    println!(
        "  GetPointerTouchpadInfo        : {}",
        wm_probe.has_get_pointer_touchpad_info
    );
    println!(
        "  Total GetPointerDevices       : {}",
        wm_probe.total_pointer_devices
    );
    println!(
        "  Touchpad entries              : {}",
        wm_probe.touchpad_devices.len()
    );
    for tp in &wm_probe.touchpad_devices {
        println!("    - {tp}");
    }
    println!(
        "  Pointer physical rect         : {:?}",
        wm_probe.physical_rect
    );

    println!();
    println!("[3/3] Non-destructive Adapter Registration Test:");
    let (tx, rx) = mpsc::sync_channel::<InputEvent>(256);

    let mut raw_adapter = RawInputPtpAdapter::new();
    match raw_adapter.start(tx.clone()) {
        Ok(()) => println!("  RawInputPtpAdapter (RIDEV_INPUTSINK) : REGISTERED OK"),
        Err(e) => println!("  RawInputPtpAdapter (RIDEV_INPUTSINK) : FAILED ({e})"),
    }

    let mut ptr_adapter = WmPointerPtpAdapter::new();
    match ptr_adapter.start(tx) {
        Ok(()) => println!("  WmPointerPtpAdapter (scoped window)  : REGISTERED OK"),
        Err(e) => println!("  WmPointerPtpAdapter (scoped window)  : FAILED ({e})"),
    }

    if !interactive {
        let _ = raw_adapter.stop();
        let _ = ptr_adapter.stop();
        println!();
        println!("Automated registration & descriptor probe complete.");
        println!("NOTE: No physical finger movement was synthesized or claimed.");
        println!("Run `ptp_probe.exe --interactive --seconds 30` and perform:");
        println!("  1. One-finger slide on the RIGHT edge (up/down)");
        println!("  2. One-finger slide on the BOTTOM edge (left/right)");
        println!("  3. Single, double, and triple taps in a corner");
        println!("  4. Two-finger pan gesture");
        println!("  5. Repeat steps 1-4 while Notepad/browser is focused (foreground test)");
        return;
    }

    println!();
    println!("=== INTERACTIVE CAPTURE ({duration_secs}s) ===");
    println!(
        "Touch the touchpad now (test 1-finger edges, corner taps, 2-finger pan, and switch focus to another app)..."
    );
    let _ = std::io::stdout().flush();

    let deadline = Instant::now() + Duration::from_secs(duration_secs);
    let mut raw_count = 0usize;
    let mut ptr_count = 0usize;
    let mut sample_logged = 0usize;

    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(InputEvent::Contact(c)) => {
                match c.source {
                    InputSource::RawInputPtp => raw_count += 1,
                    InputSource::WmPointerPtp => ptr_count += 1,
                    _ => {}
                }
                if sample_logged < 120
                    || matches!(
                        c.phase,
                        edgetap::events::ContactPhase::Down | edgetap::events::ContactPhase::Up
                    )
                {
                    println!(
                        "  [{:>6} ms] {:?} {:?} id={} count={} ({:.3}, {:.3}) conf={} btn={}",
                        c.timestamp_ms,
                        c.source,
                        c.phase,
                        c.contact_id,
                        c.contact_count,
                        c.x,
                        c.y,
                        c.confidence,
                        c.button_pressed
                    );
                    sample_logged += 1;
                }
            }
            Ok(InputEvent::FrameSync {
                source,
                contact_count,
                timestamp_ms,
            }) => {
                println!(
                    "  [{timestamp_ms:>6} ms] {source:?} FrameSync contact_count={contact_count}"
                );
            }
            Ok(other) => {
                println!("  {other:?}");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    let _ = raw_adapter.stop();
    let _ = ptr_adapter.stop();
    println!();
    println!("Summary: RawInputPtp events={raw_count}, WmPointerPtp events={ptr_count}");
}
