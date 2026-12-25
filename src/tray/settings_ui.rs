//! Sleek 6-page Native Win32/GDI Windows 11 App Interface for EdgeTap (`900 x 640`, PerMonitorV2).
//!
//! Covers 100% of `EdgeTapConfig` fields with zero WebView/Electron/Tauri bloat:
//! - Page 0: Overview (live zone map, status readout, quick runtime & startup toggles)
//! - Page 1: Edges & Sliders (all Volume, Brightness, Left/Top Extra Edge & step settings)
//! - Page 2: Zones & Preview (large live zone map + separate Left/Top/Right/Bottom/Corner W×H)
//! - Page 3: Corner Actions (all 8 slots, 21 hotkey presets, custom app picker + args, URL + Test)
//! - Page 4: Detection & Rules (Input mode, pause hotkey, recognition tuning, exclusions, URL schemes)
//! - Page 5: System & Tools (diagnostics, DXVA2 probe, TOML/folder, reset confirm, exit, guide)
//!
//! Strictly avoids holding `RefCell` borrows across any Win32 call that can re-enter `WndProc`.

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FONT_CHARSET,
    FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, FW_BOLD, FW_NORMAL, FW_SEMIBOLD,
    FillRect, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect, PAINTSTRUCT, PS_SOLID, RoundRect,
    ScreenToClient, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, CBS_DROPDOWNLIST, CreateWindowExW, DefWindowProcW,
    DestroyWindow, ES_AUTOHSCROLL, ES_MULTILINE, ES_WANTRETURN, GetClientRect, GetSystemMetrics,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HICON, HMENU, ICON_BIG, ICON_SMALL,
    LBS_NOTIFY, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_YESNO, MINMAXINFO, MessageBoxW,
    RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, SWP_NOACTIVATE,
    SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT, WM_SETFONT,
    WM_SETICON, WM_SIZE, WNDCLASSW, WS_BORDER, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{PCSTR, PCWSTR};

use crate::app::{AppController, is_autostart_enabled, set_autostart_enabled, trim_working_set};
use crate::config::{
    ActionConfig, ActivationModifier, Axis, BrightnessBackendKind, Edge, EdgeAction, EdgeTapConfig,
    HotkeyPreset, InputMode, PauseHotkey,
};
use crate::events::{Corner, TapCount};

// Palette (COLORREF = 0x00BBGGRR)
const COL_HEADER_BG: COLORREF = COLORREF(0x002A_170F); // #0F172A deep slate
const COL_SIDEBAR_BG: COLORREF = COLORREF(0x0031_1D13); // #131D31 sidebar slate
const COL_SIDEBAR_ACTIVE: COLORREF = COLORREF(0x003B_291E); // #1E293B active tab
const COL_SIDEBAR_HOVER: COLORREF = COLORREF(0x0038_2419); // #192438 hover tab
const COL_SIDEBAR_MUTED: COLORREF = COLORREF(0x00B8_A394); // #94A3B8 nav inactive
const COL_ACCENT_TEAL: COLORREF = COLORREF(0x00A6_B814); // #14B8A6 teal
const COL_CANVAS_BG: COLORREF = COLORREF(0x00FC_FAF8); // #F8FAFC canvas
const COL_CARD_BG: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF card
const COL_CARD_BORDER: COLORREF = COLORREF(0x00F0_E8E2); // #E2E8F0 hairline
const COL_FOOTER_BG: COLORREF = COLORREF(0x00F9_F5F1); // #F1F5F9 footer
const COL_FOOTER_BORDER: COLORREF = COLORREF(0x00E1_D5CB); // #CBD5E1 footer border
const COL_TEXT_DARK: COLORREF = COLORREF(0x002A_170F); // #0F172A
const COL_TEXT_MUTED: COLORREF = COLORREF(0x008B_7464); // #64748B
const COL_TEXT_LIGHT: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF
const COL_TEXT_TEAL_LIGHT: COLORREF = COLORREF(0x00D4_EA5E); // #5EEAD4
const COL_STATUS_OK: COLORREF = COLORREF(0x0057_7A04); // #047A57 emerald
const COL_STATUS_WARN: COLORREF = COLORREF(0x000B_9EF5); // #F59E0B amber
const COL_STATUS_ERR: COLORREF = COLORREF(0x0026_26DC); // #DC2626 crimson
const COL_PAD_BG: COLORREF = COLORREF(0x003B_291E); // #1E293B touchpad surface
const COL_VOL_FILL: COLORREF = COLORREF(0x00F8_BD38); // #38BDF8 cyan volume strip
const COL_BRI_FILL: COLORREF = COLORREF(0x000B_9EF5); // #F59E0B amber brightness strip
const COL_SCROLL_FILL: COLORREF = COLORREF(0x00F6_5C8B); // #8B5CF6 violet scroll strip
const COL_TAB_FILL: COLORREF = COLORREF(0x00F1_6663); // #6366F1 indigo tab switch strip
const COL_SEEK_FILL: COLORREF = COLORREF(0x005E_3FF4); // #F43F5E rose media seek strip
const COL_CORNER_FILL: COLORREF = COLORREF(0x0081_B910); // #10B981 mint corner zones
const COL_DISABLED_STRIP: COLORREF = COLORREF(0x0069_5547); // muted slate

const PAGE_COUNT: usize = 6;
const NAV_LABELS: [&str; PAGE_COUNT] = [
    "Overview",
    "Edges & Sliders",
    "Zones & Preview",
    "Corner Actions",
    "Detection & Rules",
    "System & Tools",
];
const PAGE_TITLES: [(&str, &str); PAGE_COUNT] = [
    (
        "Overview",
        "Live touchpad layout, hardware status, and everyday toggles.",
    ),
    (
        "Edges & Sliders",
        "Customize volume, brightness, left & top edges, direction, ranges, and update rates.",
    ),
    (
        "Zones & Preview",
        "Adjust every edge strip and corner width/height independently with real-time preview.",
    ),
    (
        "Corner Actions",
        "Configure all 8 corner tap slots with built-in presets, custom apps, or URLs.",
    ),
    (
        "Detection & Rules",
        "Tune input adapter mode, pause hotkey, palm rejection, tap timing, and exclusions.",
    ),
    (
        "System & Tools",
        "Hardware summary, diagnostics export, configuration files, and maintenance.",
    ),
];

const WIN_W: i32 = 900;
const WIN_H: i32 = 640;
const HDR_H: i32 = 66;
const SIDEBAR_W: i32 = 196;
const FOOTER_Y: i32 = 584;
const NAV_Y0: i32 = 82;
const NAV_H: i32 = 42;
const NAV_GAP: i32 = 2;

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
const ID_BTN_TEST_VOL: usize = 3003;
const ID_BTN_TEST_BRI: usize = 3004;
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
const ID_ED_LEFT: usize = 3030;
const ID_ED_TOP: usize = 3031;
const ID_ED_RIGHT: usize = 3032;
const ID_ED_BOTTOM: usize = 3033;
const ID_ED_CORNER_W: usize = 3034;
const ID_ED_CORNER_H: usize = 3035;
const ID_LST_SLOTS: usize = 3040;
const ID_CMB_ACT_TYPE: usize = 3041;
const ID_BTN_BROWSE_APP: usize = 3042;
const ID_BTN_APPLY_SLOT: usize = 3043;
const ID_BTN_TEST_SLOT: usize = 3044;
// Public programmatic nav/tab switch hook (WM_APP + 50 + page) for keyboard/test automation.
const WM_SELECT_PAGE: u32 = 0x8000 + 50;

const EDGE_LABELS: [&str; 4] = ["Right", "Bottom", "Left", "Top"];
const AXIS_LABELS: [&str; 2] = ["Vertical", "Horizontal"];
const EDGE_ACTION_LABELS: [&str; 7] = [
    "Disabled",
    "Volume",
    "Brightness",
    "Scroll (Vertical)",
    "Scroll (Horizontal)",
    "Switch Tabs",
    "Media Seek",
];
const ACT_TYPE_LABELS: [&str; 8] = [
    "None",
    "Toggle Speaker Mute",
    "Toggle Microphone Mute",
    "Media Play / Pause",
    "Lock PC (Windows Lock)",
    "Run Hotkey Preset",
    "Launch Application (exe + args)",
    "Open URL",
];
const PAUSE_HOTKEY_LABELS: [&str; 3] = ["None", "Ctrl+Alt+P", "Ctrl+Alt+Shift+E"];
const ACTIVATION_MOD_LABELS: [&str; 4] = [
    "Hold Alt (Recommended)",
    "Hold Ctrl",
    "Hold Shift",
    "None (Always Active)",
];
const INPUT_MODE_LABELS: [&str; 5] = [
    "PTP Preferred (Physical Touchpad Surface)",
    "PTP RawInput Only (HID 0x0D/0x05)",
    "PTP WM_POINTER Only (window-scoped)",
    "Screen-Edge Fallback (display edges only)",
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
    match a {
        Axis::Vertical => 0,
        Axis::Horizontal => 1,
    }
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
        HotkeyPreset::WinShiftS => "Win+Shift+S  (Screenshot Snip)",
        HotkeyPreset::CtrlShiftEsc => "Ctrl+Shift+Esc  (Task Manager)",
        HotkeyPreset::WinD => "Win+D  (Show Desktop)",
        HotkeyPreset::WinE => "Win+E  (File Explorer)",
        HotkeyPreset::AltTab => "Alt+Tab  (Switch Window)",
        HotkeyPreset::VolumeMute => "VolumeMute  (Media Key)",
        HotkeyPreset::MediaPlayPause => "MediaPlayPause  (Media Key)",
        HotkeyPreset::MediaNext => "MediaNext  (Next Track)",
        HotkeyPreset::MediaPrev => "MediaPrev  (Previous Track)",
        HotkeyPreset::MediaStop => "MediaStop  (Stop Media)",
        HotkeyPreset::TaskView => "Win+Tab  (Task View)",
        HotkeyPreset::ClipboardHistory => "Win+V  (Clipboard History)",
        HotkeyPreset::EmojiPicker => "Win+.  (Emoji Picker)",
        HotkeyPreset::PrevTab => "Ctrl+Shift+Tab  (Previous Tab)",
        HotkeyPreset::NextTab => "Ctrl+Tab  (Next Tab)",
        HotkeyPreset::CloseTab => "Ctrl+W  (Close Tab)",
        HotkeyPreset::ReopenTab => "Ctrl+Shift+T  (Reopen Tab)",
        HotkeyPreset::PrevDesktop => "Ctrl+Win+Left  (Prev Desktop)",
        HotkeyPreset::NextDesktop => "Ctrl+Win+Right  (Next Desktop)",
        HotkeyPreset::ZoomIn => "Ctrl+Plus  (Zoom In)",
        HotkeyPreset::ZoomOut => "Ctrl+Minus  (Zoom Out)",
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn draw_w(s: &str) -> Vec<u16> {
    // DrawTextW takes explicit slice length; omit trailing NUL so DT_CENTER is pixel-exact.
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
    let face = wide("Segoe UI");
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
            "Could not open '{}' (ShellExecuteW code {}).",
            target, h.0 as isize
        ))
    }
}

/// Lazy `comdlg32.dll` `GetOpenFileNameW` file picker so `comdlg32.dll` stays unloaded while idle.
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

    // Double-NUL terminated filter string.
    let filter: Vec<u16> = "Executables (*.exe)\0*.exe\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = wide("Choose application executable");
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
        flags: 0x0008_0000 | 0x0000_1000 | 0x0000_0800 | 0x0000_0008, // OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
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
    let ok = unsafe { get_open(&mut ofn) } != 0;
    if !ok {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
    if end == 0 {
        None
    } else {
        Some(String::from_utf16_lossy(&file_buf[..end]))
    }
}

/// Split space-separated command arguments while respecting simple `"double quotes"`.
fn parse_args_line(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn format_args_line(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.contains(' ') {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn action_short_label(a: &ActionConfig) -> String {
    match a {
        ActionConfig::None => "None".to_string(),
        ActionConfig::ToggleMute => "Toggle Speaker Mute".to_string(),
        ActionConfig::ToggleMicMute => "Toggle Microphone Mute".to_string(),
        ActionConfig::MediaPlayPause => "Media Play / Pause".to_string(),
        ActionConfig::LockScreen => "Lock PC".to_string(),
        ActionConfig::RunHotkey { preset } => format!("Hotkey: {}", preset.name()),
        ActionConfig::LaunchApp { exe, args } if args.is_empty() => format!("App: {exe}"),
        ActionConfig::LaunchApp { exe, args } => format!("App: {exe} ({} arg)", args.len()),
        ActionConfig::OpenUrl { url } => format!("URL: {url}"),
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
    status_tone: u8, // 0=muted, 1=ok, 2=err
    badge_state: u8, // 0=active, 1=paused, 2=disabled
    draft_cfg: EdgeTapConfig,
    selected_slot: usize,
    page_ctrls: [Vec<HWND>; PAGE_COUNT],
    layout: Vec<LayoutEntry>,

    // Brushes & fonts (destroyed cleanly on close!)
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

    // Chrome controls
    hdr_sub: HWND,
    status_lbl: HWND,

    // Page 0: Overview
    ov_status_lines: [HWND; 6],
    chk_enabled_live: HWND,
    chk_pause_live: HWND,
    chk_start_enabled: HWND,
    chk_autostart: HWND,
    chk_show_osd: HWND,
    chk_show_notifs: HWND,

    // Page 1: Edges & Sliders
    chk_vol_en: HWND,
    cmb_vol_edge: HWND,
    cmb_vol_axis: HWND,
    chk_vol_inv: HWND,
    ed_vol_sens: HWND,
    ed_vol_min: HWND,
    ed_vol_max: HWND,
    ed_vol_hz: HWND,

    chk_bri_en: HWND,
    cmb_bri_edge: HWND,
    cmb_bri_axis: HWND,
    chk_bri_inv: HWND,
    ed_bri_sens: HWND,
    ed_bri_min: HWND,
    ed_bri_max: HWND,
    ed_bri_hz: HWND,
    cmb_bri_backend: HWND,
    chk_bri_dxva2: HWND,

    cmb_left_act: HWND,
    chk_left_inv: HWND,
    cmb_top_act: HWND,
    chk_top_inv: HWND,
    ed_step_ratio: HWND,

    // Page 2: Zones & Preview
    ed_left: HWND,
    ed_top: HWND,
    ed_right: HWND,
    ed_bottom: HWND,
    ed_corner_w: HWND,
    ed_corner_h: HWND,

    // Page 3: Corner Actions
    lst_slots: HWND,
    lbl_slot_editing: HWND,
    cmb_act_type: HWND,
    lbl_hotkey: HWND,
    cmb_hotkey: HWND,
    lbl_exe: HWND,
    ed_exe: HWND,
    btn_browse_app: HWND,
    lbl_args: HWND,
    ed_args: HWND,
    lbl_url: HWND,
    ed_url: HWND,
    lbl_act_hint: HWND,

    // Page 4: Detection & Rules
    cmb_mode: HWND,
    cmb_pause_hk: HWND,
    cmb_act_mod: HWND,
    chk_system_osd: HWND,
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
    ed_excluded: HWND,
    ed_schemes: HWND,

    // Page 5: System & Tools
    sys_info_lines: [HWND; 6],

    // Live zone preview cache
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
}

impl AppUiState {
    fn dispose_gdi(&self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.br_header.0));
            let _ = DeleteObject(HGDIOBJ(self.br_sidebar.0));
            let _ = DeleteObject(HGDIOBJ(self.br_canvas.0));
            let _ = DeleteObject(HGDIOBJ(self.br_card.0));
            let _ = DeleteObject(HGDIOBJ(self.br_footer.0));
            let _ = DeleteObject(HGDIOBJ(self.font_title.0));
            let _ = DeleteObject(HGDIOBJ(self.font_h1.0));
            let _ = DeleteObject(HGDIOBJ(self.font_bold.0));
            let _ = DeleteObject(HGDIOBJ(self.font_reg.0));
            let _ = DeleteObject(HGDIOBJ(self.font_small.0));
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
        );
    }
}

fn get_sel(hwnd: HWND) -> usize {
    unsafe { SendMessageW(hwnd, CB_GETCURSEL, None, None) }
        .0
        .max(0) as usize
}

fn set_sel(hwnd: HWND, idx: usize) {
    unsafe {
        SendMessageW(hwnd, CB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
    }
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
            );
        }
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
    let base_w = scale_dpi(WIN_W, dpi);
    let base_h = scale_dpi(WIN_H, dpi);
    let extra_w = (client.right - base_w).max(0);
    let extra_h = (client.bottom - base_h).max(0);
    let ox = extra_w / 2;
    let oy = (extra_h / 2).min(scale_dpi(48, dpi));
    (extra_w, extra_h, ox, oy)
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
    let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
}

pub fn active_hwnd() -> Option<HWND> {
    APP_UI.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|u| u.hwnd)))
}

pub fn close_and_dispose() {
    let taken = APP_UI.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take()));
    if let Some(ui) = taken {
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
            ui.chk_enabled_live,
            ui.chk_pause_live,
            ui.ov_status_lines,
            ui.sys_info_lines,
            Arc::clone(&ui.controller),
        ))
    });
    if let Some((hwnd, hdr_sub, chk_en, chk_pa, ov, sys, ctrl)) = snap {
        populate_status_readouts(hdr_sub, chk_en, chk_pa, &ov, &sys, &ctrl);
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

fn populate_status_readouts(
    hdr_sub: HWND,
    chk_en: HWND,
    chk_pa: HWND,
    ov: &[HWND; 6],
    sys: &[HWND; 6],
    ctrl: &Arc<AppController>,
) {
    let st = ctrl.input_status();
    let (drop_in, drop_act) = ctrl.dropped_counts();
    let phys = st
        .physical_rect
        .map(|r| format!("{:.1} × {:.1} mm", r.width_mm, r.height_mm))
        .unwrap_or_else(|| "Unspecified".to_string());
    let aud = ctrl.audio_menu_status();
    let bri = ctrl.brightness_menu_status();
    set_txt(
        hdr_sub,
        &format!(
            "v{}  |  {}  |  Audio: {}  |  Brightness: {}",
            env!("CARGO_PKG_VERSION"),
            st.label,
            aud,
            bri
        ),
    );
    set_chk(chk_en, ctrl.is_enabled());
    set_chk(chk_pa, ctrl.is_paused());

    let lines_ov = [
        format!("Mode:  {}", st.label),
        format!("Touchpad size:  {phys}"),
        format!("Audio backend:  {aud}"),
        format!("Brightness backend:  {bri}"),
        format!("Dropped events:  {drop_in} in / {drop_act} act"),
        format!(
            "Config:  {}",
            ctrl.config_path()
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("config.toml")
        ),
    ];
    for (h, s) in ov.iter().zip(lines_ov.iter()) {
        set_txt(*h, s);
    }

    let dev = st
        .capabilities
        .as_ref()
        .and_then(|c| c.device_summary.first())
        .cloned()
        .unwrap_or_else(|| "None detected".to_string());
    let lines_sys = [
        format!(
            "Version:  EdgeTap v{} (native Rust + Win32/COM, PerMonitorV2)",
            env!("CARGO_PKG_VERSION")
        ),
        format!("Input Mode:  {}", st.label),
        format!("Device:  {dev}"),
        format!(
            "Audio:  {aud}   |   Brightness:  {bri}   |   Dropped:  {drop_in} in / {drop_act} act"
        ),
        format!("Config File:  {}", ctrl.config_path().display()),
        format!(
            "Global Pause:  {:?}   |   Activation:  {}",
            ctrl.config().app.pause_hotkey,
            ctrl.config().app.activation_modifier.label()
        ),
    ];
    for (h, s) in sys.iter().zip(lines_sys.iter()) {
        set_txt(*h, s);
    }
}

fn sync_slot_editor_visibility_unlocked(page: usize, act_type: usize) {
    let handles = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            ui.lbl_hotkey,
            ui.cmb_hotkey,
            ui.lbl_exe,
            ui.ed_exe,
            ui.btn_browse_app,
            ui.lbl_args,
            ui.ed_args,
            ui.lbl_url,
            ui.ed_url,
            ui.lbl_act_hint,
        ))
    });
    let Some((
        lbl_hk,
        cmb_hk,
        lbl_exe,
        ed_exe,
        btn_br,
        lbl_args,
        ed_args,
        lbl_url,
        ed_url,
        lbl_hint,
    )) = handles
    else {
        return;
    };
    let on_page = page == 3;
    let sw = |v: bool| if v { SW_SHOW } else { SW_HIDE };
    unsafe {
        let _ = ShowWindow(lbl_hk, sw(on_page && act_type == 5));
        let _ = ShowWindow(cmb_hk, sw(on_page && act_type == 5));
        let _ = ShowWindow(lbl_exe, sw(on_page && act_type == 6));
        let _ = ShowWindow(ed_exe, sw(on_page && act_type == 6));
        let _ = ShowWindow(btn_br, sw(on_page && act_type == 6));
        let _ = ShowWindow(lbl_args, sw(on_page && act_type == 6));
        let _ = ShowWindow(ed_args, sw(on_page && act_type == 6));
        let _ = ShowWindow(lbl_url, sw(on_page && act_type == 7));
        let _ = ShowWindow(ed_url, sw(on_page && act_type == 7));
        let _ = ShowWindow(lbl_hint, sw(on_page && matches!(act_type, 6 | 7)));
    }
    if on_page && act_type == 6 {
        set_txt(
            lbl_hint,
            "Shell hosts (cmd/powershell) & script files (.bat/.ps1/.vbs) are blocked for safety.",
        );
    } else if on_page && act_type == 7 {
        set_txt(
            lbl_hint,
            "Allows http://, https://, and extra schemes listed under Detection & Rules.",
        );
    }
}

fn switch_page_unlocked(new_page: usize) {
    let p = new_page.min(PAGE_COUNT - 1);
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.active_page = p;
        let lists = ui.page_ctrls.clone();
        Some((ui.hwnd, lists, get_sel(ui.cmb_act_type)))
    });
    let Some((hwnd, lists, act_type)) = snap else {
        return;
    };
    for (idx, ctrls) in lists.iter().enumerate() {
        let cmd = if idx == p { SW_SHOW } else { SW_HIDE };
        for &h in ctrls {
            let _ = unsafe { ShowWindow(h, cmd) };
        }
    }
    sync_slot_editor_visibility_unlocked(p, act_type);
    if p == 0 || p == 5 {
        refresh_live_status_from_external();
    }
    let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
}

fn load_slot_into_editor_unlocked(slot_idx: usize) {
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        let idx = slot_idx.min(7);
        ui.selected_slot = idx;
        let (corner, tc, label) = SLOT_META[idx];
        let act = ui.draft_cfg.actions.get(corner, tc).clone();
        Some((
            ui.active_page,
            label,
            act,
            ui.lbl_slot_editing,
            ui.cmb_act_type,
            ui.cmb_hotkey,
            ui.ed_exe,
            ui.ed_args,
            ui.ed_url,
        ))
    });
    let Some((page, label, act, lbl, cmb_t, cmb_hk, ed_exe, ed_args, ed_url)) = snap else {
        return;
    };
    set_txt(lbl, &format!("Editing: {label}"));
    let (type_idx, hk_idx, exe, args, url) = match act {
        ActionConfig::None => (0, 0, String::new(), String::new(), String::new()),
        ActionConfig::ToggleMute => (1, 0, String::new(), String::new(), String::new()),
        ActionConfig::ToggleMicMute => (2, 0, String::new(), String::new(), String::new()),
        ActionConfig::MediaPlayPause => (3, 0, String::new(), String::new(), String::new()),
        ActionConfig::LockScreen => (4, 0, String::new(), String::new(), String::new()),
        ActionConfig::RunHotkey { preset } => {
            let hi = HotkeyPreset::ALL
                .iter()
                .position(|p| *p == preset)
                .unwrap_or(0);
            (5, hi, String::new(), String::new(), String::new())
        }
        ActionConfig::LaunchApp { exe, args } => {
            (6, 0, exe, format_args_line(&args), String::new())
        }
        ActionConfig::OpenUrl { url } => (7, 0, String::new(), String::new(), url),
    };
    set_sel(cmb_t, type_idx);
    set_sel(cmb_hk, hk_idx);
    set_txt(ed_exe, &exe);
    set_txt(ed_args, &args);
    set_txt(ed_url, &url);
    sync_slot_editor_visibility_unlocked(page, type_idx);
}

fn read_slot_editor_action(
    cmb_t: HWND,
    cmb_hk: HWND,
    ed_exe: HWND,
    ed_args: HWND,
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
        6 => ActionConfig::LaunchApp {
            exe: get_txt(ed_exe).trim().to_string(),
            args: parse_args_line(&get_txt(ed_args)),
        },
        7 => ActionConfig::OpenUrl {
            url: get_txt(ed_url).trim().to_string(),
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
                    action_short_label(ui.draft_cfg.actions.get(*corner, *tc))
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

fn commit_current_slot_to_draft_unlocked() -> Result<(), String> {
    let handles = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            ui.selected_slot,
            ui.cmb_act_type,
            ui.cmb_hotkey,
            ui.ed_exe,
            ui.ed_args,
            ui.ed_url,
            ui.ed_schemes,
        ))
    });
    let Some((slot, cmb_t, cmb_hk, ed_exe, ed_args, ed_url, ed_schemes)) = handles else {
        return Ok(());
    };
    let action = read_slot_editor_action(cmb_t, cmb_hk, ed_exe, ed_args, ed_url);
    match &action {
        ActionConfig::LaunchApp { exe, args } => {
            crate::config::validate_launch_target(exe, args)?;
        }
        ActionConfig::OpenUrl { url } => {
            let schemes: Vec<String> = get_txt(ed_schemes)
                .split([',', ';', '\n', '\r'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let extra = crate::config::normalized_url_schemes(&schemes);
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
        ui.badge_state = if !ui.controller.is_enabled() {
            2
        } else if ui.controller.is_paused() {
            1
        } else {
            0
        };
        Some((
            ui.hwnd,
            ui.selected_slot,
            ui.chk_start_enabled,
            ui.chk_autostart,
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
            ui.ed_step_ratio,
            ui.ed_left,
            ui.ed_top,
            ui.ed_right,
            ui.ed_bottom,
            ui.ed_corner_w,
            ui.ed_corner_h,
            ui.cmb_mode,
            ui.cmb_pause_hk,
            ui.cmb_act_mod,
            ui.chk_system_osd,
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
        chk_start_en,
        chk_auto,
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
        ed_step_ratio,
        ed_left,
        ed_top,
        ed_right,
        ed_bottom,
        ed_corner_w,
        ed_corner_h,
        cmb_mode,
        cmb_pause_hk,
        cmb_act_mod,
        chk_system_osd,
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

    set_chk(chk_start_en, cfg.app.start_enabled);
    set_chk(chk_auto, is_autostart_enabled());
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
    set_sel(
        cmb_act_mod,
        match cfg.app.activation_modifier {
            ActivationModifier::Alt => 0,
            ActivationModifier::Ctrl => 1,
            ActivationModifier::Shift => 2,
            ActivationModifier::None => 3,
        },
    );
    set_chk(chk_system_osd, cfg.app.use_system_osd);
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
        ed_l,
        ed_t,
        ed_r,
        ed_b,
        ed_cw,
        ed_ch,
        chk_v,
        chk_b,
        cmb_ve,
        cmb_be,
        cmb_la,
        cmb_ta,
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
    let pl = parse_pct(ed_l, fl);
    let pt = parse_pct(ed_t, ft);
    let pr = parse_pct(ed_r, fr);
    let pb = parse_pct(ed_b, fb);
    let pcw = parse_pct(ed_cw, fcw).max(0.06);
    let pch = parse_pct(ed_ch, fch).max(0.06);
    let ve = get_chk(chk_v);
    let be = get_chk(chk_b);
    let vedge = idx_to_edge(get_sel(cmb_ve));
    let bedge = idx_to_edge(get_sel(cmb_be));
    let la = idx_to_edge_action(get_sel(cmb_la));
    let ta = idx_to_edge_action(get_sel(cmb_ta));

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
            }
        }
    });
    if page == 0 || page == 2 {
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

fn save_all_unlocked() {
    if let Err(e) = commit_current_slot_to_draft_unlocked() {
        set_status_unlocked(&format!("Corner slot error: {e}"), 2);
        return;
    }

    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            Arc::clone(&ui.controller),
            ui.callbacks.clone(),
            ui.draft_cfg.clone(),
            ui.chk_start_enabled,
            ui.chk_autostart,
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
            ui.ed_step_ratio,
            ui.ed_left,
            ui.ed_top,
            ui.ed_right,
            ui.ed_bottom,
            ui.ed_corner_w,
            ui.ed_corner_h,
            ui.cmb_mode,
            ui.cmb_pause_hk,
            ui.cmb_act_mod,
            ui.chk_system_osd,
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
        chk_start_en,
        chk_auto,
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
        ed_step_ratio,
        ed_left,
        ed_top,
        ed_right,
        ed_bottom,
        ed_corner_w,
        ed_corner_h,
        cmb_mode,
        cmb_pause_hk,
        cmb_act_mod,
        chk_system_osd,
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

    let pf = |h: HWND, name: &str| -> Result<f32, String> {
        let s = get_txt(h);
        s.trim()
            .parse::<f32>()
            .map_err(|_| format!("Invalid number for {name}: '{s}'"))
    };
    let pu8 = |h: HWND, name: &str| -> Result<u8, String> {
        let s = get_txt(h);
        s.trim()
            .parse::<u8>()
            .map_err(|_| format!("Invalid 0-100 integer for {name}: '{s}'"))
    };
    let pu32 = |h: HWND, name: &str| -> Result<u32, String> {
        let s = get_txt(h);
        s.trim()
            .parse::<u32>()
            .map_err(|_| format!("Invalid integer for {name}: '{s}'"))
    };
    let pu64 = |h: HWND, name: &str| -> Result<u64, String> {
        let s = get_txt(h);
        s.trim()
            .parse::<u64>()
            .map_err(|_| format!("Invalid integer for {name}: '{s}'"))
    };

    let build_res = (|| -> Result<(), String> {
        cfg.app.start_enabled = get_chk(chk_start_en);
        cfg.app.start_with_windows = get_chk(chk_auto);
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
        cfg.app.activation_modifier = match get_sel(cmb_act_mod) {
            1 => ActivationModifier::Ctrl,
            2 => ActivationModifier::Shift,
            3 => ActivationModifier::None,
            _ => ActivationModifier::Alt,
        };
        cfg.app.use_system_osd = get_chk(chk_system_osd);
        cfg.app.excluded_apps = get_txt(ed_excluded)
            .split([',', ';', '\n', '\r'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        cfg.volume.enabled = get_chk(chk_vol_en);
        cfg.volume.edge = idx_to_edge(get_sel(cmb_vol_edge));
        cfg.volume.axis = idx_to_axis(get_sel(cmb_vol_axis));
        cfg.volume.up_increases = !get_chk(chk_vol_inv);
        cfg.volume.percent_per_pad_ratio = pf(ed_vol_sens, "Volume %/pad")?;
        cfg.volume.minimum_percent = pu8(ed_vol_min, "Volume Min %")?;
        cfg.volume.maximum_percent = pu8(ed_vol_max, "Volume Max %")?;
        cfg.volume.update_hz = pu32(ed_vol_hz, "Volume Hz")?;

        cfg.brightness.enabled = get_chk(chk_bri_en);
        cfg.brightness.edge = idx_to_edge(get_sel(cmb_bri_edge));
        cfg.brightness.axis = idx_to_axis(get_sel(cmb_bri_axis));
        cfg.brightness.right_increases = !get_chk(chk_bri_inv);
        cfg.brightness.percent_per_pad_ratio = pf(ed_bri_sens, "Brightness %/pad")?;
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
        cfg.extra_edges.step_ratio = pf(ed_step_ratio, "Step %")? / 100.0;

        cfg.zones.left_edge_ratio = pf(ed_left, "Left Edge %")? / 100.0;
        cfg.zones.top_edge_ratio = pf(ed_top, "Top Edge %")? / 100.0;
        cfg.zones.right_edge_ratio = pf(ed_right, "Right Edge %")? / 100.0;
        cfg.zones.bottom_edge_ratio = pf(ed_bottom, "Bottom Edge %")? / 100.0;
        cfg.zones.corner_width_ratio = pf(ed_corner_w, "Corner Width %")? / 100.0;
        cfg.zones.corner_height_ratio = pf(ed_corner_h, "Corner Height %")? / 100.0;

        cfg.recognition.drag_deadzone_ratio = pf(ed_deadzone, "Deadzone %")? / 100.0;
        cfg.recognition.tap_max_duration_ms = pu64(ed_tap_dur, "Tap max ms")?;
        cfg.recognition.tap_interval_ms = pu64(ed_tap_int, "Tap gap ms")?;
        cfg.recognition.tap_max_drift_ratio = pf(ed_tap_drift, "Tap drift %")? / 100.0;
        cfg.recognition.action_debounce_ms = pu64(ed_debounce, "Debounce ms")?;
        cfg.recognition.corner_action_exact_count = get_chk(chk_exact_count);
        cfg.recognition.cancel_on_contact_count_change = get_chk(chk_cancel_multi);
        cfg.recognition.require_confident_contacts = get_chk(chk_palm_reject);
        cfg.recognition.allowed_url_schemes = get_txt(ed_schemes)
            .split([',', ';', '\n', '\r'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let issues = cfg.validate();
        if let Some(first) = issues.first() {
            return Err(format!("{}: {}", first.key, first.message));
        }

        ctrl.save_and_reload_config(cfg.clone())?;
        if let Ok(exe) = std::env::current_exe() {
            if let Err(e) = set_autostart_enabled(cfg.app.start_with_windows, &exe) {
                return Err(format!("Saved config, but autostart update failed: {e}"));
            }
        }
        Ok(())
    })();

    match build_res {
        Ok(()) => {
            populate_all_fields_unlocked(&cfg);
            (cbs.on_saved)();
            set_status_unlocked("Saved and applied cleanly.", 1);
        }
        Err(e) => set_status_unlocked(&e, 2),
    }
}

fn draw_card(hdc: HDC, d: u32, x: i32, y: i32, w: i32, h: i32, br_card: HBRUSH) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, COL_CARD_BORDER);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_b = SelectObject(hdc, HGDIOBJ(br_card.0));
        let r = scale_dpi(8, d);
        let _ = RoundRect(
            hdc,
            scale_dpi(x, d),
            scale_dpi(y, d),
            scale_dpi(x + w, d),
            scale_dpi(y + h, d),
            r,
            r,
        );
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn edge_effective_color(ui: &AppUiState, edge: Edge) -> (COLORREF, &'static str) {
    let extra = match edge {
        Edge::Left => ui.prev_left_act,
        Edge::Top => ui.prev_top_act,
        _ => EdgeAction::None,
    };
    if extra != EdgeAction::None {
        let lbl = match extra {
            EdgeAction::Volume => "Vol",
            EdgeAction::Brightness => "Bri",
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
    let px = scale_dpi(x96, d);
    let py = scale_dpi(y96, d);
    let pw = scale_dpi(w96, d);
    let ph = scale_dpi(h96, d);
    let pr = scale_dpi(12, d);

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
        SetBkMode(hdc, TRANSPARENT);
        for (edge, rc) in strips {
            if rc.right <= rc.left || rc.bottom <= rc.top {
                continue;
            }
            let (col, lbl) = edge_effective_color(ui, edge);
            if !lbl.is_empty() || edge == Edge::Right || edge == Edge::Bottom {
                let br = CreateSolidBrush(col);
                FillRect(hdc, &rc, br);
                let _ = DeleteObject(HGDIOBJ(br.0));
                if !lbl.is_empty()
                    && (rc.right - rc.left) >= scale_dpi(22, d)
                    && (rc.bottom - rc.top) >= scale_dpi(14, d)
                {
                    SetTextColor(hdc, COL_HEADER_BG);
                    let mut tr = rc;
                    let mut tw_s = draw_w(lbl);
                    let _ = DrawTextW(
                        hdc,
                        &mut tw_s,
                        &mut tr,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
        }

        let br_cor = CreateSolidBrush(COL_CORNER_FILL);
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
                FillRect(hdc, &cr, br_cor);
                if (cr.right - cr.left) >= scale_dpi(22, d)
                    && (cr.bottom - cr.top) >= scale_dpi(16, d)
                {
                    SetTextColor(hdc, COL_HEADER_BG);
                    let mut tr = cr;
                    let mut cw_s = draw_w(c_lbl);
                    let _ = DrawTextW(
                        hdc,
                        &mut cw_s,
                        &mut tr,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
        }
        let _ = DeleteObject(HGDIOBJ(br_cor.0));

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

fn paint_window(ui: &AppUiState, hdc: HDC, client: &RECT) {
    let d = ui.dpi;
    let (_extra_w, _extra_h, ox_px, oy_px) = content_offsets(client, d);
    let ftr_h = scale_dpi(WIN_H - FOOTER_Y, d);
    let ftr_y = (client.bottom - ftr_h).max(scale_dpi(HDR_H + 100, d));
    // Helper converting 96-DPI base content coordinates + centering offsets into physical px.
    let cx = |px96: i32| scale_dpi(px96, d) + ox_px;
    let cy = |py96: i32| scale_dpi(py96, d) + oy_px;
    let draw_card_off = |x: i32, y: i32, w: i32, h: i32| unsafe {
        let pen = CreatePen(PS_SOLID, 1, COL_CARD_BORDER);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_b = SelectObject(hdc, HGDIOBJ(ui.br_card.0));
        let r = scale_dpi(8, d);
        let _ = RoundRect(
            hdc,
            cx(x),
            cy(y),
            cx(x) + scale_dpi(w, d),
            cy(y) + scale_dpi(h, d),
            r,
            r,
        );
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    };
    let _ = draw_card;
    unsafe {
        // Canvas background
        FillRect(hdc, client, ui.br_canvas);

        // Header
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

        // Header right-side live state pill badge (anchored to right edge)
        let (badge_col, badge_txt) = match ui.badge_state {
            2 => (COL_STATUS_ERR, "DISABLED"),
            1 => (COL_STATUS_WARN, "PAUSED"),
            _ => (COL_CORNER_FILL, "ACTIVE"),
        };
        let br_badge = CreateSolidBrush(badge_col);
        let pen_badge = CreatePen(PS_SOLID, 1, badge_col);
        let ob = SelectObject(hdc, HGDIOBJ(br_badge.0));
        let op = SelectObject(hdc, HGDIOBJ(pen_badge.0));
        let bx2 = client.right - scale_dpi(24, d);
        let bx1 = bx2 - scale_dpi(100, d);
        let by1 = scale_dpi(20, d);
        let by2 = scale_dpi(46, d);
        let _ = RoundRect(hdc, bx1, by1, bx2, by2, scale_dpi(12, d), scale_dpi(12, d));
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
        let mut b_rc = RECT {
            left: bx1,
            top: by1,
            right: bx2,
            bottom: by2,
        };
        let mut bt = draw_w(badge_txt);
        let _ = DrawTextW(
            hdc,
            &mut bt,
            &mut b_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Sidebar (full height between header and footer)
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

        for (idx, lbl) in NAV_LABELS.iter().enumerate() {
            let y1 = scale_dpi(NAV_Y0 + idx as i32 * (NAV_H + NAV_GAP), d);
            let y2 = y1 + scale_dpi(NAV_H, d);
            let item_rc = RECT {
                left: scale_dpi(10, d),
                top: y1,
                right: sb_w - scale_dpi(10, d),
                bottom: y2,
            };
            let is_active = idx == ui.active_page;
            let is_hover = ui.hover_page == Some(idx) && !is_active;
            if is_active || is_hover {
                let col = if is_active {
                    COL_SIDEBAR_ACTIVE
                } else {
                    COL_SIDEBAR_HOVER
                };
                let br_i = CreateSolidBrush(col);
                let pen_i = CreatePen(PS_SOLID, 1, col);
                let o1 = SelectObject(hdc, HGDIOBJ(br_i.0));
                let o2 = SelectObject(hdc, HGDIOBJ(pen_i.0));
                let _ = RoundRect(
                    hdc,
                    item_rc.left,
                    item_rc.top,
                    item_rc.right,
                    item_rc.bottom,
                    scale_dpi(6, d),
                    scale_dpi(6, d),
                );
                SelectObject(hdc, o1);
                SelectObject(hdc, o2);
                let _ = DeleteObject(HGDIOBJ(br_i.0));
                let _ = DeleteObject(HGDIOBJ(pen_i.0));
            }
            if is_active {
                FillRect(
                    hdc,
                    &RECT {
                        left: item_rc.left,
                        top: y1 + scale_dpi(9, d),
                        right: item_rc.left + scale_dpi(3, d),
                        bottom: y2 - scale_dpi(9, d),
                    },
                    br_acc,
                );
            }
            SelectObject(
                hdc,
                HGDIOBJ(if is_active {
                    ui.font_bold.0
                } else {
                    ui.font_reg.0
                }),
            );
            SetTextColor(
                hdc,
                if is_active {
                    COL_TEXT_LIGHT
                } else {
                    COL_SIDEBAR_MUTED
                },
            );
            let mut tr = RECT {
                left: scale_dpi(26, d),
                top: y1,
                right: item_rc.right - scale_dpi(8, d),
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

        // Sidebar footer version note
        SelectObject(hdc, HGDIOBJ(ui.font_small.0));
        SetTextColor(hdc, COL_SIDEBAR_MUTED);
        let mut sbf = RECT {
            left: scale_dpi(18, d),
            top: ftr_y - scale_dpi(32, d),
            right: sb_w - scale_dpi(10, d),
            bottom: ftr_y - scale_dpi(12, d),
        };
        let mut sft = draw_w(&format!("v{} · Zero telemetry", env!("CARGO_PKG_VERSION")));
        let _ = DrawTextW(
            hdc,
            &mut sft,
            &mut sbf,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = DeleteObject(HGDIOBJ(br_acc.0));

        // Page title + subtitle + divider
        let (ptitle, psub) = PAGE_TITLES[ui.active_page];
        SelectObject(hdc, HGDIOBJ(ui.font_h1.0));
        SetTextColor(hdc, COL_TEXT_DARK);
        let mut pt_rc = RECT {
            left: cx(220),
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
            left: cx(220),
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
                left: cx(220),
                top: cy(132),
                right: cx(876),
                bottom: cy(133),
            },
            br_div,
        );
        let _ = DeleteObject(HGDIOBJ(br_div.0));

        // Offset zone map origin in logical 96-DPI units matching physical (ox_px, oy_px).
        let map_ox = (ox_px as i64 * 96 / d as i64) as i32;
        let map_oy = (oy_px as i64 * 96 / d as i64) as i32;

        // Page-specific card frames + live zone maps
        match ui.active_page {
            0 => {
                draw_card_off(220, 144, 336, 232);
                draw_card_off(572, 144, 304, 232);
                draw_card_off(220, 392, 656, 158);
                draw_zone_map(hdc, ui, 234 + map_ox, 174 + map_oy, 308, 174);
            }
            1 => {
                draw_card_off(220, 144, 656, 128);
                draw_card_off(220, 286, 656, 152);
                draw_card_off(220, 452, 656, 110);
            }
            2 => {
                draw_card_off(220, 144, 656, 276);
                draw_card_off(220, 434, 656, 128);
                draw_zone_map(hdc, ui, 338 + map_ox, 166 + map_oy, 420, 232);
            }
            3 => {
                draw_card_off(220, 144, 656, 198);
                draw_card_off(220, 356, 656, 206);
            }
            4 => {
                draw_card_off(220, 144, 656, 126);
                draw_card_off(220, 284, 656, 142);
                draw_card_off(220, 440, 656, 122);
            }
            5 => {
                draw_card_off(220, 144, 656, 156);
                draw_card_off(220, 314, 656, 112);
                draw_card_off(220, 440, 656, 122);
            }
            _ => {}
        }

        // Footer bar + top hairline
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
            // Skip relayout while minimized (SIZE_MINIMIZED = 1).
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
            APP_UI.with(|c| {
                if let Ok(g) = c.try_borrow() {
                    if let Some(ui) = g.as_ref() {
                        paint_window(ui, hdc, &client);
                    }
                }
            });
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let changed = APP_UI.with(|c| {
                let mut g = c.try_borrow_mut().ok()?;
                let ui = g.as_mut()?;
                let h = hit_test_nav(x, y, ui.dpi);
                if h != ui.hover_page {
                    ui.hover_page = h;
                    Some(ui.dpi)
                } else {
                    None
                }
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
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let hit = APP_UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().and_then(|ui| hit_test_nav(x, y, ui.dpi)))
            });
            if let Some(page) = hit {
                switch_page_unlocked(page);
            }
            LRESULT(0)
        }
        m if (WM_SELECT_PAGE..WM_SELECT_PAGE + PAGE_COUNT as u32).contains(&m) => {
            switch_page_unlocked((m - WM_SELECT_PAGE) as usize);
            LRESULT(0)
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
                        ID_CMB_VOL_EDGE | ID_CMB_BRI_EDGE | ID_CMB_LEFT_ACT | ID_CMB_TOP_ACT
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
                        // Keep the user on the current slot so unsaved edits are never silently discarded.
                        unsafe {
                            SendMessageW(
                                lst,
                                LB_SETCURSEL,
                                Some(WPARAM(prev_idx)),
                                Some(LPARAM(0)),
                            );
                        }
                        set_status_unlocked(&format!("Fix current slot first: {e}"), 2);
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
                    sync_slot_editor_visibility_unlocked(page, ty);
                }
                return LRESULT(0);
            }
            // Only respond to real clicks (BN_CLICKED == 0) on buttons and checkboxes.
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
                                "Gestures enabled."
                            } else {
                                "Gestures disabled."
                            },
                            if val { 1 } else { 0 },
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
                                "Gestures paused."
                            } else {
                                "Gestures resumed."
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
                                        "Start with Windows enabled (--background)."
                                    } else {
                                        "Start with Windows disabled."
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
                        let ed = APP_UI.with(|c| {
                            c.try_borrow()
                                .ok()
                                .and_then(|g| g.as_ref().map(|u| u.ed_exe))
                        });
                        if let Some(h) = ed {
                            set_txt(h, &chosen);
                        }
                    }
                }
                ID_BTN_APPLY_SLOT => match commit_current_slot_to_draft_unlocked() {
                    Ok(()) => set_status_unlocked(
                        "Corner slot updated. Click Save & Apply to persist.",
                        1,
                    ),
                    Err(e) => set_status_unlocked(&e, 2),
                },
                ID_BTN_TEST_SLOT => {
                    let snap = APP_UI.with(|c| {
                        let g = c.try_borrow().ok()?;
                        let ui = g.as_ref()?;
                        Some((
                            Arc::clone(&ui.controller),
                            read_slot_editor_action(
                                ui.cmb_act_type,
                                ui.cmb_hotkey,
                                ui.ed_exe,
                                ui.ed_args,
                                ui.ed_url,
                            ),
                        ))
                    });
                    if let Some((ctrl, action)) = snap {
                        if matches!(action, ActionConfig::LockScreen) {
                            let ans = unsafe {
                                MessageBoxW(
                                    Some(hwnd),
                                    PCWSTR(
                                        wide("Lock your PC now to test this corner action?")
                                            .as_ptr(),
                                    ),
                                    PCWSTR(wide("Confirm Lock PC Test").as_ptr()),
                                    MB_YESNO | MB_ICONQUESTION,
                                )
                            };
                            if ans.0 != IDYES {
                                return LRESULT(0);
                            }
                        }
                        match ctrl.test_action(&action) {
                            Ok(m) => {
                                if let ActionConfig::RunHotkey { preset } = &action {
                                    set_status_unlocked(
                                        &format!(
                                            "Sent {} to active window (EdgeTap had focus).",
                                            preset.name()
                                        ),
                                        1,
                                    );
                                } else {
                                    set_status_unlocked(&m, 1);
                                }
                            }
                            Err(e) => set_status_unlocked(&e, 2),
                        }
                    }
                }
                ID_BTN_TEST_VOL => {
                    let ctrl = APP_UI.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| Arc::clone(&u.controller)))
                    });
                    if let Some(ctrl) = ctrl {
                        let r = ctrl.test_volume_pulse();
                        refresh_live_status_from_external();
                        match r {
                            Ok(m) => set_status_unlocked(&m, 1),
                            Err(e) => set_status_unlocked(&e, 2),
                        }
                    }
                }
                ID_BTN_TEST_BRI => {
                    let ctrl = APP_UI.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| Arc::clone(&u.controller)))
                    });
                    if let Some(ctrl) = ctrl {
                        let r = ctrl.test_brightness_pulse();
                        refresh_live_status_from_external();
                        match r {
                            Ok(m) => set_status_unlocked(&m, 1),
                            Err(e) => set_status_unlocked(&e, 2),
                        }
                    }
                }
                ID_BTN_DIAG | ID_BTN_DIAG_DXVA2 => {
                    let ctrl = APP_UI.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| Arc::clone(&u.controller)))
                    });
                    if let Some(ctrl) = ctrl {
                        let dxva2 = id == ID_BTN_DIAG_DXVA2;
                        match ctrl.export_diagnostics(dxva2) {
                            Ok(p) => match open_with_shell(&p.to_string_lossy()) {
                                Ok(()) => set_status_unlocked(
                                    if dxva2 {
                                        "DXVA2 diagnostics report opened."
                                    } else {
                                        "Diagnostics report opened."
                                    },
                                    1,
                                ),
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
                    let p = APP_UI.with(|c| {
                        c.try_borrow().ok().and_then(|g| {
                            g.as_ref().map(|u| u.controller.config_dir().to_path_buf())
                        })
                    });
                    if let Some(dir) = p {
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
                            PCWSTR(wide("Reset all EdgeTap zones, edges, recognition timings, corner actions, and startup toggle back to defaults?").as_ptr()),
                            PCWSTR(wide("Reset EdgeTap Defaults").as_ptr()),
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
                                set_status_unlocked(
                                    "Reset all settings and startup toggle to defaults.",
                                    1,
                                );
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
                                wide(
                                    "Uninstall EdgeTap completely?\r\n\r\nThis will stop EdgeTap, reset all settings (deleting config, backups, and logs), remove shortcuts and autostart, and delete all app files automatically.",
                                )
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
                        let has_uninstaller = uninstaller.as_ref().is_some_and(|p| p.is_file());
                        if let (Some(un_exe), Some(inst_dir)) = (uninstaller, install_dir) {
                            if has_uninstaller {
                                let mut cmd = std::process::Command::new(&un_exe);
                                cmd.args(["--uninstall", "--silent", "--delete-settings"])
                                    .arg("--install-dir")
                                    .arg(&inst_dir)
                                    .creation_flags(0x0000_0208); // CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS
                                match cmd.spawn() {
                                    Ok(_) => {
                                        close_and_dispose();
                                        (cbs.on_exit_requested)();
                                    }
                                    Err(e) => {
                                        set_status_unlocked(
                                            &format!("Failed to launch uninstaller: {e}"),
                                            2,
                                        );
                                    }
                                }
                                return LRESULT(0);
                            }
                            // Portable fallback: reset autostart, delete saved settings/logs & local config.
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
                                    PCWSTR(
                                        wide("EdgeTap settings, logs, and autostart were reset and deleted.\r\n\r\nYou can now delete the portable folder.")
                                            .as_ptr(),
                                    ),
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
    // WS_OVERLAPPEDWINDOW provides native Minimize, Maximize/Restore, Close, Snap Layouts, and resize borders.
    let style = WS_OVERLAPPEDWINDOW;
    let (win_w, win_h) = calc_win_size(WIN_W, WIN_H, style, dpi);
    let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let title = wide("EdgeTap — Touchpad Edge Customizer");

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
    let btn_st = hid | WS_TABSTOP.0;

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
        hwnd, dpi, "STATIC", "", base, 64, 39, 690, 18, 0, font_small, None,
    );

    // Footer chrome
    let status_lbl = mk(
        hwnd, dpi, "STATIC", "Ready.", base, 20, 602, 510, 20, 0, font_small, None,
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Reset...",
        base | WS_TABSTOP.0,
        540,
        597,
        78,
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
        base | WS_TABSTOP.0,
        626,
        597,
        112,
        30,
        ID_BTN_HIDE,
        font_reg,
        None,
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Save && Apply",
        base | WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
        746,
        597,
        132,
        30,
        ID_BTN_SAVE,
        font_bold,
        None,
    );

    let mut pages: [Vec<HWND>; PAGE_COUNT] = Default::default();

    // ===== PAGE 0: OVERVIEW =====
    let p0 = &mut pages[0];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "LIVE TOUCHPAD MAP",
        hid,
        236,
        152,
        240,
        18,
        0,
        font_bold,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Mint: Corners  |  Cyan: Vol  |  Amber: Bright",
        hid,
        234,
        353,
        314,
        16,
        0,
        font_small,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "SYSTEM STATUS",
        hid,
        588,
        152,
        240,
        18,
        0,
        font_bold,
        Some(p0),
    );
    let ov_status_lines = [
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            588,
            178,
            272,
            18,
            0,
            font_small,
            Some(p0),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            588,
            201,
            272,
            18,
            0,
            font_small,
            Some(p0),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            588,
            224,
            272,
            18,
            0,
            font_small,
            Some(p0),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            588,
            247,
            272,
            18,
            0,
            font_small,
            Some(p0),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            588,
            270,
            272,
            18,
            0,
            font_small,
            Some(p0),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            588,
            293,
            272,
            18,
            0,
            font_small,
            Some(p0),
        ),
    ];
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Test Vol",
        btn_st,
        588,
        330,
        84,
        28,
        ID_BTN_TEST_VOL,
        font_reg,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Test Bri",
        btn_st,
        680,
        330,
        84,
        28,
        ID_BTN_TEST_BRI,
        font_reg,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Diagnostics",
        btn_st,
        772,
        330,
        88,
        28,
        ID_BTN_DIAG,
        font_reg,
        Some(p0),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "QUICK CONTROLS & STARTUP",
        hid,
        238,
        404,
        300,
        18,
        0,
        font_bold,
        Some(p0),
    );
    let chk_enabled_live = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Enable gestures now (live)",
        chk_st,
        238,
        430,
        270,
        22,
        ID_CHK_ENABLED_LIVE,
        font_reg,
        Some(p0),
    );
    let chk_pause_live = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Pause all gestures (live)",
        chk_st,
        238,
        458,
        270,
        22,
        ID_CHK_PAUSE_LIVE,
        font_reg,
        Some(p0),
    );
    let chk_start_enabled = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Start with gestures enabled on launch",
        chk_st,
        238,
        486,
        280,
        22,
        0,
        font_reg,
        Some(p0),
    );
    let chk_autostart = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Start with Windows (minimized to tray)",
        chk_st,
        540,
        430,
        310,
        22,
        ID_CHK_AUTOSTART,
        font_reg,
        Some(p0),
    );
    let chk_show_osd = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Show floating OSD feedback pill",
        chk_st,
        540,
        458,
        310,
        22,
        0,
        font_reg,
        Some(p0),
    );
    let chk_show_notifs = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Show tray notifications",
        chk_st,
        540,
        486,
        310,
        22,
        0,
        font_reg,
        Some(p0),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Hold Alt while sliding/tapping (change in Detection & Rules). Close hides to tray (~2 MB RAM).",
        hid,
        238,
        520,
        622,
        18,
        0,
        font_small,
        Some(p0),
    );

    // ===== PAGE 1: EDGES & SLIDERS =====
    let p1 = &mut pages[1];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "VOLUME SLIDER",
        hid,
        238,
        152,
        240,
        18,
        0,
        font_bold,
        Some(p1),
    );
    let chk_vol_en = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Enable volume",
        chk_st,
        238,
        178,
        130,
        22,
        ID_CHK_VOL_EN,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Edge:",
        hid,
        384,
        181,
        40,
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
        424,
        177,
        94,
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
        "Axis:",
        hid,
        536,
        181,
        36,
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
        177,
        100,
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
        "Invert direction",
        chk_st,
        692,
        178,
        160,
        22,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "%/pad:",
        hid,
        238,
        222,
        46,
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
        286,
        219,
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
        360,
        222,
        44,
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
        408,
        219,
        50,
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
        472,
        222,
        46,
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
        520,
        219,
        50,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Rate Hz:",
        hid,
        584,
        222,
        52,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_vol_hz = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        640,
        219,
        48,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Test Volume",
        btn_st,
        742,
        217,
        114,
        28,
        ID_BTN_TEST_VOL,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "BRIGHTNESS SLIDER",
        hid,
        238,
        294,
        260,
        18,
        0,
        font_bold,
        Some(p1),
    );
    let chk_bri_en = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Enable brightness",
        chk_st,
        238,
        320,
        138,
        22,
        ID_CHK_BRI_EN,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Edge:",
        hid,
        384,
        323,
        40,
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
        424,
        319,
        94,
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
        "Axis:",
        hid,
        536,
        323,
        36,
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
        100,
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
        "Invert direction",
        chk_st,
        692,
        320,
        160,
        22,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "%/pad:",
        hid,
        238,
        364,
        46,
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
        286,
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
        360,
        364,
        44,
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
        408,
        361,
        50,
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
        472,
        364,
        46,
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
        520,
        361,
        50,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Rate Hz:",
        hid,
        584,
        364,
        52,
        18,
        0,
        font_small,
        Some(p1),
    );
    let ed_bri_hz = mk(
        hwnd,
        dpi,
        "EDIT",
        "8",
        ed_st,
        640,
        361,
        48,
        24,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Test Brightness",
        btn_st,
        742,
        359,
        114,
        28,
        ID_BTN_TEST_BRI,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Backend:",
        hid,
        238,
        404,
        58,
        18,
        0,
        font_small,
        Some(p1),
    );
    let cmb_bri_backend = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        298,
        400,
        186,
        100,
        0,
        font_reg,
        Some(p1),
    );
    add_combo_items(cmb_bri_backend, &["WMI Internal Panel", "Disabled"]);
    let chk_bri_dxva2 = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Allow optional DXVA2 external monitor probe",
        chk_st,
        504,
        402,
        352,
        22,
        0,
        font_reg,
        Some(p1),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "EXTRA EDGES (LEFT & TOP)",
        hid,
        238,
        462,
        300,
        18,
        0,
        font_bold,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Left Edge:",
        hid,
        238,
        492,
        68,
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
        308,
        488,
        160,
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
        "Invert Left",
        chk_st,
        482,
        490,
        104,
        22,
        0,
        font_reg,
        Some(p1),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Step % (scroll/tab/seek):",
        hid,
        604,
        492,
        152,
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
        762,
        489,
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
        "Top Edge:",
        hid,
        238,
        528,
        68,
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
        308,
        524,
        160,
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
        "Invert Top",
        chk_st,
        482,
        526,
        104,
        22,
        0,
        font_reg,
        Some(p1),
    );

    // ===== PAGE 2: ZONES & PREVIEW =====
    let p2 = &mut pages[2];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "EDGE & CORNER ZONE RATIOS (%)",
        hid,
        238,
        444,
        300,
        18,
        0,
        font_bold,
        Some(p2),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Left Edge %",
        hid,
        238,
        474,
        88,
        18,
        0,
        font_small,
        Some(p2),
    );
    let ed_left = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        330,
        471,
        64,
        24,
        ID_ED_LEFT,
        font_reg,
        Some(p2),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Top Edge %",
        hid,
        446,
        474,
        84,
        18,
        0,
        font_small,
        Some(p2),
    );
    let ed_top = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        536,
        471,
        64,
        24,
        ID_ED_TOP,
        font_reg,
        Some(p2),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Right Edge %",
        hid,
        654,
        474,
        88,
        18,
        0,
        font_small,
        Some(p2),
    );
    let ed_right = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        748,
        471,
        64,
        24,
        ID_ED_RIGHT,
        font_reg,
        Some(p2),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Bottom Edge %",
        hid,
        238,
        509,
        90,
        18,
        0,
        font_small,
        Some(p2),
    );
    let ed_bottom = mk(
        hwnd,
        dpi,
        "EDIT",
        "12",
        ed_st,
        330,
        506,
        64,
        24,
        ID_ED_BOTTOM,
        font_reg,
        Some(p2),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Corner Width %",
        hid,
        446,
        509,
        88,
        18,
        0,
        font_small,
        Some(p2),
    );
    let ed_corner_w = mk(
        hwnd,
        dpi,
        "EDIT",
        "18",
        ed_st,
        536,
        506,
        64,
        24,
        ID_ED_CORNER_W,
        font_reg,
        Some(p2),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Corner Height %",
        hid,
        654,
        509,
        92,
        18,
        0,
        font_small,
        Some(p2),
    );
    let ed_corner_h = mk(
        hwnd,
        dpi,
        "EDIT",
        "18",
        ed_st,
        748,
        506,
        64,
        24,
        ID_ED_CORNER_H,
        font_reg,
        Some(p2),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Valid edges: 3–35%  |  Corners: 6–35% (corners take strict priority over strips; 2 × Corner < 90%).",
        hid,
        238,
        538,
        620,
        18,
        0,
        font_small,
        Some(p2),
    );

    // ===== PAGE 3: CORNER ACTIONS =====
    let p3 = &mut pages[3];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "ALL 8 CORNER TAP SLOTS  (click a row to customize)",
        hid,
        238,
        152,
        460,
        18,
        0,
        font_bold,
        Some(p3),
    );
    let lst_slots = mk(
        hwnd,
        dpi,
        "LISTBOX",
        "",
        hid | WS_TABSTOP.0 | WS_BORDER.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32 | LBS_USETABSTOPS,
        236,
        175,
        624,
        154,
        ID_LST_SLOTS,
        font_reg,
        Some(p3),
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
        238,
        368,
        420,
        18,
        0,
        font_bold,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Action Type:",
        hid,
        238,
        400,
        80,
        18,
        0,
        font_small,
        Some(p3),
    );
    let cmb_act_type = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        322,
        396,
        260,
        220,
        ID_CMB_ACT_TYPE,
        font_reg,
        Some(p3),
    );
    add_combo_items(cmb_act_type, &ACT_TYPE_LABELS);
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Test Action",
        btn_st,
        744,
        394,
        114,
        28,
        ID_BTN_TEST_SLOT,
        font_reg,
        Some(p3),
    );

    let lbl_hotkey = mk(
        hwnd,
        dpi,
        "STATIC",
        "Hotkey:",
        hid,
        238,
        439,
        80,
        18,
        0,
        font_small,
        Some(p3),
    );
    let cmb_hotkey = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        322,
        435,
        310,
        250,
        0,
        font_reg,
        Some(p3),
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
        "Executable:",
        hid,
        238,
        439,
        80,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_exe = mk(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        322,
        435,
        426,
        25,
        0,
        font_reg,
        Some(p3),
    );
    let btn_browse_app = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Browse...",
        btn_st,
        758,
        434,
        100,
        27,
        ID_BTN_BROWSE_APP,
        font_reg,
        Some(p3),
    );
    let lbl_args = mk(
        hwnd,
        dpi,
        "STATIC",
        "Arguments:",
        hid,
        238,
        475,
        80,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_args = mk(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        322,
        471,
        536,
        25,
        0,
        font_reg,
        Some(p3),
    );

    let lbl_url = mk(
        hwnd,
        dpi,
        "STATIC",
        "URL:",
        hid,
        238,
        439,
        80,
        18,
        0,
        font_small,
        Some(p3),
    );
    let ed_url = mk(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        322,
        435,
        536,
        25,
        0,
        font_reg,
        Some(p3),
    );
    let lbl_act_hint = mk(
        hwnd,
        dpi,
        "STATIC",
        "",
        hid,
        322,
        502,
        536,
        18,
        0,
        font_small,
        Some(p3),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Use light finger taps (physical clickpad clicks pass through as mouse clicks).",
        hid,
        238,
        530,
        490,
        18,
        0,
        font_small,
        Some(p3),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Apply to Slot",
        btn_st,
        744,
        524,
        114,
        28,
        ID_BTN_APPLY_SLOT,
        font_bold,
        Some(p3),
    );

    // ===== PAGE 4: DETECTION & RULES =====
    let p4 = &mut pages[4];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "INPUT MODE & SAFETY",
        hid,
        238,
        152,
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
        "Input Mode:",
        hid,
        238,
        181,
        78,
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
        320,
        177,
        268,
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
        "Pause Key:",
        hid,
        606,
        181,
        72,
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
        682,
        177,
        174,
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
        "Activation:",
        hid,
        238,
        214,
        78,
        18,
        0,
        font_small,
        Some(p4),
    );
    let cmb_act_mod = mk(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        320,
        210,
        210,
        140,
        0,
        font_reg,
        Some(p4),
    );
    add_combo_items(cmb_act_mod, &ACTIVATION_MOD_LABELS);
    let chk_system_osd = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Use Windows system slider bar (Vol / Bri)",
        chk_st,
        550,
        212,
        314,
        22,
        0,
        font_reg,
        Some(p4),
    );
    let chk_auto_fb = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Auto screen-edge fallback if no PTP device",
        chk_st,
        238,
        242,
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
        "Auto-pause in fullscreen games / presentations",
        chk_st,
        550,
        242,
        314,
        22,
        0,
        font_reg,
        Some(p4),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "GESTURE RECOGNITION TUNING",
        hid,
        238,
        294,
        300,
        18,
        0,
        font_bold,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Deadzone %",
        hid,
        238,
        323,
        74,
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
        316,
        320,
        56,
        24,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Tap max ms",
        hid,
        392,
        323,
        74,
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
        470,
        320,
        56,
        24,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Tap gap ms",
        hid,
        546,
        323,
        72,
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
        622,
        320,
        56,
        24,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Drift %",
        hid,
        700,
        323,
        46,
        18,
        0,
        font_small,
        Some(p4),
    );
    let ed_tap_drift = mk(
        hwnd,
        dpi,
        "EDIT",
        "2.0",
        ed_st,
        750,
        320,
        56,
        24,
        0,
        font_reg,
        Some(p4),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "Debounce ms",
        hid,
        238,
        360,
        78,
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
        316,
        357,
        56,
        24,
        0,
        font_reg,
        Some(p4),
    );
    let chk_exact_count = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Exact tap count (Double waits for Triple)",
        chk_st,
        392,
        358,
        266,
        22,
        0,
        font_reg,
        Some(p4),
    );
    let chk_cancel_multi = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Cancel on multi-finger",
        chk_st,
        668,
        358,
        190,
        22,
        0,
        font_reg,
        Some(p4),
    );
    let chk_palm_reject = mk(
        hwnd,
        dpi,
        "BUTTON",
        "Palm rejection (require confident Precision Touchpad contacts)",
        chk_st,
        238,
        392,
        460,
        22,
        0,
        font_reg,
        Some(p4),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "EXCLUSIONS & ALLOWED URL SCHEMES",
        hid,
        238,
        450,
        360,
        18,
        0,
        font_bold,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Excluded apps (comma or newline separated, e.g. game.exe):",
        hid,
        238,
        474,
        360,
        18,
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
        238,
        495,
        356,
        54,
        0,
        font_reg,
        Some(p4),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "Extra URL schemes (beyond http/https):",
        hid,
        616,
        474,
        244,
        18,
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
        616,
        495,
        242,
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
        616,
        526,
        246,
        22,
        0,
        font_small,
        Some(p4),
    );

    // ===== PAGE 5: SYSTEM & TOOLS =====
    let p5 = &mut pages[5];
    mk(
        hwnd,
        dpi,
        "STATIC",
        "HARDWARE & DIAGNOSTICS SUMMARY",
        hid,
        238,
        152,
        340,
        18,
        0,
        font_bold,
        Some(p5),
    );
    let sys_info_lines = [
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            238,
            178,
            620,
            18,
            0,
            font_small,
            Some(p5),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            238,
            198,
            620,
            18,
            0,
            font_small,
            Some(p5),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            238,
            218,
            620,
            18,
            0,
            font_small,
            Some(p5),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            238,
            238,
            620,
            18,
            0,
            font_small,
            Some(p5),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            238,
            258,
            620,
            18,
            0,
            font_small,
            Some(p5),
        ),
        mk(
            hwnd,
            dpi,
            "STATIC",
            "",
            hid,
            238,
            278,
            620,
            18,
            0,
            font_small,
            Some(p5),
        ),
    ];

    mk(
        hwnd,
        dpi,
        "STATIC",
        "TOOLS & MAINTENANCE",
        hid,
        238,
        322,
        280,
        18,
        0,
        font_bold,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Run Diagnostics",
        btn_st,
        238,
        348,
        146,
        29,
        ID_BTN_DIAG,
        font_reg,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Probe DXVA2 Monitors",
        btn_st,
        396,
        348,
        166,
        29,
        ID_BTN_DIAG_DXVA2,
        font_reg,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Edit config.toml",
        btn_st,
        574,
        348,
        134,
        29,
        ID_BTN_OPEN_TOML,
        font_reg,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Open Folder",
        btn_st,
        720,
        348,
        136,
        29,
        ID_BTN_OPEN_FOLDER,
        font_reg,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Reset to Defaults...",
        btn_st,
        238,
        386,
        156,
        29,
        ID_BTN_RESET,
        font_reg,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Exit EdgeTap",
        btn_st,
        406,
        386,
        134,
        29,
        ID_BTN_EXIT_APP,
        font_reg,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "BUTTON",
        "Uninstall EdgeTap...",
        btn_st,
        552,
        386,
        156,
        29,
        ID_BTN_UNINSTALL_APP,
        font_reg,
        Some(p5),
    );

    mk(
        hwnd,
        dpi,
        "STATIC",
        "QUICK GUIDE & PRIVACY",
        hid,
        238,
        450,
        280,
        18,
        0,
        font_bold,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "• Hold Alt (default) and slide Right / Bottom edges for Volume & Brightness (native/Win11-style bar).",
        hid,
        238,
        476,
        622,
        18,
        0,
        font_small,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "• Double-tap or triple-tap any corner for mute, mic mute, lock PC, hotkeys, apps, or URLs.",
        hid,
        238,
        496,
        622,
        18,
        0,
        font_small,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "• Use ptp_probe.exe --interactive --seconds 30 in the install folder to test raw touchpad packets.",
        hid,
        238,
        516,
        622,
        18,
        0,
        font_small,
        Some(p5),
    );
    mk(
        hwnd,
        dpi,
        "STATIC",
        "• 100% local & private: zero telemetry, zero networking, zero keystroke or window-title logging.",
        hid,
        238,
        536,
        622,
        18,
        0,
        font_small,
        Some(p5),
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
            ov_status_lines,
            chk_enabled_live,
            chk_pause_live,
            chk_start_enabled,
            chk_autostart,
            chk_show_osd,
            chk_show_notifs,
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
            ed_step_ratio,
            ed_left,
            ed_top,
            ed_right,
            ed_bottom,
            ed_corner_w,
            ed_corner_h,
            lst_slots,
            lbl_slot_editing,
            cmb_act_type,
            lbl_hotkey,
            cmb_hotkey,
            lbl_exe,
            ed_exe,
            btn_browse_app,
            lbl_args,
            ed_args,
            lbl_url,
            ed_url,
            lbl_act_hint,
            cmb_mode,
            cmb_pause_hk,
            cmb_act_mod,
            chk_system_osd,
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
            sys_info_lines,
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
        });
    });

    populate_all_fields_unlocked(&init_cfg);
    switch_page_unlocked(0);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(hwnd) };
}
