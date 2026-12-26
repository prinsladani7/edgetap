use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::actions::brightness::{BrightnessCapabilities, probe_dxva2_external_summary};
use crate::config::{ConfigLoadReport, ensure_not_reparse_point};
use crate::input::ptp::ActiveInputStatus;
use crate::input::ptp_raw_input::discover_ptp_devices;
use crate::input::ptp_wm_pointer::probe_wm_pointer_support;
use crate::logging::LocalLogger;

pub struct DiagnosticsInput<'a> {
    pub input_status: &'a ActiveInputStatus,
    pub audio_status: &'a str,
    pub brightness_caps: Option<&'a BrightnessCapabilities>,
    pub config_report: &'a ConfigLoadReport,
    pub dropped_events: u64,
    pub dropped_actions: u64,
    pub include_dxva2_probe: bool,
    pub logger: &'a LocalLogger,
}

/// Generate a privacy-safe diagnostic report (versions, device capabilities, config validation,
/// and recent technical errors only — no keystrokes, window titles, or raw touch paths).
pub fn build_diagnostics_markdown(inp: &DiagnosticsInput<'_>) -> String {
    let mut s = String::new();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    s.push_str("# EdgeTap Diagnostic Report\n\n");
    s.push_str(&format!("- Version: `{}`\n", env!("CARGO_PKG_VERSION")));
    s.push_str(&format!("- Timestamp (Unix): `{ts}`\n"));
    s.push_str(&format!(
        "- Architecture: `{}` / `{}`\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    s.push_str(&format!(
        "- Elevated (admin): `{}`\n",
        is_process_elevated()
    ));
    s.push_str(&format!(
        "- Dropped input events: `{}`\n",
        inp.dropped_events
    ));
    s.push_str(&format!(
        "- Dropped action jobs: `{}`\n",
        inp.dropped_actions
    ));
    s.push_str("\n## Active Input Mode\n\n");
    s.push_str(&format!("- Status: **{}**\n", inp.input_status.label));
    s.push_str(&format!("- Detail: {}\n", inp.input_status.detail));
    s.push_str(&format!(
        "- Coordinate space: `{}`\n",
        inp.input_status
            .coordinate_space
            .map(|c| c.label())
            .unwrap_or("none")
    ));
    s.push_str(&format!(
        "- Global single-finger touchpad delivery: `{}`\n",
        inp.input_status.global_single_finger
    ));
    s.push_str(&format!(
        "- Screen-edge fallback active: `{}`\n",
        inp.input_status.is_screen_edge_fallback
    ));

    s.push_str("\n## Windows Precision Touchpad Probes\n\n");
    let raw_devs = discover_ptp_devices();
    s.push_str(&format!(
        "- RawInput HID Precision Touchpad (`0x0D/0x05`) devices: `{}`\n",
        raw_devs.len()
    ));
    for d in &raw_devs {
        let phys = d
            .physical_rect
            .map(|r| format!("{:.1} x {:.1} mm", r.width_mm, r.height_mm))
            .unwrap_or_else(|| "unspecified".to_string());
        s.push_str(&format!(
            "  - `VID:{:04X} PID:{:04X}` InputLen={} Slots={} LogicalX={:?} LogicalY={:?} Physical={} ConfidenceBit={} ContactCount={} ScanTime={} ClickButton={}\n",
            d.vendor_id,
            d.product_id,
            d.input_report_len,
            d.finger_slots,
            d.logical_x,
            d.logical_y,
            phys,
            d.has_confidence_bit,
            d.has_contact_count,
            d.has_scan_time,
            d.has_button_1
        ));
    }

    let wm_ptr = probe_wm_pointer_support();
    s.push_str(&format!(
        "- `RegisterTouchpadCapableWindow` export: `{}`\n",
        wm_ptr.has_register_window
    ));
    s.push_str(&format!(
        "- `RegisterTouchpadCapableThread` export: `{}`\n",
        wm_ptr.has_register_thread
    ));
    s.push_str(&format!(
        "- `GetPointerTouchpadInfo` export: `{}`\n",
        wm_ptr.has_get_pointer_touchpad_info
    ));
    s.push_str(&format!(
        "- `GetPointerDevices` touchpad entries: `{}` (total pointer devices: `{}`)\n",
        wm_ptr.touchpad_devices.len(),
        wm_ptr.total_pointer_devices
    ));
    for name in &wm_ptr.touchpad_devices {
        s.push_str(&format!("  - {name}\n"));
    }

    s.push_str("\n## System Control Backends\n\n");
    s.push_str(&format!(
        "- Core Audio (master volume): {}\n",
        inp.audio_status
    ));
    match inp.brightness_caps {
        Some(bc) => {
            s.push_str(&format!(
                "- Internal brightness (root\\WMI): readable=`{}`, writable=`{}`, levels=`{}`, target=`{}`\n",
                bc.readable,
                bc.writable,
                bc.supported_levels.len(),
                bc.active_target.as_deref().unwrap_or("none")
            ));
            s.push_str(&format!("  - Status: {}\n", bc.status_message));
        }
        None => {
            s.push_str("- Internal brightness (root\\WMI): disabled or not probed\n");
        }
    }

    if inp.include_dxva2_probe {
        s.push_str("\n### Optional External Monitor Probe (DXVA2 MCCS/DDC-CI)\n\n");
        let ext = probe_dxva2_external_summary();
        if ext.is_empty() {
            s.push_str("- No physical monitors returned.\n");
        } else {
            for line in ext {
                s.push_str(&format!("- {line}\n"));
            }
        }
    }

    s.push_str("\n## Configuration Status\n\n");
    s.push_str(&format!("- Path: `{}`\n", inp.config_report.path.display()));
    s.push_str(&format!(
        "- Created default: `{}`\n",
        inp.config_report.created_default
    ));
    s.push_str(&format!(
        "- Fallback defaults active: `{}`\n",
        inp.config_report.used_fallback_defaults
    ));
    let c = &inp.config_report.config;
    s.push_str(&format!(
        "- Features: osd=`{}`, pause_in_fullscreen=`{}`, pause_hotkey=`{:?}`, left_edge=`{:?}`, top_edge=`{:?}`, bottom_edge=`{:?}`, excluded_apps_count=`{}`\n",
        c.app.show_osd,
        c.app.pause_in_fullscreen,
        c.app.pause_hotkey,
        c.extra_edges.left_action,
        c.extra_edges.top_action,
        c.extra_edges.bottom_action,
        c.app.excluded_apps.len()
    ));
    if inp.config_report.issues.is_empty() {
        s.push_str("- Validation issues: none\n");
    } else {
        s.push_str("- Validation issues:\n");
        for issue in &inp.config_report.issues {
            s.push_str(&format!("  - `{}`: {}\n", issue.key, issue.message));
        }
    }

    s.push_str("\n## Precision Touchpad Verification Steps (Windows 11)\n\n");
    s.push_str("1. Open **Settings > Bluetooth & devices > Touchpad**.\n");
    s.push_str("2. Confirm the page says *Your PC has a precision touchpad*.\n");
    s.push_str(
        "3. Toggle **Touchpad** on and check **Taps** / **Scroll & zoom** remain enabled.\n",
    );
    s.push_str("4. Run `ptp_probe.exe --interactive` to observe live `WM_INPUT` and `WM_POINTER` traces.\n");

    s.push_str("\n## Recent Technical Log Entries\n\n```text\n");
    for entry in inp.logger.recent_entries() {
        s.push_str(&entry);
        s.push('\n');
    }
    s.push_str("```\n");

    s
}

/// Write diagnostic report to `%LOCALAPPDATA%\EdgeTap\diagnostics\report-<ts>.md`.
pub fn write_diagnostics_file(config_dir: &Path, markdown: &str) -> Result<PathBuf, String> {
    let dir = config_dir.join("diagnostics");
    ensure_not_reparse_point(&dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("report-{ts}.md"));
    ensure_not_reparse_point(&path).map_err(|e| e.to_string())?;
    fs::write(&path, markdown).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn is_process_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let mut elev = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elev as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    }
    .is_ok();
    let _ = unsafe { CloseHandle(token) };
    ok && elev.TokenIsElevated != 0
}
