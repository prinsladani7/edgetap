//! Native Win32 system tray icon, popup menu, and compact native Settings window.
//! Zero webviews, zero Tauri/Electron, zero external UI frameworks.

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, CreateFontW,
    DIB_RGB_COLORS, DeleteObject, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
    FONT_QUALITY, FW_NORMAL, FW_SEMIBOLD, HBITMAP, HFONT, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BS_AUTOCHECKBOX, CBS_DROPDOWNLIST, CreateIconIndirect, CreatePopupMenu,
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
    ES_AUTOHSCROLL, GetCursorPos, GetMessageW, GetWindowTextLengthW, GetWindowTextW, HICON,
    ICONINFO, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MessageBoxW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, SendMessageW, SetForegroundWindow,
    SetWindowTextW, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu,
    TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_LBUTTONDBLCLK, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETFONT, WNDCLASSW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

use crate::app::{AppController, is_autostart_enabled, set_autostart_enabled};
use crate::config::{ActionConfig, EdgeTapConfig, HotkeyPreset, InputMode};
use crate::events::{Corner, TapCount};

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1001;

// Tray menu command IDs
const CMD_TOGGLE_ENABLED: usize = 2001;
const CMD_TOGGLE_PAUSE: usize = 2002;
const CMD_MODE_PTP_PREFERRED: usize = 2010;
const CMD_MODE_PTP_RAW: usize = 2011;
const CMD_MODE_PTP_PTR: usize = 2012;
const CMD_MODE_SCREEN_EDGE: usize = 2013;
const CMD_MODE_DISABLED: usize = 2014;
const CMD_OPEN_SETTINGS: usize = 2020;
const CMD_OPEN_CONFIG: usize = 2021;
const CMD_OPEN_FOLDER: usize = 2022;
const CMD_RUN_DIAGNOSTICS: usize = 2023;
const CMD_TOGGLE_AUTOSTART: usize = 2024;
const CMD_EXIT: usize = 2099;

// Settings dialog control IDs
const ID_BTN_SAVE: usize = 3001;
const ID_BTN_RESET: usize = 3002;
const ID_BTN_TEST_VOL: usize = 3003;
const ID_BTN_TEST_BRI: usize = 3004;
const ID_BTN_OPEN_TOML: usize = 3005;
const ID_BTN_CLOSE: usize = 3006;

const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CB_ADDSTRING: u32 = 0x0143;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_CHECKED: usize = 1;

const ACTION_PRESET_LABELS: &[&str] = &[
    "None",
    "Toggle Mute",
    "Media Play/Pause",
    "Launch Notepad",
    "Launch Calculator",
    "Hotkey: Win+Shift+S",
    "Hotkey: Ctrl+Shift+Esc",
    "Hotkey: Win+D",
    "Hotkey: Win+E",
    "Hotkey: Alt+Tab",
];

fn action_to_preset_index(action: &ActionConfig) -> usize {
    match action {
        ActionConfig::None => 0,
        ActionConfig::ToggleMute => 1,
        ActionConfig::MediaPlayPause => 2,
        ActionConfig::LaunchApp { exe, .. } if exe.eq_ignore_ascii_case("notepad.exe") => 3,
        ActionConfig::LaunchApp { exe, .. } if exe.eq_ignore_ascii_case("calc.exe") => 4,
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinShiftS,
        } => 5,
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::CtrlShiftEsc,
        } => 6,
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinD,
        } => 7,
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinE,
        } => 8,
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::AltTab,
        } => 9,
        _ => 0,
    }
}

fn preset_index_to_action(idx: usize) -> ActionConfig {
    match idx {
        1 => ActionConfig::ToggleMute,
        2 => ActionConfig::MediaPlayPause,
        3 => ActionConfig::LaunchApp {
            exe: "notepad.exe".to_string(),
            args: Vec::new(),
        },
        4 => ActionConfig::LaunchApp {
            exe: "calc.exe".to_string(),
            args: Vec::new(),
        },
        5 => ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinShiftS,
        },
        6 => ActionConfig::RunHotkey {
            preset: HotkeyPreset::CtrlShiftEsc,
        },
        7 => ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinD,
        },
        8 => ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinE,
        },
        9 => ActionConfig::RunHotkey {
            preset: HotkeyPreset::AltTab,
        },
        _ => ActionConfig::None,
    }
}

struct SettingsHandles {
    hwnd: HWND,
    status_lbl: HWND,
    chk_vol: HWND,
    chk_bri: HWND,
    chk_auto_fb: HWND,
    cmb_mode: HWND,
    ed_right: HWND,
    ed_bottom: HWND,
    ed_corner: HWND,
    ed_deadzone: HWND,
    ed_tap_dur: HWND,
    ed_tap_int: HWND,
    cmb_actions: [HWND; 8], // 4 corners * (double, triple)
}

struct TrayState {
    controller: Arc<AppController>,
    hwnd: HWND,
    icon: HICON,
    taskbar_created_msg: u32,
    settings: Option<SettingsHandles>,
    font_regular: HFONT,
    font_bold: HFONT,
}

thread_local! {
    static TRAY_STATE: std::cell::RefCell<Option<TrayState>> = const { std::cell::RefCell::new(None) };
}

fn tray_class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| "EdgeTapTrayWindow\0".encode_utf16().collect())
}

fn settings_class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| "EdgeTapSettingsWindow\0".encode_utf16().collect())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn create_font(height: i32, weight: i32) -> HFONT {
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            FONT_CHARSET(0),
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            FONT_QUALITY(0),
            0,
            PCWSTR(face.as_ptr()),
        )
    }
}

/// Generate a crisp 32x32 procedural ARGB icon depicting a touchpad surface with active edge strips.
fn create_procedural_icon() -> Option<HICON> {
    let w = 32i32;
    let h = 32i32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let color_bmp: HBITMAP =
        unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(color_bmp.0)) };
        return None;
    }

    let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize) };
    for y in 0..h {
        for x in 0..w {
            let in_pad = (2..=29).contains(&x) && (5..=26).contains(&y);
            let is_border = in_pad && (x == 2 || x == 29 || y == 5 || y == 26);
            let is_right_strip = (25..=28).contains(&x) && (9..=22).contains(&y);
            let is_bottom_strip = (6..=23).contains(&x) && (22..=25).contains(&y);
            let is_corner_dot = (5..=8).contains(&x) && (8..=11).contains(&y);

            let argb: u32 = if !in_pad {
                0x0000_0000
            } else if is_border {
                0xFF2B_B5A8 // teal border
            } else if is_right_strip {
                0xFF38_BDF8 // cyan volume strip
            } else if is_bottom_strip {
                0xFFF5_9E0B // amber brightness strip
            } else if is_corner_dot {
                0xFF5E_EAD4 // bright mint corner tap dot
            } else {
                0xFF0F_172A // dark slate surface
            };
            pixels[(y * w + x) as usize] = argb;
        }
    }

    let mask_bytes = vec![0u8; ((w / 8) * h) as usize];
    let mask_bmp = unsafe { CreateBitmap(w, h, 1, 1, Some(mask_bytes.as_ptr().cast())) };
    let ii = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let icon = unsafe { CreateIconIndirect(&ii) }.ok();
    let _ = unsafe { DeleteObject(HGDIOBJ(color_bmp.0)) };
    let _ = unsafe { DeleteObject(HGDIOBJ(mask_bmp.0)) };
    icon
}

fn fill_tooltip(nid: &mut NOTIFYICONDATAW, text: &str) {
    let encoded: Vec<u16> = text.encode_utf16().collect();
    let max = nid.szTip.len().saturating_sub(1);
    let len = encoded.len().min(max);
    nid.szTip.fill(0);
    nid.szTip[..len].copy_from_slice(&encoded[..len]);
}

fn add_or_update_tray_icon(state: &TrayState, modify: bool) {
    let status = state.controller.input_status();
    let tip = if state.controller.is_paused() {
        format!("EdgeTap (Paused) — {}", status.label)
    } else if !state.controller.is_enabled() {
        format!("EdgeTap (Disabled) — {}", status.label)
    } else {
        format!("EdgeTap — {}", status.label)
    };
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: state.hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: state.icon,
        ..Default::default()
    };
    fill_tooltip(&mut nid, &tip);
    let op = if modify { NIM_MODIFY } else { NIM_ADD };
    let _ = unsafe { Shell_NotifyIconW(op, &nid) };
}

fn remove_tray_icon(state: &TrayState) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: state.hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
}

fn open_with_shell(target: &str) {
    let verb = wide("open");
    let path = wide(target);
    let _ = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
}

fn show_msg(parent: HWND, title: &str, body: &str, error: bool) {
    let t = wide(title);
    let b = wide(body);
    let flags = if error {
        MB_OK | MB_ICONERROR
    } else {
        MB_OK | MB_ICONINFORMATION
    };
    let _ = unsafe { MessageBoxW(Some(parent), PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), flags) };
}

fn show_context_menu(state: &mut TrayState) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let status = state.controller.input_status();
    let enabled = state.controller.is_enabled();
    let paused = state.controller.is_paused();
    let cfg = state.controller.config();

    let hdr = wide(&format!("Mode: {}", status.label));
    let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(hdr.as_ptr())) };

    let feat = wide(&format!(
        "Vol: {} | Bright: {}",
        if state.controller.audio_status_text().starts_with("Ready") {
            "Ready"
        } else {
            "Unavail"
        },
        if state
            .controller
            .brightness_status_text()
            .starts_with("Ready")
        {
            "Ready"
        } else {
            "Unavail"
        }
    ));
    let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(feat.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };

    let en_txt = wide("Enabled");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING | if enabled { MF_CHECKED } else { MF_UNCHECKED },
            CMD_TOGGLE_ENABLED,
            PCWSTR(en_txt.as_ptr()),
        )
    };
    let pa_txt = wide("Pause Gestures");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING | if paused { MF_CHECKED } else { MF_UNCHECKED },
            CMD_TOGGLE_PAUSE,
            PCWSTR(pa_txt.as_ptr()),
        )
    };

    if let Ok(sub) = unsafe { CreatePopupMenu() } {
        let modes = [
            (
                CMD_MODE_PTP_PREFERRED,
                InputMode::PtpPreferred,
                "PTP Preferred (Auto)",
            ),
            (
                CMD_MODE_PTP_RAW,
                InputMode::PtpRawInput,
                "Touchpad RawInput (0x0D/0x05)",
            ),
            (
                CMD_MODE_PTP_PTR,
                InputMode::PtpWmPointer,
                "Touchpad WM_POINTER (scoped)",
            ),
            (
                CMD_MODE_SCREEN_EDGE,
                InputMode::ScreenEdgeFallback,
                "Screen-Edge Fallback (display edges)",
            ),
            (CMD_MODE_DISABLED, InputMode::Disabled, "Disabled"),
        ];
        for (id, m, label) in modes {
            let txt = wide(label);
            let _ = unsafe {
                AppendMenuW(
                    sub,
                    MF_STRING
                        | if cfg.app.input_mode == m {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        },
                    id,
                    PCWSTR(txt.as_ptr()),
                )
            };
        }
        let sub_lbl = wide("Input Mode");
        let _ = unsafe { AppendMenuW(menu, MF_POPUP, sub.0 as usize, PCWSTR(sub_lbl.as_ptr())) };
    }

    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    let settings_lbl = wide("Open Settings...");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_OPEN_SETTINGS,
            PCWSTR(settings_lbl.as_ptr()),
        )
    };
    let cfg_lbl = wide("Edit config.toml");
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_OPEN_CONFIG, PCWSTR(cfg_lbl.as_ptr())) };
    let fld_lbl = wide("Open Config Folder");
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_OPEN_FOLDER, PCWSTR(fld_lbl.as_ptr())) };
    let diag_lbl = wide("Run Diagnostics");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_RUN_DIAGNOSTICS,
            PCWSTR(diag_lbl.as_ptr()),
        )
    };

    let auto_lbl = wide("Start with Windows");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING
                | if is_autostart_enabled() {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            CMD_TOGGLE_AUTOSTART,
            PCWSTR(auto_lbl.as_ptr()),
        )
    };

    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    let exit_lbl = wide("Exit");
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(exit_lbl.as_ptr())) };

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let _ = unsafe { SetForegroundWindow(state.hwnd) };
    let cmd = unsafe {
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            Some(0),
            state.hwnd,
            None,
        )
    };
    let _ = unsafe { DestroyMenu(menu) };

    if cmd.0 != 0 {
        handle_tray_command(state, cmd.0 as usize);
    }
}

fn handle_tray_command(state: &mut TrayState, cmd_id: usize) {
    match cmd_id {
        CMD_TOGGLE_ENABLED => {
            let next = !state.controller.is_enabled();
            state.controller.set_enabled(next);
            add_or_update_tray_icon(state, true);
        }
        CMD_TOGGLE_PAUSE => {
            let next = !state.controller.is_paused();
            state.controller.set_paused(next);
            add_or_update_tray_icon(state, true);
        }
        CMD_MODE_PTP_PREFERRED => switch_mode(state, InputMode::PtpPreferred),
        CMD_MODE_PTP_RAW => switch_mode(state, InputMode::PtpRawInput),
        CMD_MODE_PTP_PTR => switch_mode(state, InputMode::PtpWmPointer),
        CMD_MODE_SCREEN_EDGE => switch_mode(state, InputMode::ScreenEdgeFallback),
        CMD_MODE_DISABLED => switch_mode(state, InputMode::Disabled),
        CMD_OPEN_SETTINGS => open_or_refresh_settings_window(state),
        CMD_OPEN_CONFIG => open_with_shell(&state.controller.config_path().to_string_lossy()),
        CMD_OPEN_FOLDER => open_with_shell(&state.controller.config_dir().to_string_lossy()),
        CMD_RUN_DIAGNOSTICS => match state.controller.export_diagnostics(false) {
            Ok(path) => {
                open_with_shell(&path.to_string_lossy());
            }
            Err(e) => show_msg(state.hwnd, "EdgeTap Diagnostics", &e, true),
        },
        CMD_TOGGLE_AUTOSTART => {
            let target = !is_autostart_enabled();
            match std::env::current_exe() {
                Ok(exe) => {
                    if let Err(e) = set_autostart_enabled(target, &exe) {
                        show_msg(state.hwnd, "EdgeTap Autostart", &e, true);
                    }
                }
                Err(e) => show_msg(state.hwnd, "EdgeTap Autostart", &e.to_string(), true),
            }
        }
        CMD_EXIT => {
            remove_tray_icon(state);
            unsafe { PostQuitMessage(0) };
        }
        _ => {}
    }
}

fn switch_mode(state: &mut TrayState, mode: InputMode) {
    if let Err(e) = state.controller.set_input_mode(mode) {
        show_msg(state.hwnd, "EdgeTap Input Mode", &e, true);
    }
    add_or_update_tray_icon(state, true);
    if let Some(sh) = &state.settings {
        populate_settings_controls(sh, &state.controller);
    }
}

fn set_font(hwnd: HWND, font: HFONT) {
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn make_ctrl(
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    font: HFONT,
) -> HWND {
    let cls = wide(class);
    let txt = wide(text);
    let hinst = unsafe { GetModuleHandleW(None) }.ok();
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(ex_style),
            PCWSTR(cls.as_ptr()),
            PCWSTR(txt.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(style),
            x,
            y,
            w,
            h,
            Some(parent),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                id as *mut c_void,
            )),
            hinst.map(Into::into),
            None,
        )
    }
    .unwrap_or_default();
    set_font(hwnd, font);
    hwnd
}

fn open_or_refresh_settings_window(state: &mut TrayState) {
    if let Some(sh) = &state.settings {
        populate_settings_controls(sh, &state.controller);
        let _ = unsafe { ShowWindow(sh.hwnd, SW_SHOW) };
        let _ = unsafe { SetForegroundWindow(sh.hwnd) };
        return;
    }

    let hinst = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h,
        Err(_) => return,
    };
    let cname = PCWSTR(settings_class_name().as_ptr());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: hinst.into(),
        lpszClassName: cname,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let title = wide("EdgeTap Settings — Native Win32");
    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cname,
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU,
            180,
            120,
            560,
            575,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    let fr = state.font_regular;
    let fb = state.font_bold;
    let base = (WS_CHILD | WS_VISIBLE).0;

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Touchpad Edge Customizer — Native Status & Calibration",
        base,
        0,
        16,
        12,
        510,
        22,
        0,
        fb,
    );
    let status_lbl = make_ctrl(hwnd, "STATIC", "", base, 0, 16, 36, 510, 56, 0, fr);

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Input mode:",
        base,
        0,
        16,
        98,
        120,
        20,
        0,
        fr,
    );
    let cmb_mode = make_ctrl(
        hwnd,
        "COMBOBOX",
        "",
        base | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
        0,
        140,
        95,
        380,
        140,
        0,
        fr,
    );
    for lbl in [
        "PTP Preferred (Touchpad Surface)",
        "PTP RawInput Only (0x0D/0x05)",
        "PTP WM_POINTER Only (scoped)",
        "Screen-Edge Fallback (display edges)",
        "Disabled",
    ] {
        let lw = wide(lbl);
        unsafe {
            SendMessageW(
                cmb_mode,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(lw.as_ptr() as isize)),
            );
        }
    }

    let chk_vol = make_ctrl(
        hwnd,
        "BUTTON",
        "Enable Right-Edge Volume Slide",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        0,
        16,
        128,
        240,
        22,
        0,
        fr,
    );
    let chk_bri = make_ctrl(
        hwnd,
        "BUTTON",
        "Enable Bottom-Edge Brightness Slide",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        0,
        270,
        128,
        250,
        22,
        0,
        fr,
    );
    let chk_auto_fb = make_ctrl(
        hwnd,
        "BUTTON",
        "Allow automatic fallback to screen edges if touchpad API missing (not recommended)",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        0,
        16,
        152,
        510,
        22,
        0,
        fr,
    );

    let edit_style = base | WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32;
    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Right edge % (3-35):",
        base,
        0,
        16,
        186,
        150,
        20,
        0,
        fr,
    );
    let ed_right = make_ctrl(hwnd, "EDIT", "12", edit_style, 0, 170, 183, 60, 22, 0, fr);

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Bottom edge % (3-35):",
        base,
        0,
        270,
        186,
        150,
        20,
        0,
        fr,
    );
    let ed_bottom = make_ctrl(hwnd, "EDIT", "12", edit_style, 0, 424, 183, 60, 22, 0, fr);

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Corner box % (6-35):",
        base,
        0,
        16,
        216,
        150,
        20,
        0,
        fr,
    );
    let ed_corner = make_ctrl(hwnd, "EDIT", "18", edit_style, 0, 170, 213, 60, 22, 0, fr);

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Drag deadzone %:",
        base,
        0,
        270,
        216,
        150,
        20,
        0,
        fr,
    );
    let ed_deadzone = make_ctrl(hwnd, "EDIT", "3", edit_style, 0, 424, 213, 60, 22, 0, fr);

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Tap max ms (50-1000):",
        base,
        0,
        16,
        246,
        150,
        20,
        0,
        fr,
    );
    let ed_tap_dur = make_ctrl(hwnd, "EDIT", "250", edit_style, 0, 170, 243, 60, 22, 0, fr);

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Inter-tap ms (100-1200):",
        base,
        0,
        270,
        246,
        150,
        20,
        0,
        fr,
    );
    let ed_tap_int = make_ctrl(hwnd, "EDIT", "350", edit_style, 0, 424, 243, 60, 22, 0, fr);

    let _ = make_ctrl(
        hwnd,
        "STATIC",
        "Corner Tap Actions (Double / Triple exact count):",
        base,
        0,
        16,
        280,
        400,
        20,
        0,
        fb,
    );

    let labels = [
        ("Top-Left Double:", 306),
        ("Top-Left Triple:", 332),
        ("Top-Right Double:", 358),
        ("Top-Right Triple:", 384),
        ("Bottom-Left Double:", 410),
        ("Bottom-Left Triple:", 436),
        ("Bottom-Right Double:", 462),
        ("Bottom-Right Triple:", 488),
    ];
    let mut cmb_actions = [HWND::default(); 8];
    for (idx, (lbl, y)) in labels.iter().enumerate() {
        let _ = make_ctrl(hwnd, "STATIC", lbl, base, 0, 16, *y, 150, 20, 0, fr);
        let cb = make_ctrl(
            hwnd,
            "COMBOBOX",
            "",
            base | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            0,
            170,
            *y - 3,
            210,
            180,
            0,
            fr,
        );
        for p in ACTION_PRESET_LABELS {
            let pw = wide(p);
            unsafe {
                SendMessageW(
                    cb,
                    CB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(pw.as_ptr() as isize)),
                );
            }
        }
        cmb_actions[idx] = cb;
    }

    let _ = make_ctrl(
        hwnd,
        "BUTTON",
        "Test Volume",
        base | WS_TABSTOP.0,
        0,
        402,
        303,
        120,
        26,
        ID_BTN_TEST_VOL,
        fr,
    );
    let _ = make_ctrl(
        hwnd,
        "BUTTON",
        "Test Brightness",
        base | WS_TABSTOP.0,
        0,
        402,
        335,
        120,
        26,
        ID_BTN_TEST_BRI,
        fr,
    );
    let _ = make_ctrl(
        hwnd,
        "BUTTON",
        "Open config.toml",
        base | WS_TABSTOP.0,
        0,
        402,
        375,
        120,
        26,
        ID_BTN_OPEN_TOML,
        fr,
    );
    let _ = make_ctrl(
        hwnd,
        "BUTTON",
        "Reset Defaults",
        base | WS_TABSTOP.0,
        0,
        402,
        415,
        120,
        26,
        ID_BTN_RESET,
        fr,
    );
    let _ = make_ctrl(
        hwnd,
        "BUTTON",
        "Save & Apply",
        base | WS_TABSTOP.0,
        0,
        402,
        455,
        120,
        28,
        ID_BTN_SAVE,
        fb,
    );
    let _ = make_ctrl(
        hwnd,
        "BUTTON",
        "Close",
        base | WS_TABSTOP.0,
        0,
        402,
        490,
        120,
        26,
        ID_BTN_CLOSE,
        fr,
    );

    let sh = SettingsHandles {
        hwnd,
        status_lbl,
        chk_vol,
        chk_bri,
        chk_auto_fb,
        cmb_mode,
        ed_right,
        ed_bottom,
        ed_corner,
        ed_deadzone,
        ed_tap_dur,
        ed_tap_int,
        cmb_actions,
    };
    populate_settings_controls(&sh, &state.controller);
    state.settings = Some(sh);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(hwnd) };
}

fn populate_settings_controls(sh: &SettingsHandles, ctrl: &Arc<AppController>) {
    let status = ctrl.input_status();
    let cfg = ctrl.config();
    let status_text = format!(
        "{}\r\nVolume: {}\r\nBrightness: {}",
        status.label,
        ctrl.audio_status_text(),
        ctrl.brightness_status_text()
    );
    let sw = wide(&status_text);
    let _ = unsafe { SetWindowTextW(sh.status_lbl, PCWSTR(sw.as_ptr())) };

    let mode_idx = match cfg.app.input_mode {
        InputMode::PtpPreferred => 0,
        InputMode::PtpRawInput => 1,
        InputMode::PtpWmPointer => 2,
        InputMode::ScreenEdgeFallback => 3,
        InputMode::Disabled => 4,
    };
    unsafe {
        SendMessageW(
            sh.cmb_mode,
            CB_SETCURSEL,
            Some(WPARAM(mode_idx)),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.chk_vol,
            BM_SETCHECK,
            Some(WPARAM(usize::from(cfg.volume.enabled))),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.chk_bri,
            BM_SETCHECK,
            Some(WPARAM(usize::from(cfg.brightness.enabled))),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.chk_auto_fb,
            BM_SETCHECK,
            Some(WPARAM(usize::from(cfg.app.allow_screen_edge_auto_fallback))),
            Some(LPARAM(0)),
        );
    }

    set_edit(
        sh.ed_right,
        &format!("{:.0}", cfg.zones.right_edge_ratio * 100.0),
    );
    set_edit(
        sh.ed_bottom,
        &format!("{:.0}", cfg.zones.bottom_edge_ratio * 100.0),
    );
    set_edit(
        sh.ed_corner,
        &format!("{:.0}", cfg.zones.corner_width_ratio * 100.0),
    );
    set_edit(
        sh.ed_deadzone,
        &format!("{:.1}", cfg.recognition.drag_deadzone_ratio * 100.0),
    );
    set_edit(
        sh.ed_tap_dur,
        &cfg.recognition.tap_max_duration_ms.to_string(),
    );
    set_edit(sh.ed_tap_int, &cfg.recognition.tap_interval_ms.to_string());

    let pairs = [
        (Corner::TopLeft, TapCount::Double),
        (Corner::TopLeft, TapCount::Triple),
        (Corner::TopRight, TapCount::Double),
        (Corner::TopRight, TapCount::Triple),
        (Corner::BottomLeft, TapCount::Double),
        (Corner::BottomLeft, TapCount::Triple),
        (Corner::BottomRight, TapCount::Double),
        (Corner::BottomRight, TapCount::Triple),
    ];
    for (idx, (corner, tc)) in pairs.iter().enumerate() {
        let sel = action_to_preset_index(cfg.actions.get(*corner, *tc));
        unsafe {
            SendMessageW(
                sh.cmb_actions[idx],
                CB_SETCURSEL,
                Some(WPARAM(sel)),
                Some(LPARAM(0)),
            );
        }
    }
}

fn set_edit(hwnd: HWND, text: &str) {
    let w = wide(text);
    let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(w.as_ptr())) };
}

fn get_edit(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let got = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..got as usize])
}

fn save_from_settings(state: &mut TrayState) {
    let Some(sh) = &state.settings else { return };
    let mut cfg = state.controller.config();

    let mode_idx = unsafe { SendMessageW(sh.cmb_mode, CB_GETCURSEL, None, None) }.0;
    cfg.app.input_mode = match mode_idx {
        1 => InputMode::PtpRawInput,
        2 => InputMode::PtpWmPointer,
        3 => InputMode::ScreenEdgeFallback,
        4 => InputMode::Disabled,
        _ => InputMode::PtpPreferred,
    };
    cfg.volume.enabled =
        unsafe { SendMessageW(sh.chk_vol, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    cfg.brightness.enabled =
        unsafe { SendMessageW(sh.chk_bri, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    cfg.app.allow_screen_edge_auto_fallback =
        unsafe { SendMessageW(sh.chk_auto_fb, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;

    let parse_pct = |hwnd: HWND, name: &str| -> Result<f32, String> {
        let s = get_edit(hwnd);
        let v: f32 = s
            .trim()
            .parse()
            .map_err(|_| format!("Invalid number for {name}: '{s}'"))?;
        Ok(v / 100.0)
    };
    let parse_u64 = |hwnd: HWND, name: &str| -> Result<u64, String> {
        let s = get_edit(hwnd);
        s.trim()
            .parse()
            .map_err(|_| format!("Invalid integer for {name}: '{s}'"))
    };

    let result = (|| -> Result<(), String> {
        cfg.zones.right_edge_ratio = parse_pct(sh.ed_right, "Right edge %")?;
        cfg.zones.bottom_edge_ratio = parse_pct(sh.ed_bottom, "Bottom edge %")?;
        let corner = parse_pct(sh.ed_corner, "Corner box %")?;
        cfg.zones.corner_width_ratio = corner;
        cfg.zones.corner_height_ratio = corner;
        cfg.recognition.drag_deadzone_ratio = parse_pct(sh.ed_deadzone, "Drag deadzone %")?;
        cfg.recognition.tap_max_duration_ms = parse_u64(sh.ed_tap_dur, "Tap max ms")?;
        cfg.recognition.tap_interval_ms = parse_u64(sh.ed_tap_int, "Inter-tap ms")?;

        let pairs = [
            (Corner::TopLeft, TapCount::Double),
            (Corner::TopLeft, TapCount::Triple),
            (Corner::TopRight, TapCount::Double),
            (Corner::TopRight, TapCount::Triple),
            (Corner::BottomLeft, TapCount::Double),
            (Corner::BottomLeft, TapCount::Triple),
            (Corner::BottomRight, TapCount::Double),
            (Corner::BottomRight, TapCount::Triple),
        ];
        for (idx, (corner, tc)) in pairs.iter().enumerate() {
            let sel = unsafe { SendMessageW(sh.cmb_actions[idx], CB_GETCURSEL, None, None) }.0;
            if sel >= 0 {
                cfg.actions
                    .set(*corner, *tc, preset_index_to_action(sel as usize));
            }
        }
        state.controller.save_and_reload_config(cfg)
    })();

    match result {
        Ok(()) => {
            add_or_update_tray_icon(state, true);
            if let Some(sh2) = &state.settings {
                populate_settings_controls(sh2, &state.controller);
                show_msg(
                    sh2.hwnd,
                    "EdgeTap Settings",
                    "Settings saved atomically and applied.",
                    false,
                );
            }
        }
        Err(e) => {
            show_msg(sh.hwnd, "EdgeTap Settings Error", &e, true);
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            TRAY_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        match id {
                            ID_BTN_SAVE => save_from_settings(state),
                            ID_BTN_RESET => {
                                let def = EdgeTapConfig::default();
                                if let Err(e) = state.controller.save_and_reload_config(def) {
                                    show_msg(hwnd, "EdgeTap Reset", &e, true);
                                } else {
                                    add_or_update_tray_icon(state, true);
                                    if let Some(sh) = &state.settings {
                                        populate_settings_controls(sh, &state.controller);
                                    }
                                }
                            }
                            ID_BTN_TEST_VOL => match state.controller.test_volume_pulse() {
                                Ok(m) => show_msg(hwnd, "Volume Test", &m, false),
                                Err(e) => show_msg(hwnd, "Volume Test Failed", &e, true),
                            },
                            ID_BTN_TEST_BRI => match state.controller.test_brightness_pulse() {
                                Ok(m) => show_msg(hwnd, "Brightness Test", &m, false),
                                Err(e) => show_msg(hwnd, "Brightness Test Failed", &e, true),
                            },
                            ID_BTN_OPEN_TOML => {
                                open_with_shell(&state.controller.config_path().to_string_lossy());
                            }
                            ID_BTN_CLOSE => {
                                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                            }
                            _ => {}
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = TRAY_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        if msg == state.taskbar_created_msg && state.taskbar_created_msg != 0 {
            add_or_update_tray_icon(state, false);
            return true;
        }
        match msg {
            WM_TRAY_CALLBACK => {
                let ev = lparam.0 as u32;
                if ev == WM_RBUTTONUP {
                    show_context_menu(state);
                } else if ev == WM_LBUTTONDBLCLK {
                    open_or_refresh_settings_window(state);
                }
                true
            }
            WM_POWERBROADCAST => {
                state.controller.notify_power_event();
                true
            }
            WM_DISPLAYCHANGE => {
                state.controller.notify_display_change();
                true
            }
            WM_DESTROY => {
                remove_tray_icon(state);
                unsafe { PostQuitMessage(0) };
                true
            }
            _ => false,
        }
    });
    if handled {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

/// Run the native Win32 tray message loop until Exit is selected.
pub fn run_tray_loop(controller: Arc<AppController>) -> Result<(), String> {
    let hinst = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let cname = PCWSTR(tray_class_name().as_ptr());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinst.into(),
        lpszClassName: cname,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    // Top-level hidden window (NOT HWND_MESSAGE) so it receives WM_POWERBROADCAST, WM_DISPLAYCHANGE,
    // and TaskbarCreated broadcasts when Explorer restarts.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cname,
            PCWSTR(wide("EdgeTap").as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW(tray): {e}"))?;

    let icon = create_procedural_icon().unwrap_or_default();
    let tc_name = wide("TaskbarCreated");
    let taskbar_created_msg = unsafe { RegisterWindowMessageW(PCWSTR(tc_name.as_ptr())) };
    let font_regular = create_font(-14, FW_NORMAL.0 as i32);
    let font_bold = create_font(-14, FW_SEMIBOLD.0 as i32);

    let state = TrayState {
        controller,
        hwnd,
        icon,
        taskbar_created_msg,
        settings: None,
        font_regular,
        font_bold,
    };
    add_or_update_tray_icon(&state, false);
    TRAY_STATE.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }

    TRAY_STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().take() {
            remove_tray_icon(&st);
            if let Some(sh) = st.settings {
                let _ = unsafe { DestroyWindow(sh.hwnd) };
            }
            let _ = unsafe { DestroyWindow(st.hwnd) };
            if !st.icon.is_invalid() {
                let _ = unsafe { DestroyIcon(st.icon) };
            }
            let _ = unsafe { DeleteObject(HGDIOBJ(st.font_regular.0)) };
            let _ = unsafe { DeleteObject(HGDIOBJ(st.font_bold.0)) };
        }
    });

    Ok(())
}
