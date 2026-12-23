//! Professional Native Win32 System Tray Icon, Popup Menu & Settings Window (Windows 11).
//!
//! - Zero webviews, zero Tauri/Electron, zero external UI frameworks.
//! - Per-Monitor DPI Awareness V2 + Common Controls v6 manifest (modern crisp controls).
//! - Live pure-GDI visual touchpad zone preview updating in real time as ratios change.
//! - Preserves custom TOML actions (never silently overwrites `open_url` or custom `launch_app`).
//! - Destroys Settings HWNDs/GDI objects on close and trims working set to keep idle RAM minimal.

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateBitmap, CreateDIBSection, CreateFontW,
    CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    DeleteObject, DrawTextW, EndPaint, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
    FONT_QUALITY, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, FillRect, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ,
    InvalidateRect, PAINTSTRUCT, PS_SOLID, RoundRect, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
    GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, CBS_DROPDOWNLIST, CreateIconIndirect,
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, ES_AUTOHSCROLL, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowTextLengthW, GetWindowTextW, HICON, HMENU, ICON_BIG, ICON_SMALL, ICONINFO,
    IsDialogMessageW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MessageBoxW, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SW_SHOWNORMAL,
    SendMessageW, SetForegroundWindow, SetWindowTextW, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_NULL, WM_PAINT, WM_POWERBROADCAST,
    WM_RBUTTONUP, WM_SETFONT, WM_SETICON, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

use crate::app::{AppController, is_autostart_enabled, set_autostart_enabled, trim_working_set};
use crate::config::{ActionConfig, EdgeTapConfig, HotkeyPreset, InputMode};
use crate::events::{Corner, TapCount};

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1001;

// Modern Windows 11 color palette (COLORREF is 0x00BBGGRR)
const COL_HEADER_BG: COLORREF = COLORREF(0x002A_170F); // #0F172A deep slate
const COL_ACCENT_TEAL: COLORREF = COLORREF(0x00A6_B814); // #14B8A6 teal
const COL_BODY_BG: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF crisp white
const COL_FOOTER_BG: COLORREF = COLORREF(0x00FC_FAF8); // #F8FAFC soft footer
const COL_DIVIDER: COLORREF = COLORREF(0x00F0_E8E2); // #E2E8F0 subtle border
const COL_TEXT_DARK: COLORREF = COLORREF(0x002A_170F); // #0F172A
const COL_TEXT_MUTED: COLORREF = COLORREF(0x008B_7464); // #64748B
const COL_TEXT_LIGHT: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF
const COL_TEXT_TEAL_LIGHT: COLORREF = COLORREF(0x00D4_EA5E); // #5EEAD4
const COL_STATUS_OK: COLORREF = COLORREF(0x0057_7A04); // #047A57 emerald
const COL_STATUS_ERR: COLORREF = COLORREF(0x0026_26DC); // #DC2626 crimson
const COL_PAD_BG: COLORREF = COLORREF(0x003B_291E); // #1E293B touchpad surface
const COL_VOL_FILL: COLORREF = COLORREF(0x00F8_BD38); // #38BDF8 cyan volume strip
const COL_BRI_FILL: COLORREF = COLORREF(0x000B_9EF5); // #F59E0B amber brightness strip
const COL_CORNER_FILL: COLORREF = COLORREF(0x0081_B910); // #10B981 mint corner zones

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

// Settings dialog control IDs (1=IDOK -> Enter saves, 2=IDCANCEL -> Esc closes)
const ID_BTN_SAVE: usize = 1;
const ID_BTN_CLOSE: usize = 2;
const ID_BTN_RESET: usize = 3002;
const ID_BTN_TEST_VOL: usize = 3003;
const ID_BTN_TEST_BRI: usize = 3004;
const ID_BTN_OPEN_TOML: usize = 3005;
const ID_BTN_DIAG: usize = 3006;
const ID_ED_RIGHT: usize = 3010;
const ID_ED_BOTTOM: usize = 3011;
const ID_ED_CORNER: usize = 3012;
const ID_CHK_PAUSE: usize = 3020;
const ID_CHK_AUTOSTART: usize = 3021;
const ID_CHK_VOL: usize = 3022;
const ID_CHK_BRI: usize = 3023;

const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CB_ADDSTRING: u32 = 0x0143;
const CB_DELETESTRING: u32 = 0x0144;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_CHECKED: usize = 1;
const EN_CHANGE: usize = 0x0300;
const EM_SETMARGINS: u32 = 0x00D3;
const EC_LEFTMARGIN_RIGHTMARGIN: usize = 0x0003;
const STM_SETIMAGE: u32 = 0x0172;
const IMAGE_ICON: usize = 1;
const SS_ICON: u32 = 0x0000_0003;
const COL_DISABLED_STRIP: COLORREF = COLORREF(0x0069_5547); // muted slate when disabled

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
    "Hotkey: Volume Mute",
    "Hotkey: Media Next",
    "Hotkey: Media Prev",
    "Hotkey: Media Stop",
];

fn action_to_preset_index(action: &ActionConfig) -> Option<usize> {
    match action {
        ActionConfig::None => Some(0),
        ActionConfig::ToggleMute => Some(1),
        ActionConfig::MediaPlayPause => Some(2),
        ActionConfig::LaunchApp { exe, args }
            if exe.eq_ignore_ascii_case("notepad.exe") && args.is_empty() =>
        {
            Some(3)
        }
        ActionConfig::LaunchApp { exe, args }
            if exe.eq_ignore_ascii_case("calc.exe") && args.is_empty() =>
        {
            Some(4)
        }
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinShiftS,
        } => Some(5),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::CtrlShiftEsc,
        } => Some(6),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinD,
        } => Some(7),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinE,
        } => Some(8),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::AltTab,
        } => Some(9),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::VolumeMute,
        } => Some(10),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaNext,
        } => Some(11),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaPrev,
        } => Some(12),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaStop,
        } => Some(13),
        _ => None, // Custom action — preserved via extra "Custom: ..." entry!
    }
}

fn preset_index_to_action(idx: usize) -> Option<ActionConfig> {
    match idx {
        0 => Some(ActionConfig::None),
        1 => Some(ActionConfig::ToggleMute),
        2 => Some(ActionConfig::MediaPlayPause),
        3 => Some(ActionConfig::LaunchApp {
            exe: "notepad.exe".to_string(),
            args: Vec::new(),
        }),
        4 => Some(ActionConfig::LaunchApp {
            exe: "calc.exe".to_string(),
            args: Vec::new(),
        }),
        5 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinShiftS,
        }),
        6 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::CtrlShiftEsc,
        }),
        7 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinD,
        }),
        8 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinE,
        }),
        9 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::AltTab,
        }),
        10 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::VolumeMute,
        }),
        11 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaNext,
        }),
        12 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaPrev,
        }),
        13 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaStop,
        }),
        _ => None, // Custom item selected -> keep existing ActionConfig untouched!
    }
}

struct SettingsHandles {
    hwnd: HWND,
    dpi: u32,
    header_mode_lbl: HWND,
    inline_status: HWND,
    inline_status_tone: u8, // 0 = neutral muted, 1 = success green, 2 = error red
    chk_vol: HWND,
    chk_bri: HWND,
    chk_auto_fb: HWND,
    chk_pause: HWND,
    chk_autostart: HWND,
    cmb_mode: HWND,
    ed_right: HWND,
    ed_bottom: HWND,
    ed_corner: HWND,
    ed_deadzone: HWND,
    ed_tap_dur: HWND,
    ed_tap_int: HWND,
    cmb_actions: [HWND; 8],
    has_custom_slot: [bool; 8],
    // Owned GDI handles destroyed cleanly with the Settings window.
    br_header: HBRUSH,
    br_body: HBRUSH,
    br_footer: HBRUSH,
    font_title: HFONT,
    font_bold: HFONT,
    font_reg: HFONT,
    font_small: HFONT,
    // Preview state (fractions 0.03..0.35) updated live on EN_CHANGE & toggle checkboxes.
    prev_right: f32,
    prev_bottom: f32,
    prev_corner: f32,
    prev_vol_enabled: bool,
    prev_bri_enabled: bool,
    initial_corner_text: String,
}

impl SettingsHandles {
    fn dispose_gdi(self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.br_header.0));
            let _ = DeleteObject(HGDIOBJ(self.br_body.0));
            let _ = DeleteObject(HGDIOBJ(self.br_footer.0));
            let _ = DeleteObject(HGDIOBJ(self.font_title.0));
            let _ = DeleteObject(HGDIOBJ(self.font_bold.0));
            let _ = DeleteObject(HGDIOBJ(self.font_reg.0));
            let _ = DeleteObject(HGDIOBJ(self.font_small.0));
        }
    }
}

struct TrayState {
    controller: Arc<AppController>,
    hwnd: HWND,
    icon: HICON,
    taskbar_created_msg: u32,
    settings: Option<SettingsHandles>,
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
    NAME.get_or_init(|| "EdgeTapSettingsWindowV5\0".encode_utf16().collect())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn scale_dpi(px: i32, dpi: u32) -> i32 {
    ((px as i64 * dpi as i64) + 48) as i32 / 96
}

fn create_font_scaled(height_96: i32, dpi: u32, weight: i32) -> HFONT {
    let face = wide("Segoe UI");
    let h = scale_dpi(height_96, dpi);
    unsafe {
        CreateFontW(
            h,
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
            FONT_QUALITY(5), // CLEARTYPE_QUALITY
            0,
            PCWSTR(face.as_ptr()),
        )
    }
}

fn enable_dark_caption(hwnd: HWND) {
    let dark: i32 = 1;
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    };
}

/// Generate a crisp 32x32 procedural HICON from the shared icon source of truth.
fn create_procedural_icon() -> Option<HICON> {
    let w = 32i32;
    let h = 32i32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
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
    let src = crate::icon::generate_icon_bgra_top_down();
    unsafe {
        std::ptr::copy_nonoverlapping(src.as_ptr(), bits.cast::<u8>(), src.len());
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
        format!("EdgeTap (Paused) - {}", status.label)
    } else if !state.controller.is_enabled() {
        format!("EdgeTap (Disabled) - {}", status.label)
    } else {
        format!("EdgeTap - {}", status.label)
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
    if !unsafe { Shell_NotifyIconW(op, &nid) }.as_bool() && !modify {
        // One short retry handles Explorer taskbar startup races cleanly.
        std::thread::sleep(std::time::Duration::from_millis(250));
        let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    }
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

fn open_with_shell(target: &str) -> Result<(), String> {
    let verb = wide("open");
    let path = wide(target);
    let h = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if h.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!(
            "Could not open '{}' (ShellExecuteW code {}).",
            target, h.0 as isize
        ))
    }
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
        "Vol: {}  |  Bright: {}",
        state.controller.audio_menu_status(),
        state.controller.brightness_menu_status()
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
    // Win32 KB135788: ensure tray popup menu dismisses cleanly when user clicks elsewhere.
    let _ = unsafe { PostMessageW(Some(state.hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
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
        CMD_OPEN_CONFIG => {
            if let Err(e) = open_with_shell(&state.controller.config_path().to_string_lossy()) {
                show_msg(state.hwnd, "EdgeTap Config", &e, true);
            }
        }
        CMD_OPEN_FOLDER => {
            if let Err(e) = open_with_shell(&state.controller.config_dir().to_string_lossy()) {
                show_msg(state.hwnd, "EdgeTap Config Folder", &e, true);
            }
        }
        CMD_RUN_DIAGNOSTICS => match state.controller.export_diagnostics(false) {
            Ok(path) => {
                if let Err(e) = open_with_shell(&path.to_string_lossy()) {
                    show_msg(state.hwnd, "EdgeTap Diagnostics", &e, true);
                }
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
    if let Some(sh) = &mut state.settings {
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
    dpi: u32,
    class: &str,
    text: &str,
    style: u32,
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
            WINDOW_EX_STYLE(0),
            PCWSTR(cls.as_ptr()),
            PCWSTR(txt.as_ptr()),
            WINDOW_STYLE(style),
            scale_dpi(x, dpi),
            scale_dpi(y, dpi),
            scale_dpi(w, dpi),
            scale_dpi(h, dpi),
            Some(parent),
            Some(HMENU(id as *mut c_void)),
            hinst.map(Into::into),
            None,
        )
    }
    .unwrap_or_default();
    set_font(hwnd, font);
    hwnd
}

fn set_inline_status(sh: &mut SettingsHandles, text: &str, tone: u8) {
    sh.inline_status_tone = tone;
    let w = wide(text);
    unsafe {
        let _ = SetWindowTextW(sh.inline_status, PCWSTR(w.as_ptr()));
        let _ = InvalidateRect(Some(sh.inline_status), None, true);
    }
}

fn calc_window_size_for_client(
    client_w_96: i32,
    client_h_96: i32,
    style: WINDOW_STYLE,
    dpi: u32,
) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: scale_dpi(client_w_96, dpi),
        bottom: scale_dpi(client_h_96, dpi),
    };
    if unsafe { AdjustWindowRectExForDpi(&mut rc, style, false, WINDOW_EX_STYLE(0), dpi) }.is_ok() {
        (rc.right - rc.left, rc.bottom - rc.top)
    } else {
        (
            scale_dpi(client_w_96 + 16, dpi),
            scale_dpi(client_h_96 + 39, dpi),
        )
    }
}

fn open_or_refresh_settings_window(state: &mut TrayState) {
    if let Some(sh) = &mut state.settings {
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
        hIcon: state.icon,
        lpszClassName: cname,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let dpi = unsafe { GetDpiForSystem() }.max(96);
    let style = WS_CAPTION | WS_SYSMENU;
    let (win_w, win_h) = calc_window_size_for_client(768, 526, style, dpi);
    let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let init_x = ((scr_w - win_w) / 2).max(16);
    let init_y = ((scr_h - win_h) / 2).max(16);

    let title = wide("EdgeTap Settings");
    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cname,
            PCWSTR(title.as_ptr()),
            style,
            init_x,
            init_y,
            win_w,
            win_h,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    enable_dark_caption(hwnd);
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(dpi);

    if !state.icon.is_invalid() {
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(state.icon.0 as isize)),
            );
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(state.icon.0 as isize)),
            );
        }
    }

    let font_title = create_font_scaled(-20, dpi, FW_BOLD.0 as i32);
    let font_bold = create_font_scaled(-13, dpi, FW_SEMIBOLD.0 as i32);
    let font_reg = create_font_scaled(-13, dpi, FW_NORMAL.0 as i32);
    let font_small = create_font_scaled(-12, dpi, FW_NORMAL.0 as i32);
    let br_header = unsafe { CreateSolidBrush(COL_HEADER_BG) };
    let br_body = unsafe { CreateSolidBrush(COL_BODY_BG) };
    let br_footer = unsafe { CreateSolidBrush(COL_FOOTER_BG) };
    let base = (WS_CHILD | WS_VISIBLE).0;

    // Header band (y=0..68)
    let pic = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "",
        base | SS_ICON,
        20,
        18,
        32,
        32,
        0,
        font_reg,
    );
    if !state.icon.is_invalid() {
        unsafe {
            SendMessageW(
                pic,
                STM_SETIMAGE,
                Some(WPARAM(IMAGE_ICON)),
                Some(LPARAM(state.icon.0 as isize)),
            );
        }
    }
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        &format!("EdgeTap Settings  v{}", env!("CARGO_PKG_VERSION")),
        base,
        64,
        13,
        420,
        26,
        0,
        font_title,
    );
    let header_mode_lbl = make_ctrl(
        hwnd, dpi, "STATIC", "", base, 64, 41, 670, 18, 0, font_small,
    );

    // Left column: live touchpad preview caption + quick controls underneath
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "LIVE TOUCHPAD ZONE MAP",
        base,
        22,
        88,
        260,
        18,
        0,
        font_bold,
    );
    // Preview rect itself is painted in WM_PAINT at (22, 110, 260, 152).
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Mint: Corners  |  Cyan: Volume  |  Amber: Brightness",
        base,
        22,
        270,
        270,
        18,
        0,
        font_small,
    );

    let chk_pause = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Pause all gestures",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        304,
        240,
        22,
        ID_CHK_PAUSE,
        font_reg,
    );
    let chk_vol = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Enable right-edge volume slide",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        329,
        250,
        22,
        ID_CHK_VOL,
        font_reg,
    );
    let chk_bri = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Enable bottom-edge brightness slide",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        354,
        260,
        22,
        ID_CHK_BRI,
        font_reg,
    );
    let chk_autostart = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Start EdgeTap with Windows",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        379,
        250,
        22,
        ID_CHK_AUTOSTART,
        font_reg,
    );
    let chk_auto_fb = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Auto screen-edge fallback if no PTP",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        404,
        260,
        22,
        0,
        font_reg,
    );

    // Quick hardware test buttons under preview
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Test Volume",
        base | WS_TABSTOP.0,
        22,
        434,
        124,
        27,
        ID_BTN_TEST_VOL,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Test Brightness",
        base | WS_TABSTOP.0,
        156,
        434,
        126,
        27,
        ID_BTN_TEST_BRI,
        font_reg,
    );

    // Right column: Input Mode, Zones/Timings, Corner Actions
    let rx = 310i32;
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "INPUT MODE && CALIBRATION",
        base,
        rx,
        88,
        320,
        18,
        0,
        font_bold,
    );
    let cmb_mode = make_ctrl(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        base | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
        rx,
        110,
        434,
        160,
        0,
        font_reg,
    );
    for lbl in [
        "PTP Preferred (Physical Touchpad Surface)",
        "PTP RawInput Only (HID 0x0D/0x05)",
        "PTP WM_POINTER Only (window-scoped)",
        "Screen-Edge Fallback (display edges only)",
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

    let edit_style = base | WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32;
    let _ = make_ctrl(
        hwnd, dpi, "STATIC", "Right %", base, rx, 146, 66, 18, 0, font_small,
    );
    let ed_right = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "12",
        edit_style,
        rx,
        164,
        62,
        23,
        ID_ED_RIGHT,
        font_reg,
    );

    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Bottom %",
        base,
        rx + 74,
        146,
        66,
        18,
        0,
        font_small,
    );
    let ed_bottom = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "12",
        edit_style,
        rx + 74,
        164,
        62,
        23,
        ID_ED_BOTTOM,
        font_reg,
    );

    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Corner %",
        base,
        rx + 148,
        146,
        66,
        18,
        0,
        font_small,
    );
    let ed_corner = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "18",
        edit_style,
        rx + 148,
        164,
        62,
        23,
        ID_ED_CORNER,
        font_reg,
    );

    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Deadzone %",
        base,
        rx + 222,
        146,
        72,
        18,
        0,
        font_small,
    );
    let ed_deadzone = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "3.0",
        edit_style,
        rx + 222,
        164,
        64,
        23,
        0,
        font_reg,
    );

    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Tap ms",
        base,
        rx + 298,
        146,
        62,
        18,
        0,
        font_small,
    );
    let ed_tap_dur = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "250",
        edit_style,
        rx + 298,
        164,
        62,
        23,
        0,
        font_reg,
    );

    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Gap ms",
        base,
        rx + 372,
        146,
        62,
        18,
        0,
        font_small,
    );
    let ed_tap_int = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "350",
        edit_style,
        rx + 372,
        164,
        62,
        23,
        0,
        font_reg,
    );
    let pad = scale_dpi(4, dpi) as usize;
    for ed in [
        ed_right,
        ed_bottom,
        ed_corner,
        ed_deadzone,
        ed_tap_dur,
        ed_tap_int,
    ] {
        unsafe {
            SendMessageW(
                ed,
                EM_SETMARGINS,
                Some(WPARAM(EC_LEFTMARGIN_RIGHTMARGIN)),
                Some(LPARAM(((pad << 16) | pad) as isize)),
            );
        }
    }

    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "CORNER TAP ACTIONS  (Double waits for Triple window)",
        base,
        rx,
        204,
        430,
        18,
        0,
        font_bold,
    );

    let labels = [
        ("Top-Left Double", 228),
        ("Top-Left Triple", 257),
        ("Top-Right Double", 286),
        ("Top-Right Triple", 315),
        ("Bottom-Left Double", 344),
        ("Bottom-Left Triple", 373),
        ("Bottom-Right Double", 402),
        ("Bottom-Right Triple", 431),
    ];
    let mut cmb_actions = [HWND::default(); 8];
    for (idx, (lbl, y)) in labels.iter().enumerate() {
        let _ = make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            lbl,
            base,
            rx,
            *y + 3,
            150,
            20,
            0,
            font_reg,
        );
        let cb = make_ctrl(
            hwnd,
            dpi,
            "COMBOBOX",
            "",
            base | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            rx + 156,
            *y,
            278,
            200,
            0,
            font_reg,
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

    // Footer bar (y=474..524)
    let inline_status = make_ctrl(
        hwnd, dpi, "STATIC", "Ready.", base, 22, 490, 290, 20, 0, font_small,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Diagnostics",
        base | WS_TABSTOP.0,
        320,
        486,
        88,
        28,
        ID_BTN_DIAG,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Edit TOML",
        base | WS_TABSTOP.0,
        414,
        486,
        82,
        28,
        ID_BTN_OPEN_TOML,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Reset",
        base | WS_TABSTOP.0,
        502,
        486,
        66,
        28,
        ID_BTN_RESET,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Close",
        base | WS_TABSTOP.0,
        574,
        486,
        66,
        28,
        ID_BTN_CLOSE,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Save && Apply",
        base | WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
        646,
        486,
        102,
        28,
        ID_BTN_SAVE,
        font_bold,
    );

    let mut sh = SettingsHandles {
        hwnd,
        dpi,
        header_mode_lbl,
        inline_status,
        inline_status_tone: 0,
        chk_vol,
        chk_bri,
        chk_auto_fb,
        chk_pause,
        chk_autostart,
        cmb_mode,
        ed_right,
        ed_bottom,
        ed_corner,
        ed_deadzone,
        ed_tap_dur,
        ed_tap_int,
        cmb_actions,
        has_custom_slot: [false; 8],
        br_header,
        br_body,
        br_footer,
        font_title,
        font_bold,
        font_reg,
        font_small,
        prev_right: 0.12,
        prev_bottom: 0.12,
        prev_corner: 0.18,
        prev_vol_enabled: true,
        prev_bri_enabled: true,
        initial_corner_text: String::new(),
    };
    populate_settings_controls(&mut sh, &state.controller);
    state.settings = Some(sh);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(hwnd) };
}

fn refresh_settings_header(sh: &SettingsHandles, ctrl: &Arc<AppController>) {
    let status = ctrl.input_status();
    let hdr_txt = format!(
        "{}  |  Audio: {}  |  Brightness: {}",
        status.label,
        ctrl.audio_menu_status(),
        ctrl.brightness_menu_status()
    );
    let sw = wide(&hdr_txt);
    let _ = unsafe { SetWindowTextW(sh.header_mode_lbl, PCWSTR(sw.as_ptr())) };
}

fn populate_settings_controls(sh: &mut SettingsHandles, ctrl: &Arc<AppController>) {
    let cfg = ctrl.config();
    refresh_settings_header(sh, ctrl);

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
        SendMessageW(
            sh.chk_pause,
            BM_SETCHECK,
            Some(WPARAM(usize::from(ctrl.is_paused()))),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.chk_autostart,
            BM_SETCHECK,
            Some(WPARAM(usize::from(is_autostart_enabled()))),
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
    let corner_txt = format!("{:.0}", cfg.zones.corner_width_ratio * 100.0);
    set_edit(sh.ed_corner, &corner_txt);
    sh.initial_corner_text = corner_txt;
    set_edit(
        sh.ed_deadzone,
        &format!("{:.1}", cfg.recognition.drag_deadzone_ratio * 100.0),
    );
    set_edit(
        sh.ed_tap_dur,
        &cfg.recognition.tap_max_duration_ms.to_string(),
    );
    set_edit(sh.ed_tap_int, &cfg.recognition.tap_interval_ms.to_string());

    sh.prev_right = cfg.zones.right_edge_ratio;
    sh.prev_bottom = cfg.zones.bottom_edge_ratio;
    sh.prev_corner = cfg.zones.corner_width_ratio;
    sh.prev_vol_enabled = cfg.volume.enabled;
    sh.prev_bri_enabled = cfg.brightness.enabled;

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
        // Remove any stale custom entry so changes made in config.toml always show accurately.
        if sh.has_custom_slot[idx] {
            unsafe {
                SendMessageW(
                    sh.cmb_actions[idx],
                    CB_DELETESTRING,
                    Some(WPARAM(ACTION_PRESET_LABELS.len())),
                    Some(LPARAM(0)),
                );
            }
            sh.has_custom_slot[idx] = false;
        }
        let act = cfg.actions.get(*corner, *tc);
        match action_to_preset_index(act) {
            Some(sel) => unsafe {
                SendMessageW(
                    sh.cmb_actions[idx],
                    CB_SETCURSEL,
                    Some(WPARAM(sel)),
                    Some(LPARAM(0)),
                );
            },
            None => {
                // Preserve custom action (e.g. open_url or custom launch_app) instead of wiping to None!
                let lbl = wide(&format!("Custom: {}", act.summary()));
                unsafe {
                    SendMessageW(
                        sh.cmb_actions[idx],
                        CB_ADDSTRING,
                        Some(WPARAM(0)),
                        Some(LPARAM(lbl.as_ptr() as isize)),
                    );
                    SendMessageW(
                        sh.cmb_actions[idx],
                        CB_SETCURSEL,
                        Some(WPARAM(ACTION_PRESET_LABELS.len())),
                        Some(LPARAM(0)),
                    );
                }
                sh.has_custom_slot[idx] = true;
            }
        }
    }
    let _ = unsafe { InvalidateRect(Some(sh.hwnd), None, true) };
}

fn refresh_zone_preview(sh: &mut SettingsHandles) {
    let parse_clamped = |hwnd: HWND, fallback: f32| -> f32 {
        get_edit(hwnd)
            .trim()
            .parse::<f32>()
            .map(|v| (v / 100.0).clamp(0.03, 0.35))
            .unwrap_or(fallback)
    };
    sh.prev_right = parse_clamped(sh.ed_right, sh.prev_right);
    sh.prev_bottom = parse_clamped(sh.ed_bottom, sh.prev_bottom);
    sh.prev_corner = parse_clamped(sh.ed_corner, sh.prev_corner);
    sh.prev_vol_enabled =
        unsafe { SendMessageW(sh.chk_vol, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    sh.prev_bri_enabled =
        unsafe { SendMessageW(sh.chk_bri, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    let rc = RECT {
        left: scale_dpi(18, sh.dpi),
        top: scale_dpi(106, sh.dpi),
        right: scale_dpi(290, sh.dpi),
        bottom: scale_dpi(268, sh.dpi),
    };
    let _ = unsafe { InvalidateRect(Some(sh.hwnd), Some(&rc), true) };
}

fn paint_settings_chrome(sh: &SettingsHandles, hdc: HDC, client: &RECT) {
    let d = sh.dpi;
    let hdr_h = scale_dpi(68, d);
    let accent_h = scale_dpi(3, d);
    let footer_y = scale_dpi(474, d);

    // Body background
    unsafe { FillRect(hdc, client, sh.br_body) };

    // Header band + teal accent line
    let hdr_rc = RECT {
        left: 0,
        top: 0,
        right: client.right,
        bottom: hdr_h,
    };
    unsafe { FillRect(hdc, &hdr_rc, sh.br_header) };
    let br_accent = unsafe { CreateSolidBrush(COL_ACCENT_TEAL) };
    let acc_rc = RECT {
        left: 0,
        top: hdr_h,
        right: client.right,
        bottom: hdr_h + accent_h,
    };
    unsafe {
        FillRect(hdc, &acc_rc, br_accent);
        let _ = DeleteObject(HGDIOBJ(br_accent.0));
    }

    // Footer band + top divider line
    let ftr_rc = RECT {
        left: 0,
        top: footer_y,
        right: client.right,
        bottom: client.bottom,
    };
    unsafe { FillRect(hdc, &ftr_rc, sh.br_footer) };
    let br_div = unsafe { CreateSolidBrush(COL_DIVIDER) };
    let div_rc = RECT {
        left: 0,
        top: footer_y,
        right: client.right,
        bottom: footer_y + scale_dpi(1, d).max(1),
    };
    // Subtle vertical divider between preview and right form
    let vdiv = RECT {
        left: scale_dpi(295, d),
        top: scale_dpi(86, d),
        right: scale_dpi(296, d),
        bottom: footer_y - scale_dpi(12, d),
    };
    unsafe {
        FillRect(hdc, &div_rc, br_div);
        FillRect(hdc, &vdiv, br_div);
        let _ = DeleteObject(HGDIOBJ(br_div.0));
    }

    // Live interactive Touchpad Zone Map (22, 110, 260, 152)
    let px = scale_dpi(22, d);
    let py = scale_dpi(110, d);
    let pw = scale_dpi(260, d);
    let ph = scale_dpi(152, d);
    let pr = scale_dpi(10, d);

    let br_pad = unsafe { CreateSolidBrush(COL_PAD_BG) };
    let pen_border = unsafe { CreatePen(PS_SOLID, scale_dpi(2, d).max(1), COL_ACCENT_TEAL) };
    let old_b = unsafe { SelectObject(hdc, HGDIOBJ(br_pad.0)) };
    let old_p = unsafe { SelectObject(hdc, HGDIOBJ(pen_border.0)) };
    let _ = unsafe { RoundRect(hdc, px, py, px + pw, py + ph, pr, pr) };

    let cw = ((pw as f32) * sh.prev_corner) as i32;
    let ch = ((ph as f32) * sh.prev_corner) as i32;
    let rw = ((pw as f32) * sh.prev_right) as i32;
    let bh = ((ph as f32) * sh.prev_bottom) as i32;
    let pad_in = scale_dpi(3, d);

    // Right-edge Volume strip (muted gray when disabled in checkbox)
    let br_vol = unsafe {
        CreateSolidBrush(if sh.prev_vol_enabled {
            COL_VOL_FILL
        } else {
            COL_DISABLED_STRIP
        })
    };
    let vol_rc = RECT {
        left: px + pw - rw,
        top: py + ch + pad_in,
        right: px + pw - pad_in,
        bottom: py + ph - ch - pad_in,
    };
    if vol_rc.bottom > vol_rc.top {
        unsafe { FillRect(hdc, &vol_rc, br_vol) };
    }

    // Bottom-edge Brightness strip (muted gray when disabled in checkbox)
    let br_bri = unsafe {
        CreateSolidBrush(if sh.prev_bri_enabled {
            COL_BRI_FILL
        } else {
            COL_DISABLED_STRIP
        })
    };
    let bri_rc = RECT {
        left: px + cw + pad_in,
        top: py + ph - bh,
        right: px + pw - cw - pad_in,
        bottom: py + ph - pad_in,
    };
    if bri_rc.right > bri_rc.left {
        unsafe { FillRect(hdc, &bri_rc, br_bri) };
    }

    // 4 Corner tap boxes (corners take strict precedence)
    let br_cor = unsafe { CreateSolidBrush(COL_CORNER_FILL) };
    for cr in [
        RECT {
            left: px + pad_in,
            top: py + pad_in,
            right: px + cw,
            bottom: py + ch,
        },
        RECT {
            left: px + pw - cw,
            top: py + pad_in,
            right: px + pw - pad_in,
            bottom: py + ch,
        },
        RECT {
            left: px + pad_in,
            top: py + ph - ch,
            right: px + cw,
            bottom: py + ph - pad_in,
        },
        RECT {
            left: px + pw - cw,
            top: py + ph - ch,
            right: px + pw - pad_in,
            bottom: py + ph - pad_in,
        },
    ] {
        unsafe { FillRect(hdc, &cr, br_cor) };
    }

    let old_f = unsafe { SelectObject(hdc, HGDIOBJ(sh.font_small.0)) };
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COL_TEXT_LIGHT);
    }
    let mut center_rc = RECT {
        left: px + cw,
        top: py + ch,
        right: px + pw - rw,
        bottom: py + ph - bh,
    };
    let mut center_txt = wide("Normal Touchpad");
    unsafe {
        DrawTextW(
            hdc,
            &mut center_txt,
            &mut center_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
    unsafe {
        SetTextColor(hdc, COL_HEADER_BG);
        if (vol_rc.right - vol_rc.left) >= scale_dpi(14, d)
            && (vol_rc.bottom - vol_rc.top) >= scale_dpi(16, d)
        {
            let mut v_rc = vol_rc;
            let mut v_txt = wide("V");
            let _ = DrawTextW(
                hdc,
                &mut v_txt,
                &mut v_rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
        if (bri_rc.bottom - bri_rc.top) >= scale_dpi(14, d)
            && (bri_rc.right - bri_rc.left) >= scale_dpi(60, d)
        {
            let mut b_rc = bri_rc;
            let mut b_txt = wide("Brightness");
            let _ = DrawTextW(
                hdc,
                &mut b_txt,
                &mut b_rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }

    unsafe {
        SelectObject(hdc, old_f);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(br_pad.0));
        let _ = DeleteObject(HGDIOBJ(pen_border.0));
        let _ = DeleteObject(HGDIOBJ(br_vol.0));
        let _ = DeleteObject(HGDIOBJ(br_bri.0));
        let _ = DeleteObject(HGDIOBJ(br_cor.0));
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
    let Some(sh) = &mut state.settings else {
        return;
    };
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
        cfg.zones.right_edge_ratio = parse_pct(sh.ed_right, "Right %")?;
        cfg.zones.bottom_edge_ratio = parse_pct(sh.ed_bottom, "Bottom %")?;
        let corner_raw = get_edit(sh.ed_corner);
        // Preserve distinct corner_width_ratio / corner_height_ratio from config.toml if unchanged.
        if corner_raw.trim() != sh.initial_corner_text.trim() {
            let corner = parse_pct(sh.ed_corner, "Corner %")?;
            cfg.zones.corner_width_ratio = corner;
            cfg.zones.corner_height_ratio = corner;
        }
        cfg.recognition.drag_deadzone_ratio = parse_pct(sh.ed_deadzone, "Deadzone %")?;
        cfg.recognition.tap_max_duration_ms = parse_u64(sh.ed_tap_dur, "Tap ms")?;
        cfg.recognition.tap_interval_ms = parse_u64(sh.ed_tap_int, "Gap ms")?;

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
                if let Some(action) = preset_index_to_action(sel as usize) {
                    cfg.actions.set(*corner, *tc, action);
                }
                // None => custom item selected; keep existing cfg.actions entry untouched!
            }
        }
        state.controller.save_and_reload_config(cfg)
    })();

    match result {
        Ok(()) => {
            add_or_update_tray_icon(state, true);
            if let Some(sh2) = &mut state.settings {
                populate_settings_controls(sh2, &state.controller);
                set_inline_status(sh2, "Saved and applied cleanly.", 1);
            }
        }
        Err(e) => {
            if let Some(sh2) = &mut state.settings {
                set_inline_status(sh2, &e, 2);
            }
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
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut client = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut client) };
            TRAY_STATE.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(state) = guard.as_ref() {
                        if let Some(sh) = &state.settings {
                            paint_settings_chrome(sh, hdc, &client);
                        }
                    }
                }
            });
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let ctrl = HWND(lparam.0 as *mut c_void);
            let brush = TRAY_STATE.with(|cell| {
                let Ok(guard) = cell.try_borrow() else {
                    return HBRUSH::default();
                };
                let Some(state) = guard.as_ref() else {
                    return HBRUSH::default();
                };
                let Some(sh) = &state.settings else {
                    return HBRUSH::default();
                };
                let mut rc = RECT::default();
                let _ = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::GetWindowRect(ctrl, &mut rc)
                };
                let mut pt = POINT {
                    x: rc.left,
                    y: rc.top,
                };
                let _ = unsafe { windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt) };
                let hdr_h = scale_dpi(68, sh.dpi);
                let footer_y = scale_dpi(474, sh.dpi);

                if pt.y < hdr_h {
                    unsafe {
                        SetBkColor(hdc, COL_HEADER_BG);
                        SetTextColor(
                            hdc,
                            if ctrl == sh.header_mode_lbl {
                                COL_TEXT_TEAL_LIGHT
                            } else {
                                COL_TEXT_LIGHT
                            },
                        );
                    }
                    sh.br_header
                } else if pt.y >= footer_y {
                    unsafe {
                        SetBkColor(hdc, COL_FOOTER_BG);
                        SetTextColor(
                            hdc,
                            if ctrl == sh.inline_status {
                                match sh.inline_status_tone {
                                    2 => COL_STATUS_ERR,
                                    1 => COL_STATUS_OK,
                                    _ => COL_TEXT_MUTED,
                                }
                            } else {
                                COL_TEXT_DARK
                            },
                        );
                    }
                    sh.br_footer
                } else {
                    unsafe {
                        SetBkColor(hdc, COL_BODY_BG);
                        SetTextColor(hdc, COL_TEXT_DARK);
                    }
                    let _ = COL_TEXT_MUTED;
                    sh.br_body
                }
            });
            LRESULT(brush.0 as isize)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = (wparam.0 >> 16) & 0xFFFF;
            TRAY_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        if code == EN_CHANGE
                            && matches!(id, ID_ED_RIGHT | ID_ED_BOTTOM | ID_ED_CORNER)
                        {
                            if let Some(sh) = &mut state.settings {
                                refresh_zone_preview(sh);
                            }
                            return;
                        }
                        match id {
                            ID_CHK_VOL | ID_CHK_BRI => {
                                if let Some(sh) = &mut state.settings {
                                    refresh_zone_preview(sh);
                                }
                            }
                            ID_CHK_PAUSE => {
                                if let Some(sh) = &state.settings {
                                    let p = unsafe {
                                        SendMessageW(sh.chk_pause, BM_GETCHECK, None, None)
                                    }
                                    .0 as usize
                                        == BST_CHECKED;
                                    state.controller.set_paused(p);
                                    add_or_update_tray_icon(state, true);
                                    refresh_settings_header(sh, &state.controller);
                                }
                            }
                            ID_CHK_AUTOSTART => {
                                if let Some(sh) = &mut state.settings {
                                    let want = unsafe {
                                        SendMessageW(sh.chk_autostart, BM_GETCHECK, None, None)
                                    }
                                    .0 as usize
                                        == BST_CHECKED;
                                    match std::env::current_exe().and_then(|exe| {
                                        set_autostart_enabled(want, &exe)
                                            .map_err(std::io::Error::other)
                                    }) {
                                        Ok(()) => set_inline_status(
                                            sh,
                                            if want {
                                                "Autostart enabled."
                                            } else {
                                                "Autostart disabled."
                                            },
                                            1,
                                        ),
                                        Err(e) => set_inline_status(sh, &e.to_string(), 2),
                                    }
                                }
                            }
                            ID_BTN_SAVE => save_from_settings(state),
                            ID_BTN_RESET => {
                                let def = EdgeTapConfig::default();
                                if let Err(e) = state.controller.save_and_reload_config(def) {
                                    if let Some(sh) = &mut state.settings {
                                        set_inline_status(sh, &e, 2);
                                    }
                                } else {
                                    add_or_update_tray_icon(state, true);
                                    if let Some(sh) = &mut state.settings {
                                        populate_settings_controls(sh, &state.controller);
                                        set_inline_status(sh, "Reset to defaults.", 1);
                                    }
                                }
                            }
                            ID_BTN_TEST_VOL => {
                                let r = state.controller.test_volume_pulse();
                                if let Some(sh) = &mut state.settings {
                                    refresh_settings_header(sh, &state.controller);
                                    match r {
                                        Ok(m) => set_inline_status(sh, &m, 1),
                                        Err(e) => set_inline_status(sh, &e, 2),
                                    }
                                }
                            }
                            ID_BTN_TEST_BRI => {
                                let r = state.controller.test_brightness_pulse();
                                if let Some(sh) = &mut state.settings {
                                    refresh_settings_header(sh, &state.controller);
                                    match r {
                                        Ok(m) => set_inline_status(sh, &m, 1),
                                        Err(e) => set_inline_status(sh, &e, 2),
                                    }
                                }
                            }
                            ID_BTN_DIAG => match state.controller.export_diagnostics(false) {
                                Ok(path) => {
                                    let open_res = open_with_shell(&path.to_string_lossy());
                                    if let Some(sh) = &mut state.settings {
                                        match open_res {
                                            Ok(()) => set_inline_status(
                                                sh,
                                                "Diagnostics report opened.",
                                                1,
                                            ),
                                            Err(e) => set_inline_status(sh, &e, 2),
                                        }
                                    }
                                }
                                Err(e) => {
                                    if let Some(sh) = &mut state.settings {
                                        set_inline_status(sh, &e, 2);
                                    }
                                }
                            },
                            ID_BTN_OPEN_TOML => {
                                if let Err(e) = open_with_shell(
                                    &state.controller.config_path().to_string_lossy(),
                                ) {
                                    if let Some(sh) = &mut state.settings {
                                        set_inline_status(sh, &e, 2);
                                    }
                                }
                            }
                            ID_BTN_CLOSE => {
                                if let Some(sh) = state.settings.take() {
                                    sh.dispose_gdi();
                                }
                                let _ = unsafe { DestroyWindow(hwnd) };
                                trim_working_set();
                            }
                            _ => {}
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_CLOSE => {
            TRAY_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        if let Some(sh) = state.settings.take() {
                            sh.dispose_gdi();
                        }
                    }
                }
            });
            let _ = unsafe { DestroyWindow(hwnd) };
            trim_working_set();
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
                if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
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
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let hinst = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let cname = PCWSTR(tray_class_name().as_ptr());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinst.into(),
        lpszClassName: cname,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let title = wide("EdgeTap");
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cname,
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(0),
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

    let state = TrayState {
        controller,
        hwnd,
        icon,
        taskbar_created_msg,
        settings: None,
    };
    add_or_update_tray_icon(&state, false);
    TRAY_STATE.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });
    // Trim one-time DLL startup pages (comctl32, uxtheme, dwmapi, etc.) loaded during tray init.
    trim_working_set();

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // Forward Tab/Shift+Tab/Enter/Esc cleanly when Settings window is open.
        let handled = TRAY_STATE.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|g| g.as_ref().and_then(|s| s.settings.as_ref().map(|h| h.hwnd)))
                .is_some_and(|sh| unsafe { IsDialogMessageW(sh, &msg) }.as_bool())
        });
        if !handled {
            let _ = unsafe { TranslateMessage(&msg) };
            unsafe { DispatchMessageW(&msg) };
        }
    }

    TRAY_STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().take() {
            remove_tray_icon(&st);
            if let Some(sh) = st.settings {
                let _ = unsafe { DestroyWindow(sh.hwnd) };
                sh.dispose_gdi();
            }
            let _ = unsafe { DestroyWindow(st.hwnd) };
            if !st.icon.is_invalid() {
                let _ = unsafe { DestroyIcon(st.icon) };
            }
        }
    });

    Ok(())
}
