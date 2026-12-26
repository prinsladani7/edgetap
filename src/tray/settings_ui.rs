//! Minimal, friendly 5-page native Win32/GDI interface for EdgeTap (`900 x 640`, PerMonitorV2).
//!
//! Designed so non-technical users understand EdgeTap in seconds while preserving 100% of
//! `EdgeTapConfig` fields under `Advanced`:
//! - Page 0: Home (visual touchpad map, simple ON/OFF & Hold-Key controls, 3-step guide)
//! - Page 1: Sliders (Volume, Brightness, and optional Left/Top edges in plain English)
//! - Page 2: Corners (all 8 corner tap shortcuts with a one-step installed app dropdown)
//! - Page 3: Zones (large live preview + adjustable edge and corner sizes)
//! - Page 4: Advanced (input mode, timing/sensitivity, exclusions, diagnostics, reset, uninstall)

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FONT_CHARSET, FONT_CLIP_PRECISION,
    FONT_OUTPUT_PRECISION, FONT_QUALITY, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, FillRect, HBRUSH, HDC,
    HFONT, HGDIOBJ, InvalidateRect, PAINTSTRUCT, PS_SOLID, Polyline, RDW_ALLCHILDREN,
    RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, RoundRect, SRCCOPY, ScreenToClient, SelectObject,
    SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellLinkW, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
    ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, BS_OWNERDRAW, CBS_DROPDOWNLIST, CreateWindowExW, DefWindowProcW,
    DestroyWindow, ES_AUTOHSCROLL, ES_MULTILINE, ES_WANTRETURN, GetClientRect, GetCursorPos,
    GetDlgCtrlID, GetSystemMetrics, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HICON,
    HMENU, ICON_BIG, ICON_SMALL, IDC_HAND, KillTimer, LBS_NOTIFY, LoadCursorW, MB_ICONERROR,
    MB_ICONQUESTION, MB_OK, MB_YESNO, MINMAXINFO, MessageBoxW, RegisterClassW, SM_CXSCREEN,
    SM_CYSCREEN, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ERASEBKGND, WM_GETMINMAXINFO,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SETFONT, WM_SETICON, WM_SETREDRAW,
    WM_SIZE, WM_TIMER, WNDCLASSW, WS_BORDER, WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_NAV_ANIM: usize = 7001;
use windows::core::{Interface, PCSTR, PCWSTR};

use crate::app::{AppController, is_autostart_enabled, set_autostart_enabled, trim_working_set};
use crate::config::{
    APPS_FOLDER_PREFIX, ActionConfig, ActivationModifier, Axis, BUILT_IN_APPS,
    BrightnessBackendKind, Edge, EdgeAction, EdgeTapConfig, HotkeyPreset, InputMode, PauseHotkey,
    friendly_app_label, normalize_website_input,
};
use crate::events::{Corner, TapCount};

// Calm, minimal palette (COLORREF = 0x00BBGGRR)
const COL_HEADER_BG: COLORREF = COLORREF(0x002A_170F); // #0F172A deep slate
const COL_SIDEBAR_BG: COLORREF = COLORREF(0x0031_1D13); // #131D31 sidebar slate
const COL_SIDEBAR_ACTIVE: COLORREF = COLORREF(0x003B_291E); // #1E293B active item
const COL_SIDEBAR_HOVER: COLORREF = COLORREF(0x0038_2419); // #192438 hover item
const COL_SIDEBAR_MUTED: COLORREF = COLORREF(0x00B8_A394); // #94A3B8 inactive nav
const COL_ACCENT_TEAL: COLORREF = COLORREF(0x00A6_B814); // #14B8A6 teal
const COL_CANVAS_BG: COLORREF = COLORREF(0x00F6_F2EE); // #EEF2F6 cool modern surface
const COL_CARD_BG: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF card
const COL_CARD_SHADOW: COLORREF = COLORREF(0x00E8_E0D8); // #D8E0E8 subtle elevation shadow
const COL_CARD_BORDER: COLORREF = COLORREF(0x00EC_E4DC); // #DCE4EC crisp hairline
const COL_FOOTER_BG: COLORREF = COLORREF(0x00FA_F6F2); // #F2F6FA footer
const COL_FOOTER_BORDER: COLORREF = COLORREF(0x00E1_D5CB); // #CBD5E1 divider
const COL_BTN_PRIMARY: COLORREF = COLORREF(0x0088_940D); // #0D9488 primary teal
const COL_BTN_PRIMARY_PRESS: COLORREF = COLORREF(0x006E_760F); // #0F766E pressed teal
const COL_BTN_SEC_PRESS: COLORREF = COLORREF(0x00F0_E8E2); // #E2E8F0 pressed neutral
const COL_BTN_SEC_BORDER: COLORREF = COLORREF(0x00DB_CDC2); // #C2CDDB neutral border
const COL_BTN_DANGER_BG: COLORREF = COLORREF(0x00F2_F2FE); // #FEF2F2 soft danger
const COL_BTN_DANGER_PRESS: COLORREF = COLORREF(0x00E2_E2FE); // #FEE2E2 pressed danger
const COL_BTN_DANGER_BORDER: COLORREF = COLORREF(0x00CA_CAFE); // #FECACA danger border
const COL_BADGE_ON_HOVER: COLORREF = COLORREF(0x0069_9605); // #059669
const COL_BADGE_PAUSED_HOVER: COLORREF = COLORREF(0x0006_77D9); // #D97706
const COL_BADGE_OFF_HOVER: COLORREF = COLORREF(0x001C_1CB9); // #B91C1C
const COL_TEXT_DARK: COLORREF = COLORREF(0x002A_170F); // #0F172A
const COL_TEXT_MUTED: COLORREF = COLORREF(0x008B_7464); // #64748B
const COL_TEXT_LIGHT: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF
const COL_TEXT_TEAL_LIGHT: COLORREF = COLORREF(0x00D4_EA5E); // #5EEAD4
const COL_STATUS_OK: COLORREF = COLORREF(0x0057_7A04); // #047A57
const COL_STATUS_WARN: COLORREF = COLORREF(0x000B_9EF5); // #F59E0B
const COL_STATUS_ERR: COLORREF = COLORREF(0x0026_26DC); // #DC2626
const COL_PAD_BG: COLORREF = COLORREF(0x003B_291E); // #1E293B touchpad surface
const COL_VOL_FILL: COLORREF = COLORREF(0x00F8_BD38); // #38BDF8 cyan volume strip
const COL_BRI_FILL: COLORREF = COLORREF(0x000B_9EF5); // #F59E0B amber brightness strip
const COL_SCROLL_FILL: COLORREF = COLORREF(0x00F6_5C8B); // #8B5CF6 violet scroll
const COL_TAB_FILL: COLORREF = COLORREF(0x00F1_6663); // #6366F1 indigo tabs
const COL_SEEK_FILL: COLORREF = COLORREF(0x005E_3FF4); // #F43F5E rose seek
const COL_CORNER_FILL: COLORREF = COLORREF(0x0081_B910); // #10B981 mint corners
const COL_DISABLED_STRIP: COLORREF = COLORREF(0x0069_5547);

const PAGE_COUNT: usize = 5;
const NAV_LABELS: [&str; PAGE_COUNT] = ["Home", "Sliders", "Corners", "Zones", "Advanced"];
const PAGE_TITLES: [(&str, &str); PAGE_COUNT] = [
    (
        "Home",
        "Quick controls and a simple guide to your touchpad.",
    ),
    (
        "Sliders",
        "Pick which touchpad edges control sound, brightness, and scrolling.",
    ),
    (
        "Corners",
        "Choose what happens when you double-tap or triple-tap a corner.",
    ),
    (
        "Zones",
        "Adjust how wide the edge strips and corner areas feel.",
    ),
    (
        "Advanced",
        "Extra options, timing tweaks, diagnostics, reset, and uninstall.",
    ),
];

const WIN_W: i32 = 900;
const WIN_H: i32 = 640;
const HDR_H: i32 = 66;
const SIDEBAR_W: i32 = 180;
const FOOTER_Y: i32 = 584;
const NAV_Y0: i32 = 84;
const NAV_H: i32 = 42;
const NAV_GAP: i32 = 4;

const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CB_ADDSTRING: u32 = 0x0143;
const LB_ADDSTRING: u32 = 0x0180;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_GETCURSEL: u32 = 0x0188;
const LB_SETCURSEL: u32 = 0x0186;
const LB_SETTABSTOPS: u32 = 0x0192;
const LBS_USETABSTOPS: u32 = 0x0080;
const SS_NOPREFIX: u32 = 0x0080;
const CBN_SELCHANGE: usize = 1;
const LBN_SELCHANGE: usize = 1;
const BN_CLICKED: usize = 0;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_CHECKED: usize = 1;
const EN_CHANGE: usize = 0x0300;
const EM_SETMARGINS: u32 = 0x00D3;
const EC_LEFTMARGIN_RIGHTMARGIN: usize = 0x0003;
const STM_SETIMAGE: u32 = 0x0172;
const IMAGE_ICON: usize = 1;
const SS_ICON: u32 = 0x0000_0003;
const IDYES: i32 = 6;
const WS_EX_NOPARENTNOTIFY: u32 = 0x0000_0004;

// Control IDs
const ID_BTN_SAVE: usize = 1;
const ID_BTN_HIDE: usize = 2;
const ID_BTN_RESET: usize = 3002;
const ID_BTN_OPEN_TOML: usize = 3005;
const ID_BTN_DIAG: usize = 3006;
const ID_BTN_DIAG_DXVA2: usize = 3007;
const ID_BTN_OPEN_FOLDER: usize = 3008;
const ID_BTN_EXIT_APP: usize = 3009;
const ID_CHK_ENABLED_LIVE: usize = 3010;
const ID_CHK_PAUSE_LIVE: usize = 3011;
const ID_CHK_AUTOSTART: usize = 3012;
const ID_BTN_UNINSTALL_APP: usize = 3013;
const ID_CHK_VOL_EN: usize = 3020;
const ID_CHK_BRI_EN: usize = 3021;
const ID_CMB_VOL_EDGE: usize = 3022;
const ID_CMB_BRI_EDGE: usize = 3023;
const ID_CMB_LEFT_ACT: usize = 3024;
const ID_CMB_TOP_ACT: usize = 3025;
const ID_CMB_BOTTOM_ACT: usize = 3026;
const ID_ED_LEFT: usize = 3030;
const ID_ED_TOP: usize = 3031;
const ID_ED_RIGHT: usize = 3032;
const ID_ED_BOTTOM: usize = 3033;
const ID_ED_CORNER_W: usize = 3034;
const ID_ED_CORNER_H: usize = 3035;
const ID_LST_SLOTS: usize = 3040;
const ID_CMB_ACT_TYPE: usize = 3041;
const ID_BTN_BROWSE_APP: usize = 3042;
const ID_CMB_HOTKEY: usize = 3044;
const ID_CMB_APP_LIST: usize = 3045;
const ID_ED_URL: usize = 3046;
const WM_SELECT_PAGE: u32 = 0x8000 + 50;

const EDGE_LABELS: [&str; 4] = ["Right edge", "Bottom edge", "Left edge", "Top edge"];
const AXIS_LABELS: [&str; 2] = ["Up / Down", "Left / Right"];
const EDGE_ACTION_LABELS: [&str; 7] = [
    "Off",
    "Volume",
    "Brightness",
    "Scroll Up / Down",
    "Scroll Left / Right",
    "Switch Tabs",
    "Video Seek",
];
const ACT_TYPE_LABELS: [&str; 8] = [
    "Do nothing",
    "Mute / Unmute Sound",
    "Mute / Unmute Mic",
    "Play / Pause Media",
    "Lock Computer",
    "Keyboard Shortcut",
    "Open an App",
    "Open a Website",
];
const ACTIVATION_MOD_LABELS: [&str; 4] = ["Hold Alt", "Hold Ctrl", "Hold Shift", "No key needed"];
const PAUSE_HOTKEY_LABELS: [&str; 3] = ["None", "Ctrl+Alt+P", "Ctrl+Alt+Shift+E"];
const INPUT_MODE_LABELS: [&str; 5] = [
    "Touchpad (Auto — Best)",
    "Touchpad RawInput only",
    "Touchpad WM_POINTER (window)",
    "Screen edges (mouse fallback)",
    "Disabled",
];

const SLOT_META: [(Corner, TapCount, &str); 8] = [
    (Corner::TopLeft, TapCount::Double, "Top-Left — Double Tap"),
    (Corner::TopLeft, TapCount::Triple, "Top-Left — Triple Tap"),
    (Corner::TopRight, TapCount::Double, "Top-Right — Double Tap"),
    (Corner::TopRight, TapCount::Triple, "Top-Right — Triple Tap"),
    (
        Corner::BottomLeft,
        TapCount::Double,
        "Bottom-Left — Double Tap",
    ),
    (
        Corner::BottomLeft,
        TapCount::Triple,
        "Bottom-Left — Triple Tap",
    ),
    (
        Corner::BottomRight,
        TapCount::Double,
        "Bottom-Right — Double Tap",
    ),
    (
        Corner::BottomRight,
        TapCount::Triple,
        "Bottom-Right — Triple Tap",
    ),
];

fn edge_to_idx(e: Edge) -> usize {
    match e {
        Edge::Right => 0,
        Edge::Bottom => 1,
        Edge::Left => 2,
        Edge::Top => 3,
    }
}
fn idx_to_edge(i: usize) -> Edge {
    match i {
        1 => Edge::Bottom,
        2 => Edge::Left,
        3 => Edge::Top,
        _ => Edge::Right,
    }
}
fn axis_to_idx(a: Axis) -> usize {
    usize::from(a == Axis::Horizontal)
}
fn idx_to_axis(i: usize) -> Axis {
    if i == 1 {
        Axis::Horizontal
    } else {
        Axis::Vertical
    }
}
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
fn hotkey_label(p: HotkeyPreset) -> &'static str {
    match p {
        HotkeyPreset::WinShiftS => "Take Screenshot  (Win+Shift+S)",
        HotkeyPreset::CtrlShiftEsc => "Task Manager  (Ctrl+Shift+Esc)",
        HotkeyPreset::WinD => "Show Desktop  (Win+D)",
        HotkeyPreset::WinE => "File Explorer  (Win+E)",
        HotkeyPreset::AltTab => "Switch Window  (Alt+Tab)",
        HotkeyPreset::VolumeMute => "Mute Sound Key",
        HotkeyPreset::MediaPlayPause => "Play / Pause Key",
        HotkeyPreset::MediaNext => "Next Song Key",
        HotkeyPreset::MediaPrev => "Previous Song Key",
        HotkeyPreset::MediaStop => "Stop Media Key",
        HotkeyPreset::TaskView => "Task View  (Win+Tab)",
        HotkeyPreset::ClipboardHistory => "Clipboard History  (Win+V)",
        HotkeyPreset::EmojiPicker => "Emoji Picker  (Win+.)",
        HotkeyPreset::PrevTab => "Previous Tab  (Ctrl+Shift+Tab)",
        HotkeyPreset::NextTab => "Next Tab  (Ctrl+Tab)",
        HotkeyPreset::CloseTab => "Close Tab  (Ctrl+W)",
        HotkeyPreset::ReopenTab => "Reopen Tab  (Ctrl+Shift+T)",
        HotkeyPreset::PrevDesktop => "Previous Desktop  (Ctrl+Win+Left)",
        HotkeyPreset::NextDesktop => "Next Desktop  (Ctrl+Win+Right)",
        HotkeyPreset::ZoomIn => "Zoom In  (Ctrl+Plus)",
        HotkeyPreset::ZoomOut => "Zoom Out  (Ctrl+Minus)",
    }
}

fn friendly_mode_hint(m: ActivationModifier) -> &'static str {
    match m {
        ActivationModifier::Alt => "Hold Alt + slide or tap your touchpad",
        ActivationModifier::Ctrl => "Hold Ctrl + slide or tap your touchpad",
        ActivationModifier::Shift => "Hold Shift + slide or tap your touchpad",
        ActivationModifier::None => "Slide or tap anytime (no key needed)",
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn draw_w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
fn scale_dpi(px: i32, dpi: u32) -> i32 {
    ((px as i64 * dpi as i64) + 48) as i32 / 96
}
fn class_name() -> &'static [u16] {
    static N: OnceLock<Vec<u16>> = OnceLock::new();
    N.get_or_init(|| "EdgeTapAppWindowV8\0".encode_utf16().collect())
}
fn create_font_s(height_96: i32, dpi: u32, weight: i32) -> HFONT {
    // Windows 11 native smooth variable font; GDI falls back seamlessly to Segoe UI on older builds.
    let face = wide("Segoe UI Variable Text");
    unsafe {
        CreateFontW(
            scale_dpi(height_96, dpi),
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
            FONT_QUALITY(5),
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
    let round = DWMWCP_ROUND;
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&round).cast(),
            std::mem::size_of_val(&round) as u32,
        )
    };
}
fn calc_win_size(cw_96: i32, ch_96: i32, style: WINDOW_STYLE, dpi: u32) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: scale_dpi(cw_96, dpi),
        bottom: scale_dpi(ch_96, dpi),
    };
    if unsafe { AdjustWindowRectExForDpi(&mut rc, style, false, WINDOW_EX_STYLE(0), dpi) }.is_ok() {
        (rc.right - rc.left, rc.bottom - rc.top)
    } else {
        (scale_dpi(cw_96 + 16, dpi), scale_dpi(ch_96 + 39, dpi))
    }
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
            "Could not open '{}' (code {}).",
            target, h.0 as isize
        ))
    }
}

/// Lazy `comdlg32.dll` `GetOpenFileNameW` file picker (with `OFN_NOCHANGEDIR`).
fn pick_executable(owner: HWND) -> Option<String> {
    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }
    type GetOpenFileNameWFn = unsafe extern "system" fn(*mut OpenFileNameW) -> i32;

    let dll = wide("comdlg32.dll");
    let hmod = unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) }.ok()?;
    let proc = unsafe { GetProcAddress(hmod, PCSTR(c"GetOpenFileNameW".as_ptr().cast())) }?;
    let get_open: GetOpenFileNameWFn = unsafe { std::mem::transmute(proc) };

    let filter: Vec<u16> = "Apps (*.exe)\0*.exe\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = wide("Choose an app to open");
    let mut file_buf = vec![0u16; 1024];
    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner.0,
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: 0x0008_0000 | 0x0000_1000 | 0x0000_0800 | 0x0000_0008,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: std::ptr::null(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };
    if unsafe { get_open(&mut ofn) } == 0 {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
    if end == 0 {
        None
    } else {
        Some(String::from_utf16_lossy(&file_buf[..end]))
    }
}

const SKIP_SHORTCUT_SUBSTRINGS: [&str; 15] = [
    "uninstall",
    "help",
    "readme",
    "manual",
    "documentation",
    "on the web",
    "website",
    "updater",
    "license",
    "release notes",
    "command prompt",
    "powershell",
    "git bash",
    "wsl",
    "edgetap",
];

fn is_ignored_shortcut_name(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    SKIP_SHORTCUT_SUBSTRINGS.iter().any(|s| lower.contains(s))
}

const SKIP_NON_APP_EXTS: [&str; 16] = [
    ".bat", ".cmd", ".ps1", ".vbs", ".js", ".hta", ".jse", ".wsf", ".msc", ".url", ".txt", ".html",
    ".htm", ".ini", ".chm", ".pdf",
];

fn is_non_app_target(target: &str) -> bool {
    let lower = target
        .trim()
        .trim_end_matches(['.', ' '])
        .to_ascii_lowercase();
    SKIP_NON_APP_EXTS.iter().any(|ext| lower.ends_with(ext))
}

fn pwstr_to_string_and_free(p: windows::core::PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { p.to_string().ok() };
    unsafe { CoTaskMemFree(Some(p.0.cast())) };
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Enumerate every app shown in the Windows 11 Start Menu via `shell:AppsFolder`
/// (Microsoft Store/MSIX/UWP apps like Spotify & WhatsApp plus all Win32 desktop apps).
fn scan_apps_folder(
    out: &mut Vec<(String, String)>,
    seen_names: &mut std::collections::BTreeSet<String>,
    seen_exes: &mut std::collections::BTreeSet<String>,
) -> bool {
    let Ok(folder): windows::core::Result<IShellItem> =
        (unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) })
    else {
        return false;
    };
    let Ok(enum_items): windows::core::Result<IEnumShellItems> =
        (unsafe { folder.BindToHandler(None, &BHID_EnumItems) })
    else {
        return false;
    };
    loop {
        if out.len() >= 500 {
            break;
        }
        let mut batch: [Option<IShellItem>; 1] = [None];
        let mut fetched = 0u32;
        if unsafe { enum_items.Next(&mut batch, Some(&mut fetched)) }.is_err() || fetched == 0 {
            break;
        }
        let Some(item) = batch[0].take() else {
            break;
        };
        let Some(name) = (unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY).ok() })
            .and_then(pwstr_to_string_and_free)
        else {
            continue;
        };
        if is_ignored_shortcut_name(&name) {
            continue;
        }
        let Some(app_id) = (unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok() })
            .and_then(pwstr_to_string_and_free)
        else {
            continue;
        };
        if is_non_app_target(&app_id) {
            continue;
        }
        // Store real local .exe files directly; Store/MSIX/AppUserModelIDs use shell:AppsFolder\<AppID>.
        let target = if !app_id.contains('!')
            && app_id.to_ascii_lowercase().ends_with(".exe")
            && std::path::Path::new(&app_id).is_file()
        {
            app_id
        } else {
            format!("{APPS_FOLDER_PREFIX}{app_id}")
        };
        if crate::config::validate_launch_target(&target, &[]).is_err() {
            continue;
        }
        let name_key = name.to_ascii_lowercase();
        let exe_key = target.to_ascii_lowercase();
        if seen_names.contains(&name_key) || seen_exes.contains(&exe_key) {
            continue;
        }
        seen_names.insert(name_key);
        seen_exes.insert(exe_key);
        out.push((name, target));
    }
    true
}

fn resolve_lnk_exe(path: &std::path::Path) -> Option<String> {
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let persist: IPersistFile = link.cast().ok()?;
    let wide_path = wide(&path.to_string_lossy());
    unsafe { persist.Load(PCWSTR(wide_path.as_ptr()), STGM_READ) }.ok()?;
    let mut buf = [0u16; 1024];
    unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0) }.ok()?;
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if end == 0 {
        return None;
    }
    let exe = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if !exe.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    if !std::path::Path::new(&exe).is_file() {
        return None;
    }
    if crate::config::validate_launch_target(&exe, &[]).is_err() {
        return None;
    }
    Some(exe)
}

fn scan_shortcuts_dir(
    dir: &std::path::Path,
    depth: usize,
    out: &mut Vec<(String, String)>,
    seen_names: &mut std::collections::BTreeSet<String>,
    seen_exes: &mut std::collections::BTreeSet<String>,
) {
    if depth > 3 || out.len() >= 500 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= 500 {
            return;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            scan_shortcuts_dir(&path, depth + 1, out, seen_names, seen_exes);
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
        if !is_lnk {
            continue;
        }
        let Some(name) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if is_ignored_shortcut_name(name) {
            continue;
        }
        let name_key = name.to_ascii_lowercase();
        if seen_names.contains(&name_key) {
            continue;
        }
        let Some(exe) = resolve_lnk_exe(&path) else {
            continue;
        };
        let exe_key = exe.to_ascii_lowercase();
        if seen_exes.contains(&exe_key) {
            continue;
        }
        seen_names.insert(name_key);
        seen_exes.insert(exe_key);
        out.push((name.to_string(), exe));
    }
}

/// Lazily enumerate friendly Windows apps (built-ins pinned first, `shell:AppsFolder` for Store/MSIX/Win32).
fn discover_installed_apps() -> Vec<(String, String)> {
    let mut apps: Vec<(String, String)> = BUILT_IN_APPS
        .iter()
        .map(|(n, e)| ((*n).to_string(), (*e).to_string()))
        .collect();
    let mut seen_names: std::collections::BTreeSet<String> =
        apps.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
    let mut seen_exes: std::collections::BTreeSet<String> =
        apps.iter().map(|(_, e)| e.to_ascii_lowercase()).collect();

    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let mut scanned = Vec::new();
    let got_apps_folder = scan_apps_folder(&mut scanned, &mut seen_names, &mut seen_exes);
    if !got_apps_folder || scanned.is_empty() {
        for env_key in ["APPDATA", "ProgramData"] {
            if let Some(root) = std::env::var_os(env_key) {
                let start_menu = std::path::PathBuf::from(root)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs");
                scan_shortcuts_dir(
                    &start_menu,
                    0,
                    &mut scanned,
                    &mut seen_names,
                    &mut seen_exes,
                );
            }
        }
    }
    if com_hr.is_ok() {
        unsafe { CoUninitialize() };
    }
    scanned.sort_by_key(|a| a.0.to_ascii_lowercase());
    apps.extend(scanned);
    apps
}

fn action_short_label(a: &ActionConfig, known_apps: &[(String, String)]) -> String {
    match a {
        ActionConfig::None => "Do nothing".to_string(),
        ActionConfig::ToggleMute => "Mute / Unmute Sound".to_string(),
        ActionConfig::ToggleMicMute => "Mute / Unmute Mic".to_string(),
        ActionConfig::MediaPlayPause => "Play / Pause Media".to_string(),
        ActionConfig::LockScreen => "Lock Computer".to_string(),
        ActionConfig::RunHotkey { preset } => format!("Shortcut: {}", preset.name()),
        ActionConfig::LaunchApp { exe, .. } => {
            format!("Open: {}", friendly_app_label(exe, known_apps))
        }
        ActionConfig::OpenUrl { url } => format!("Website: {url}"),
    }
}

#[derive(Clone)]
pub struct UiCallbacks {
    pub on_saved: fn(),
    pub on_exit_requested: fn(),
}

#[derive(Clone, Copy)]
enum LayoutKind {
    HeaderFixed,
    HeaderStretchW,
    Content,
    FooterStatus,
    FooterRight,
}

#[derive(Clone, Copy)]
struct LayoutEntry {
    hwnd: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    kind: LayoutKind,
}

thread_local! {
    static CREATING_LAYOUT: std::cell::RefCell<Vec<LayoutEntry>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct AppUiState {
    hwnd: HWND,
    dpi: u32,
    controller: Arc<AppController>,
    callbacks: UiCallbacks,
    active_page: usize,
    hover_page: Option<usize>,
    hover_badge: bool,
    tracking_mouse: bool,
    nav_anim_y: f32,
    status_tone: u8,
    badge_state: u8,
    draft_cfg: EdgeTapConfig,
    selected_slot: usize,
    page_ctrls: [Vec<HWND>; PAGE_COUNT],
    layout: Vec<LayoutEntry>,

    br_header: HBRUSH,
    br_sidebar: HBRUSH,
    br_canvas: HBRUSH,
    br_card: HBRUSH,
    br_footer: HBRUSH,
    font_title: HFONT,
    font_h1: HFONT,
    font_bold: HFONT,
    font_reg: HFONT,
    font_small: HFONT,

    hdr_sub: HWND,
    status_lbl: HWND,

    // Page 0: Home
    ov_status: HWND,
    chk_enabled_live: HWND,
    chk_pause_live: HWND,
    cmb_act_mod: HWND,
    chk_system_osd: HWND,
    chk_autostart: HWND,
    chk_start_enabled: HWND,
    chk_show_osd: HWND,
    chk_show_notifs: HWND,
    guide_step1: HWND,

    // Page 1: Sliders
    chk_vol_en: HWND,
    cmb_vol_edge: HWND,
    cmb_vol_axis: HWND,
    chk_vol_inv: HWND,
    ed_vol_sens: HWND,
    ed_vol_min: HWND,
    ed_vol_max: HWND,
    chk_bri_en: HWND,
    cmb_bri_edge: HWND,
    cmb_bri_axis: HWND,
    chk_bri_inv: HWND,
    ed_bri_sens: HWND,
    ed_bri_min: HWND,
    ed_bri_max: HWND,
    cmb_left_act: HWND,
    chk_left_inv: HWND,
    cmb_top_act: HWND,
    chk_top_inv: HWND,
    cmb_bottom_act: HWND,
    chk_bottom_inv: HWND,
    ed_step_ratio: HWND,

    // Page 2: Corners
    lst_slots: HWND,
    lbl_slot_editing: HWND,
    cmb_act_type: HWND,
    lbl_hotkey: HWND,
    cmb_hotkey: HWND,
    lbl_exe: HWND,
    cmb_app_list: HWND,
    btn_browse_app: HWND,
    lbl_url: HWND,
    ed_url: HWND,
    lbl_act_hint: HWND,
    installed_apps: Vec<(String, String)>,
    app_combo_entries: Vec<(String, String)>,
    apps_loaded: bool,
    loading_slot: bool,

    // Page 3: Zones
    ed_left: HWND,
    ed_top: HWND,
    ed_right: HWND,
    ed_bottom: HWND,
    ed_corner_w: HWND,
    ed_corner_h: HWND,

    // Page 4: Advanced
    cmb_mode: HWND,
    cmb_pause_hk: HWND,
    cmb_bri_backend: HWND,
    ed_vol_hz: HWND,
    ed_bri_hz: HWND,
    chk_bri_dxva2: HWND,
    chk_auto_fb: HWND,
    chk_fullscreen: HWND,
    ed_deadzone: HWND,
    ed_tap_dur: HWND,
    ed_tap_int: HWND,
    ed_tap_drift: HWND,
    ed_debounce: HWND,
    chk_exact_count: HWND,
    chk_cancel_multi: HWND,
    chk_palm_reject: HWND,
    sys_info_line: HWND,
    ed_excluded: HWND,
    ed_schemes: HWND,

    // Live zone map preview cache
    prev_left: f32,
    prev_top: f32,
    prev_right: f32,
    prev_bottom: f32,
    prev_cw: f32,
    prev_ch: f32,
    prev_vol_en: bool,
    prev_bri_en: bool,
    prev_vol_edge: Edge,
    prev_bri_edge: Edge,
    prev_left_act: EdgeAction,
    prev_top_act: EdgeAction,
    prev_bottom_act: EdgeAction,
}

impl AppUiState {
    fn dispose_gdi(&self) {
        unsafe {
            for h in [
                self.br_header.0,
                self.br_sidebar.0,
                self.br_canvas.0,
                self.br_card.0,
                self.br_footer.0,
                self.font_title.0,
                self.font_h1.0,
                self.font_bold.0,
                self.font_reg.0,
                self.font_small.0,
            ] {
                let _ = DeleteObject(HGDIOBJ(h));
            }
        }
    }
}

thread_local! {
    static APP_UI: std::cell::RefCell<Option<AppUiState>> = const { std::cell::RefCell::new(None) };
}

fn set_txt(hwnd: HWND, text: &str) {
    let w = wide(text);
    let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(w.as_ptr())) };
}
fn get_txt(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let got = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..got as usize])
}
fn get_chk(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED
}
fn set_chk(hwnd: HWND, val: bool) {
    unsafe {
        SendMessageW(
            hwnd,
            BM_SETCHECK,
            Some(WPARAM(usize::from(val))),
            Some(LPARAM(0)),
        )
    };
}
fn get_sel(hwnd: HWND) -> usize {
    unsafe { SendMessageW(hwnd, CB_GETCURSEL, None, None) }
        .0
        .max(0) as usize
}
fn set_sel(hwnd: HWND, idx: usize) {
    unsafe { SendMessageW(hwnd, CB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0))) };
}
fn add_combo_items(hwnd: HWND, items: &[&str]) {
    for &item in items {
        let w = wide(item);
        unsafe {
            SendMessageW(
                hwnd,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(w.as_ptr() as isize)),
            )
        };
    }
}

fn set_status_unlocked(text: &str, tone: u8) {
    let h = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.status_tone = tone;
        Some(ui.status_lbl)
    });
    if let Some(lbl) = h {
        set_txt(lbl, text);
        let _ = unsafe { InvalidateRect(Some(lbl), None, true) };
    }
}

#[allow(clippy::too_many_arguments)]
fn mk(
    parent: HWND,
    dpi: u32,
    cls: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    font: HFONT,
    bucket: Option<&mut Vec<HWND>>,
) -> HWND {
    let cw = wide(cls);
    let tw = wide(text);
    let hinst = unsafe { GetModuleHandleW(None) }.ok();
    let ex = if cls == "EDIT" || cls == "LISTBOX" {
        WINDOW_EX_STYLE(WS_EX_NOPARENTNOTIFY)
    } else {
        WINDOW_EX_STYLE(0)
    };
    let style_final = if cls == "STATIC" && (style & SS_ICON) != SS_ICON {
        style | SS_NOPREFIX
    } else {
        style
    };
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            PCWSTR(cw.as_ptr()),
            PCWSTR(tw.as_ptr()),
            WINDOW_STYLE(style_final),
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
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
        if cls == "EDIT" {
            let pad = scale_dpi(5, dpi) as usize;
            SendMessageW(
                hwnd,
                EM_SETMARGINS,
                Some(WPARAM(EC_LEFTMARGIN_RIGHTMARGIN)),
                Some(LPARAM(((pad << 16) | pad) as isize)),
            );
        }
    }
    if let Some(v) = bucket {
        v.push(hwnd);
    }
    let kind = if y < HDR_H && x == 64 && w > 300 {
        LayoutKind::HeaderStretchW
    } else if y < HDR_H {
        LayoutKind::HeaderFixed
    } else if y >= FOOTER_Y && cls == "BUTTON" {
        LayoutKind::FooterRight
    } else if y >= FOOTER_Y {
        LayoutKind::FooterStatus
    } else {
        LayoutKind::Content
    };
    CREATING_LAYOUT.with(|c| {
        if let Ok(mut v) = c.try_borrow_mut() {
            v.push(LayoutEntry {
                hwnd,
                x,
                y,
                w,
                h,
                kind,
            });
        }
    });
    hwnd
}

fn content_offsets(client: &RECT, dpi: u32) -> (i32, i32, i32, i32) {
    let extra_w = (client.right - scale_dpi(WIN_W, dpi)).max(0);
    let extra_h = (client.bottom - scale_dpi(WIN_H, dpi)).max(0);
    (
        extra_w,
        extra_h,
        extra_w / 2,
        (extra_h / 2).min(scale_dpi(48, dpi)),
    )
}

fn apply_layout_unlocked(hwnd: HWND) {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut client) };
    if client.right <= 0 || client.bottom <= 0 {
        return;
    }
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((ui.dpi, ui.layout.clone()))
    });
    let Some((d, entries)) = snap else {
        return;
    };
    let (extra_w, extra_h, ox, oy) = content_offsets(&client, d);
    for e in entries {
        let (x, y, w, h) = match e.kind {
            LayoutKind::HeaderFixed => (
                scale_dpi(e.x, d),
                scale_dpi(e.y, d),
                scale_dpi(e.w, d),
                scale_dpi(e.h, d),
            ),
            LayoutKind::HeaderStretchW => (
                scale_dpi(e.x, d),
                scale_dpi(e.y, d),
                scale_dpi(e.w, d) + extra_w,
                scale_dpi(e.h, d),
            ),
            LayoutKind::Content => (
                scale_dpi(e.x, d) + ox,
                scale_dpi(e.y, d) + oy,
                scale_dpi(e.w, d),
                scale_dpi(e.h, d),
            ),
            LayoutKind::FooterStatus => (
                scale_dpi(e.x, d),
                scale_dpi(e.y, d) + extra_h,
                scale_dpi(e.w, d) + extra_w,
                scale_dpi(e.h, d),
            ),
            LayoutKind::FooterRight => (
                scale_dpi(e.x, d) + extra_w,
                scale_dpi(e.y, d) + extra_h,
                scale_dpi(e.w, d),
                scale_dpi(e.h, d),
            ),
        };
        let _ = unsafe { SetWindowPos(e.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

pub fn active_hwnd() -> Option<HWND> {
    APP_UI.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|u| u.hwnd)))
}

pub fn close_and_dispose() {
    let taken = APP_UI.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take()));
    if let Some(ui) = taken {
        let _ = unsafe { KillTimer(Some(ui.hwnd), TIMER_NAV_ANIM) };
        let _ = unsafe { DestroyWindow(ui.hwnd) };
        ui.dispose_gdi();
    }
}

pub fn refresh_live_status_from_external() {
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.badge_state = if !ui.controller.is_enabled() {
            2
        } else if ui.controller.is_paused() {
            1
        } else {
            0
        };
        Some((
            ui.hwnd,
            ui.hdr_sub,
            ui.ov_status,
            ui.guide_step1,
            ui.sys_info_line,
            ui.chk_enabled_live,
            ui.chk_pause_live,
            Arc::clone(&ui.controller),
        ))
    });
    if let Some((hwnd, hdr_sub, ov_status, g1, sys_l, chk_en, chk_pa, ctrl)) = snap {
        let st = ctrl.input_status();
        let cfg = ctrl.config();
        let mod_hint = friendly_mode_hint(cfg.app.activation_modifier);
        let sub = if !ctrl.is_enabled() {
            format!("v{}  ·  Turned off", env!("CARGO_PKG_VERSION"))
        } else if ctrl.is_paused() {
            format!("v{}  ·  Paused right now", env!("CARGO_PKG_VERSION"))
        } else {
            format!("v{}  ·  {mod_hint}", env!("CARGO_PKG_VERSION"))
        };
        set_txt(hdr_sub, &sub);
        set_chk(chk_en, ctrl.is_enabled());
        set_chk(chk_pa, ctrl.is_paused());

        let ready_txt = if !ctrl.is_enabled() {
            "EdgeTap is turned off."
        } else if ctrl.is_paused() {
            "Paused — uncheck Pause to resume."
        } else if st.is_screen_edge_fallback {
            "Using screen edges (mouse mode)."
        } else if st.source.is_some() {
            "Ready — laptop touchpad detected."
        } else {
            "No touchpad found (try Advanced)."
        };
        set_txt(ov_status, ready_txt);

        let step1 = match cfg.app.activation_modifier {
            ActivationModifier::Alt => {
                "1.  Hold Alt on your keyboard while using the touchpad (keeps normal typing safe)."
            }
            ActivationModifier::Ctrl => {
                "1.  Hold Ctrl on your keyboard while using the touchpad (keeps normal typing safe)."
            }
            ActivationModifier::Shift => {
                "1.  Hold Shift on your keyboard while using the touchpad (keeps normal typing safe)."
            }
            ActivationModifier::None => {
                "1.  No key needed — touchpad edge slides and corner taps work anytime."
            }
        };
        set_txt(g1, step1);

        let dev = st
            .capabilities
            .as_ref()
            .and_then(|c| c.device_summary.first())
            .cloned()
            .unwrap_or_else(|| "None".to_string());
        let (di, da) = ctrl.dropped_counts();
        set_txt(
            sys_l,
            &format!(
                "v{}  ·  {}  ·  {}  ·  Dropped: {di}/{da}",
                env!("CARGO_PKG_VERSION"),
                st.label,
                dev
            ),
        );
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

fn ensure_installed_apps_loaded_unlocked() {
    let already = APP_UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|u| u.apps_loaded))
            .unwrap_or(true)
    });
    if already {
        return;
    }
    let apps = discover_installed_apps();
    let cmb = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.installed_apps = apps.clone();
        ui.app_combo_entries = apps.clone();
        ui.apps_loaded = true;
        Some(ui.cmb_app_list)
    });
    if let Some(cmb_app) = cmb {
        for (label, _) in &apps {
            let lw = wide(label);
            unsafe {
                SendMessageW(
                    cmb_app,
                    CB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(lw.as_ptr() as isize)),
                );
            }
        }
    }
    refresh_slots_listbox_unlocked();
}

fn select_or_insert_app_in_combo_unlocked(exe: &str) -> usize {
    let trimmed = exe.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        let file_name = std::path::Path::new(trimmed)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(trimmed);
        let existing = ui.app_combo_entries.iter().position(|(_, e)| {
            e.eq_ignore_ascii_case(trimmed)
                || (BUILT_IN_APPS
                    .iter()
                    .any(|(_, b)| b.eq_ignore_ascii_case(file_name))
                    && e.eq_ignore_ascii_case(file_name))
        });
        if let Some(idx) = existing {
            Some((ui.cmb_app_list, idx, None))
        } else {
            let label = format!(
                "{} (custom)",
                friendly_app_label(trimmed, &ui.installed_apps)
            );
            let idx = ui.app_combo_entries.len();
            ui.app_combo_entries
                .push((label.clone(), trimmed.to_string()));
            Some((ui.cmb_app_list, idx, Some(label)))
        }
    });
    if let Some((cmb, idx, added)) = snap {
        if let Some(label) = added {
            let lw = wide(&label);
            unsafe {
                SendMessageW(
                    cmb,
                    CB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(lw.as_ptr() as isize)),
                );
            }
        }
        set_sel(cmb, idx);
        idx
    } else {
        0
    }
}

fn update_act_hint_unlocked(page: usize, act_type: usize) {
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        let sel_label = ui
            .app_combo_entries
            .get(get_sel(ui.cmb_app_list))
            .map(|(l, _)| l.clone());
        Some((ui.lbl_act_hint, sel_label))
    });
    let Some((lbl_hint, sel_label)) = snap else {
        return;
    };
    if page != 2 {
        return;
    }
    if act_type == 6 {
        let msg = match sel_label {
            Some(l) => format!("Selected: {l}  ·  or click Other app... for another program."),
            None => "Pick an app from the list, or click Other app...".to_string(),
        };
        set_txt(lbl_hint, &msg);
    } else if act_type == 7 {
        set_txt(
            lbl_hint,
            "Just type a site like youtube.com — https:// is added automatically.",
        );
    }
}

fn sync_slot_editor_visibility_unlocked(page: usize, act_type: usize) {
    let h = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            ui.lbl_hotkey,
            ui.cmb_hotkey,
            ui.lbl_exe,
            ui.cmb_app_list,
            ui.btn_browse_app,
            ui.lbl_url,
            ui.ed_url,
            ui.lbl_act_hint,
        ))
    });
    let Some((lbl_hk, cmb_hk, lbl_exe, cmb_app, btn_br, lbl_url, ed_url, lbl_hint)) = h else {
        return;
    };
    let on = page == 2;
    let sw = |v: bool| if v { SW_SHOW } else { SW_HIDE };
    unsafe {
        let _ = ShowWindow(lbl_hk, sw(on && act_type == 5));
        let _ = ShowWindow(cmb_hk, sw(on && act_type == 5));
        let _ = ShowWindow(lbl_exe, sw(on && act_type == 6));
        let _ = ShowWindow(cmb_app, sw(on && act_type == 6));
        let _ = ShowWindow(btn_br, sw(on && act_type == 6));
        let _ = ShowWindow(lbl_url, sw(on && act_type == 7));
        let _ = ShowWindow(ed_url, sw(on && act_type == 7));
        let _ = ShowWindow(lbl_hint, sw(on && matches!(act_type, 6 | 7)));
    }
    update_act_hint_unlocked(page, act_type);
}

fn switch_page_unlocked(new_page: usize) {
    let p = new_page.min(PAGE_COUNT - 1);
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.active_page = p;
        let target_y = (NAV_Y0 + p as i32 * (NAV_H + NAV_GAP)) as f32;
        let need_anim = (ui.nav_anim_y - target_y).abs() >= 0.5;
        Some((
            ui.hwnd,
            ui.page_ctrls.clone(),
            ui.selected_slot,
            get_sel(ui.cmb_act_type),
            need_anim,
        ))
    });
    let Some((hwnd, lists, slot, act_type, need_anim)) = snap else {
        return;
    };
    if p == 2 {
        ensure_installed_apps_loaded_unlocked();
        load_slot_into_editor_unlocked(slot);
    }
    let act_type = if p == 2 {
        APP_UI
            .with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|u| get_sel(u.cmb_act_type)))
            })
            .unwrap_or(act_type)
    } else {
        act_type
    };
    // Batch hide/show under WM_SETREDRAW so page switches flip in one tear-free frame.
    unsafe {
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    for (idx, ctrls) in lists.iter().enumerate() {
        let cmd = if idx == p { SW_SHOW } else { SW_HIDE };
        for &h in ctrls {
            let _ = unsafe { ShowWindow(h, cmd) };
        }
    }
    sync_slot_editor_visibility_unlocked(p, act_type);
    if p == 0 || p == 4 {
        refresh_live_status_from_external();
    }
    unsafe {
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(1)), Some(LPARAM(0)));
        let _ = RedrawWindow(
            Some(hwnd),
            None,
            None,
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
        if need_anim {
            let _ = SetTimer(Some(hwnd), TIMER_NAV_ANIM, 16, None);
        }
    }
}

fn load_slot_into_editor_unlocked(slot_idx: usize) {
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        let idx = slot_idx.min(7);
        ui.selected_slot = idx;
        ui.loading_slot = true;
        let (corner, tc, label) = SLOT_META[idx];
        let act = ui.draft_cfg.actions.get(corner, tc).clone();
        Some((
            ui.active_page,
            ui.apps_loaded,
            label,
            act,
            ui.lbl_slot_editing,
            ui.cmb_act_type,
            ui.cmb_hotkey,
            ui.cmb_app_list,
            ui.ed_url,
        ))
    });
    let Some((page, apps_loaded, label, act, lbl, cmb_t, cmb_hk, cmb_app, ed_url)) = snap else {
        return;
    };
    set_txt(lbl, &format!("Editing: {label}"));
    let (type_idx, hk_idx, exe, url) = match act {
        ActionConfig::None => (0, 0, String::new(), String::new()),
        ActionConfig::ToggleMute => (1, 0, String::new(), String::new()),
        ActionConfig::ToggleMicMute => (2, 0, String::new(), String::new()),
        ActionConfig::MediaPlayPause => (3, 0, String::new(), String::new()),
        ActionConfig::LockScreen => (4, 0, String::new(), String::new()),
        ActionConfig::RunHotkey { preset } => {
            let hi = HotkeyPreset::ALL
                .iter()
                .position(|p| *p == preset)
                .unwrap_or(0);
            (5, hi, String::new(), String::new())
        }
        ActionConfig::LaunchApp { exe, .. } => (6, 0, exe, String::new()),
        ActionConfig::OpenUrl { url } => (7, 0, String::new(), url),
    };
    set_sel(cmb_t, type_idx);
    set_sel(cmb_hk, hk_idx);
    if apps_loaded {
        if type_idx == 6 {
            select_or_insert_app_in_combo_unlocked(&exe);
        } else {
            set_sel(cmb_app, 0);
        }
    }
    set_txt(ed_url, &url);
    APP_UI.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ui) = g.as_mut() {
                ui.loading_slot = false;
            }
        }
    });
    sync_slot_editor_visibility_unlocked(page, type_idx);
}

fn read_slot_editor_action(
    cmb_t: HWND,
    cmb_hk: HWND,
    cmb_app: HWND,
    app_entries: &[(String, String)],
    prev_action: &ActionConfig,
    ed_url: HWND,
) -> ActionConfig {
    match get_sel(cmb_t) {
        1 => ActionConfig::ToggleMute,
        2 => ActionConfig::ToggleMicMute,
        3 => ActionConfig::MediaPlayPause,
        4 => ActionConfig::LockScreen,
        5 => ActionConfig::RunHotkey {
            preset: HotkeyPreset::ALL
                .get(get_sel(cmb_hk))
                .copied()
                .unwrap_or(HotkeyPreset::WinShiftS),
        },
        6 => {
            let exe = app_entries
                .get(get_sel(cmb_app))
                .map(|(_, e)| e.clone())
                .unwrap_or_default();
            // Silently preserve any CLI args from config.toml when keeping the same app.
            let args = match prev_action {
                ActionConfig::LaunchApp {
                    exe: old_exe,
                    args: old_args,
                } if old_exe.eq_ignore_ascii_case(&exe) => old_args.clone(),
                _ => Vec::new(),
            };
            ActionConfig::LaunchApp { exe, args }
        }
        7 => ActionConfig::OpenUrl {
            url: normalize_website_input(&get_txt(ed_url)),
        },
        _ => ActionConfig::None,
    }
}

fn refresh_slots_listbox_unlocked() {
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        let rows: Vec<String> = SLOT_META
            .iter()
            .map(|(corner, tc, label)| {
                let (c_name, t_name) = label.split_once(" — ").unwrap_or((label, ""));
                format!(
                    "{c_name}\t{t_name}\t→  {}",
                    action_short_label(ui.draft_cfg.actions.get(*corner, *tc), &ui.installed_apps)
                )
            })
            .collect();
        Some((ui.lst_slots, ui.selected_slot, rows))
    });
    let Some((lst, sel, rows)) = snap else {
        return;
    };
    unsafe {
        SendMessageW(lst, LB_RESETCONTENT, None, None);
        for r in &rows {
            let w = wide(r);
            SendMessageW(
                lst,
                LB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(w.as_ptr() as isize)),
            );
        }
        SendMessageW(lst, LB_SETCURSEL, Some(WPARAM(sel)), Some(LPARAM(0)));
    }
}

fn extra_schemes_from_edit(ed_schemes: HWND) -> std::collections::BTreeSet<String> {
    let schemes: Vec<String> = get_txt(ed_schemes)
        .split([',', ';', '\n', '\r'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    crate::config::normalized_url_schemes(&schemes)
}

fn try_auto_commit_slot_unlocked() {
    let h = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        if ui.loading_slot {
            return None;
        }
        let (corner, tc, _) = SLOT_META[ui.selected_slot.min(7)];
        Some((
            ui.selected_slot,
            ui.cmb_act_type,
            ui.cmb_hotkey,
            ui.cmb_app_list,
            ui.app_combo_entries.clone(),
            ui.draft_cfg.actions.get(corner, tc).clone(),
            ui.ed_url,
            ui.ed_schemes,
        ))
    });
    let Some((slot, cmb_t, cmb_hk, cmb_app, entries, prev_action, ed_url, ed_schemes)) = h else {
        return;
    };
    if get_sel(cmb_t) == 6 && entries.is_empty() {
        return;
    }
    let action = read_slot_editor_action(cmb_t, cmb_hk, cmb_app, &entries, &prev_action, ed_url);
    let valid = match &action {
        ActionConfig::LaunchApp { exe, args } => {
            crate::config::validate_launch_target(exe, args).is_ok()
        }
        ActionConfig::OpenUrl { url } => {
            let extra = extra_schemes_from_edit(ed_schemes);
            crate::config::validate_url_target(url, &extra).is_ok()
        }
        _ => true,
    };
    if !valid {
        return;
    }
    let (corner, tc, _) = SLOT_META[slot.min(7)];
    APP_UI.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ui) = g.as_mut() {
                ui.draft_cfg.actions.set(corner, tc, action);
            }
        }
    });
    refresh_slots_listbox_unlocked();
}

fn commit_current_slot_to_draft_unlocked() -> Result<(), String> {
    let h = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        let (corner, tc, _) = SLOT_META[ui.selected_slot.min(7)];
        Some((
            ui.selected_slot,
            ui.cmb_act_type,
            ui.cmb_hotkey,
            ui.cmb_app_list,
            ui.app_combo_entries.clone(),
            ui.apps_loaded,
            ui.draft_cfg.actions.get(corner, tc).clone(),
            ui.ed_url,
            ui.ed_schemes,
        ))
    });
    let Some((slot, cmb_t, cmb_hk, cmb_app, entries, apps_loaded, prev_action, ed_url, ed_schemes)) =
        h
    else {
        return Ok(());
    };
    if get_sel(cmb_t) == 6 && !apps_loaded {
        return Ok(());
    }
    let action = read_slot_editor_action(cmb_t, cmb_hk, cmb_app, &entries, &prev_action, ed_url);
    match &action {
        ActionConfig::LaunchApp { exe, args } => crate::config::validate_launch_target(exe, args)?,
        ActionConfig::OpenUrl { url } => {
            let extra = extra_schemes_from_edit(ed_schemes);
            crate::config::validate_url_target(url, &extra)?;
        }
        _ => {}
    }
    let (corner, tc, _) = SLOT_META[slot.min(7)];
    APP_UI.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ui) = g.as_mut() {
                ui.draft_cfg.actions.set(corner, tc, action);
            }
        }
    });
    refresh_slots_listbox_unlocked();
    Ok(())
}

fn populate_all_fields_unlocked(cfg: &EdgeTapConfig) {
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.draft_cfg = cfg.clone();
        ui.prev_left = cfg.zones.left_edge_ratio;
        ui.prev_top = cfg.zones.top_edge_ratio;
        ui.prev_right = cfg.zones.right_edge_ratio;
        ui.prev_bottom = cfg.zones.bottom_edge_ratio;
        ui.prev_cw = cfg.zones.corner_width_ratio;
        ui.prev_ch = cfg.zones.corner_height_ratio;
        ui.prev_vol_en = cfg.volume.enabled;
        ui.prev_bri_en = cfg.brightness.enabled;
        ui.prev_vol_edge = cfg.volume.edge;
        ui.prev_bri_edge = cfg.brightness.edge;
        ui.prev_left_act = cfg.extra_edges.left_action;
        ui.prev_top_act = cfg.extra_edges.top_action;
        ui.prev_bottom_act = cfg.extra_edges.bottom_action;
        Some((
            ui.hwnd,
            ui.selected_slot,
            ui.cmb_act_mod,
            ui.chk_system_osd,
            ui.chk_autostart,
            ui.chk_start_enabled,
            ui.chk_show_osd,
            ui.chk_show_notifs,
            ui.chk_vol_en,
            ui.cmb_vol_edge,
            ui.cmb_vol_axis,
            ui.chk_vol_inv,
            ui.ed_vol_sens,
            ui.ed_vol_min,
            ui.ed_vol_max,
            ui.chk_bri_en,
            ui.cmb_bri_edge,
            ui.cmb_bri_axis,
            ui.chk_bri_inv,
            ui.ed_bri_sens,
            ui.ed_bri_min,
            ui.ed_bri_max,
            ui.cmb_left_act,
            ui.chk_left_inv,
            ui.cmb_top_act,
            ui.chk_top_inv,
            ui.cmb_bottom_act,
            ui.chk_bottom_inv,
            ui.ed_step_ratio,
            ui.ed_left,
            ui.ed_top,
            ui.ed_right,
            ui.ed_bottom,
            ui.ed_corner_w,
            ui.ed_corner_h,
            ui.cmb_mode,
            ui.cmb_pause_hk,
            ui.cmb_bri_backend,
            ui.ed_vol_hz,
            ui.ed_bri_hz,
            ui.chk_bri_dxva2,
            ui.chk_auto_fb,
            ui.chk_fullscreen,
            ui.ed_deadzone,
            ui.ed_tap_dur,
            ui.ed_tap_int,
            ui.ed_tap_drift,
            ui.ed_debounce,
            ui.chk_exact_count,
            ui.chk_cancel_multi,
            ui.chk_palm_reject,
            ui.ed_excluded,
            ui.ed_schemes,
        ))
    });
    let Some((
        hwnd,
        slot,
        cmb_act_mod,
        chk_sys_osd,
        chk_auto,
        chk_start_en,
        chk_osd,
        chk_notifs,
        chk_vol_en,
        cmb_vol_edge,
        cmb_vol_axis,
        chk_vol_inv,
        ed_vol_sens,
        ed_vol_min,
        ed_vol_max,
        chk_bri_en,
        cmb_bri_edge,
        cmb_bri_axis,
        chk_bri_inv,
        ed_bri_sens,
        ed_bri_min,
        ed_bri_max,
        cmb_left_act,
        chk_left_inv,
        cmb_top_act,
        chk_top_inv,
        cmb_bottom_act,
        chk_bottom_inv,
        ed_step_ratio,
        ed_left,
        ed_top,
        ed_right,
        ed_bottom,
        ed_corner_w,
        ed_corner_h,
        cmb_mode,
        cmb_pause_hk,
        cmb_bri_backend,
        ed_vol_hz,
        ed_bri_hz,
        chk_bri_dxva2,
        chk_auto_fb,
        chk_fullscreen,
        ed_deadzone,
        ed_tap_dur,
        ed_tap_int,
        ed_tap_drift,
        ed_debounce,
        chk_exact_count,
        chk_cancel_multi,
        chk_palm_reject,
        ed_excluded,
        ed_schemes,
    )) = snap
    else {
        return;
    };

    set_sel(
        cmb_act_mod,
        match cfg.app.activation_modifier {
            ActivationModifier::Alt => 0,
            ActivationModifier::Ctrl => 1,
            ActivationModifier::Shift => 2,
            ActivationModifier::None => 3,
        },
    );
    set_chk(chk_sys_osd, cfg.app.use_system_osd);
    set_chk(chk_auto, is_autostart_enabled());
    set_chk(chk_start_en, cfg.app.start_enabled);
    set_chk(chk_osd, cfg.app.show_osd);
    set_chk(chk_notifs, cfg.app.show_notifications);

    set_chk(chk_vol_en, cfg.volume.enabled);
    set_sel(cmb_vol_edge, edge_to_idx(cfg.volume.edge));
    set_sel(cmb_vol_axis, axis_to_idx(cfg.volume.axis));
    set_chk(chk_vol_inv, !cfg.volume.up_increases);
    set_txt(
        ed_vol_sens,
        &format!("{:.0}", cfg.volume.percent_per_pad_ratio),
    );
    set_txt(ed_vol_min, &cfg.volume.minimum_percent.to_string());
    set_txt(ed_vol_max, &cfg.volume.maximum_percent.to_string());
    set_txt(ed_vol_hz, &cfg.volume.update_hz.to_string());

    set_chk(chk_bri_en, cfg.brightness.enabled);
    set_sel(cmb_bri_edge, edge_to_idx(cfg.brightness.edge));
    set_sel(cmb_bri_axis, axis_to_idx(cfg.brightness.axis));
    set_chk(chk_bri_inv, !cfg.brightness.right_increases);
    set_txt(
        ed_bri_sens,
        &format!("{:.0}", cfg.brightness.percent_per_pad_ratio),
    );
    set_txt(ed_bri_min, &cfg.brightness.minimum_percent.to_string());
    set_txt(ed_bri_max, &cfg.brightness.maximum_percent.to_string());
    set_txt(ed_bri_hz, &cfg.brightness.update_hz.to_string());
    set_sel(
        cmb_bri_backend,
        usize::from(cfg.brightness.backend == BrightnessBackendKind::Disabled),
    );
    set_chk(chk_bri_dxva2, cfg.brightness.allow_dxva2_external);

    set_sel(
        cmb_left_act,
        edge_action_to_idx(cfg.extra_edges.left_action),
    );
    set_chk(chk_left_inv, cfg.extra_edges.left_invert);
    set_sel(cmb_top_act, edge_action_to_idx(cfg.extra_edges.top_action));
    set_chk(chk_top_inv, cfg.extra_edges.top_invert);
    set_sel(
        cmb_bottom_act,
        edge_action_to_idx(cfg.extra_edges.bottom_action),
    );
    set_chk(chk_bottom_inv, cfg.extra_edges.bottom_invert);
    set_txt(
        ed_step_ratio,
        &format!("{:.1}", cfg.extra_edges.step_ratio * 100.0),
    );

    set_txt(
        ed_left,
        &format!("{:.0}", cfg.zones.left_edge_ratio * 100.0),
    );
    set_txt(ed_top, &format!("{:.0}", cfg.zones.top_edge_ratio * 100.0));
    set_txt(
        ed_right,
        &format!("{:.0}", cfg.zones.right_edge_ratio * 100.0),
    );
    set_txt(
        ed_bottom,
        &format!("{:.0}", cfg.zones.bottom_edge_ratio * 100.0),
    );
    set_txt(
        ed_corner_w,
        &format!("{:.0}", cfg.zones.corner_width_ratio * 100.0),
    );
    set_txt(
        ed_corner_h,
        &format!("{:.0}", cfg.zones.corner_height_ratio * 100.0),
    );

    set_sel(
        cmb_mode,
        match cfg.app.input_mode {
            InputMode::PtpPreferred => 0,
            InputMode::PtpRawInput => 1,
            InputMode::PtpWmPointer => 2,
            InputMode::ScreenEdgeFallback => 3,
            InputMode::Disabled => 4,
        },
    );
    set_sel(
        cmb_pause_hk,
        match cfg.app.pause_hotkey {
            PauseHotkey::None => 0,
            PauseHotkey::CtrlAltP => 1,
            PauseHotkey::CtrlAltShiftE => 2,
        },
    );
    set_chk(chk_auto_fb, cfg.app.allow_screen_edge_auto_fallback);
    set_chk(chk_fullscreen, cfg.app.pause_in_fullscreen);
    set_txt(
        ed_deadzone,
        &format!("{:.1}", cfg.recognition.drag_deadzone_ratio * 100.0),
    );
    set_txt(ed_tap_dur, &cfg.recognition.tap_max_duration_ms.to_string());
    set_txt(ed_tap_int, &cfg.recognition.tap_interval_ms.to_string());
    set_txt(
        ed_tap_drift,
        &format!("{:.1}", cfg.recognition.tap_max_drift_ratio * 100.0),
    );
    set_txt(ed_debounce, &cfg.recognition.action_debounce_ms.to_string());
    set_chk(chk_exact_count, cfg.recognition.corner_action_exact_count);
    set_chk(
        chk_cancel_multi,
        cfg.recognition.cancel_on_contact_count_change,
    );
    set_chk(chk_palm_reject, cfg.recognition.require_confident_contacts);
    set_txt(ed_excluded, &cfg.app.excluded_apps.join("\r\n"));
    set_txt(ed_schemes, &cfg.recognition.allowed_url_schemes.join(", "));

    refresh_slots_listbox_unlocked();
    load_slot_into_editor_unlocked(slot);
    refresh_live_status_from_external();
    let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
}

fn refresh_preview_unlocked() {
    let parse_pct = |h: HWND, fb: f32| -> f32 {
        get_txt(h)
            .trim()
            .parse::<f32>()
            .map(|v| (v / 100.0).clamp(0.03, 0.35))
            .unwrap_or(fb)
    };
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            ui.hwnd,
            ui.active_page,
            ui.ed_left,
            ui.ed_top,
            ui.ed_right,
            ui.ed_bottom,
            ui.ed_corner_w,
            ui.ed_corner_h,
            ui.chk_vol_en,
            ui.chk_bri_en,
            ui.cmb_vol_edge,
            ui.cmb_bri_edge,
            ui.cmb_left_act,
            ui.cmb_top_act,
            ui.cmb_bottom_act,
            ui.prev_left,
            ui.prev_top,
            ui.prev_right,
            ui.prev_bottom,
            ui.prev_cw,
            ui.prev_ch,
        ))
    });
    let Some((
        hwnd,
        page,
        el,
        et,
        er,
        eb,
        ecw,
        ech,
        cv,
        cb,
        cve,
        cbe,
        cla,
        cta,
        cba,
        fl,
        ft,
        fr,
        fb,
        fcw,
        fch,
    )) = snap
    else {
        return;
    };
    let (pl, pt, pr, pb) = (
        parse_pct(el, fl),
        parse_pct(et, ft),
        parse_pct(er, fr),
        parse_pct(eb, fb),
    );
    let (pcw, pch) = (parse_pct(ecw, fcw).max(0.06), parse_pct(ech, fch).max(0.06));
    let (ve, be) = (get_chk(cv), get_chk(cb));
    let (vedge, bedge) = (idx_to_edge(get_sel(cve)), idx_to_edge(get_sel(cbe)));
    let (la, ta, ba) = (
        idx_to_edge_action(get_sel(cla)),
        idx_to_edge_action(get_sel(cta)),
        idx_to_edge_action(get_sel(cba)),
    );
    APP_UI.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ui) = g.as_mut() {
                ui.prev_left = pl;
                ui.prev_top = pt;
                ui.prev_right = pr;
                ui.prev_bottom = pb;
                ui.prev_cw = pcw;
                ui.prev_ch = pch;
                ui.prev_vol_en = ve;
                ui.prev_bri_en = be;
                ui.prev_vol_edge = vedge;
                ui.prev_bri_edge = bedge;
                ui.prev_left_act = la;
                ui.prev_top_act = ta;
                ui.prev_bottom_act = ba;
            }
        }
    });
    if page == 0 || page == 3 {
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

fn save_all_unlocked() {
    if let Err(e) = commit_current_slot_to_draft_unlocked() {
        set_status_unlocked(&format!("Corner shortcut error: {e}"), 2);
        return;
    }
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            Arc::clone(&ui.controller),
            ui.callbacks.clone(),
            ui.draft_cfg.clone(),
            ui.cmb_act_mod,
            ui.chk_system_osd,
            ui.chk_autostart,
            ui.chk_start_enabled,
            ui.chk_show_osd,
            ui.chk_show_notifs,
            ui.chk_vol_en,
            ui.cmb_vol_edge,
            ui.cmb_vol_axis,
            ui.chk_vol_inv,
            ui.ed_vol_sens,
            ui.ed_vol_min,
            ui.ed_vol_max,
            ui.ed_vol_hz,
            ui.chk_bri_en,
            ui.cmb_bri_edge,
            ui.cmb_bri_axis,
            ui.chk_bri_inv,
            ui.ed_bri_sens,
            ui.ed_bri_min,
            ui.ed_bri_max,
            ui.ed_bri_hz,
            ui.cmb_bri_backend,
            ui.chk_bri_dxva2,
            ui.cmb_left_act,
            ui.chk_left_inv,
            ui.cmb_top_act,
            ui.chk_top_inv,
            ui.cmb_bottom_act,
            ui.chk_bottom_inv,
            ui.ed_step_ratio,
            ui.ed_left,
            ui.ed_top,
            ui.ed_right,
            ui.ed_bottom,
            ui.ed_corner_w,
            ui.ed_corner_h,
            ui.cmb_mode,
            ui.cmb_pause_hk,
            ui.chk_auto_fb,
            ui.chk_fullscreen,
            ui.ed_deadzone,
            ui.ed_tap_dur,
            ui.ed_tap_int,
            ui.ed_tap_drift,
            ui.ed_debounce,
            ui.chk_exact_count,
            ui.chk_cancel_multi,
            ui.chk_palm_reject,
            ui.ed_excluded,
            ui.ed_schemes,
        ))
    });
    let Some((
        ctrl,
        cbs,
        mut cfg,
        cmb_act_mod,
        chk_sys_osd,
        chk_auto,
        chk_start_en,
        chk_osd,
        chk_notifs,
        chk_vol_en,
        cmb_vol_edge,
        cmb_vol_axis,
        chk_vol_inv,
        ed_vol_sens,
        ed_vol_min,
        ed_vol_max,
        ed_vol_hz,
        chk_bri_en,
        cmb_bri_edge,
        cmb_bri_axis,
        chk_bri_inv,
        ed_bri_sens,
        ed_bri_min,
        ed_bri_max,
        ed_bri_hz,
        cmb_bri_backend,
        chk_bri_dxva2,
        cmb_left_act,
        chk_left_inv,
        cmb_top_act,
        chk_top_inv,
        cmb_bottom_act,
        chk_bottom_inv,
        ed_step_ratio,
        ed_left,
        ed_top,
        ed_right,
        ed_bottom,
        ed_corner_w,
        ed_corner_h,
        cmb_mode,
        cmb_pause_hk,
        chk_auto_fb,
        chk_fullscreen,
        ed_deadzone,
        ed_tap_dur,
        ed_tap_int,
        ed_tap_drift,
        ed_debounce,
        chk_exact_count,
        chk_cancel_multi,
        chk_palm_reject,
        ed_excluded,
        ed_schemes,
    )) = snap
    else {
        return;
    };

    let pf = |h: HWND, name: &str| {
        get_txt(h)
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("Enter a valid number for {name}."))
    };
    let pu8 = |h: HWND, name: &str| {
        get_txt(h)
            .trim()
            .parse::<u8>()
            .map_err(|_| format!("Enter 0–100 for {name}."))
    };
    let pu32 = |h: HWND, name: &str| {
        get_txt(h)
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("Enter a whole number for {name}."))
    };
    let pu64 = |h: HWND, name: &str| {
        get_txt(h)
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("Enter a whole number for {name}."))
    };

    let res = (|| -> Result<(), String> {
        cfg.app.activation_modifier = match get_sel(cmb_act_mod) {
            1 => ActivationModifier::Ctrl,
            2 => ActivationModifier::Shift,
            3 => ActivationModifier::None,
            _ => ActivationModifier::Alt,
        };
        cfg.app.use_system_osd = get_chk(chk_sys_osd);
        cfg.app.start_with_windows = get_chk(chk_auto);
        cfg.app.start_enabled = get_chk(chk_start_en);
        cfg.app.show_osd = get_chk(chk_osd);
        cfg.app.show_notifications = get_chk(chk_notifs);
        cfg.app.pause_in_fullscreen = get_chk(chk_fullscreen);
        cfg.app.allow_screen_edge_auto_fallback = get_chk(chk_auto_fb);
        cfg.app.input_mode = match get_sel(cmb_mode) {
            1 => InputMode::PtpRawInput,
            2 => InputMode::PtpWmPointer,
            3 => InputMode::ScreenEdgeFallback,
            4 => InputMode::Disabled,
            _ => InputMode::PtpPreferred,
        };
        cfg.app.pause_hotkey = match get_sel(cmb_pause_hk) {
            1 => PauseHotkey::CtrlAltP,
            2 => PauseHotkey::CtrlAltShiftE,
            _ => PauseHotkey::None,
        };
        cfg.app.excluded_apps = get_txt(ed_excluded)
            .split([',', ';', '\n', '\r'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        cfg.volume.enabled = get_chk(chk_vol_en);
        cfg.volume.edge = idx_to_edge(get_sel(cmb_vol_edge));
        cfg.volume.axis = idx_to_axis(get_sel(cmb_vol_axis));
        cfg.volume.up_increases = !get_chk(chk_vol_inv);
        cfg.volume.percent_per_pad_ratio = pf(ed_vol_sens, "Volume speed")?;
        cfg.volume.minimum_percent = pu8(ed_vol_min, "Volume Min %")?;
        cfg.volume.maximum_percent = pu8(ed_vol_max, "Volume Max %")?;
        cfg.volume.update_hz = pu32(ed_vol_hz, "Volume Hz")?;

        cfg.brightness.enabled = get_chk(chk_bri_en);
        cfg.brightness.edge = idx_to_edge(get_sel(cmb_bri_edge));
        cfg.brightness.axis = idx_to_axis(get_sel(cmb_bri_axis));
        cfg.brightness.right_increases = !get_chk(chk_bri_inv);
        cfg.brightness.percent_per_pad_ratio = pf(ed_bri_sens, "Brightness speed")?;
        cfg.brightness.minimum_percent = pu8(ed_bri_min, "Brightness Min %")?;
        cfg.brightness.maximum_percent = pu8(ed_bri_max, "Brightness Max %")?;
        cfg.brightness.update_hz = pu32(ed_bri_hz, "Brightness Hz")?;
        cfg.brightness.backend = if get_sel(cmb_bri_backend) == 1 {
            BrightnessBackendKind::Disabled
        } else {
            BrightnessBackendKind::WmiInternalFirst
        };
        cfg.brightness.allow_dxva2_external = get_chk(chk_bri_dxva2);

        cfg.extra_edges.left_action = idx_to_edge_action(get_sel(cmb_left_act));
        cfg.extra_edges.left_invert = get_chk(chk_left_inv);
        cfg.extra_edges.top_action = idx_to_edge_action(get_sel(cmb_top_act));
        cfg.extra_edges.top_invert = get_chk(chk_top_inv);
        cfg.extra_edges.bottom_action = idx_to_edge_action(get_sel(cmb_bottom_act));
        cfg.extra_edges.bottom_invert = get_chk(chk_bottom_inv);
        cfg.extra_edges.step_ratio = pf(ed_step_ratio, "Step size %")? / 100.0;

        cfg.zones.left_edge_ratio = pf(ed_left, "Left edge %")? / 100.0;
        cfg.zones.top_edge_ratio = pf(ed_top, "Top edge %")? / 100.0;
        cfg.zones.right_edge_ratio = pf(ed_right, "Right edge %")? / 100.0;
        cfg.zones.bottom_edge_ratio = pf(ed_bottom, "Bottom edge %")? / 100.0;
        cfg.zones.corner_width_ratio = pf(ed_corner_w, "Corner width %")? / 100.0;
        cfg.zones.corner_height_ratio = pf(ed_corner_h, "Corner height %")? / 100.0;

        cfg.recognition.drag_deadzone_ratio = pf(ed_deadzone, "Deadzone %")? / 100.0;
        cfg.recognition.tap_max_duration_ms = pu64(ed_tap_dur, "Tap ms")?;
        cfg.recognition.tap_interval_ms = pu64(ed_tap_int, "Gap ms")?;
        cfg.recognition.tap_max_drift_ratio = pf(ed_tap_drift, "Drift %")? / 100.0;
        cfg.recognition.action_debounce_ms = pu64(ed_debounce, "Debounce ms")?;
        cfg.recognition.corner_action_exact_count = get_chk(chk_exact_count);
        cfg.recognition.cancel_on_contact_count_change = get_chk(chk_cancel_multi);
        cfg.recognition.require_confident_contacts = get_chk(chk_palm_reject);
        cfg.recognition.allowed_url_schemes = get_txt(ed_schemes)
            .split([',', ';', '\n', '\r'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        if let Some(first) = cfg.validate().first() {
            return Err(format!("{}: {}", first.key, first.message));
        }
        ctrl.save_and_reload_config(cfg.clone())?;
        if let Ok(exe) = std::env::current_exe() {
            set_autostart_enabled(cfg.app.start_with_windows, &exe)?;
        }
        Ok(())
    })();

    match res {
        Ok(()) => {
            populate_all_fields_unlocked(&cfg);
            (cbs.on_saved)();
            set_status_unlocked("Saved! Your new settings are active.", 1);
        }
        Err(e) => set_status_unlocked(&e, 2),
    }
}

fn edge_effective_color(ui: &AppUiState, edge: Edge) -> (COLORREF, &'static str) {
    let extra = match edge {
        Edge::Left => ui.prev_left_act,
        Edge::Top => ui.prev_top_act,
        Edge::Bottom => ui.prev_bottom_act,
        _ => EdgeAction::None,
    };
    if extra != EdgeAction::None {
        let lbl = match extra {
            EdgeAction::Volume => "Vol",
            EdgeAction::Brightness => "Bright",
            EdgeAction::ScrollVertical | EdgeAction::ScrollHorizontal => "Scroll",
            EdgeAction::TabSwitch => "Tabs",
            EdgeAction::MediaSeek => "Seek",
            EdgeAction::None => "",
        };
        return (edge_action_color(extra), lbl);
    }
    if ui.prev_vol_en && ui.prev_vol_edge == edge {
        return (COL_VOL_FILL, "Vol");
    }
    if ui.prev_bri_en && ui.prev_bri_edge == edge {
        return (COL_BRI_FILL, "Bright");
    }
    (COL_DISABLED_STRIP, "")
}

fn draw_zone_map(hdc: HDC, ui: &AppUiState, x96: i32, y96: i32, w96: i32, h96: i32) {
    let d = ui.dpi;
    let (px, py, pw, ph, pr) = (
        scale_dpi(x96, d),
        scale_dpi(y96, d),
        scale_dpi(w96, d),
        scale_dpi(h96, d),
        scale_dpi(12, d),
    );
    unsafe {
        let br_pad = CreateSolidBrush(COL_PAD_BG);
        let pen_b = CreatePen(PS_SOLID, scale_dpi(2, d).max(1), COL_ACCENT_TEAL);
        let old_b = SelectObject(hdc, HGDIOBJ(br_pad.0));
        let old_p = SelectObject(hdc, HGDIOBJ(pen_b.0));
        let _ = RoundRect(hdc, px, py, px + pw, py + ph, pr, pr);

        let pad_in = scale_dpi(4, d);
        let cw = ((pw as f32) * ui.prev_cw) as i32;
        let ch = ((ph as f32) * ui.prev_ch) as i32;
        let lw = ((pw as f32) * ui.prev_left) as i32;
        let tw = ((ph as f32) * ui.prev_top) as i32;
        let rw = ((pw as f32) * ui.prev_right) as i32;
        let bh = ((ph as f32) * ui.prev_bottom) as i32;

        let strips = [
            (
                Edge::Left,
                RECT {
                    left: px + pad_in,
                    top: py + ch + pad_in,
                    right: px + lw,
                    bottom: py + ph - ch - pad_in,
                },
            ),
            (
                Edge::Top,
                RECT {
                    left: px + cw + pad_in,
                    top: py + pad_in,
                    right: px + pw - cw - pad_in,
                    bottom: py + tw,
                },
            ),
            (
                Edge::Right,
                RECT {
                    left: px + pw - rw,
                    top: py + ch + pad_in,
                    right: px + pw - pad_in,
                    bottom: py + ph - ch - pad_in,
                },
            ),
            (
                Edge::Bottom,
                RECT {
                    left: px + cw + pad_in,
                    top: py + ph - bh,
                    right: px + pw - cw - pad_in,
                    bottom: py + ph - pad_in,
                },
            ),
        ];

        let old_f = SelectObject(hdc, HGDIOBJ(ui.font_small.0));
        let zone_r = scale_dpi(8, d);
        SetBkMode(hdc, TRANSPARENT);
        for (edge, rc) in strips {
            if rc.right <= rc.left || rc.bottom <= rc.top {
                continue;
            }
            let (col, lbl) = edge_effective_color(ui, edge);
            if !lbl.is_empty() || edge == Edge::Right || edge == Edge::Bottom {
                let br = CreateSolidBrush(col);
                let pn = CreatePen(PS_SOLID, 1, col);
                let ob_z = SelectObject(hdc, HGDIOBJ(br.0));
                let op_z = SelectObject(hdc, HGDIOBJ(pn.0));
                let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, zone_r, zone_r);
                SelectObject(hdc, ob_z);
                SelectObject(hdc, op_z);
                let _ = DeleteObject(HGDIOBJ(br.0));
                let _ = DeleteObject(HGDIOBJ(pn.0));
                if !lbl.is_empty()
                    && (rc.right - rc.left) >= scale_dpi(22, d)
                    && (rc.bottom - rc.top) >= scale_dpi(14, d)
                {
                    SetTextColor(hdc, COL_HEADER_BG);
                    let mut tr = rc;
                    let mut s = draw_w(lbl);
                    let _ = DrawTextW(
                        hdc,
                        &mut s,
                        &mut tr,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
        }

        let br_cor = CreateSolidBrush(COL_CORNER_FILL);
        let pn_cor = CreatePen(PS_SOLID, 1, COL_CORNER_FILL);
        let ob_c = SelectObject(hdc, HGDIOBJ(br_cor.0));
        let op_c = SelectObject(hdc, HGDIOBJ(pn_cor.0));
        for (c_lbl, cr) in [
            (
                "TL",
                RECT {
                    left: px + pad_in,
                    top: py + pad_in,
                    right: px + cw,
                    bottom: py + ch,
                },
            ),
            (
                "TR",
                RECT {
                    left: px + pw - cw,
                    top: py + pad_in,
                    right: px + pw - pad_in,
                    bottom: py + ch,
                },
            ),
            (
                "BL",
                RECT {
                    left: px + pad_in,
                    top: py + ph - ch,
                    right: px + cw,
                    bottom: py + ph - pad_in,
                },
            ),
            (
                "BR",
                RECT {
                    left: px + pw - cw,
                    top: py + ph - ch,
                    right: px + pw - pad_in,
                    bottom: py + ph - pad_in,
                },
            ),
        ] {
            if cr.right > cr.left && cr.bottom > cr.top {
                let _ = RoundRect(hdc, cr.left, cr.top, cr.right, cr.bottom, zone_r, zone_r);
                if (cr.right - cr.left) >= scale_dpi(22, d)
                    && (cr.bottom - cr.top) >= scale_dpi(16, d)
                {
                    SetTextColor(hdc, COL_HEADER_BG);
                    let mut tr = cr;
                    let mut s = draw_w(c_lbl);
                    let _ = DrawTextW(
                        hdc,
                        &mut s,
                        &mut tr,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
        }
        SelectObject(hdc, ob_c);
        SelectObject(hdc, op_c);
        let _ = DeleteObject(HGDIOBJ(br_cor.0));
        let _ = DeleteObject(HGDIOBJ(pn_cor.0));

        SetTextColor(hdc, COL_TEXT_LIGHT);
        let mut center_rc = RECT {
            left: px + lw.max(cw),
            top: py + tw.max(ch),
            right: px + pw - rw.max(cw),
            bottom: py + ph - bh.max(ch),
        };
        if center_rc.right > center_rc.left && center_rc.bottom > center_rc.top {
            let mut txt = draw_w("Normal Touchpad");
            let _ = DrawTextW(
                hdc,
                &mut txt,
                &mut center_rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
        SelectObject(hdc, old_f);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(br_pad.0));
        let _ = DeleteObject(HGDIOBJ(pen_b.0));
    }
}

fn draw_nav_icon(hdc: HDC, idx: usize, x: i32, y: i32, d: u32, col: COLORREF) {
    let s = |v: i32| scale_dpi(v, d);
    let pen_w = s(1).max(1);
    unsafe {
        let pen = CreatePen(PS_SOLID, pen_w, col);
        let null_br = CreateSolidBrush(COL_SIDEBAR_BG);
        let op = SelectObject(hdc, HGDIOBJ(pen.0));
        let ob = SelectObject(hdc, HGDIOBJ(null_br.0));
        match idx {
            // Home icon
            0 => {
                let roof = [
                    POINT {
                        x: x + s(1),
                        y: y + s(7),
                    },
                    POINT {
                        x: x + s(7),
                        y: y + s(2),
                    },
                    POINT {
                        x: x + s(13),
                        y: y + s(7),
                    },
                ];
                let _ = Polyline(hdc, &roof);
                let base = [
                    POINT {
                        x: x + s(3),
                        y: y + s(6),
                    },
                    POINT {
                        x: x + s(3),
                        y: y + s(12),
                    },
                    POINT {
                        x: x + s(11),
                        y: y + s(12),
                    },
                    POINT {
                        x: x + s(11),
                        y: y + s(6),
                    },
                ];
                let _ = Polyline(hdc, &base);
            }
            // Sliders icon
            1 => {
                for (row_y, knob_x) in [(3, 5), (7, 10), (11, 6)] {
                    let line = [
                        POINT {
                            x: x + s(1),
                            y: y + s(row_y),
                        },
                        POINT {
                            x: x + s(13),
                            y: y + s(row_y),
                        },
                    ];
                    let _ = Polyline(hdc, &line);
                    let _ = Ellipse(
                        hdc,
                        x + s(knob_x - 2),
                        y + s(row_y - 2),
                        x + s(knob_x + 2),
                        y + s(row_y + 2),
                    );
                }
            }
            // Corners icon (4 crisp corner brackets)
            2 => {
                let tl = [
                    POINT {
                        x: x + s(1),
                        y: y + s(5),
                    },
                    POINT {
                        x: x + s(1),
                        y: y + s(2),
                    },
                    POINT {
                        x: x + s(5),
                        y: y + s(2),
                    },
                ];
                let tr = [
                    POINT {
                        x: x + s(9),
                        y: y + s(2),
                    },
                    POINT {
                        x: x + s(13),
                        y: y + s(2),
                    },
                    POINT {
                        x: x + s(13),
                        y: y + s(5),
                    },
                ];
                let bl = [
                    POINT {
                        x: x + s(1),
                        y: y + s(9),
                    },
                    POINT {
                        x: x + s(1),
                        y: y + s(12),
                    },
                    POINT {
                        x: x + s(5),
                        y: y + s(12),
                    },
                ];
                let br = [
                    POINT {
                        x: x + s(9),
                        y: y + s(12),
                    },
                    POINT {
                        x: x + s(13),
                        y: y + s(12),
                    },
                    POINT {
                        x: x + s(13),
                        y: y + s(9),
                    },
                ];
                let _ = Polyline(hdc, &tl);
                let _ = Polyline(hdc, &tr);
                let _ = Polyline(hdc, &bl);
                let _ = Polyline(hdc, &br);
            }
            // Zones icon (rounded touchpad outline)
            3 => {
                let _ = RoundRect(hdc, x + s(1), y + s(2), x + s(13), y + s(12), s(3), s(3));
                let mid = [
                    POINT {
                        x: x + s(4),
                        y: y + s(10),
                    },
                    POINT {
                        x: x + s(10),
                        y: y + s(10),
                    },
                ];
                let _ = Polyline(hdc, &mid);
            }
            // Advanced icon (gear-ring)
            _ => {
                let _ = Ellipse(hdc, x + s(2), y + s(2), x + s(12), y + s(12));
                let _ = Ellipse(hdc, x + s(5), y + s(5), x + s(9), y + s(9));
            }
        }
        SelectObject(hdc, op);
        SelectObject(hdc, ob);
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let _ = DeleteObject(HGDIOBJ(null_br.0));
    }
}

fn badge_rect(client: &RECT, d: u32) -> RECT {
    let bx2 = client.right - scale_dpi(24, d);
    RECT {
        left: bx2 - scale_dpi(84, d),
        top: scale_dpi(20, d),
        right: bx2,
        bottom: scale_dpi(46, d),
    }
}

fn hit_test_badge(x: i32, y: i32, client: &RECT, d: u32) -> bool {
    let r = badge_rect(client, d);
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn draw_modern_button(ui: &AppUiState, dis: &DRAWITEMSTRUCT) {
    let d = ui.dpi;
    let id = dis.CtlID as usize;
    let rc = dis.rcItem;
    let pressed = (dis.itemState.0 & ODS_SELECTED.0) != 0;
    let focused = (dis.itemState.0 & ODS_FOCUS.0) != 0;
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(ui.hwnd, &mut client) };
    let mut btn_rc = RECT::default();
    let _ = unsafe { GetWindowRect(dis.hwndItem, &mut btn_rc) };
    let mut pt = POINT {
        x: btn_rc.left,
        y: btn_rc.top,
    };
    let _ = unsafe { ScreenToClient(ui.hwnd, &mut pt) };
    let ftr_y = (client.bottom - scale_dpi(WIN_H - FOOTER_Y, d)).max(scale_dpi(HDR_H, d));
    let outer_bg = if pt.y >= ftr_y {
        ui.br_footer
    } else {
        ui.br_card
    };

    let (fill_col, border_col, text_col, use_bold) = if id == ID_BTN_SAVE {
        (
            if pressed {
                COL_BTN_PRIMARY_PRESS
            } else {
                COL_BTN_PRIMARY
            },
            if pressed {
                COL_BTN_PRIMARY_PRESS
            } else {
                COL_BTN_PRIMARY
            },
            COL_TEXT_LIGHT,
            true,
        )
    } else if id == ID_BTN_UNINSTALL_APP {
        (
            if pressed {
                COL_BTN_DANGER_PRESS
            } else {
                COL_BTN_DANGER_BG
            },
            COL_BTN_DANGER_BORDER,
            COL_STATUS_ERR,
            false,
        )
    } else {
        (
            if pressed {
                COL_BTN_SEC_PRESS
            } else {
                COL_CARD_BG
            },
            if focused {
                COL_ACCENT_TEAL
            } else {
                COL_BTN_SEC_BORDER
            },
            COL_TEXT_DARK,
            false,
        )
    };

    let hdc = dis.hDC;
    unsafe {
        FillRect(hdc, &rc, outer_bg);
        let br = CreateSolidBrush(fill_col);
        let pen = CreatePen(PS_SOLID, scale_dpi(1, d).max(1), border_col);
        let ob = SelectObject(hdc, HGDIOBJ(br.0));
        let op = SelectObject(hdc, HGDIOBJ(pen.0));
        let r = scale_dpi(7, d);
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, r, r);
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(HGDIOBJ(br.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));

        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, text_col);
        let of = SelectObject(
            hdc,
            HGDIOBJ(if use_bold {
                ui.font_bold.0
            } else {
                ui.font_reg.0
            }),
        );
        let txt = get_txt(dis.hwndItem);
        let mut tw = draw_w(&txt);
        let mut tr = rc;
        if pressed {
            tr.top += scale_dpi(1, d);
            tr.bottom += scale_dpi(1, d);
        }
        let _ = DrawTextW(
            hdc,
            &mut tw,
            &mut tr,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, of);
    }
}

fn paint_window(ui: &AppUiState, hdc: HDC, client: &RECT) {
    let d = ui.dpi;
    let (_, _, ox_px, oy_px) = content_offsets(client, d);
    let ftr_y = (client.bottom - scale_dpi(WIN_H - FOOTER_Y, d)).max(scale_dpi(HDR_H + 100, d));
    let cx = |px96: i32| scale_dpi(px96, d) + ox_px;
    let cy = |py96: i32| scale_dpi(py96, d) + oy_px;
    let card = |x: i32, y: i32, w: i32, h: i32| unsafe {
        let r = scale_dpi(14, d);
        let sh_off = scale_dpi(2, d).max(1);
        let pen_sh = CreatePen(PS_SOLID, 1, COL_CARD_SHADOW);
        let br_sh = CreateSolidBrush(COL_CARD_SHADOW);
        let ops = SelectObject(hdc, HGDIOBJ(pen_sh.0));
        let obs = SelectObject(hdc, HGDIOBJ(br_sh.0));
        let _ = RoundRect(
            hdc,
            cx(x),
            cy(y) + sh_off,
            cx(x) + scale_dpi(w, d),
            cy(y) + scale_dpi(h, d) + sh_off,
            r,
            r,
        );
        SelectObject(hdc, obs);
        SelectObject(hdc, ops);
        let _ = DeleteObject(HGDIOBJ(pen_sh.0));
        let _ = DeleteObject(HGDIOBJ(br_sh.0));

        let pen = CreatePen(PS_SOLID, 1, COL_CARD_BORDER);
        let op = SelectObject(hdc, HGDIOBJ(pen.0));
        let ob = SelectObject(hdc, HGDIOBJ(ui.br_card.0));
        let _ = RoundRect(
            hdc,
            cx(x),
            cy(y),
            cx(x) + scale_dpi(w, d),
            cy(y) + scale_dpi(h, d),
            r,
            r,
        );
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    };

    unsafe {
        FillRect(hdc, client, ui.br_canvas);
        let hdr_h = scale_dpi(HDR_H, d);
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: 0,
                right: client.right,
                bottom: hdr_h,
            },
            ui.br_header,
        );
        let br_acc = CreateSolidBrush(COL_ACCENT_TEAL);
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: hdr_h,
                right: client.right,
                bottom: hdr_h + scale_dpi(3, d),
            },
            br_acc,
        );

        let (badge_col, badge_txt) = match ui.badge_state {
            2 => (
                if ui.hover_badge {
                    COL_BADGE_OFF_HOVER
                } else {
                    COL_STATUS_ERR
                },
                "OFF",
            ),
            1 => (
                if ui.hover_badge {
                    COL_BADGE_PAUSED_HOVER
                } else {
                    COL_STATUS_WARN
                },
                "PAUSED",
            ),
            _ => (
                if ui.hover_badge {
                    COL_BADGE_ON_HOVER
                } else {
                    COL_CORNER_FILL
                },
                "ON",
            ),
        };
        let br_badge = CreateSolidBrush(badge_col);
        let pen_badge = CreatePen(PS_SOLID, 1, badge_col);
        let ob = SelectObject(hdc, HGDIOBJ(br_badge.0));
        let op = SelectObject(hdc, HGDIOBJ(pen_badge.0));
        let mut b_rc = badge_rect(client, d);
        let _ = RoundRect(
            hdc,
            b_rc.left,
            b_rc.top,
            b_rc.right,
            b_rc.bottom,
            scale_dpi(13, d),
            scale_dpi(13, d),
        );
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(HGDIOBJ(br_badge.0));
        let _ = DeleteObject(HGDIOBJ(pen_badge.0));

        SetBkMode(hdc, TRANSPARENT);
        let of = SelectObject(hdc, HGDIOBJ(ui.font_bold.0));
        SetTextColor(
            hdc,
            if ui.badge_state == 1 {
                COL_HEADER_BG
            } else {
                COL_TEXT_LIGHT
            },
        );
        let mut bt = draw_w(badge_txt);
        let _ = DrawTextW(
            hdc,
            &mut bt,
            &mut b_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let sb_w = scale_dpi(SIDEBAR_W, d);
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: hdr_h + scale_dpi(3, d),
                right: sb_w,
                bottom: ftr_y,
            },
            ui.br_sidebar,
        );

        // Smooth sliding active-tab highlight & teal indicator pill.
        let ay1 = scale_dpi(ui.nav_anim_y.round() as i32, d);
        let ay2 = ay1 + scale_dpi(NAV_H, d);
        let act_rc = RECT {
            left: scale_dpi(10, d),
            top: ay1,
            right: sb_w - scale_dpi(10, d),
            bottom: ay2,
        };
        let bi_act = CreateSolidBrush(COL_SIDEBAR_ACTIVE);
        let pi_act = CreatePen(PS_SOLID, 1, COL_SIDEBAR_ACTIVE);
        let o1a = SelectObject(hdc, HGDIOBJ(bi_act.0));
        let o2a = SelectObject(hdc, HGDIOBJ(pi_act.0));
        let _ = RoundRect(
            hdc,
            act_rc.left,
            act_rc.top,
            act_rc.right,
            act_rc.bottom,
            scale_dpi(8, d),
            scale_dpi(8, d),
        );
        SelectObject(hdc, o1a);
        SelectObject(hdc, o2a);
        let _ = DeleteObject(HGDIOBJ(bi_act.0));
        let _ = DeleteObject(HGDIOBJ(pi_act.0));
        FillRect(
            hdc,
            &RECT {
                left: act_rc.left,
                top: ay1 + scale_dpi(10, d),
                right: act_rc.left + scale_dpi(3, d),
                bottom: ay2 - scale_dpi(10, d),
            },
            br_acc,
        );

        for (idx, lbl) in NAV_LABELS.iter().enumerate() {
            let y1 = scale_dpi(NAV_Y0 + idx as i32 * (NAV_H + NAV_GAP), d);
            let y2 = y1 + scale_dpi(NAV_H, d);
            let irc = RECT {
                left: scale_dpi(10, d),
                top: y1,
                right: sb_w - scale_dpi(10, d),
                bottom: y2,
            };
            let is_active = idx == ui.active_page;
            let is_hover = ui.hover_page == Some(idx) && !is_active;
            if is_hover {
                let bi = CreateSolidBrush(COL_SIDEBAR_HOVER);
                let pi = CreatePen(PS_SOLID, 1, COL_SIDEBAR_HOVER);
                let o1 = SelectObject(hdc, HGDIOBJ(bi.0));
                let o2 = SelectObject(hdc, HGDIOBJ(pi.0));
                let _ = RoundRect(
                    hdc,
                    irc.left,
                    irc.top,
                    irc.right,
                    irc.bottom,
                    scale_dpi(8, d),
                    scale_dpi(8, d),
                );
                SelectObject(hdc, o1);
                SelectObject(hdc, o2);
                let _ = DeleteObject(HGDIOBJ(bi.0));
                let _ = DeleteObject(HGDIOBJ(pi.0));
            }
            let fg = if is_active {
                COL_TEXT_LIGHT
            } else if is_hover {
                COL_TEXT_TEAL_LIGHT
            } else {
                COL_SIDEBAR_MUTED
            };
            draw_nav_icon(
                hdc,
                idx,
                scale_dpi(22, d),
                y1 + (y2 - y1 - scale_dpi(14, d)) / 2,
                d,
                if is_active { COL_ACCENT_TEAL } else { fg },
            );
            SelectObject(
                hdc,
                HGDIOBJ(if is_active {
                    ui.font_bold.0
                } else {
                    ui.font_reg.0
                }),
            );
            SetTextColor(hdc, fg);
            let mut tr = RECT {
                left: scale_dpi(46, d),
                top: y1,
                right: irc.right - scale_dpi(8, d),
                bottom: y2,
            };
            let mut lw = draw_w(lbl);
            let _ = DrawTextW(
                hdc,
                &mut lw,
                &mut tr,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        SelectObject(hdc, HGDIOBJ(ui.font_small.0));
        SetTextColor(hdc, COL_SIDEBAR_MUTED);
        let mut sbf = RECT {
            left: scale_dpi(18, d),
            top: ftr_y - scale_dpi(32, d),
            right: sb_w - scale_dpi(10, d),
            bottom: ftr_y - scale_dpi(12, d),
        };
        let mut sft = draw_w(&format!("v{} · Private", env!("CARGO_PKG_VERSION")));
        let _ = DrawTextW(
            hdc,
            &mut sft,
            &mut sbf,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = DeleteObject(HGDIOBJ(br_acc.0));

        let (ptitle, psub) = PAGE_TITLES[ui.active_page];
        SelectObject(hdc, HGDIOBJ(ui.font_h1.0));
        SetTextColor(hdc, COL_TEXT_DARK);
        let mut pt_rc = RECT {
            left: cx(208),
            top: cy(82),
            right: cx(876),
            bottom: cy(108),
        };
        let mut ptw = draw_w(ptitle);
        let _ = DrawTextW(
            hdc,
            &mut ptw,
            &mut pt_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        SelectObject(hdc, HGDIOBJ(ui.font_small.0));
        SetTextColor(hdc, COL_TEXT_MUTED);
        let mut ps_rc = RECT {
            left: cx(208),
            top: cy(109),
            right: cx(876),
            bottom: cy(128),
        };
        let mut psw = draw_w(psub);
        let _ = DrawTextW(
            hdc,
            &mut psw,
            &mut ps_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let br_div = CreateSolidBrush(COL_CARD_BORDER);
        FillRect(
            hdc,
            &RECT {
                left: cx(208),
                top: cy(132),
                right: cx(876),
                bottom: cy(133),
            },
            br_div,
        );
        let _ = DeleteObject(HGDIOBJ(br_div.0));

        let map_ox = (ox_px as i64 * 96 / d as i64) as i32;
        let map_oy = (oy_px as i64 * 96 / d as i64) as i32;
        match ui.active_page {
            0 => {
                card(208, 144, 336, 228);
                card(560, 144, 316, 228);
                card(208, 388, 668, 172);
                draw_zone_map(hdc, ui, 222 + map_ox, 174 + map_oy, 308, 170);
            }
            1 => {
                card(208, 144, 668, 124);
                card(208, 284, 668, 124);
                card(208, 424, 668, 136);
            }
            2 => {
                card(208, 144, 668, 198);
                card(208, 356, 668, 204);
            }
            3 => {
                card(208, 144, 668, 276);
                card(208, 434, 668, 126);
                draw_zone_map(hdc, ui, 332 + map_ox, 166 + map_oy, 420, 232);
            }
            4 => {
                card(208, 144, 668, 122);
                card(208, 278, 668, 118);
                card(208, 408, 668, 154);
            }
            _ => {}
        }

        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: ftr_y,
                right: client.right,
                bottom: client.bottom,
            },
            ui.br_footer,
        );
        let br_fdiv = CreateSolidBrush(COL_FOOTER_BORDER);
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: ftr_y,
                right: client.right,
                bottom: ftr_y + scale_dpi(1, d).max(1),
            },
            br_fdiv,
        );
        let _ = DeleteObject(HGDIOBJ(br_fdiv.0));
        SelectObject(hdc, of);
    }
}

fn hit_test_nav(x: i32, y: i32, dpi: u32) -> Option<usize> {
    if x < 0 || x >= scale_dpi(SIDEBAR_W, dpi) {
        return None;
    }
    for idx in 0..PAGE_COUNT {
        let y1 = scale_dpi(NAV_Y0 + idx as i32 * (NAV_H + NAV_GAP), dpi);
        let y2 = y1 + scale_dpi(NAV_H, dpi);
        if y >= y1 && y < y2 {
            return Some(idx);
        }
    }
    None
}

unsafe extern "system" fn app_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_GETMINMAXINFO => {
            let dpi = APP_UI
                .with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|u| u.dpi)))
                .unwrap_or_else(|| unsafe { GetDpiForWindow(hwnd) }.max(96));
            let (min_w, min_h) = calc_win_size(WIN_W, WIN_H, WS_OVERLAPPEDWINDOW, dpi);
            unsafe {
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = min_w;
                mmi.ptMinTrackSize.y = min_h;
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if wparam.0 != 1 {
                apply_layout_unlocked(hwnd);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut client = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut client) };
            let w = (client.right - client.left).max(1);
            let h = (client.bottom - client.top).max(1);
            // Offscreen double buffer eliminates flicker during hover, resize, and animations.
            let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
            let mem_bmp = unsafe { CreateCompatibleBitmap(hdc, w, h) };
            if !mem_dc.is_invalid() && !mem_bmp.is_invalid() {
                let old_bmp = unsafe { SelectObject(mem_dc, HGDIOBJ(mem_bmp.0)) };
                APP_UI.with(|c| {
                    if let Ok(g) = c.try_borrow() {
                        if let Some(ui) = g.as_ref() {
                            paint_window(ui, mem_dc, &client);
                        }
                    }
                });
                let _ = unsafe { BitBlt(hdc, 0, 0, w, h, Some(mem_dc), 0, 0, SRCCOPY) };
                unsafe {
                    SelectObject(mem_dc, old_bmp);
                    let _ = DeleteObject(HGDIOBJ(mem_bmp.0));
                    let _ = DeleteDC(mem_dc);
                }
            } else {
                APP_UI.with(|c| {
                    if let Ok(g) = c.try_borrow() {
                        if let Some(ui) = g.as_ref() {
                            paint_window(ui, hdc, &client);
                        }
                    }
                });
            }
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_NAV_ANIM {
                let res = APP_UI.with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    let ui = g.as_mut()?;
                    let target = (NAV_Y0 + ui.active_page as i32 * (NAV_H + NAV_GAP)) as f32;
                    let delta = target - ui.nav_anim_y;
                    let done = delta.abs() < 0.8;
                    if done {
                        ui.nav_anim_y = target;
                    } else {
                        ui.nav_anim_y += delta * 0.36;
                    }
                    Some((ui.dpi, done))
                });
                if let Some((d, done)) = res {
                    let mut client = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut client) };
                    let ftr_y =
                        (client.bottom - scale_dpi(WIN_H - FOOTER_Y, d)).max(scale_dpi(HDR_H, d));
                    let rc = RECT {
                        left: 0,
                        top: scale_dpi(HDR_H, d),
                        right: scale_dpi(SIDEBAR_W, d),
                        bottom: ftr_y,
                    };
                    let _ = unsafe { InvalidateRect(Some(hwnd), Some(&rc), false) };
                    if done {
                        let _ = unsafe { KillTimer(Some(hwnd), TIMER_NAV_ANIM) };
                    }
                }
            }
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let dis = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            APP_UI.with(|c| {
                if let Ok(g) = c.try_borrow() {
                    if let Some(ui) = g.as_ref() {
                        draw_modern_button(ui, dis);
                    }
                }
            });
            LRESULT(1)
        }
        WM_SETCURSOR => {
            let target = HWND(wparam.0 as *mut c_void);
            let mut want_hand = false;
            if target == hwnd {
                let mut pt = POINT::default();
                let mut client = RECT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok()
                    && unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool()
                    && unsafe { GetClientRect(hwnd, &mut client) }.is_ok()
                {
                    let d = APP_UI
                        .with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|u| u.dpi)))
                        .unwrap_or(96);
                    want_hand = hit_test_nav(pt.x, pt.y, d).is_some()
                        || hit_test_badge(pt.x, pt.y, &client, d);
                }
            } else {
                let cid = unsafe { GetDlgCtrlID(target) } as usize;
                want_hand = matches!(
                    cid,
                    ID_BTN_SAVE
                        | ID_BTN_HIDE
                        | ID_BTN_RESET
                        | ID_BTN_BROWSE_APP
                        | ID_BTN_DIAG
                        | ID_BTN_DIAG_DXVA2
                        | ID_BTN_OPEN_TOML
                        | ID_BTN_OPEN_FOLDER
                        | ID_BTN_EXIT_APP
                        | ID_BTN_UNINSTALL_APP
                );
            }
            if want_hand {
                if let Ok(cur) = unsafe { LoadCursorW(None, IDC_HAND) } {
                    unsafe { SetCursor(Some(cur)) };
                    return LRESULT(1);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut client = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut client) };
            let changed = APP_UI.with(|c| {
                let mut g = c.try_borrow_mut().ok()?;
                let ui = g.as_mut()?;
                if !ui.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = unsafe { TrackMouseEvent(&mut tme) };
                    ui.tracking_mouse = true;
                }
                let h_nav = hit_test_nav(x, y, ui.dpi);
                let h_badge = hit_test_badge(x, y, &client, ui.dpi);
                let nav_chg = h_nav != ui.hover_page;
                let badge_chg = h_badge != ui.hover_badge;
                if nav_chg || badge_chg {
                    ui.hover_page = h_nav;
                    ui.hover_badge = h_badge;
                    Some((ui.dpi, nav_chg, badge_chg))
                } else {
                    None
                }
            });
            if let Some((d, nav_chg, badge_chg)) = changed {
                if nav_chg {
                    let ftr_y =
                        (client.bottom - scale_dpi(WIN_H - FOOTER_Y, d)).max(scale_dpi(HDR_H, d));
                    let rc = RECT {
                        left: 0,
                        top: scale_dpi(HDR_H, d),
                        right: scale_dpi(SIDEBAR_W, d),
                        bottom: ftr_y,
                    };
                    let _ = unsafe { InvalidateRect(Some(hwnd), Some(&rc), false) };
                }
                if badge_chg {
                    let brc = badge_rect(&client, d);
                    let _ = unsafe { InvalidateRect(Some(hwnd), Some(&brc), false) };
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let changed = APP_UI.with(|c| {
                let mut g = c.try_borrow_mut().ok()?;
                let ui = g.as_mut()?;
                ui.tracking_mouse = false;
                let had = ui.hover_page.is_some() || ui.hover_badge;
                ui.hover_page = None;
                ui.hover_badge = false;
                if had { Some(ui.dpi) } else { None }
            });
            if let Some(d) = changed {
                let mut client = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut client) };
                let ftr_y =
                    (client.bottom - scale_dpi(WIN_H - FOOTER_Y, d)).max(scale_dpi(HDR_H, d));
                let rc = RECT {
                    left: 0,
                    top: scale_dpi(HDR_H, d),
                    right: scale_dpi(SIDEBAR_W, d),
                    bottom: ftr_y,
                };
                let _ = unsafe { InvalidateRect(Some(hwnd), Some(&rc), false) };
                let brc = badge_rect(&client, d);
                let _ = unsafe { InvalidateRect(Some(hwnd), Some(&brc), false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut client = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut client) };
            let action = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                if hit_test_badge(x, y, &client, ui.dpi) {
                    return Some((
                        None,
                        Some((Arc::clone(&ui.controller), ui.callbacks.clone())),
                    ));
                }
                hit_test_nav(x, y, ui.dpi).map(|p| (Some(p), None))
            });
            match action {
                Some((Some(page), _)) => switch_page_unlocked(page),
                Some((None, Some((ctrl, cbs)))) => {
                    let next = !ctrl.is_enabled();
                    ctrl.set_enabled(next);
                    (cbs.on_saved)();
                    refresh_live_status_from_external();
                    set_status_unlocked(
                        if next {
                            "EdgeTap turned on."
                        } else {
                            "EdgeTap turned off."
                        },
                        u8::from(next),
                    );
                }
                _ => {}
            }
            LRESULT(0)
        }
        m if (WM_SELECT_PAGE..WM_SELECT_PAGE + PAGE_COUNT as u32).contains(&m) => {
            switch_page_unlocked((m - WM_SELECT_PAGE) as usize);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let brush = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                unsafe {
                    SetBkColor(hdc, COL_CARD_BG);
                    SetTextColor(hdc, COL_TEXT_DARK);
                }
                Some(ui.br_card)
            });
            match brush {
                Some(b) => LRESULT(b.0 as isize),
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let ctrl = HWND(lparam.0 as *mut c_void);
            let brush = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                let mut rc = RECT::default();
                let _ = unsafe { GetWindowRect(ctrl, &mut rc) };
                let mut pt = POINT {
                    x: rc.left,
                    y: rc.top,
                };
                let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
                let mut client = RECT::default();
                let _ = unsafe { GetClientRect(hwnd, &mut client) };
                let hdr_h = scale_dpi(HDR_H, ui.dpi);
                let ftr_y = (client.bottom - scale_dpi(WIN_H - FOOTER_Y, ui.dpi)).max(hdr_h);
                if pt.y < hdr_h {
                    unsafe {
                        SetBkColor(hdc, COL_HEADER_BG);
                        SetTextColor(
                            hdc,
                            if ctrl == ui.hdr_sub {
                                COL_TEXT_TEAL_LIGHT
                            } else {
                                COL_TEXT_LIGHT
                            },
                        );
                    }
                    Some(ui.br_header)
                } else if pt.y >= ftr_y {
                    unsafe {
                        SetBkColor(hdc, COL_FOOTER_BG);
                        SetTextColor(
                            hdc,
                            if ctrl == ui.status_lbl {
                                match ui.status_tone {
                                    2 => COL_STATUS_ERR,
                                    1 => COL_STATUS_OK,
                                    _ => COL_TEXT_MUTED,
                                }
                            } else {
                                COL_TEXT_DARK
                            },
                        );
                    }
                    Some(ui.br_footer)
                } else {
                    unsafe {
                        SetBkColor(hdc, COL_CARD_BG);
                        SetTextColor(hdc, COL_TEXT_DARK);
                    }
                    Some(ui.br_card)
                }
            });
            match brush {
                Some(b) => LRESULT(b.0 as isize),
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = (wparam.0 >> 16) & 0xFFFF;
            if (code == EN_CHANGE
                && matches!(
                    id,
                    ID_ED_LEFT
                        | ID_ED_TOP
                        | ID_ED_RIGHT
                        | ID_ED_BOTTOM
                        | ID_ED_CORNER_W
                        | ID_ED_CORNER_H
                ))
                || (code == CBN_SELCHANGE
                    && matches!(
                        id,
                        ID_CMB_VOL_EDGE
                            | ID_CMB_BRI_EDGE
                            | ID_CMB_LEFT_ACT
                            | ID_CMB_TOP_ACT
                            | ID_CMB_BOTTOM_ACT
                    ))
            {
                refresh_preview_unlocked();
                return LRESULT(0);
            }
            if id == ID_LST_SLOTS && code == LBN_SELCHANGE {
                let snap = APP_UI.with(|c| {
                    let g = c.try_borrow().ok()?;
                    let ui = g.as_ref()?;
                    let cur = unsafe { SendMessageW(ui.lst_slots, LB_GETCURSEL, None, None) }.0;
                    if cur >= 0 {
                        Some((ui.lst_slots, ui.selected_slot, cur as usize))
                    } else {
                        None
                    }
                });
                if let Some((lst, prev_idx, idx)) = snap {
                    if idx == prev_idx {
                        return LRESULT(0);
                    }
                    if let Err(e) = commit_current_slot_to_draft_unlocked() {
                        unsafe {
                            SendMessageW(
                                lst,
                                LB_SETCURSEL,
                                Some(WPARAM(prev_idx)),
                                Some(LPARAM(0)),
                            );
                        }
                        set_status_unlocked(&format!("Fix this shortcut first: {e}"), 2);
                        return LRESULT(0);
                    }
                    load_slot_into_editor_unlocked(idx);
                    unsafe {
                        SendMessageW(lst, LB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
                    }
                }
                return LRESULT(0);
            }
            if id == ID_CMB_ACT_TYPE && code == CBN_SELCHANGE {
                let snap = APP_UI.with(|c| {
                    let g = c.try_borrow().ok()?;
                    let ui = g.as_ref()?;
                    Some((ui.active_page, get_sel(ui.cmb_act_type)))
                });
                if let Some((page, ty)) = snap {
                    if ty == 6 {
                        ensure_installed_apps_loaded_unlocked();
                    }
                    sync_slot_editor_visibility_unlocked(page, ty);
                    try_auto_commit_slot_unlocked();
                }
                return LRESULT(0);
            }
            if matches!(id, ID_CMB_HOTKEY | ID_CMB_APP_LIST) && code == CBN_SELCHANGE {
                let snap = APP_UI.with(|c| {
                    let g = c.try_borrow().ok()?;
                    let ui = g.as_ref()?;
                    Some((ui.active_page, get_sel(ui.cmb_act_type)))
                });
                if let Some((page, ty)) = snap {
                    try_auto_commit_slot_unlocked();
                    update_act_hint_unlocked(page, ty);
                    set_status_unlocked("Shortcut updated. Click Save to keep it.", 1);
                }
                return LRESULT(0);
            }
            if id == ID_ED_URL && code == EN_CHANGE {
                try_auto_commit_slot_unlocked();
                return LRESULT(0);
            }
            if code != BN_CLICKED {
                return LRESULT(0);
            }
            match id {
                ID_CHK_VOL_EN | ID_CHK_BRI_EN => refresh_preview_unlocked(),
                ID_CHK_ENABLED_LIVE => {
                    let snap = APP_UI.with(|c| {
                        let g = c.try_borrow().ok()?;
                        let ui = g.as_ref()?;
                        Some((
                            Arc::clone(&ui.controller),
                            get_chk(ui.chk_enabled_live),
                            ui.callbacks.clone(),
                        ))
                    });
                    if let Some((ctrl, val, cbs)) = snap {
                        ctrl.set_enabled(val);
                        (cbs.on_saved)();
                        refresh_live_status_from_external();
                        set_status_unlocked(
                            if val {
                                "EdgeTap turned on."
                            } else {
                                "EdgeTap turned off."
                            },
                            u8::from(val),
                        );
                    }
                }
                ID_CHK_PAUSE_LIVE => {
                    let snap = APP_UI.with(|c| {
                        let g = c.try_borrow().ok()?;
                        let ui = g.as_ref()?;
                        Some((
                            Arc::clone(&ui.controller),
                            get_chk(ui.chk_pause_live),
                            ui.callbacks.clone(),
                        ))
                    });
                    if let Some((ctrl, val, cbs)) = snap {
                        ctrl.set_paused(val);
                        (cbs.on_saved)();
                        refresh_live_status_from_external();
                        set_status_unlocked(
                            if val {
                                "EdgeTap paused."
                            } else {
                                "EdgeTap resumed."
                            },
                            0,
                        );
                    }
                }
                ID_CHK_AUTOSTART => {
                    let snap = APP_UI.with(|c| {
                        let g = c.try_borrow().ok()?;
                        let ui = g.as_ref()?;
                        Some((ui.chk_autostart, get_chk(ui.chk_autostart)))
                    });
                    if let Some((chk, w)) = snap {
                        match std::env::current_exe().and_then(|exe| {
                            set_autostart_enabled(w, &exe).map_err(std::io::Error::other)
                        }) {
                            Ok(()) => {
                                APP_UI.with(|c| {
                                    if let Ok(mut g) = c.try_borrow_mut() {
                                        if let Some(ui) = g.as_mut() {
                                            ui.draft_cfg.app.start_with_windows = w;
                                        }
                                    }
                                });
                                set_status_unlocked(
                                    if w {
                                        "Will start automatically with Windows."
                                    } else {
                                        "Startup disabled."
                                    },
                                    1,
                                );
                            }
                            Err(e) => {
                                set_chk(chk, !w);
                                set_status_unlocked(&e.to_string(), 2);
                            }
                        }
                    }
                }
                ID_BTN_BROWSE_APP => {
                    if let Some(chosen) = pick_executable(hwnd) {
                        if let Err(e) = crate::config::validate_launch_target(&chosen, &[]) {
                            set_status_unlocked(&e, 2);
                        } else {
                            ensure_installed_apps_loaded_unlocked();
                            select_or_insert_app_in_combo_unlocked(&chosen);
                            try_auto_commit_slot_unlocked();
                            update_act_hint_unlocked(2, 6);
                            let name = APP_UI
                                .with(|c| {
                                    c.try_borrow().ok().and_then(|g| {
                                        g.as_ref()
                                            .map(|u| friendly_app_label(&chosen, &u.installed_apps))
                                    })
                                })
                                .unwrap_or_else(|| friendly_app_label(&chosen, &[]));
                            set_status_unlocked(
                                &format!("Selected {name}. Click Save to keep it."),
                                1,
                            );
                        }
                    }
                }
                ID_BTN_DIAG | ID_BTN_DIAG_DXVA2 => {
                    if let Some(ctrl) = APP_UI.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| Arc::clone(&u.controller)))
                    }) {
                        let dxva2 = id == ID_BTN_DIAG_DXVA2;
                        match ctrl.export_diagnostics(dxva2) {
                            Ok(p) => match open_with_shell(&p.to_string_lossy()) {
                                Ok(()) => set_status_unlocked("Opened diagnostics report.", 1),
                                Err(e) => set_status_unlocked(&e, 2),
                            },
                            Err(e) => set_status_unlocked(&e, 2),
                        }
                    }
                }
                ID_BTN_OPEN_TOML => {
                    let snap = APP_UI.with(|c| {
                        c.try_borrow().ok().and_then(|g| {
                            g.as_ref().map(|u| {
                                (
                                    u.controller.config_path().to_path_buf(),
                                    u.controller.config(),
                                )
                            })
                        })
                    });
                    if let Some((path, cfg)) = snap {
                        if !path.exists() {
                            let _ = crate::config::save_config_atomic(&path, &cfg);
                        }
                        if let Err(e) = open_with_shell(&path.to_string_lossy()) {
                            set_status_unlocked(&e, 2);
                        }
                    }
                }
                ID_BTN_OPEN_FOLDER => {
                    if let Some(dir) = APP_UI.with(|c| {
                        c.try_borrow().ok().and_then(|g| {
                            g.as_ref().map(|u| u.controller.config_dir().to_path_buf())
                        })
                    }) {
                        let _ = std::fs::create_dir_all(&dir);
                        if let Err(e) = open_with_shell(&dir.to_string_lossy()) {
                            set_status_unlocked(&e, 2);
                        }
                    }
                }
                ID_BTN_SAVE => save_all_unlocked(),
                ID_BTN_RESET => {
                    let ans = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(wide("Reset all EdgeTap settings and shortcuts back to the defaults?").as_ptr()),
                            PCWSTR(wide("Reset EdgeTap").as_ptr()),
                            MB_YESNO | MB_ICONQUESTION,
                        )
                    };
                    if ans.0 != IDYES {
                        return LRESULT(0);
                    }
                    let snap = APP_UI.with(|c| {
                        let g = c.try_borrow().ok()?;
                        let ui = g.as_ref()?;
                        Some((Arc::clone(&ui.controller), ui.callbacks.clone()))
                    });
                    if let Some((ctrl, cbs)) = snap {
                        let def = EdgeTapConfig::default();
                        match ctrl.save_and_reload_config(def.clone()) {
                            Ok(()) => {
                                ctrl.set_enabled(true);
                                ctrl.set_paused(false);
                                if let Ok(exe) = std::env::current_exe() {
                                    let _ = set_autostart_enabled(false, &exe);
                                }
                                populate_all_fields_unlocked(&def);
                                (cbs.on_saved)();
                                set_status_unlocked("All settings reset to defaults.", 1);
                            }
                            Err(e) => set_status_unlocked(&e, 2),
                        }
                    }
                }
                ID_BTN_UNINSTALL_APP => {
                    let ans = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(
                                wide("Uninstall EdgeTap completely?\r\n\r\nThis resets all settings, removes shortcuts and startup entries, and deletes all app files automatically.")
                                    .as_ptr(),
                            ),
                            PCWSTR(wide("Uninstall EdgeTap").as_ptr()),
                            MB_YESNO | MB_ICONQUESTION,
                        )
                    };
                    if ans.0 != IDYES {
                        return LRESULT(0);
                    }
                    let snap = APP_UI.with(|c| {
                        let g = c.try_borrow().ok()?;
                        let ui = g.as_ref()?;
                        Some((
                            Arc::clone(&ui.controller),
                            ui.callbacks.clone(),
                            ui.controller.config_dir().to_path_buf(),
                        ))
                    });
                    if let Some((ctrl, cbs, cfg_dir)) = snap {
                        use std::os::windows::process::CommandExt;
                        let exe_path = std::env::current_exe().ok();
                        let install_dir = exe_path
                            .as_deref()
                            .and_then(|p| p.parent())
                            .map(std::path::Path::to_path_buf);
                        let uninstaller = install_dir.as_ref().map(|d| d.join("Uninstall.exe"));
                        if let (Some(un_exe), Some(inst_dir)) = (uninstaller, install_dir) {
                            if un_exe.is_file() {
                                let mut cmd = std::process::Command::new(&un_exe);
                                cmd.args(["--uninstall", "--silent", "--delete-settings"])
                                    .arg("--install-dir")
                                    .arg(&inst_dir)
                                    .creation_flags(0x0000_0208);
                                match cmd.spawn() {
                                    Ok(_) => {
                                        close_and_dispose();
                                        (cbs.on_exit_requested)();
                                    }
                                    Err(e) => set_status_unlocked(
                                        &format!("Could not start uninstaller: {e}"),
                                        2,
                                    ),
                                }
                                return LRESULT(0);
                            }
                            if let Some(ref exe) = exe_path {
                                let _ = set_autostart_enabled(false, exe);
                            }
                            let _ = std::fs::remove_dir_all(&cfg_dir);
                            if let Some(appdata) = std::env::var_os("APPDATA") {
                                let _ = std::fs::remove_dir_all(
                                    std::path::PathBuf::from(appdata).join("EdgeTap"),
                                );
                            }
                            let _ = std::fs::remove_file(inst_dir.join("config.toml"));
                            let _ = std::fs::remove_file(inst_dir.join("config.toml.bak"));
                            ctrl.log_warn("uninstall", "Portable reset complete");
                            let _ = unsafe {
                                MessageBoxW(
                                    Some(hwnd),
                                    PCWSTR(wide("EdgeTap settings and logs were removed.\r\n\r\nYou can now delete the portable folder.").as_ptr()),
                                    PCWSTR(wide("EdgeTap Reset Complete").as_ptr()),
                                    MB_OK,
                                )
                            };
                            close_and_dispose();
                            (cbs.on_exit_requested)();
                        }
                    }
                }
                ID_BTN_EXIT_APP => {
                    let cb = APP_UI.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| u.callbacks.clone()))
                    });
                    close_and_dispose();
                    if let Some(cbs) = cb {
                        (cbs.on_exit_requested)();
                    }
                }
                ID_BTN_HIDE => {
                    close_and_dispose();
                    trim_working_set();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            close_and_dispose();
            trim_working_set();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn open_or_focus(controller: &Arc<AppController>, icon: HICON, callbacks: UiCallbacks) {
    if let Some(existing) = active_hwnd() {
        refresh_live_status_from_external();
        let _ = unsafe { ShowWindow(existing, SW_SHOW) };
        let _ = unsafe { SetForegroundWindow(existing) };
        return;
    }

    let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let cname = PCWSTR(class_name().as_ptr());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(app_wnd_proc),
        hInstance: hinst.into(),
        hIcon: icon,
        lpszClassName: cname,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let dpi = unsafe { GetDpiForSystem() }.max(96);
    let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
    let (win_w, win_h) = calc_win_size(WIN_W, WIN_H, style, dpi);
    let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let title = wide("EdgeTap");

    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cname,
            PCWSTR(title.as_ptr()),
            style,
            ((scr_w - win_w) / 2).max(16),
            ((scr_h - win_h) / 2).max(16),
            win_w,
            win_h,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            let _ = unsafe {
                MessageBoxW(
                    None,
                    PCWSTR(wide(&format!("Could not open EdgeTap window: {e}")).as_ptr()),
                    PCWSTR(wide("EdgeTap Error").as_ptr()),
                    MB_OK | MB_ICONERROR,
                )
            };
            return;
        }
    };

    enable_dark_caption(hwnd);
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(dpi);
    if !icon.is_invalid() {
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }

    let font_title = create_font_s(-20, dpi, FW_BOLD.0 as i32);
    let font_h1 = create_font_s(-18, dpi, FW_BOLD.0 as i32);
    let font_bold = create_font_s(-13, dpi, FW_SEMIBOLD.0 as i32);
    let font_reg = create_font_s(-13, dpi, FW_NORMAL.0 as i32);
    let font_small = create_font_s(-12, dpi, FW_NORMAL.0 as i32);

    let br_header = unsafe { CreateSolidBrush(COL_HEADER_BG) };
    let br_sidebar = unsafe { CreateSolidBrush(COL_SIDEBAR_BG) };
    let br_canvas = unsafe { CreateSolidBrush(COL_CANVAS_BG) };
    let br_card = unsafe { CreateSolidBrush(COL_CARD_BG) };
    let br_footer = unsafe { CreateSolidBrush(COL_FOOTER_BG) };

    let base = (WS_CHILD | WS_VISIBLE).0;
    let hid = WS_CHILD.0;
    let ed_st = hid | WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32;
    let cmb_st = hid | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0;
    let chk_st = hid | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32;
    let btn_st = hid | WS_TABSTOP.0 | BS_OWNERDRAW as u32;

    CREATING_LAYOUT.with(|c| {
        if let Ok(mut v) = c.try_borrow_mut() {
            v.clear();
        }
    });

    // Header chrome
    let pic = mk(
        hwnd,
        dpi,
        "STATIC",
        "",
        base | SS_ICON,
        20,
        17,
        32,
        32,
        0,
        font_reg,
        None,
    );
    if !icon.is_invalid() {
        unsafe {
            SendMessageW(
                pic,
                STM_SETIMAGE,
                Some(WPARAM(IMAGE_ICON)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
    mk(
        hwnd, dpi, "STATIC", "EdgeTap", base, 64, 11, 200, 26, 0, font_title, None,
    );
    let hdr_sub = mk(
        hwnd, dpi, "STATIC", "", base, 64, 39, 710, 18, 0, font_small, None,
    );

    // Footer chrome
    let status_lbl = mk(
        hwnd, dpi, "STATIC", "Ready.", base, 20, 602, 540, 20, 0, font_small, None,
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Reset",
        base | WS_TABSTOP.0 | BS_OWNERDRAW as u32,
        580,
        597,
        76,
        30,
        ID_BTN_RESET,
        font_reg,
        None,
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Hide to Tray",
        base | WS_TABSTOP.0 | BS_OWNERDRAW as u32,
        666,
        597,
        108,
        30,
        ID_BTN_HIDE,
        font_reg,
        None,
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Save",
        base | WS_TABSTOP.0 | BS_OWNERDRAW as u32,
        784,
        597,
        94,
        30,
        ID_BTN_SAVE,
        font_bold,
        None,
    );

    let mut pages: [Vec<HWND>; PAGE_COUNT] = Default::default();

    // ===== PAGE 0: HOME (Simple & Non-Technical) =====
    let p0 = &mut pages[0];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "YOUR TOUCHPAD",
        hid,
        224,
        152,
        220,
        18,
        0,
        font_bold,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Green: Corners  ·  Blue: Sound  ·  Orange: Bright  ·  Pink: Video",
        hid,
        218,
        349,
        320,
        16,
        0,
        font_small,
        Some(p0),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "QUICK CONTROLS",
        hid,
        576,
        152,
        220,
        18,
        0,
        font_bold,
        Some(p0),
    );
    let ov_status = mk(
        hwnd,
        dpi,
        "STATIC",
        "",
        hid,
        576,
        174,
        286,
        18,
        0,
        font_small,
        Some(p0),
    );
    let chk_enabled_live = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Turn EdgeTap on",
        chk_st,
        576,
        198,
        280,
        22,
        ID_CHK_ENABLED_LIVE,
        font_reg,
        Some(p0),
    );
    let chk_pause_live = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Pause for now",
        chk_st,
        576,
        224,
        280,
        22,
        ID_CHK_PAUSE_LIVE,
        font_reg,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Trigger key:",
        hid,
        576,
        257,
        74,
        18,
        0,
        font_small,
        Some(p0),
    );
    let cmb_act_mod = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        654,
        252,
        206,
        140,
        0,
        font_reg,
        Some(p0),
    );
    add_combo_items(cmb_act_mod, &ACTIVATION_MOD_LABELS);
    let chk_system_osd = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Windows slider bar (Vol / Bri)",
        chk_st,
        576,
        294,
        284,
        22,
        0,
        font_reg,
        Some(p0),
    );
    let chk_autostart = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Start with Windows",
        chk_st,
        576,
        326,
        284,
        22,
        ID_CHK_AUTOSTART,
        font_reg,
        Some(p0),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "HOW TO USE  (3 EASY STEPS)",
        hid,
        226,
        402,
        300,
        18,
        0,
        font_bold,
        Some(p0),
    );
    let guide_step1 = mk(
        hwnd,
        dpi,
        "STATIC",
        "",
        hid,
        226,
        426,
        634,
        20,
        0,
        font_reg,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "2.  Right edge: Sound  ·  Left edge: Brightness  ·  Bottom edge: Video forward / back.",
        hid,
        226,
        450,
        634,
        20,
        0,
        font_reg,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "3.  Lightly double-tap or triple-tap any corner for quick shortcuts (Mute, Lock PC, Apps).",
        hid,
        226,
        474,
        634,
        20,
        0,
        font_reg,
        Some(p0),
    );
    let chk_start_enabled = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Turn on at launch",
        chk_st,
        226,
        504,
        196,
        22,
        0,
        font_reg,
        Some(p0),
    );
    let chk_show_osd = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Show on-screen bar",
        chk_st,
        434,
        504,
        196,
        22,
        0,
        font_reg,
        Some(p0),
    );
    let chk_show_notifs = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Show tray tips",
        chk_st,
        642,
        504,
        196,
        22,
        0,
        font_reg,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Tip: Closing this window keeps EdgeTap running quietly in the taskbar tray.",
        hid,
        226,
        534,
        630,
        18,
        0,
        font_small,
        Some(p0),
    );

    // ===== PAGE 1: SLIDERS =====
    let p1 = &mut pages[1];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "VOLUME SLIDER",
        hid,
        226,
        152,
        220,
        18,
        0,
        font_bold,
        Some(p1),
    );
    let chk_vol_en = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Turn on",
        chk_st,
        226,
        180,
        92,
        22,
        ID_CHK_VOL_EN,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Where:",
        hid,
        330,
        183,
        46,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_vol_edge = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        378,
        179,
        114,
        140,
        ID_CMB_VOL_EDGE,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_vol_edge, &EDGE_LABELS);
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Direction:",
        hid,
        510,
        183,
        60,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_vol_axis = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        574,
        179,
        112,
        100,
        0,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_vol_axis, &AXIS_LABELS);
    let chk_vol_inv = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Flip direction",
        chk_st,
        704,
        180,
        146,
        22,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Speed (%):",
        hid,
        226,
        224,
        68,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_vol_sens = mk(
        hwnd,
        dpi,
        "EDIT",
        "66",
        ed_st,
        296,
        221,
        58,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Min %:",
        hid,
        376,
        224,
        46,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_vol_min = mk(
        hwnd,
        dpi,
        "EDIT",
        "0",
        ed_st,
        424,
        221,
        52,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Max %:",
        hid,
        496,
        224,
        48,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_vol_max = mk(
        hwnd,
        dpi,
        "EDIT",
        "100",
        ed_st,
        546,
        221,
        52,
        24,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "BRIGHTNESS SLIDER",
        hid,
        226,
        292,
        220,
        18,
        0,
        font_bold,
        Some(p1),
    );
    let chk_bri_en = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Turn on",
        chk_st,
        226,
        320,
        92,
        22,
        ID_CHK_BRI_EN,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Where:",
        hid,
        330,
        323,
        46,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_bri_edge = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        378,
        319,
        114,
        140,
        ID_CMB_BRI_EDGE,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_bri_edge, &EDGE_LABELS);
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Direction:",
        hid,
        510,
        323,
        60,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_bri_axis = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        574,
        319,
        112,
        100,
        0,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_bri_axis, &AXIS_LABELS);
    let chk_bri_inv = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Flip direction",
        chk_st,
        704,
        320,
        146,
        22,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Speed (%):",
        hid,
        226,
        364,
        68,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_bri_sens = mk(
        hwnd,
        dpi,
        "EDIT",
        "66",
        ed_st,
        296,
        361,
        58,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Min %:",
        hid,
        376,
        364,
        46,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_bri_min = mk(
        hwnd,
        dpi,
        "EDIT",
        "0",
        ed_st,
        424,
        361,
        52,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Max %:",
        hid,
        496,
        364,
        48,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_bri_max = mk(
        hwnd,
        dpi,
        "EDIT",
        "100",
        ed_st,
        546,
        361,
        52,
        24,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "OTHER EDGES  (VIDEO SEEK, SCROLL, TABS)",
        hid,
        226,
        432,
        360,
        18,
        0,
        font_bold,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Bottom Edge:",
        hid,
        226,
        459,
        78,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_bottom_act = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        306,
        455,
        168,
        190,
        ID_CMB_BOTTOM_ACT,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_bottom_act, &EDGE_ACTION_LABELS);
    let chk_bottom_inv = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Flip direction",
        chk_st,
        488,
        457,
        120,
        22,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Step size (%):",
        hid,
        638,
        459,
        86,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_step_ratio = mk(
        hwnd,
        dpi,
        "EDIT",
        "6.0",
        ed_st,
        728,
        456,
        58,
        24,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Left Edge:",
        hid,
        226,
        493,
        78,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_left_act = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        306,
        489,
        168,
        190,
        ID_CMB_LEFT_ACT,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_left_act, &EDGE_ACTION_LABELS);
    let chk_left_inv = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Flip direction",
        chk_st,
        488,
        491,
        120,
        22,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Slide Right / Left = Fwd / Back.",
        hid,
        638,
        493,
        222,
        18,
        0,
        font_small,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Top Edge:",
        hid,
        226,
        527,
        78,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_top_act = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        306,
        523,
        168,
        190,
        ID_CMB_TOP_ACT,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_top_act, &EDGE_ACTION_LABELS);
    let chk_top_inv = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Flip direction",
        chk_st,
        488,
        525,
        120,
        22,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Works in YouTube, VLC, etc.",
        hid,
        638,
        527,
        222,
        18,
        0,
        font_small,
        Some(p1),
    );

    // ===== PAGE 2: CORNERS =====
    let p2 = &mut pages[2];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "PICK A CORNER SHORTCUT  (click any row)",
        hid,
        226,
        152,
        420,
        18,
        0,
        font_bold,
        Some(p2),
    );
    let lst_slots = mk(
        hwnd,
        dpi,
        "LISTBOX",
        "",
        hid | WS_TABSTOP.0 | WS_BORDER.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32 | LBS_USETABSTOPS,
        224,
        175,
        636,
        154,
        ID_LST_SLOTS,
        font_reg,
        Some(p2),
    );
    let tabs: [i32; 2] = [66, 134];
    unsafe {
        SendMessageW(
            lst_slots,
            LB_SETTABSTOPS,
            Some(WPARAM(tabs.len())),
            Some(LPARAM(tabs.as_ptr() as isize)),
        );
    }

    let lbl_slot_editing = mk(
        hwnd,
        dpi,
        "STATIC",
        "Editing: Top-Left — Double Tap",
        hid,
        226,
        368,
        420,
        18,
        0,
        font_bold,
        Some(p2),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Do this:",
        hid,
        226,
        400,
        74,
        18,
        0,
        font_small,
        Some(p2),
    );
    let cmb_act_type = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        304,
        396,
        268,
        220,
        ID_CMB_ACT_TYPE,
        font_reg,
        Some(p2),
    );
    add_combo_items(cmb_act_type, &ACT_TYPE_LABELS);

    let lbl_hotkey = mk(
        hwnd,
        dpi,
        "STATIC",
        "Shortcut:",
        hid,
        226,
        439,
        74,
        18,
        0,
        font_small,
        Some(p2),
    );
    let cmb_hotkey = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        304,
        440,
        340,
        250,
        ID_CMB_HOTKEY,
        font_reg,
        Some(p2),
    );
    for p in HotkeyPreset::ALL {
        let lw = wide(hotkey_label(p));
        unsafe {
            SendMessageW(
                cmb_hotkey,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(lw.as_ptr() as isize)),
            );
        }
    }

    let lbl_exe = mk(
        hwnd,
        dpi,
        "STATIC",
        "Pick an app:",
        hid,
        226,
        444,
        76,
        18,
        0,
        font_small,
        Some(p2),
    );
    let cmb_app_list = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        304,
        440,
        438,
        300,
        ID_CMB_APP_LIST,
        font_reg,
        Some(p2),
    );
    let btn_browse_app = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Other app...",
        btn_st,
        752,
        439,
        108,
        27,
        ID_BTN_BROWSE_APP,
        font_reg,
        Some(p2),
    );

    let lbl_url = mk(
        hwnd,
        dpi,
        "STATIC",
        "Website:",
        hid,
        226,
        444,
        76,
        18,
        0,
        font_small,
        Some(p2),
    );
    let ed_url = mk(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        304,
        440,
        556,
        25,
        ID_ED_URL,
        font_reg,
        Some(p2),
    );
    let lbl_act_hint = mk(
        hwnd,
        dpi,
        "STATIC",
        "",
        hid,
        304,
        476,
        556,
        18,
        0,
        font_small,
        Some(p2),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Just pick your shortcut above, then click Save at the bottom right. Use light finger taps.",
        hid,
        226,
        528,
        634,
        18,
        0,
        font_small,
        Some(p2),
    );

    // ===== PAGE 3: ZONES =====
    let p3 = &mut pages[3];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "ZONE SIZES  (% OF TOUCHPAD)",
        hid,
        226,
        444,
        300,
        18,
        0,
        font_bold,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Left edge %",
        hid,
        226,
        474,
        86,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_left = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        316,
        471,
        64,
        24,
        ID_ED_LEFT,
        font_reg,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Top edge %",
        hid,
        436,
        474,
        84,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_top = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        526,
        471,
        64,
        24,
        ID_ED_TOP,
        font_reg,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Right edge %",
        hid,
        648,
        474,
        88,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_right = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        742,
        471,
        64,
        24,
        ID_ED_RIGHT,
        font_reg,
        Some(p3),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Bottom edge %",
        hid,
        226,
        509,
        90,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_bottom = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        316,
        506,
        64,
        24,
        ID_ED_BOTTOM,
        font_reg,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Corner width %",
        hid,
        436,
        509,
        88,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_corner_w = mk(
        hwnd,
        dpi,
        "EDIT",
        "18",
        ed_st,
        526,
        506,
        64,
        24,
        ID_ED_CORNER_W,
        font_reg,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Corner height %",
        hid,
        648,
        509,
        92,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_corner_h = mk(
        hwnd,
        dpi,
        "EDIT",
        "18",
        ed_st,
        742,
        506,
        64,
        24,
        ID_ED_CORNER_H,
        font_reg,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Tip: Use larger numbers if edges feel hard to hit (edges 3–35%, corners 6–35%).",
        hid,
        226,
        538,
        630,
        18,
        0,
        font_small,
        Some(p3),
    );

    // ===== PAGE 4: ADVANCED (100% of power-user fields & tools) =====
    let p4 = &mut pages[4];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "DETECTION & BACKENDS",
        hid,
        224,
        150,
        260,
        18,
        0,
        font_bold,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Input mode:",
        hid,
        224,
        176,
        74,
        18,
        0,
        font_small,
        Some(p4),
    );
    let cmb_mode = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        302,
        172,
        254,
        170,
        0,
        font_reg,
        Some(p4),
    );
    add_combo_items(cmb_mode, &INPUT_MODE_LABELS);
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Pause key:",
        hid,
        570,
        176,
        70,
        18,
        0,
        font_small,
        Some(p4),
    );
    let cmb_pause_hk = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        644,
        172,
        214,
        120,
        0,
        font_reg,
        Some(p4),
    );
    add_combo_items(cmb_pause_hk, &PAUSE_HOTKEY_LABELS);

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Brightness:",
        hid,
        224,
        208,
        74,
        18,
        0,
        font_small,
        Some(p4),
    );
    let cmb_bri_backend = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        302,
        204,
        162,
        100,
        0,
        font_reg,
        Some(p4),
    );
    add_combo_items(cmb_bri_backend, &["WMI Internal", "Disabled"]);
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Vol Hz:",
        hid,
        476,
        208,
        46,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_vol_hz = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        526,
        205,
        44,
        23,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Bri Hz:",
        hid,
        584,
        208,
        44,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_bri_hz = mk(
        hwnd,
        dpi,
        "EDIT",
        "8",
        ed_st,
        632,
        205,
        44,
        23,
        0,
        font_reg,
        Some(p4),
    );
    let chk_bri_dxva2 = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Allow DXVA2 probe",
        chk_st,
        690,
        206,
        170,
        22,
        0,
        font_reg,
        Some(p4),
    );

    let chk_auto_fb = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Auto screen-edge fallback if no touchpad",
        chk_st,
        224,
        237,
        300,
        22,
        0,
        font_reg,
        Some(p4),
    );
    let chk_fullscreen = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Pause automatically in fullscreen apps",
        chk_st,
        540,
        237,
        318,
        22,
        0,
        font_reg,
        Some(p4),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "SENSITIVITY & TAP TIMING",
        hid,
        224,
        285,
        280,
        18,
        0,
        font_bold,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Deadzone%",
        hid,
        224,
        311,
        70,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_deadzone = mk(
        hwnd,
        dpi,
        "EDIT",
        "3.0",
        ed_st,
        298,
        308,
        50,
        23,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Tap ms",
        hid,
        362,
        311,
        44,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_tap_dur = mk(
        hwnd,
        dpi,
        "EDIT",
        "250",
        ed_st,
        408,
        308,
        50,
        23,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Gap ms",
        hid,
        472,
        311,
        48,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_tap_int = mk(
        hwnd,
        dpi,
        "EDIT",
        "350",
        ed_st,
        522,
        308,
        50,
        23,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Drift%",
        hid,
        586,
        311,
        44,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_tap_drift = mk(
        hwnd,
        dpi,
        "EDIT",
        "4.0",
        ed_st,
        632,
        308,
        50,
        23,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Debounce",
        hid,
        696,
        311,
        60,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_debounce = mk(
        hwnd,
        dpi,
        "EDIT",
        "250",
        ed_st,
        758,
        308,
        50,
        23,
        0,
        font_reg,
        Some(p4),
    );

    let chk_exact_count = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Exact tap count (wait for 3rd)",
        chk_st,
        224,
        340,
        258,
        22,
        0,
        font_reg,
        Some(p4),
    );
    let chk_cancel_multi = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Cancel on 2+ fingers",
        chk_st,
        490,
        340,
        186,
        22,
        0,
        font_reg,
        Some(p4),
    );
    let chk_palm_reject = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Palm rejection",
        chk_st,
        684,
        340,
        174,
        22,
        0,
        font_reg,
        Some(p4),
    );
    let sys_info_line = mk(
        hwnd,
        dpi,
        "STATIC",
        "",
        hid,
        224,
        369,
        636,
        18,
        0,
        font_small,
        Some(p4),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "EXCLUSIONS, TOOLS & UNINSTALL",
        hid,
        224,
        415,
        320,
        18,
        0,
        font_bold,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Ignore these apps (e.g. game.exe):",
        hid,
        224,
        437,
        310,
        16,
        0,
        font_small,
        Some(p4),
    );
    let ed_excluded = mk(
        hwnd,
        dpi,
        "EDIT",
        "",
        hid | WS_TABSTOP.0
            | WS_BORDER.0
            | WS_VSCROLL.0
            | ES_MULTILINE as u32
            | ES_WANTRETURN as u32,
        224,
        456,
        316,
        48,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Extra link types (beyond http/https):",
        hid,
        556,
        437,
        300,
        16,
        0,
        font_small,
        Some(p4),
    );
    let ed_schemes = mk(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        556,
        456,
        302,
        24,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "e.g. slack, mailto (never logged).",
        hid,
        556,
        485,
        302,
        18,
        0,
        font_small,
        Some(p4),
    );

    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Diagnostics",
        btn_st,
        224,
        518,
        92,
        28,
        ID_BTN_DIAG,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "DXVA2",
        btn_st,
        324,
        518,
        72,
        28,
        ID_BTN_DIAG_DXVA2,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Config File",
        btn_st,
        404,
        518,
        92,
        28,
        ID_BTN_OPEN_TOML,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Folder",
        btn_st,
        504,
        518,
        68,
        28,
        ID_BTN_OPEN_FOLDER,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Reset All",
        btn_st,
        580,
        518,
        82,
        28,
        ID_BTN_RESET,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Quit",
        btn_st,
        670,
        518,
        64,
        28,
        ID_BTN_EXIT_APP,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Uninstall...",
        btn_st,
        742,
        518,
        116,
        28,
        ID_BTN_UNINSTALL_APP,
        font_reg,
        Some(p4),
    );

    let layout = CREATING_LAYOUT.with(|c| {
        c.try_borrow_mut()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    });
    let init_cfg = controller.config();
    APP_UI.with(|c| {
        *c.borrow_mut() = Some(AppUiState {
            hwnd,
            dpi,
            controller: Arc::clone(controller),
            callbacks,
            active_page: 0,
            hover_page: None,
            hover_badge: false,
            tracking_mouse: false,
            nav_anim_y: NAV_Y0 as f32,
            status_tone: 0,
            badge_state: 0,
            draft_cfg: init_cfg.clone(),
            selected_slot: 0,
            page_ctrls: pages,
            layout,
            br_header,
            br_sidebar,
            br_canvas,
            br_card,
            br_footer,
            font_title,
            font_h1,
            font_bold,
            font_reg,
            font_small,
            hdr_sub,
            status_lbl,
            ov_status,
            chk_enabled_live,
            chk_pause_live,
            cmb_act_mod,
            chk_system_osd,
            chk_autostart,
            chk_start_enabled,
            chk_show_osd,
            chk_show_notifs,
            guide_step1,
            chk_vol_en,
            cmb_vol_edge,
            cmb_vol_axis,
            chk_vol_inv,
            ed_vol_sens,
            ed_vol_min,
            ed_vol_max,
            chk_bri_en,
            cmb_bri_edge,
            cmb_bri_axis,
            chk_bri_inv,
            ed_bri_sens,
            ed_bri_min,
            ed_bri_max,
            cmb_left_act,
            chk_left_inv,
            cmb_top_act,
            chk_top_inv,
            cmb_bottom_act,
            chk_bottom_inv,
            ed_step_ratio,
            lst_slots,
            lbl_slot_editing,
            cmb_act_type,
            lbl_hotkey,
            cmb_hotkey,
            lbl_exe,
            cmb_app_list,
            btn_browse_app,
            lbl_url,
            ed_url,
            lbl_act_hint,
            installed_apps: Vec::new(),
            app_combo_entries: Vec::new(),
            apps_loaded: false,
            loading_slot: false,
            ed_left,
            ed_top,
            ed_right,
            ed_bottom,
            ed_corner_w,
            ed_corner_h,
            cmb_mode,
            cmb_pause_hk,
            cmb_bri_backend,
            ed_vol_hz,
            ed_bri_hz,
            chk_bri_dxva2,
            chk_auto_fb,
            chk_fullscreen,
            ed_deadzone,
            ed_tap_dur,
            ed_tap_int,
            ed_tap_drift,
            ed_debounce,
            chk_exact_count,
            chk_cancel_multi,
            chk_palm_reject,
            sys_info_line,
            ed_excluded,
            ed_schemes,
            prev_left: init_cfg.zones.left_edge_ratio,
            prev_top: init_cfg.zones.top_edge_ratio,
            prev_right: init_cfg.zones.right_edge_ratio,
            prev_bottom: init_cfg.zones.bottom_edge_ratio,
            prev_cw: init_cfg.zones.corner_width_ratio,
            prev_ch: init_cfg.zones.corner_height_ratio,
            prev_vol_en: init_cfg.volume.enabled,
            prev_bri_en: init_cfg.brightness.enabled,
            prev_vol_edge: init_cfg.volume.edge,
            prev_bri_edge: init_cfg.brightness.edge,
            prev_left_act: init_cfg.extra_edges.left_action,
            prev_top_act: init_cfg.extra_edges.top_action,
            prev_bottom_act: init_cfg.extra_edges.bottom_action,
        });
    });

    populate_all_fields_unlocked(&init_cfg);
    switch_page_unlocked(0);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(hwnd) };
}
