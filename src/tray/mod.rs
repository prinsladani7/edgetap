//! Professional Native Win32 System Tray Icon, Popup Menu, Floating OSD & Settings Window (Windows 11).
//!
//! - Zero webviews, zero Tauri/Electron, zero external UI frameworks.
//! - Per-Monitor DPI Awareness V2 + Common Controls v6 manifest (modern crisp controls).
//! - Live pure-GDI 4-edge touchpad zone preview updating in real time as ratios & edge actions change.
//! - Preserves custom TOML actions (never silently overwrites `open_url` or custom `launch_app`).
//! - Destroys Settings HWNDs/GDI objects on close and trims working set to keep idle RAM minimal.

pub mod osd;

use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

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
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey,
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
    WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_NULL, WM_PAINT,
    WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETFONT, WM_SETICON, WNDCLASSW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

use crate::app::{
    AppController, OsdEvent, is_autostart_enabled, set_autostart_enabled, trim_working_set,
};
use crate::config::{
    ActionConfig, EdgeAction, EdgeTapConfig, HotkeyPreset, InputMode, PauseHotkey,
};
use crate::events::{Corner, TapCount};

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_OSD_NOTIFY: u32 = WM_APP + 2;
const TRAY_ICON_ID: u32 = 1001;
const PAUSE_HOTKEY_ID: i32 = 5001;

static PENDING_OSD: OnceLock<Mutex<Option<OsdEvent>>> = OnceLock::new();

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
const COL_SCROLL_FILL: COLORREF = COLORREF(0x00F6_5C8B); // #8B5CF6 violet scroll strip
const COL_TAB_FILL: COLORREF = COLORREF(0x00F1_6663); // #6366F1 indigo tab switch strip
const COL_SEEK_FILL: COLORREF = COLORREF(0x005E_3FF4); // #F43F5E rose media seek strip
const COL_CORNER_FILL: COLORREF = COLORREF(0x0081_B910); // #10B981 mint corner zones

// Tray menu command IDs
const CMD_TOGGLE_ENABLED: usize = 2001;
const CMD_TOGGLE_PAUSE: usize = 2002;
const CMD_TOGGLE_SPEAKER_MUTE: usize = 2003;
const CMD_TOGGLE_MIC_MUTE: usize = 2004;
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
const ID_ED_LEFT: usize = 3013;
const ID_ED_TOP: usize = 3014;
const ID_CHK_PAUSE: usize = 3020;
const ID_CHK_AUTOSTART: usize = 3021;
const ID_CHK_VOL: usize = 3022;
const ID_CHK_BRI: usize = 3023;
const ID_CMB_LEFT_ACT: usize = 3030;
const ID_CMB_TOP_ACT: usize = 3031;

const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CB_ADDSTRING: u32 = 0x0143;
const CB_DELETESTRING: u32 = 0x0144;
const CBN_SELCHANGE: usize = 1;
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

const EDGE_ACTION_LABELS: &[&str] = &[
    "Disabled",
    "Volume",
    "Brightness",
    "Scroll (Vertical)",
    "Scroll (Horizontal)",
    "Switch Tabs",
    "Media Seek",
];

fn edge_action_to_idx(a: EdgeAction) -> usize {
    match a {
        EdgeAction::None => 0,
        EdgeAction::Volume => 1,
        EdgeAction::Brightness => 2,
        EdgeAction::ScrollVertical => 3,
        EdgeAction::ScrollHorizontal => 4,
        EdgeAction::TabSwitch => 5,
        EdgeAction::MediaSeek => 6,
    }
}

fn idx_to_edge_action(i: usize) -> EdgeAction {
    match i {
        1 => EdgeAction::Volume,
        2 => EdgeAction::Brightness,
        3 => EdgeAction::ScrollVertical,
        4 => EdgeAction::ScrollHorizontal,
        5 => EdgeAction::TabSwitch,
        6 => EdgeAction::MediaSeek,
        _ => EdgeAction::None,
    }
}

fn edge_action_color(a: EdgeAction) -> COLORREF {
    match a {
        EdgeAction::None => COL_DISABLED_STRIP,
        EdgeAction::Volume => COL_VOL_FILL,
        EdgeAction::Brightness => COL_BRI_FILL,
        EdgeAction::ScrollVertical | EdgeAction::ScrollHorizontal => COL_SCROLL_FILL,
        EdgeAction::TabSwitch => COL_TAB_FILL,
        EdgeAction::MediaSeek => COL_SEEK_FILL,
    }
}

const PAUSE_HOTKEY_LABELS: &[&str] = &[
    "Hotkey: None",
    "Pause: Ctrl+Alt+P",
    "Pause: Ctrl+Alt+Shift+E",
];

const ACTION_PRESET_LABELS: &[&str] = &[
    "None",
    "Toggle Speaker Mute",
    "Toggle Microphone Mute",
    "Media Play/Pause",
    "Lock PC (Windows Lock)",
    "Launch Notepad",
    "Launch Calculator",
    "Hotkey: Win+Shift+S (Snip)",
    "Hotkey: Ctrl+Shift+Esc (Task Mgr)",
    "Hotkey: Win+D (Desktop)",
    "Hotkey: Win+E (Explorer)",
    "Hotkey: Win+Tab (Task View)",
    "Hotkey: Win+V (Clipboard)",
    "Hotkey: Win+. (Emoji)",
    "Hotkey: Alt+Tab",
    "Hotkey: Ctrl+Shift+Tab (Prev Tab)",
    "Hotkey: Ctrl+Tab (Next Tab)",
    "Hotkey: Ctrl+W (Close Tab)",
    "Hotkey: Ctrl+Shift+T (Reopen Tab)",
    "Hotkey: Ctrl+Win+Left (Prev Desk)",
    "Hotkey: Ctrl+Win+Right (Next Desk)",
    "Hotkey: Ctrl++ (Zoom In)",
    "Hotkey: Ctrl+- (Zoom Out)",
    "Hotkey: Volume Mute",
    "Hotkey: Media Next",
    "Hotkey: Media Prev",
    "Hotkey: Media Stop",
];

fn action_to_preset_index(action: &ActionConfig) -> Option<usize> {
    match action {
        ActionConfig::None => Some(0),
        ActionConfig::ToggleMute => Some(1),
        ActionConfig::ToggleMicMute => Some(2),
        ActionConfig::MediaPlayPause => Some(3),
        ActionConfig::LockScreen => Some(4),
        ActionConfig::LaunchApp { exe, args }
            if exe.eq_ignore_ascii_case("notepad.exe") && args.is_empty() =>
        {
            Some(5)
        }
        ActionConfig::LaunchApp { exe, args }
            if exe.eq_ignore_ascii_case("calc.exe") && args.is_empty() =>
        {
            Some(6)
        }
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinShiftS,
        } => Some(7),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::CtrlShiftEsc,
        } => Some(8),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinD,
        } => Some(9),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinE,
        } => Some(10),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::TaskView,
        } => Some(11),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::ClipboardHistory,
        } => Some(12),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::EmojiPicker,
        } => Some(13),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::AltTab,
        } => Some(14),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::PrevTab,
        } => Some(15),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::NextTab,
        } => Some(16),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::CloseTab,
        } => Some(17),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::ReopenTab,
        } => Some(18),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::PrevDesktop,
        } => Some(19),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::NextDesktop,
        } => Some(20),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::ZoomIn,
        } => Some(21),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::ZoomOut,
        } => Some(22),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::VolumeMute,
        } => Some(23),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaNext,
        } => Some(24),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaPrev,
        } => Some(25),
        ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaStop,
        } => Some(26),
        _ => None, // Custom action — preserved via extra "Custom: ..." entry!
    }
}

fn preset_index_to_action(idx: usize) -> Option<ActionConfig> {
    match idx {
        0 => Some(ActionConfig::None),
        1 => Some(ActionConfig::ToggleMute),
        2 => Some(ActionConfig::ToggleMicMute),
        3 => Some(ActionConfig::MediaPlayPause),
        4 => Some(ActionConfig::LockScreen),
        5 => Some(ActionConfig::LaunchApp {
            exe: "notepad.exe".to_string(),
            args: Vec::new(),
        }),
        6 => Some(ActionConfig::LaunchApp {
            exe: "calc.exe".to_string(),
            args: Vec::new(),
        }),
        7 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinShiftS,
        }),
        8 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::CtrlShiftEsc,
        }),
        9 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinD,
        }),
        10 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::WinE,
        }),
        11 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::TaskView,
        }),
        12 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::ClipboardHistory,
        }),
        13 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::EmojiPicker,
        }),
        14 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::AltTab,
        }),
        15 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::PrevTab,
        }),
        16 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::NextTab,
        }),
        17 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::CloseTab,
        }),
        18 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::ReopenTab,
        }),
        19 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::PrevDesktop,
        }),
        20 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::NextDesktop,
        }),
        21 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::ZoomIn,
        }),
        22 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::ZoomOut,
        }),
        23 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::VolumeMute,
        }),
        24 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaNext,
        }),
        25 => Some(ActionConfig::RunHotkey {
            preset: HotkeyPreset::MediaPrev,
        }),
        26 => Some(ActionConfig::RunHotkey {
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
    chk_inv_vol: HWND,
    chk_inv_bri: HWND,
    chk_fullscreen: HWND,
    chk_osd: HWND,
    chk_auto_fb: HWND,
    chk_pause: HWND,
    chk_autostart: HWND,
    cmb_mode: HWND,
    cmb_pause_hk: HWND,
    cmb_left_act: HWND,
    cmb_top_act: HWND,
    ed_left: HWND,
    ed_top: HWND,
    ed_right: HWND,
    ed_bottom: HWND,
    ed_corner: HWND,
    ed_deadzone: HWND,
    ed_tap_dur: HWND,
    ed_tap_int: HWND,
    ed_vol_sens: HWND,
    ed_bri_sens: HWND,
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
    // Preview state updated live on EN_CHANGE / toggle / dropdown changes.
    prev_left: f32,
    prev_top: f32,
    prev_right: f32,
    prev_bottom: f32,
    prev_corner: f32,
    prev_vol_enabled: bool,
    prev_bri_enabled: bool,
    prev_left_act: EdgeAction,
    prev_top_act: EdgeAction,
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

struct PopupSnapshot {
    hwnd: HWND,
    controller: Arc<AppController>,
}

fn show_context_menu(snap: &PopupSnapshot) -> usize {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return 0;
    };
    let status = snap.controller.input_status();
    let enabled = snap.controller.is_enabled();
    let paused = snap.controller.is_paused();
    let cfg = snap.controller.config();

    let hdr = wide(&format!("Mode: {}", status.label));
    let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(hdr.as_ptr())) };

    let feat = wide(&format!(
        "Vol: {}  |  Bright: {}",
        snap.controller.audio_menu_status(),
        snap.controller.brightness_menu_status()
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
    let spk_txt = wide("Toggle Speaker Mute");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_TOGGLE_SPEAKER_MUTE,
            PCWSTR(spk_txt.as_ptr()),
        )
    };
    let mic_txt = wide("Toggle Microphone Mute");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_TOGGLE_MIC_MUTE,
            PCWSTR(mic_txt.as_ptr()),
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
    let _ = unsafe { SetForegroundWindow(snap.hwnd) };
    let cmd = unsafe {
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            Some(0),
            snap.hwnd,
            None,
        )
    };
    // Win32 KB135788: ensure tray popup menu dismisses cleanly when user clicks elsewhere.
    let _ = unsafe { PostMessageW(Some(snap.hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    let _ = unsafe { DestroyMenu(menu) };

    cmd.0.max(0) as usize
}

fn dispatch_tray_command_unlocked(snap: &PopupSnapshot, cmd_id: usize) {
    match cmd_id {
        CMD_TOGGLE_ENABLED => {
            let next = !snap.controller.is_enabled();
            snap.controller.set_enabled(next);
            TRAY_STATE.with(|c| {
                if let Ok(g) = c.try_borrow() {
                    if let Some(st) = g.as_ref() {
                        add_or_update_tray_icon(st, true);
                    }
                }
            });
        }
        CMD_TOGGLE_PAUSE => {
            let next = !snap.controller.is_paused();
            snap.controller.set_paused(next);
            TRAY_STATE.with(|c| {
                if let Ok(g) = c.try_borrow() {
                    if let Some(st) = g.as_ref() {
                        add_or_update_tray_icon(st, true);
                    }
                }
            });
        }
        CMD_TOGGLE_SPEAKER_MUTE => {
            if let Err(e) = snap.controller.toggle_speaker_mute() {
                show_msg(snap.hwnd, "EdgeTap Audio", &e, true);
            }
        }
        CMD_TOGGLE_MIC_MUTE => {
            if let Err(e) = snap.controller.toggle_mic_mute() {
                show_msg(snap.hwnd, "EdgeTap Microphone", &e, true);
            }
        }
        CMD_MODE_PTP_PREFERRED => switch_mode_unlocked(snap, InputMode::PtpPreferred),
        CMD_MODE_PTP_RAW => switch_mode_unlocked(snap, InputMode::PtpRawInput),
        CMD_MODE_PTP_PTR => switch_mode_unlocked(snap, InputMode::PtpWmPointer),
        CMD_MODE_SCREEN_EDGE => switch_mode_unlocked(snap, InputMode::ScreenEdgeFallback),
        CMD_MODE_DISABLED => switch_mode_unlocked(snap, InputMode::Disabled),
        CMD_OPEN_SETTINGS => {
            let show_hwnd = TRAY_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(st) = g.as_mut() {
                        return open_or_refresh_settings_window(st);
                    }
                }
                None
            });
            if let Some(hwnd) = show_hwnd {
                let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
                let _ = unsafe { SetForegroundWindow(hwnd) };
            }
        }
        CMD_OPEN_CONFIG => {
            if let Err(e) = open_with_shell(&snap.controller.config_path().to_string_lossy()) {
                show_msg(snap.hwnd, "EdgeTap Config", &e, true);
            }
        }
        CMD_OPEN_FOLDER => {
            if let Err(e) = open_with_shell(&snap.controller.config_dir().to_string_lossy()) {
                show_msg(snap.hwnd, "EdgeTap Config Folder", &e, true);
            }
        }
        CMD_RUN_DIAGNOSTICS => match snap.controller.export_diagnostics(false) {
            Ok(path) => {
                if let Err(e) = open_with_shell(&path.to_string_lossy()) {
                    show_msg(snap.hwnd, "EdgeTap Diagnostics", &e, true);
                }
            }
            Err(e) => show_msg(snap.hwnd, "EdgeTap Diagnostics", &e, true),
        },
        CMD_TOGGLE_AUTOSTART => {
            let target = !is_autostart_enabled();
            match std::env::current_exe() {
                Ok(exe) => {
                    if let Err(e) = set_autostart_enabled(target, &exe) {
                        show_msg(snap.hwnd, "EdgeTap Autostart", &e, true);
                    }
                }
                Err(e) => show_msg(snap.hwnd, "EdgeTap Autostart", &e.to_string(), true),
            }
        }
        CMD_EXIT => {
            TRAY_STATE.with(|c| {
                if let Ok(g) = c.try_borrow() {
                    if let Some(st) = g.as_ref() {
                        remove_tray_icon(st);
                    }
                }
            });
            unsafe { PostQuitMessage(0) };
        }
        _ => {}
    }
}

fn switch_mode_unlocked(snap: &PopupSnapshot, mode: InputMode) {
    if let Err(e) = snap.controller.set_input_mode(mode) {
        show_msg(snap.hwnd, "EdgeTap Input Mode", &e, true);
    }
    TRAY_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(st) = g.as_mut() {
                add_or_update_tray_icon(st, true);
                if let Some(sh) = &mut st.settings {
                    populate_settings_controls(sh, &st.controller);
                }
            }
        }
    });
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

fn open_or_refresh_settings_window(state: &mut TrayState) -> Option<HWND> {
    if let Some(sh) = &mut state.settings {
        populate_settings_controls(sh, &state.controller);
        return Some(sh.hwnd);
    }

    let hinst = unsafe { GetModuleHandleW(None) }.ok()?;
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
    let (win_w, win_h) = calc_window_size_for_client(820, 620, style, dpi);
    let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let init_x = ((scr_w - win_w) / 2).max(16);
    let init_y = ((scr_h - win_h) / 2).max(16);

    let title = wide("EdgeTap Settings");
    let hwnd = unsafe {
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
    }
    .ok()?;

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
        hwnd, dpi, "STATIC", "", base, 64, 41, 720, 18, 0, font_small,
    );

    // Left column: live 4-edge touchpad preview + toggles
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "LIVE TOUCHPAD ZONE MAP",
        base,
        22,
        86,
        274,
        18,
        0,
        font_bold,
    );
    // Preview rect itself is painted in WM_PAINT at (22, 108, 274, 156).
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Corners: Mint  |  Vol: Cyan  |  Bri: Amber",
        base,
        22,
        270,
        280,
        16,
        0,
        font_small,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Scroll: Violet  |  Tabs: Indigo  |  Seek: Rose",
        base,
        22,
        287,
        280,
        16,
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
        312,
        260,
        21,
        ID_CHK_PAUSE,
        font_reg,
    );
    let chk_vol = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Right-edge volume slide",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        335,
        260,
        21,
        ID_CHK_VOL,
        font_reg,
    );
    let chk_bri = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Bottom-edge brightness slide",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        358,
        265,
        21,
        ID_CHK_BRI,
        font_reg,
    );
    let chk_inv_vol = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Invert volume direction",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        381,
        260,
        21,
        0,
        font_reg,
    );
    let chk_inv_bri = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Invert brightness direction",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        404,
        260,
        21,
        0,
        font_reg,
    );
    let chk_fullscreen = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Auto-pause in fullscreen apps/games",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        427,
        275,
        21,
        0,
        font_reg,
    );
    let chk_osd = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Show floating OSD feedback pill",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        450,
        275,
        21,
        0,
        font_reg,
    );
    let chk_autostart = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Start EdgeTap with Windows",
        base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
        22,
        473,
        260,
        21,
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
        496,
        275,
        21,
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
        526,
        130,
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
        166,
        526,
        130,
        27,
        ID_BTN_TEST_BRI,
        font_reg,
    );

    // Right column: Input Mode, Pause Hotkey, Zones/Timings, Extra Edges & Corner Actions
    let rx = 328i32;
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "INPUT MODE && CALIBRATION",
        base,
        rx,
        86,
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
        108,
        296,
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

    let cmb_pause_hk = make_ctrl(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        base | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
        rx + 306,
        108,
        164,
        120,
        0,
        font_reg,
    );
    for lbl in PAUSE_HOTKEY_LABELS {
        let lw = wide(lbl);
        unsafe {
            SendMessageW(
                cmb_pause_hk,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(lw.as_ptr() as isize)),
            );
        }
    }

    let edit_style = base | WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32;
    let _ = make_ctrl(
        hwnd, dpi, "STATIC", "Left %", base, rx, 142, 52, 18, 0, font_small,
    );
    let ed_left = make_ctrl(
        hwnd, dpi, "EDIT", "12", edit_style, rx, 160, 52, 23, ID_ED_LEFT, font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Top %",
        base,
        rx + 59,
        142,
        52,
        18,
        0,
        font_small,
    );
    let ed_top = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "12",
        edit_style,
        rx + 59,
        160,
        52,
        23,
        ID_ED_TOP,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Right %",
        base,
        rx + 118,
        142,
        52,
        18,
        0,
        font_small,
    );
    let ed_right = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "12",
        edit_style,
        rx + 118,
        160,
        52,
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
        rx + 177,
        142,
        54,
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
        rx + 177,
        160,
        52,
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
        rx + 236,
        142,
        56,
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
        rx + 236,
        160,
        54,
        23,
        ID_ED_CORNER,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Deadz %",
        base,
        rx + 297,
        142,
        56,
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
        rx + 297,
        160,
        54,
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
        rx + 358,
        142,
        52,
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
        rx + 358,
        160,
        52,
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
        rx + 417,
        142,
        54,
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
        rx + 417,
        160,
        53,
        23,
        0,
        font_reg,
    );

    // Extra Edges & Sensitivity row
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Left Edge Action",
        base,
        rx,
        194,
        140,
        18,
        0,
        font_small,
    );
    let cmb_left_act = make_ctrl(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        base | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
        rx,
        212,
        152,
        180,
        ID_CMB_LEFT_ACT,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Top Edge Action",
        base,
        rx + 162,
        194,
        140,
        18,
        0,
        font_small,
    );
    let cmb_top_act = make_ctrl(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        base | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
        rx + 162,
        212,
        152,
        180,
        ID_CMB_TOP_ACT,
        font_reg,
    );
    for cb in [cmb_left_act, cmb_top_act] {
        for lbl in EDGE_ACTION_LABELS {
            let lw = wide(lbl);
            unsafe {
                SendMessageW(
                    cb,
                    CB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(lw.as_ptr() as isize)),
                );
            }
        }
    }
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Vol %/pad",
        base,
        rx + 324,
        194,
        68,
        18,
        0,
        font_small,
    );
    let ed_vol_sens = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "66",
        edit_style,
        rx + 324,
        212,
        68,
        23,
        0,
        font_reg,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Bri %/pad",
        base,
        rx + 400,
        194,
        70,
        18,
        0,
        font_small,
    );
    let ed_bri_sens = make_ctrl(
        hwnd,
        dpi,
        "EDIT",
        "66",
        edit_style,
        rx + 400,
        212,
        70,
        23,
        0,
        font_reg,
    );

    let pad = scale_dpi(4, dpi) as usize;
    for ed in [
        ed_left,
        ed_top,
        ed_right,
        ed_bottom,
        ed_corner,
        ed_deadzone,
        ed_tap_dur,
        ed_tap_int,
        ed_vol_sens,
        ed_bri_sens,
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
        250,
        460,
        18,
        0,
        font_bold,
    );

    let labels = [
        ("Top-Left Double", 274),
        ("Top-Left Triple", 304),
        ("Top-Right Double", 334),
        ("Top-Right Triple", 364),
        ("Bottom-Left Double", 394),
        ("Bottom-Left Triple", 424),
        ("Bottom-Right Double", 454),
        ("Bottom-Right Triple", 484),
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
            144,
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
            rx + 150,
            *y,
            320,
            240,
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

    let _ = make_ctrl(
        hwnd,
        dpi,
        "STATIC",
        "Tip: Custom URLs, apps, and excluded_apps in config.toml are preserved on Save.",
        base,
        rx,
        522,
        470,
        18,
        0,
        font_small,
    );

    // Footer bar (y=568..620)
    let inline_status = make_ctrl(
        hwnd, dpi, "STATIC", "Ready.", base, 22, 585, 340, 20, 0, font_small,
    );
    let _ = make_ctrl(
        hwnd,
        dpi,
        "BUTTON",
        "Diagnostics",
        base | WS_TABSTOP.0,
        368,
        580,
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
        462,
        580,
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
        550,
        580,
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
        622,
        580,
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
        694,
        580,
        104,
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
        chk_inv_vol,
        chk_inv_bri,
        chk_fullscreen,
        chk_osd,
        chk_auto_fb,
        chk_pause,
        chk_autostart,
        cmb_mode,
        cmb_pause_hk,
        cmb_left_act,
        cmb_top_act,
        ed_left,
        ed_top,
        ed_right,
        ed_bottom,
        ed_corner,
        ed_deadzone,
        ed_tap_dur,
        ed_tap_int,
        ed_vol_sens,
        ed_bri_sens,
        cmb_actions,
        has_custom_slot: [false; 8],
        br_header,
        br_body,
        br_footer,
        font_title,
        font_bold,
        font_reg,
        font_small,
        prev_left: 0.12,
        prev_top: 0.12,
        prev_right: 0.12,
        prev_bottom: 0.12,
        prev_corner: 0.18,
        prev_vol_enabled: true,
        prev_bri_enabled: true,
        prev_left_act: EdgeAction::None,
        prev_top_act: EdgeAction::None,
        initial_corner_text: String::new(),
    };
    populate_settings_controls(&mut sh, &state.controller);
    state.settings = Some(sh);
    Some(hwnd)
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
    let hk_idx = match cfg.app.pause_hotkey {
        PauseHotkey::None => 0,
        PauseHotkey::CtrlAltP => 1,
        PauseHotkey::CtrlAltShiftE => 2,
    };
    unsafe {
        SendMessageW(
            sh.cmb_mode,
            CB_SETCURSEL,
            Some(WPARAM(mode_idx)),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.cmb_pause_hk,
            CB_SETCURSEL,
            Some(WPARAM(hk_idx)),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.cmb_left_act,
            CB_SETCURSEL,
            Some(WPARAM(edge_action_to_idx(cfg.extra_edges.left_action))),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.cmb_top_act,
            CB_SETCURSEL,
            Some(WPARAM(edge_action_to_idx(cfg.extra_edges.top_action))),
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
            sh.chk_inv_vol,
            BM_SETCHECK,
            Some(WPARAM(usize::from(!cfg.volume.up_increases))),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.chk_inv_bri,
            BM_SETCHECK,
            Some(WPARAM(usize::from(!cfg.brightness.right_increases))),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.chk_fullscreen,
            BM_SETCHECK,
            Some(WPARAM(usize::from(cfg.app.pause_in_fullscreen))),
            Some(LPARAM(0)),
        );
        SendMessageW(
            sh.chk_osd,
            BM_SETCHECK,
            Some(WPARAM(usize::from(cfg.app.show_osd))),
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
        sh.ed_left,
        &format!("{:.0}", cfg.zones.left_edge_ratio * 100.0),
    );
    set_edit(
        sh.ed_top,
        &format!("{:.0}", cfg.zones.top_edge_ratio * 100.0),
    );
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
    set_edit(
        sh.ed_vol_sens,
        &format!("{:.0}", cfg.volume.percent_per_pad_ratio),
    );
    set_edit(
        sh.ed_bri_sens,
        &format!("{:.0}", cfg.brightness.percent_per_pad_ratio),
    );

    sh.prev_left = cfg.zones.left_edge_ratio;
    sh.prev_top = cfg.zones.top_edge_ratio;
    sh.prev_right = cfg.zones.right_edge_ratio;
    sh.prev_bottom = cfg.zones.bottom_edge_ratio;
    sh.prev_corner = cfg.zones.corner_width_ratio;
    sh.prev_vol_enabled = cfg.volume.enabled;
    sh.prev_bri_enabled = cfg.brightness.enabled;
    sh.prev_left_act = cfg.extra_edges.left_action;
    sh.prev_top_act = cfg.extra_edges.top_action;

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
    sh.prev_left = parse_clamped(sh.ed_left, sh.prev_left);
    sh.prev_top = parse_clamped(sh.ed_top, sh.prev_top);
    sh.prev_right = parse_clamped(sh.ed_right, sh.prev_right);
    sh.prev_bottom = parse_clamped(sh.ed_bottom, sh.prev_bottom);
    sh.prev_corner = parse_clamped(sh.ed_corner, sh.prev_corner);
    sh.prev_vol_enabled =
        unsafe { SendMessageW(sh.chk_vol, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    sh.prev_bri_enabled =
        unsafe { SendMessageW(sh.chk_bri, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    let lsel = unsafe { SendMessageW(sh.cmb_left_act, CB_GETCURSEL, None, None) }.0;
    let tsel = unsafe { SendMessageW(sh.cmb_top_act, CB_GETCURSEL, None, None) }.0;
    sh.prev_left_act = idx_to_edge_action(lsel.max(0) as usize);
    sh.prev_top_act = idx_to_edge_action(tsel.max(0) as usize);
    let rc = RECT {
        left: scale_dpi(18, sh.dpi),
        top: scale_dpi(104, sh.dpi),
        right: scale_dpi(302, sh.dpi),
        bottom: scale_dpi(268, sh.dpi),
    };
    let _ = unsafe { InvalidateRect(Some(sh.hwnd), Some(&rc), true) };
}

fn paint_settings_chrome(sh: &SettingsHandles, hdc: HDC, client: &RECT) {
    let d = sh.dpi;
    let hdr_h = scale_dpi(68, d);
    let accent_h = scale_dpi(3, d);
    let footer_y = scale_dpi(568, d);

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
    let vdiv = RECT {
        left: scale_dpi(312, d),
        top: scale_dpi(84, d),
        right: scale_dpi(313, d),
        bottom: footer_y - scale_dpi(12, d),
    };
    unsafe {
        FillRect(hdc, &div_rc, br_div);
        FillRect(hdc, &vdiv, br_div);
        let _ = DeleteObject(HGDIOBJ(br_div.0));
    }

    // Live interactive 4-edge Touchpad Zone Map (22, 108, 274, 156)
    let px = scale_dpi(22, d);
    let py = scale_dpi(108, d);
    let pw = scale_dpi(274, d);
    let ph = scale_dpi(156, d);
    let pr = scale_dpi(10, d);

    let br_pad = unsafe { CreateSolidBrush(COL_PAD_BG) };
    let pen_border = unsafe { CreatePen(PS_SOLID, scale_dpi(2, d).max(1), COL_ACCENT_TEAL) };
    let old_b = unsafe { SelectObject(hdc, HGDIOBJ(br_pad.0)) };
    let old_p = unsafe { SelectObject(hdc, HGDIOBJ(pen_border.0)) };
    let _ = unsafe { RoundRect(hdc, px, py, px + pw, py + ph, pr, pr) };

    let cw = ((pw as f32) * sh.prev_corner) as i32;
    let ch = ((ph as f32) * sh.prev_corner) as i32;
    let lw = ((pw as f32) * sh.prev_left) as i32;
    let tw = ((ph as f32) * sh.prev_top) as i32;
    let rw = ((pw as f32) * sh.prev_right) as i32;
    let bh = ((ph as f32) * sh.prev_bottom) as i32;
    let pad_in = scale_dpi(3, d);

    // Optional Left-edge strip
    let left_rc = RECT {
        left: px + pad_in,
        top: py + ch + pad_in,
        right: px + lw,
        bottom: py + ph - ch - pad_in,
    };
    if sh.prev_left_act != EdgeAction::None && left_rc.bottom > left_rc.top {
        let br_l = unsafe { CreateSolidBrush(edge_action_color(sh.prev_left_act)) };
        unsafe {
            FillRect(hdc, &left_rc, br_l);
            let _ = DeleteObject(HGDIOBJ(br_l.0));
        }
    }

    // Optional Top-edge strip
    let top_rc = RECT {
        left: px + cw + pad_in,
        top: py + pad_in,
        right: px + pw - cw - pad_in,
        bottom: py + tw,
    };
    if sh.prev_top_act != EdgeAction::None && top_rc.right > top_rc.left {
        let br_t = unsafe { CreateSolidBrush(edge_action_color(sh.prev_top_act)) };
        unsafe {
            FillRect(hdc, &top_rc, br_t);
            let _ = DeleteObject(HGDIOBJ(br_t.0));
        }
    }

    // Right-edge Volume strip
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

    // Bottom-edge Brightness strip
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
        left: px
            + if sh.prev_left_act != EdgeAction::None {
                lw
            } else {
                cw
            },
        top: py
            + if sh.prev_top_act != EdgeAction::None {
                tw
            } else {
                ch
            },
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
        if sh.prev_top_act != EdgeAction::None
            && (top_rc.bottom - top_rc.top) >= scale_dpi(14, d)
            && (top_rc.right - top_rc.left) >= scale_dpi(54, d)
        {
            let mut t_rc = top_rc;
            let mut t_txt = wide(match sh.prev_top_act {
                EdgeAction::TabSwitch => "Tabs",
                EdgeAction::MediaSeek => "Seek",
                EdgeAction::Volume => "Volume",
                EdgeAction::Brightness => "Bright",
                EdgeAction::ScrollVertical | EdgeAction::ScrollHorizontal => "Scroll",
                EdgeAction::None => "",
            });
            let _ = DrawTextW(
                hdc,
                &mut t_txt,
                &mut t_rc,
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

fn set_inline_status_unlocked(text: &str, tone: u8) {
    let status_hwnd = TRAY_STATE.with(|cell| {
        let mut g = cell.try_borrow_mut().ok()?;
        let st = g.as_mut()?;
        let sh = st.settings.as_mut()?;
        sh.inline_status_tone = tone;
        Some(sh.inline_status)
    });
    if let Some(h) = status_hwnd {
        let w = wide(text);
        unsafe {
            let _ = SetWindowTextW(h, PCWSTR(w.as_ptr()));
            let _ = InvalidateRect(Some(h), None, true);
        }
    }
}

fn save_from_settings(state: &mut TrayState) -> Option<(String, u8)> {
    let Some(sh) = &mut state.settings else {
        return None;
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
    let hk_idx = unsafe { SendMessageW(sh.cmb_pause_hk, CB_GETCURSEL, None, None) }.0;
    cfg.app.pause_hotkey = match hk_idx {
        1 => PauseHotkey::CtrlAltP,
        2 => PauseHotkey::CtrlAltShiftE,
        _ => PauseHotkey::None,
    };
    let left_idx = unsafe { SendMessageW(sh.cmb_left_act, CB_GETCURSEL, None, None) }.0;
    let top_idx = unsafe { SendMessageW(sh.cmb_top_act, CB_GETCURSEL, None, None) }.0;
    cfg.extra_edges.left_action = idx_to_edge_action(left_idx.max(0) as usize);
    cfg.extra_edges.top_action = idx_to_edge_action(top_idx.max(0) as usize);
    cfg.volume.enabled =
        unsafe { SendMessageW(sh.chk_vol, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    cfg.brightness.enabled =
        unsafe { SendMessageW(sh.chk_bri, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    cfg.volume.up_increases =
        unsafe { SendMessageW(sh.chk_inv_vol, BM_GETCHECK, None, None) }.0 as usize != BST_CHECKED;
    cfg.brightness.right_increases =
        unsafe { SendMessageW(sh.chk_inv_bri, BM_GETCHECK, None, None) }.0 as usize != BST_CHECKED;
    cfg.app.pause_in_fullscreen =
        unsafe { SendMessageW(sh.chk_fullscreen, BM_GETCHECK, None, None) }.0 as usize
            == BST_CHECKED;
    cfg.app.show_osd =
        unsafe { SendMessageW(sh.chk_osd, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;
    cfg.app.allow_screen_edge_auto_fallback =
        unsafe { SendMessageW(sh.chk_auto_fb, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED;

    let parse_f32 = |hwnd: HWND, name: &str| -> Result<f32, String> {
        let s = get_edit(hwnd);
        s.trim()
            .parse()
            .map_err(|_| format!("Invalid number for {name}: '{s}'"))
    };
    let parse_pct =
        |hwnd: HWND, name: &str| -> Result<f32, String> { Ok(parse_f32(hwnd, name)? / 100.0) };
    let parse_u64 = |hwnd: HWND, name: &str| -> Result<u64, String> {
        let s = get_edit(hwnd);
        s.trim()
            .parse()
            .map_err(|_| format!("Invalid integer for {name}: '{s}'"))
    };

    let result = (|| -> Result<(), String> {
        cfg.zones.left_edge_ratio = parse_pct(sh.ed_left, "Left %")?;
        cfg.zones.top_edge_ratio = parse_pct(sh.ed_top, "Top %")?;
        cfg.zones.right_edge_ratio = parse_pct(sh.ed_right, "Right %")?;
        cfg.zones.bottom_edge_ratio = parse_pct(sh.ed_bottom, "Bottom %")?;
        let corner_raw = get_edit(sh.ed_corner);
        // Preserve distinct corner_width_ratio / corner_height_ratio from config.toml if unchanged.
        if corner_raw.trim() != sh.initial_corner_text.trim() {
            let corner = parse_pct(sh.ed_corner, "Corner %")?;
            cfg.zones.corner_width_ratio = corner;
            cfg.zones.corner_height_ratio = corner;
        }
        cfg.recognition.drag_deadzone_ratio = parse_pct(sh.ed_deadzone, "Deadz %")?;
        cfg.recognition.tap_max_duration_ms = parse_u64(sh.ed_tap_dur, "Tap ms")?;
        cfg.recognition.tap_interval_ms = parse_u64(sh.ed_tap_int, "Gap ms")?;
        cfg.volume.percent_per_pad_ratio = parse_f32(sh.ed_vol_sens, "Vol %/pad")?;
        cfg.brightness.percent_per_pad_ratio = parse_f32(sh.ed_bri_sens, "Bri %/pad")?;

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
            let hk_res = sync_pause_hotkey(state.hwnd, state.controller.config().app.pause_hotkey);
            add_or_update_tray_icon(state, true);
            if let Some(sh2) = &mut state.settings {
                populate_settings_controls(sh2, &state.controller);
            }
            Some(match hk_res {
                Ok(()) => ("Saved and applied cleanly.".to_string(), 1),
                Err(w) => (format!("Saved ({w})"), 2),
            })
        }
        Err(e) => Some((e, 2)),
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
                let guard = cell.try_borrow().ok()?;
                let state = guard.as_ref()?;
                let sh = state.settings.as_ref()?;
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
                let footer_y = scale_dpi(568, sh.dpi);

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
                    Some(sh.br_header)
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
                    Some(sh.br_footer)
                } else {
                    unsafe {
                        SetBkColor(hdc, COL_BODY_BG);
                        SetTextColor(hdc, COL_TEXT_DARK);
                    }
                    Some(sh.br_body)
                }
            });
            match brush {
                Some(br) => LRESULT(br.0 as isize),
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = (wparam.0 >> 16) & 0xFFFF;
            enum PostCmd {
                None,
                Status(String, u8),
                TestVol(Arc<AppController>),
                TestBri(Arc<AppController>),
                Diag(Arc<AppController>),
                OpenToml(String),
                Close(Box<SettingsHandles>),
            }
            let post = TRAY_STATE.with(|cell| {
                let Ok(mut guard) = cell.try_borrow_mut() else {
                    return PostCmd::None;
                };
                let Some(state) = guard.as_mut() else {
                    return PostCmd::None;
                };
                if (code == EN_CHANGE
                    && matches!(
                        id,
                        ID_ED_LEFT | ID_ED_TOP | ID_ED_RIGHT | ID_ED_BOTTOM | ID_ED_CORNER
                    ))
                    || (code == CBN_SELCHANGE && matches!(id, ID_CMB_LEFT_ACT | ID_CMB_TOP_ACT))
                {
                    if let Some(sh) = &mut state.settings {
                        refresh_zone_preview(sh);
                    }
                    return PostCmd::None;
                }
                match id {
                    ID_CHK_VOL | ID_CHK_BRI => {
                        if let Some(sh) = &mut state.settings {
                            refresh_zone_preview(sh);
                        }
                        PostCmd::None
                    }
                    ID_CHK_PAUSE => {
                        if let Some(sh) = &state.settings {
                            let p = unsafe { SendMessageW(sh.chk_pause, BM_GETCHECK, None, None) }.0
                                as usize
                                == BST_CHECKED;
                            state.controller.set_paused(p);
                            add_or_update_tray_icon(state, true);
                            refresh_settings_header(sh, &state.controller);
                        }
                        PostCmd::None
                    }
                    ID_CHK_AUTOSTART => {
                        if let Some(sh) = &state.settings {
                            let want = unsafe {
                                SendMessageW(sh.chk_autostart, BM_GETCHECK, None, None)
                            }
                            .0 as usize
                                == BST_CHECKED;
                            match std::env::current_exe().and_then(|exe| {
                                set_autostart_enabled(want, &exe).map_err(std::io::Error::other)
                            }) {
                                Ok(()) => PostCmd::Status(
                                    if want {
                                        "Autostart enabled."
                                    } else {
                                        "Autostart disabled."
                                    }
                                    .to_string(),
                                    1,
                                ),
                                Err(e) => PostCmd::Status(e.to_string(), 2),
                            }
                        } else {
                            PostCmd::None
                        }
                    }
                    ID_BTN_SAVE => match save_from_settings(state) {
                        Some((txt, tone)) => PostCmd::Status(txt, tone),
                        None => PostCmd::None,
                    },
                    ID_BTN_RESET => {
                        let def = EdgeTapConfig::default();
                        if let Err(e) = state.controller.save_and_reload_config(def) {
                            PostCmd::Status(e, 2)
                        } else {
                            let _ = sync_pause_hotkey(
                                state.hwnd,
                                state.controller.config().app.pause_hotkey,
                            );
                            add_or_update_tray_icon(state, true);
                            if let Some(sh) = &mut state.settings {
                                populate_settings_controls(sh, &state.controller);
                            }
                            PostCmd::Status("Reset to defaults.".to_string(), 1)
                        }
                    }
                    // Run blocking COM/WMI pulses, shell launches, and DestroyWindow OUTSIDE TRAY_STATE borrow!
                    ID_BTN_TEST_VOL => PostCmd::TestVol(Arc::clone(&state.controller)),
                    ID_BTN_TEST_BRI => PostCmd::TestBri(Arc::clone(&state.controller)),
                    ID_BTN_DIAG => PostCmd::Diag(Arc::clone(&state.controller)),
                    ID_BTN_OPEN_TOML => {
                        PostCmd::OpenToml(state.controller.config_path().to_string_lossy().into())
                    }
                    ID_BTN_CLOSE => match state.settings.take() {
                        Some(sh) => PostCmd::Close(Box::new(sh)),
                        None => PostCmd::None,
                    },
                    _ => PostCmd::None,
                }
            });
            match post {
                PostCmd::None => {}
                PostCmd::Status(txt, tone) => set_inline_status_unlocked(&txt, tone),
                PostCmd::TestVol(ctrl) => {
                    let r = ctrl.test_volume_pulse();
                    TRAY_STATE.with(|cell| {
                        if let Ok(g) = cell.try_borrow() {
                            if let Some(st) = g.as_ref() {
                                if let Some(sh) = &st.settings {
                                    refresh_settings_header(sh, &ctrl);
                                }
                            }
                        }
                    });
                    match r {
                        Ok(m) => set_inline_status_unlocked(&m, 1),
                        Err(e) => set_inline_status_unlocked(&e, 2),
                    }
                }
                PostCmd::TestBri(ctrl) => {
                    let r = ctrl.test_brightness_pulse();
                    TRAY_STATE.with(|cell| {
                        if let Ok(g) = cell.try_borrow() {
                            if let Some(st) = g.as_ref() {
                                if let Some(sh) = &st.settings {
                                    refresh_settings_header(sh, &ctrl);
                                }
                            }
                        }
                    });
                    match r {
                        Ok(m) => set_inline_status_unlocked(&m, 1),
                        Err(e) => set_inline_status_unlocked(&e, 2),
                    }
                }
                PostCmd::Diag(ctrl) => match ctrl.export_diagnostics(false) {
                    Ok(path) => match open_with_shell(&path.to_string_lossy()) {
                        Ok(()) => set_inline_status_unlocked("Diagnostics report opened.", 1),
                        Err(e) => set_inline_status_unlocked(&e, 2),
                    },
                    Err(e) => set_inline_status_unlocked(&e, 2),
                },
                PostCmd::OpenToml(p) => {
                    if let Err(e) = open_with_shell(&p) {
                        set_inline_status_unlocked(&e, 2);
                    }
                }
                PostCmd::Close(sh) => {
                    sh.dispose_gdi();
                    let _ = unsafe { DestroyWindow(hwnd) };
                    trim_working_set();
                }
            }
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

fn sync_pause_hotkey(hwnd: HWND, hotkey: PauseHotkey) -> Result<(), String> {
    let _ = unsafe { UnregisterHotKey(Some(hwnd), PAUSE_HOTKEY_ID) };
    let spec: Option<(HOT_KEY_MODIFIERS, u32, &str)> = match hotkey {
        PauseHotkey::None => None,
        PauseHotkey::CtrlAltP => Some((
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            b'P' as u32,
            "Ctrl+Alt+P",
        )),
        PauseHotkey::CtrlAltShiftE => Some((
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            b'E' as u32,
            "Ctrl+Alt+Shift+E",
        )),
    };
    if let Some((mods, vk, label)) = spec {
        unsafe { RegisterHotKey(Some(hwnd), PAUSE_HOTKEY_ID, mods, vk) }
            .map_err(|_| format!("Hotkey {label} is already in use by another app"))?;
    }
    Ok(())
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TRAY_CALLBACK {
        let ev = lparam.0 as u32;
        let snap = TRAY_STATE.with(|cell| {
            let g = cell.try_borrow().ok()?;
            let st = g.as_ref()?;
            Some(PopupSnapshot {
                hwnd: st.hwnd,
                controller: Arc::clone(&st.controller),
            })
        });
        if let Some(snap) = snap {
            if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                let cmd = show_context_menu(&snap);
                if cmd != 0 {
                    dispatch_tray_command_unlocked(&snap, cmd);
                }
            } else if ev == WM_LBUTTONDBLCLK {
                let show_hwnd = TRAY_STATE.with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    open_or_refresh_settings_window(g.as_mut()?)
                });
                if let Some(h) = show_hwnd {
                    let _ = unsafe { ShowWindow(h, SW_SHOW) };
                    let _ = unsafe { SetForegroundWindow(h) };
                }
            }
        }
        return LRESULT(0);
    }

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
            WM_HOTKEY if wparam.0 as i32 == PAUSE_HOTKEY_ID => {
                let next = !state.controller.is_paused();
                state.controller.set_paused(next);
                add_or_update_tray_icon(state, true);
                if let Some(sh) = &state.settings {
                    unsafe {
                        SendMessageW(
                            sh.chk_pause,
                            BM_SETCHECK,
                            Some(WPARAM(usize::from(next))),
                            Some(LPARAM(0)),
                        );
                    }
                    refresh_settings_header(sh, &state.controller);
                }
                if state.controller.config().app.show_osd {
                    osd::show_osd(
                        if next {
                            "EdgeTap Paused"
                        } else {
                            "EdgeTap Active"
                        },
                        None,
                        if next { 0x0026_26DC } else { 0x00A6_B814 },
                    );
                }
                true
            }
            WM_OSD_NOTIFY => {
                if let Some(ev) = PENDING_OSD
                    .get()
                    .and_then(|m| m.lock().ok().and_then(|mut g| g.take()))
                {
                    osd::show_osd(&ev.label, ev.percent, ev.accent_rgb);
                }
                true
            }
            WM_POWERBROADCAST => {
                // Ignore battery percentage ticks (PBT_APMPOWERSTATUSCHANGE); only react to suspend/resume.
                const PBT_APMSUSPEND: usize = 0x0004;
                const PBT_APMRESUMESUSPEND: usize = 0x0007;
                const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
                if matches!(
                    wparam.0,
                    PBT_APMSUSPEND | PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC
                ) {
                    state.controller.notify_power_event();
                }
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

    let initial_hk = controller.config().app.pause_hotkey;
    let hwnd_raw = hwnd.0 as usize;
    let _ = PENDING_OSD.get_or_init(|| Mutex::new(None));
    controller.set_osd_hook(Some(Arc::new(move |ev: OsdEvent| {
        if let Some(m) = PENDING_OSD.get() {
            if let Ok(mut g) = m.lock() {
                *g = Some(ev);
            }
        }
        let target = HWND(hwnd_raw as *mut c_void);
        let _ = unsafe { PostMessageW(Some(target), WM_OSD_NOTIFY, WPARAM(0), LPARAM(0)) };
    })));
    if let Err(e) = sync_pause_hotkey(hwnd, initial_hk) {
        controller.log_warn("hotkey", &e);
    }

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
            st.controller.set_osd_hook(None);
            let _ = unsafe { UnregisterHotKey(Some(st.hwnd), PAUSE_HOTKEY_ID) };
            osd::destroy_osd();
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
