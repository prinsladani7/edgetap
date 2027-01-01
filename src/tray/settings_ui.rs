//! True-black + light-blue native Win32/GDI interface for EdgeTap (`940 x 660`, PerMonitorV2).
//!
//! Styled after modern Windows 11 dark settings apps:
//! - 8-section sidebar (`General`, `Sliders`, `Corners`, `Shapes`, `Zones`, `Advanced`, `Privacy`, `About`)
//! - Smooth 60 fps sliding light-blue active nav pill & animated toggle switches (0% idle CPU)
//! - Bootstrap-style dark confirmation modal for resetting settings with scrim backdrop
//! - Zero-flicker offscreen double-buffering (`WS_CLIPCHILDREN` + `BitBlt` + `WM_SETREDRAW`)
//! - Instant auto-save on toggles, segmented controls, dropdowns, and corner selections
//! - Real `Privacy` logging toggle & real GitHub Releases updater with BCrypt SHA-256 verification

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FONT_CHARSET, FONT_CLIP_PRECISION,
    FONT_OUTPUT_PRECISION, FONT_QUALITY, FW_NORMAL, FW_SEMIBOLD, FillRect, GdiFlush,
    GetStockObject, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect, LineTo, MoveToEx, NULL_BRUSH,
    PAINTSTRUCT, PS_SOLID, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, SRCCOPY,
    ScreenToClient, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellLinkW, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
    ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CBS_DROPDOWNLIST, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ES_AUTOHSCROLL, ES_MULTILINE, ES_WANTRETURN, GetClientRect, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, HICON, HMENU, ICON_BIG, ICON_SMALL,
    IDC_HAND, IsWindow, KillTimer, LBS_NOTIFY, LWA_ALPHA, LoadCursorW, MB_ICONERROR,
    MB_ICONQUESTION, MB_OK, MB_YESNO, MINMAXINFO, MSG, MessageBoxW, PostMessageW, PostQuitMessage,
    RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, SWP_NOACTIVATE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW, SetCursor, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ERASEBKGND, WM_GETMINMAXINFO,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MEASUREITEM, WM_MOUSEMOVE, WM_PAINT, WM_QUIT,
    WM_SETCURSOR, WM_SETFONT, WM_SETICON, WM_SETREDRAW, WM_SIZE, WM_TIMER, WNDCLASSW, WS_BORDER,
    WS_CHILD, WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_POPUP,
    WS_TABSTOP, WS_VSCROLL,
};
use windows::core::{Interface, PCSTR, PCWSTR, PWSTR};

use crate::app::{AppController, is_autostart_enabled, set_autostart_enabled, trim_working_set};
use crate::config::{
    APPS_FOLDER_PREFIX, ActionConfig, ActivationModifier, Axis, BUILT_IN_APPS,
    BrightnessBackendKind, Edge, EdgeAction, EdgeTapConfig, HotkeyPreset, InputMode, PauseHotkey,
    friendly_app_label, normalize_website_input,
};
use crate::events::{Corner, ShapeKind, TapCount};
use crate::updater::{GITHUB_RELEASES_PAGE, UpdateStatus, launch_verified_update};

// True Black + Light Blue Dark Palette (COLORREF = 0x00BBGGRR)
const COL_BG_MAIN: COLORREF = COLORREF(0x000D_0A0A); // #0A0A0D deep OLED black
const COL_BG_SIDEBAR: COLORREF = COLORREF(0x0007_0505); // #050507 pure black sidebar
const COL_DIVIDER: COLORREF = COLORREF(0x0024_1C18); // #181C24 crisp hairline divider
const COL_CARD_BG: COLORREF = COLORREF(0x0019_1311); // #111319 dark elevated card
const COL_CARD_HOVER: COLORREF = COLORREF(0x0024_1B18); // #181B24 subtle hover card
const COL_CARD_BORDER: COLORREF = COLORREF(0x0033_2621); // #212633 crisp border
const COL_INPUT_BG: COLORREF = COLORREF(0x0023_1A16); // #161A23 dark input surface
const COL_ACCENT: COLORREF = COLORREF(0x00FF_B856); // #56B8FF crisp light blue
const COL_ACCENT_HOVER: COLORREF = COLORREF(0x00FF_CE82); // #82CEFF bright ice-blue hover
const COL_ACCENT_PRESSED: COLORREF = COLORREF(0x00F0_9933); // #3399F0 deeper sky-blue press
const COL_ACCENT_BG: COLORREF = COLORREF(0x0033_210C); // #0C2133 subtle light-blue active pill fill
const COL_ON_ACCENT: COLORREF = COLORREF(0x0020_1306); // #061320 high-contrast dark ink on light blue
const COL_KNOB_ON: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF crisp white knob on light blue
const COL_TOGGLE_OFF: COLORREF = COLORREF(0x0036_2B26); // #262B36 muted OFF track
const COL_TOGGLE_OFF_BDR: COLORREF = COLORREF(0x004A_3B34); // #343B4A OFF track border
const COL_KNOB_LIGHT: COLORREF = COLORREF(0x00F0_E8E2); // #E2E8F0 crisp light knob
const COL_KNOB_DARK: COLORREF = COLORREF(0x0018_100B); // #0B1018 subtle rim dark
const COL_SEG_BG: COLORREF = COLORREF(0x0012_0D0B); // #0B0D12 segmented tray
const COL_BTN_BG: COLORREF = COLORREF(0x0038_2613); // #132638 cool dark sky-slate pill button
const COL_BTN_HOVER: COLORREF = COLORREF(0x004F_361B); // #1B364F light-blue-tinted hover button
const COL_BTN_PRESSED: COLORREF = COLORREF(0x0029_1B0D); // #0D1B29 pressed button
const COL_BTN_BORDER: COLORREF = COLORREF(0x006E_4D27); // #274D6E subtle light-blue border
const COL_DANGER_BG: COLORREF = COLORREF(0x0018_132A); // #2A1318 soft crimson card/pill
const COL_DANGER_HOVER: COLORREF = COLORREF(0x0021_1A3A); // #3A1A21
const COL_DANGER_BORDER: COLORREF = COLORREF(0x0030_256B); // #6B2530
const COL_DANGER_TEXT: COLORREF = COLORREF(0x0071_71F8); // #F87171 soft coral
const COL_TEXT_PRIMARY: COLORREF = COLORREF(0x00FC_F5F1); // #F1F5FC crisp cool white
const COL_TEXT_SEC: COLORREF = COLORREF(0x00B2_9B8E); // #8E9BB2 clean slate gray
const COL_TEXT_MUTED: COLORREF = COLORREF(0x0080_6B5E); // #5E6B80 subtle label
const COL_STATUS_OK: COLORREF = COLORREF(0x0081_B910); // #10B981 crisp emerald green
const COL_PAD_BG: COLORREF = COLORREF(0x000A_0706); // #06070A pure black touchpad
const COL_VOL_FILL: COLORREF = COLORREF(0x00F8_BD38); // #38BDF8 sky cyan volume
const COL_BRI_FILL: COLORREF = COLORREF(0x003F_A8F5); // #F5A83F warm amber brightness
const COL_SCROLL_FILL: COLORREF = COLORREF(0x00F6_5C8B); // #8B5CF6 violet scroll
const COL_TAB_FILL: COLORREF = COLORREF(0x00F1_6663); // #6366F1 indigo tabs
const COL_SEEK_FILL: COLORREF = COLORREF(0x006E_5EF4); // #F45E6E rose video seek
const COL_CORNER_FILL: COLORREF = COLORREF(0x0081_B910); // #10B981 mint corners
const COL_DISABLED_STRIP: COLORREF = COLORREF(0x002B_2420);

const WIN_W: i32 = 940;
const WIN_H: i32 = 660;
const SB_W: i32 = 226;
const NAV_Y0: i32 = 76;
const NAV_H: i32 = 38;
const NAV_GAP: i32 = 4;

const PAGE_COUNT: usize = 8;
const NAV_LABELS: [&str; PAGE_COUNT] = [
    "General", "Sliders", "Corners", "Shapes", "Zones", "Advanced", "Privacy", "About",
];

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_SELECT_PAGE: u32 = 0x8000 + 50;
const WM_UPDATE_REFRESH: u32 = 0x8000 + 60;
const TIMER_ANIM: usize = 7001;

const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CB_ADDSTRING: u32 = 0x0143;
const LB_ADDSTRING: u32 = 0x0180;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_GETCURSEL: u32 = 0x0188;
const LB_GETTEXT: u32 = 0x0189;
const LB_GETTEXTLEN: u32 = 0x018A;
const LB_SETCURSEL: u32 = 0x0186;
const LB_SETITEMHEIGHT: u32 = 0x01A0;
const LBS_OWNERDRAWFIXED: u32 = 0x0010;
const LBS_HASSTRINGS: u32 = 0x0040;
const ODS_SELECTED: u32 = 0x0001;
const ES_AUTOVSCROLL: u32 = 0x0040;
const COL_LIST_SEL_BG: COLORREF = COLORREF(0x003A_250D); // #0D253A light-blue row selection
const SS_NOPREFIX: u32 = 0x0080;
const CBN_SELCHANGE: usize = 1;
const LBN_SELCHANGE: usize = 1;
const EN_CHANGE: usize = 0x0300;
const EM_SETMARGINS: u32 = 0x00D3;
const EC_LEFTMARGIN_RIGHTMARGIN: usize = 0x0003;
const IDYES: i32 = 6;
const WS_EX_NOPARENTNOTIFY: u32 = 0x0000_0004;

// Child control IDs
const ID_CMB_BOTTOM_ACT: usize = 3020;
const ID_CMB_LEFT_ACT: usize = 3021;
const ID_CMB_TOP_ACT: usize = 3022;
const ID_LST_SLOTS: usize = 3040;
const ID_CMB_ACT_TYPE: usize = 3041;
const ID_CMB_HOTKEY: usize = 3044;
const ID_CMB_APP_LIST: usize = 3045;
const ID_ED_URL: usize = 3046;
const ID_CMB_MODE: usize = 3050;
const ID_CMB_PAUSE_HK: usize = 3051;
const ID_CMB_BRI_BACKEND: usize = 3052;
const ID_LST_SHAPES: usize = 3060;
const ID_CMB_SHAPE_ACT_TYPE: usize = 3061;
const ID_CMB_SHAPE_HOTKEY: usize = 3062;
const ID_CMB_SHAPE_APP_LIST: usize = 3063;
const ID_ED_SHAPE_URL: usize = 3064;

const EDGE_SHORT: [&str; 4] = ["Right", "Bottom", "Left", "Top"];
const AXIS_SHORT: [&str; 2] = ["Up/Down", "L/R"];
const TRIG_SHORT: [&str; 4] = ["Alt", "Ctrl", "Shift", "Off"];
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
const INPUT_MODE_LABELS: [&str; 5] = [
    "Touchpad (Auto — Best)",
    "Touchpad RawInput only",
    "Touchpad WM_POINTER (window)",
    "Screen edges (mouse fallback)",
    "Disabled",
];
const PAUSE_HOTKEY_LABELS: [&str; 3] = ["None", "Ctrl+Alt+P", "Ctrl+Alt+Shift+E"];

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum SliderId {
    VolSpeed,
    VolMin,
    VolMax,
    BriSpeed,
    BriMin,
    BriMax,
    StepRatio,
    ZoneLeft,
    ZoneTop,
    ZoneRight,
    ZoneBottom,
    ZoneCornerW,
    ZoneCornerH,
    VolHz,
    BriHz,
    Deadzone,
    TapDuration,
    TapInterval,
    TapDrift,
    Debounce,
    ShapeMinSize,
    ShapeConfidence,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitId {
    Nav(usize),
    Slider(SliderId),
    ToggleEnabled,
    TogglePaused,
    SegTrigger(usize),
    ToggleSystemOsd,
    ToggleAutostart,
    ToggleStartEnabled,
    ToggleFullscreen,
    ToggleNotifs,
    ToggleVolEnabled,
    SegVolEdge(usize),
    SegVolAxis(usize),
    ToggleVolInvert,
    ToggleBriEnabled,
    SegBriEdge(usize),
    SegBriAxis(usize),
    ToggleBriInvert,
    ToggleBottomInvert,
    ToggleLeftInvert,
    ToggleTopInvert,
    BtnBrowseApp,
    ToggleShapesEnabled,
    BtnBrowseShapeApp,
    ToggleDxva2,
    ToggleAutoFallback,
    ToggleExactCount,
    ToggleCancelMulti,
    TogglePalmReject,
    BtnDiag,
    BtnDiagDxva2,
    BtnOpenToml,
    BtnOpenFolder,
    BtnResetPage,
    BtnReset,
    BtnSave,
    ToggleLogging,
    BtnUpdateAction,
    ToggleCheckUpdates,
    BtnOpenGithub,
    BtnQuit,
    BtnUninstall,
}

#[derive(Clone, Copy)]
struct HitZone {
    id: HitId,
    rc: RECT,
}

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
    N.get_or_init(|| "EdgeTapAppWindowV9\0".encode_utf16().collect())
}

fn create_font_s(face_name: &str, height_96: i32, dpi: u32, weight: i32) -> HFONT {
    let face = wide(face_name);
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

fn apply_dark_dwm(hwnd: HWND) {
    let dark: i32 = 1;
    let caption = COL_BG_SIDEBAR.0;
    let border = COL_DIVIDER.0;
    let text = COL_TEXT_PRIMARY.0;
    let round = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            std::ptr::from_ref(&caption).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::from_ref(&border).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            std::ptr::from_ref(&text).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&round).cast(),
            std::mem::size_of_val(&round) as u32,
        );
    }
}

fn apply_dark_theme(ctrl: HWND, theme: &str) {
    type SetWindowThemeFn = unsafe extern "system" fn(HWND, PCWSTR, PCWSTR) -> i32;
    let dll = wide("uxtheme.dll");
    let Ok(hmod) = (unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) }) else {
        return;
    };
    let Some(proc) = (unsafe { GetProcAddress(hmod, PCSTR(c"SetWindowTheme".as_ptr().cast())) })
    else {
        return;
    };
    let func: SetWindowThemeFn = unsafe { std::mem::transmute(proc) };
    let tw = wide(theme);
    unsafe {
        let _ = func(ctrl, PCWSTR(tw.as_ptr()), PCWSTR::null());
    }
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

// ===== Installed Apps Discovery (`shell:AppsFolder` for Store/MSIX/UWP + Win32) =====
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
const SKIP_NON_APP_EXTS: [&str; 16] = [
    ".bat", ".cmd", ".ps1", ".vbs", ".js", ".hta", ".jse", ".wsf", ".msc", ".url", ".txt", ".html",
    ".htm", ".ini", ".chm", ".pdf",
];

fn is_ignored_shortcut_name(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    SKIP_SHORTCUT_SUBSTRINGS.iter().any(|s| lower.contains(s))
}
fn is_non_app_target(target: &str) -> bool {
    let lower = target
        .trim()
        .trim_end_matches(['.', ' '])
        .to_ascii_lowercase();
    SKIP_NON_APP_EXTS.iter().any(|ext| lower.ends_with(ext))
}
fn pwstr_to_string_and_free(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { p.to_string().ok() };
    unsafe { CoTaskMemFree(Some(p.0.cast())) };
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn scan_apps_folder(
    out: &mut Vec<(String, String)>,
    seen_names: &mut BTreeSet<String>,
    seen_exes: &mut BTreeSet<String>,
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
        let nk = name.to_ascii_lowercase();
        let ek = target.to_ascii_lowercase();
        if seen_names.contains(&nk) || seen_exes.contains(&ek) {
            continue;
        }
        seen_names.insert(nk);
        seen_exes.insert(ek);
        out.push((name, target));
    }
    true
}

fn resolve_lnk_exe(path: &std::path::Path) -> Option<String> {
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let persist: IPersistFile = link.cast().ok()?;
    let wp = wide(&path.to_string_lossy());
    unsafe { persist.Load(PCWSTR(wp.as_ptr()), STGM_READ) }.ok()?;
    let mut buf = [0u16; 1024];
    unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0) }.ok()?;
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if end == 0 {
        return None;
    }
    let exe = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if !exe.to_ascii_lowercase().ends_with(".exe")
        || !std::path::Path::new(&exe).is_file()
        || crate::config::validate_launch_target(&exe, &[]).is_err()
    {
        return None;
    }
    Some(exe)
}

fn scan_shortcuts_dir(
    dir: &std::path::Path,
    depth: usize,
    out: &mut Vec<(String, String)>,
    seen_names: &mut BTreeSet<String>,
    seen_exes: &mut BTreeSet<String>,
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
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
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
        let nk = name.to_ascii_lowercase();
        if seen_names.contains(&nk) {
            continue;
        }
        let Some(exe) = resolve_lnk_exe(&path) else {
            continue;
        };
        let ek = exe.to_ascii_lowercase();
        if seen_exes.contains(&ek) {
            continue;
        }
        seen_names.insert(nk);
        seen_exes.insert(ek);
        out.push((name.to_string(), exe));
    }
}

fn discover_installed_apps() -> Vec<(String, String)> {
    let mut apps: Vec<(String, String)> = BUILT_IN_APPS
        .iter()
        .map(|(n, e)| ((*n).to_string(), (*e).to_string()))
        .collect();
    let mut seen_names: BTreeSet<String> =
        apps.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
    let mut seen_exes: BTreeSet<String> =
        apps.iter().map(|(_, e)| e.to_ascii_lowercase()).collect();

    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let mut scanned = Vec::new();
    if !scan_apps_folder(&mut scanned, &mut seen_names, &mut seen_exes) || scanned.is_empty() {
        for env_key in ["APPDATA", "ProgramData"] {
            if let Some(root) = std::env::var_os(env_key) {
                let sm = std::path::PathBuf::from(root)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs");
                scan_shortcuts_dir(&sm, 0, &mut scanned, &mut seen_names, &mut seen_exes);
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
enum LayoutRule {
    RightEdge {
        off_r: i32,
        y: i32,
        w: i32,
        h: i32,
    },
    Stretch {
        off_l: i32,
        off_r: i32,
        y: i32,
        h: i32,
    },
    SplitLeft {
        pad: i32,
        gap: i32,
        lbl_w: i32,
        y: i32,
        h: i32,
    },
    SplitRight {
        pad: i32,
        gap: i32,
        lbl_w: i32,
        y: i32,
        h: i32,
    },
    LeftFixed {
        off_l: i32,
        y: i32,
        w: i32,
        h: i32,
    },
}

#[derive(Clone, Copy)]
struct LayoutEntry {
    hwnd: HWND,
    rule: LayoutRule,
}

fn slider_idx(id: SliderId) -> usize {
    match id {
        SliderId::VolSpeed => 0,
        SliderId::VolMin => 1,
        SliderId::VolMax => 2,
        SliderId::BriSpeed => 3,
        SliderId::BriMin => 4,
        SliderId::BriMax => 5,
        SliderId::StepRatio => 6,
        SliderId::ZoneLeft => 7,
        SliderId::ZoneTop => 8,
        SliderId::ZoneRight => 9,
        SliderId::ZoneBottom => 10,
        SliderId::ZoneCornerW => 11,
        SliderId::ZoneCornerH => 12,
        SliderId::VolHz => 13,
        SliderId::BriHz => 14,
        SliderId::Deadzone => 15,
        SliderId::TapDuration => 16,
        SliderId::TapInterval => 17,
        SliderId::TapDrift => 18,
        SliderId::Debounce => 19,
        SliderId::ShapeMinSize => 20,
        SliderId::ShapeConfidence => 21,
    }
}

fn toggle_slot(id: HitId) -> Option<usize> {
    match id {
        HitId::ToggleEnabled => Some(0),
        HitId::TogglePaused => Some(1),
        HitId::ToggleSystemOsd => Some(2),
        HitId::ToggleAutostart => Some(3),
        HitId::ToggleStartEnabled => Some(4),
        HitId::ToggleFullscreen => Some(5),
        HitId::ToggleNotifs => Some(6),
        HitId::ToggleVolEnabled => Some(7),
        HitId::ToggleVolInvert => Some(8),
        HitId::ToggleBriEnabled => Some(9),
        HitId::ToggleBriInvert => Some(10),
        HitId::ToggleBottomInvert => Some(11),
        HitId::ToggleLeftInvert => Some(12),
        HitId::ToggleTopInvert => Some(13),
        HitId::ToggleDxva2 => Some(14),
        HitId::ToggleAutoFallback => Some(15),
        HitId::ToggleExactCount => Some(16),
        HitId::ToggleCancelMulti => Some(17),
        HitId::TogglePalmReject => Some(18),
        HitId::ToggleLogging => Some(19),
        HitId::ToggleCheckUpdates => Some(20),
        HitId::ToggleShapesEnabled => Some(21),
        _ => None,
    }
}

const TOGGLE_COUNT: usize = 22;
const SEG_COUNT: usize = 5;
const SLIDER_COUNT: usize = 22;

thread_local! {
    static CREATING_LAYOUT: std::cell::RefCell<Vec<LayoutEntry>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct AppUiState {
    hwnd: HWND,
    dpi: u32,
    controller: Arc<AppController>,
    callbacks: UiCallbacks,
    active_page: usize,
    nav_anim_y: f32,
    toggle_anim: [f32; TOGGLE_COUNT],
    seg_anim: [f32; SEG_COUNT],
    slider_anim: [f32; SLIDER_COUNT],
    hover_anim: Vec<(HitId, f32)>,
    hover_hit: Option<HitId>,
    pressed_hit: Option<HitId>,
    dragging_slider: Option<(SliderId, RECT)>,
    tracking_mouse: bool,
    status_text: String,
    status_tone: u8, // 0=muted, 1=ok, 2=err
    cfg: EdgeTapConfig,
    autostart: bool,
    selected_slot: usize,
    loading_slot: bool,
    selected_shape: usize,
    loading_shape: bool,
    apps_loaded: bool,
    installed_apps: Vec<(String, String)>,
    app_combo_entries: Vec<(String, String)>,
    hit_zones: Vec<HitZone>,
    slider_tracks: Vec<(SliderId, RECT)>,
    page_ctrls: [Vec<HWND>; PAGE_COUNT],
    layout: Vec<LayoutEntry>,

    br_main: HBRUSH,
    br_sidebar: HBRUSH,
    br_card: HBRUSH,
    br_input: HBRUSH,
    font_brand: HFONT,
    font_h1: HFONT,
    font_sec: HFONT,
    font_row: HFONT,
    font_row_bold: HFONT,
    font_sub: HFONT,
    font_small: HFONT,

    // Native child controls (used only for dropdowns, listbox, and text inputs)
    cmb_bottom_act: HWND,
    cmb_left_act: HWND,
    cmb_top_act: HWND,

    lst_slots: HWND,
    cmb_act_type: HWND,
    cmb_hotkey: HWND,
    cmb_app_list: HWND,
    ed_url: HWND,

    lst_shapes: HWND,
    cmb_shape_act_type: HWND,
    cmb_shape_hotkey: HWND,
    cmb_shape_app_list: HWND,
    ed_shape_url: HWND,

    cmb_mode: HWND,
    cmb_pause_hk: HWND,
    cmb_bri_backend: HWND,
    ed_excluded: HWND,
    ed_schemes: HWND,
}

impl AppUiState {
    fn dispose_gdi(&self) {
        unsafe {
            for h in [
                self.br_main.0,
                self.br_sidebar.0,
                self.br_card.0,
                self.br_input.0,
                self.font_brand.0,
                self.font_h1.0,
                self.font_sec.0,
                self.font_row.0,
                self.font_row_bold.0,
                self.font_sub.0,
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

fn on_updater_changed() {
    if let Some(h) = active_hwnd() {
        let _ = unsafe { PostMessageW(Some(h), WM_UPDATE_REFRESH, WPARAM(0), LPARAM(0)) };
    }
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
        ui.status_text = text.to_string();
        ui.status_tone = tone;
        Some(ui.hwnd)
    });
    if let Some(hwnd) = h {
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

#[allow(clippy::too_many_arguments)]
fn mk_r(
    parent: HWND,
    dpi: u32,
    cls: &str,
    text: &str,
    style: u32,
    rule: LayoutRule,
    id: usize,
    font: HFONT,
    bucket: Option<&mut Vec<HWND>>,
) -> HWND {
    let dummy = RECT {
        left: 0,
        top: 0,
        right: scale_dpi(WIN_W, dpi),
        bottom: scale_dpi(WIN_H, dpi),
    };
    let (x, y, w, h) = resolve_rule(rule, &dummy, dpi);
    let cw = wide(cls);
    let tw = wide(text);
    let hinst = unsafe { GetModuleHandleW(None) }.ok();
    let ex = if cls == "EDIT" || cls == "LISTBOX" {
        WINDOW_EX_STYLE(WS_EX_NOPARENTNOTIFY)
    } else {
        WINDOW_EX_STYLE(0)
    };
    let sf = if cls == "STATIC" {
        style | SS_NOPREFIX
    } else {
        style
    };
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            PCWSTR(cw.as_ptr()),
            PCWSTR(tw.as_ptr()),
            WINDOW_STYLE(sf),
            x,
            y,
            w,
            h,
            Some(parent),
            Some(HMENU(id as *mut c_void)),
            hinst.map(Into::into),
            None,
        )
    }
    .unwrap_or_default();
    if !hwnd.0.is_null() {
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            if cls == "EDIT" {
                let m = ((scale_dpi(6, dpi) as usize) << 16) | (scale_dpi(6, dpi) as usize);
                SendMessageW(
                    hwnd,
                    EM_SETMARGINS,
                    Some(WPARAM(EC_LEFTMARGIN_RIGHTMARGIN)),
                    Some(LPARAM(m as isize)),
                );
                apply_dark_theme(hwnd, "DarkMode_CFD");
            } else if cls == "COMBOBOX" {
                apply_dark_theme(hwnd, "DarkMode_CFD");
            } else if cls == "LISTBOX" {
                apply_dark_theme(hwnd, "DarkMode_Explorer");
            }
        }
    }
    if let Some(b) = bucket {
        b.push(hwnd);
    }
    CREATING_LAYOUT.with(|c| {
        if let Ok(mut v) = c.try_borrow_mut() {
            v.push(LayoutEntry { hwnd, rule });
        }
    });
    hwnd
}

fn content_metrics(client: &RECT, dpi: u32) -> (i32, i32, i32) {
    let s = |v: i32| scale_dpi(v, dpi);
    let avail_w = (client.right - s(SB_W)).max(s(640));
    let cw = (avail_w - s(64)).clamp(s(610), s(1060));
    let cl = s(SB_W) + (avail_w - cw) / 2;
    let oy = ((client.bottom - s(WIN_H)).max(0) / 2).min(s(36));
    (cl, cw, oy)
}

fn resolve_rule(rule: LayoutRule, client: &RECT, dpi: u32) -> (i32, i32, i32, i32) {
    let s = |v: i32| scale_dpi(v, dpi);
    let (cl, cw, oy) = content_metrics(client, dpi);
    match rule {
        LayoutRule::RightEdge { off_r, y, w, h } => (cl + cw - s(off_r + w), s(y) + oy, s(w), s(h)),
        LayoutRule::Stretch { off_l, off_r, y, h } => (
            cl + s(off_l),
            s(y) + oy,
            (cw - s(off_l + off_r)).max(s(60)),
            s(h),
        ),
        LayoutRule::SplitLeft {
            pad,
            gap,
            lbl_w,
            y,
            h,
        } => {
            let half = (cw - s(pad * 2 + gap)) / 2;
            (
                cl + s(pad + lbl_w),
                s(y) + oy,
                (half - s(lbl_w)).max(s(60)),
                s(h),
            )
        }
        LayoutRule::SplitRight {
            pad,
            gap,
            lbl_w,
            y,
            h,
        } => {
            let half = (cw - s(pad * 2 + gap)) / 2;
            (
                cl + s(pad) + half + s(gap + lbl_w),
                s(y) + oy,
                (half - s(lbl_w)).max(s(60)),
                s(h),
            )
        }
        LayoutRule::LeftFixed { off_l, y, w, h } => (cl + s(off_l), s(y) + oy, s(w), s(h)),
    }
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
    for e in entries {
        let (x, y, w, h) = resolve_rule(e.rule, &client, d);
        let _ = unsafe { SetWindowPos(e.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn kick_anim(hwnd: HWND) {
    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER_ANIM, 16, None);
    }
}

fn hover_amount(ui: &AppUiState, id: HitId) -> f32 {
    ui.hover_anim
        .iter()
        .find(|(h, _)| *h == id)
        .map(|(_, v)| *v)
        .unwrap_or(0.0)
}

fn blend_cr(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let ch = |shift: u32| -> u32 {
        let va = ((a.0 >> shift) & 0xFF) as f32 / 255.0;
        let vb = ((b.0 >> shift) & 0xFF) as f32 / 255.0;
        ((va * va * inv + vb * vb * t).sqrt() * 255.0 + 0.5).clamp(0.0, 255.0) as u32
    };
    COLORREF(ch(0) | (ch(8) << 8) | (ch(16) << 16))
}

fn sync_anim_targets_now(ui: &mut AppUiState) {
    let en = ui.controller.is_enabled();
    let pa = ui.controller.is_paused();
    for (slot, val) in [
        (0, en),
        (1, pa),
        (2, ui.cfg.app.use_system_osd),
        (3, ui.autostart),
        (4, ui.cfg.app.start_enabled),
        (5, ui.cfg.app.pause_in_fullscreen),
        (6, ui.cfg.app.show_notifications),
        (7, ui.cfg.volume.enabled),
        (8, !ui.cfg.volume.up_increases),
        (9, ui.cfg.brightness.enabled),
        (10, !ui.cfg.brightness.right_increases),
        (11, ui.cfg.extra_edges.bottom_invert),
        (12, ui.cfg.extra_edges.left_invert),
        (13, ui.cfg.extra_edges.top_invert),
        (14, ui.cfg.brightness.allow_dxva2_external),
        (15, ui.cfg.app.allow_screen_edge_auto_fallback),
        (16, ui.cfg.recognition.corner_action_exact_count),
        (17, ui.cfg.recognition.cancel_on_contact_count_change),
        (18, ui.cfg.recognition.require_confident_contacts),
        (19, ui.cfg.app.enable_logging),
        (20, ui.cfg.app.check_updates),
        (21, ui.cfg.shapes.enabled),
    ] {
        ui.toggle_anim[slot] = if val { 1.0 } else { 0.0 };
    }
    ui.seg_anim[0] = match ui.cfg.app.activation_modifier {
        ActivationModifier::Alt => 0.0,
        ActivationModifier::Ctrl => 1.0,
        ActivationModifier::Shift => 2.0,
        ActivationModifier::None => 3.0,
    };
    ui.seg_anim[1] = edge_to_idx(ui.cfg.volume.edge) as f32;
    ui.seg_anim[2] = axis_to_idx(ui.cfg.volume.axis) as f32;
    ui.seg_anim[3] = edge_to_idx(ui.cfg.brightness.edge) as f32;
    ui.seg_anim[4] = axis_to_idx(ui.cfg.brightness.axis) as f32;
    for sid in [
        SliderId::VolSpeed,
        SliderId::VolMin,
        SliderId::VolMax,
        SliderId::BriSpeed,
        SliderId::BriMin,
        SliderId::BriMax,
        SliderId::StepRatio,
        SliderId::ZoneLeft,
        SliderId::ZoneTop,
        SliderId::ZoneRight,
        SliderId::ZoneBottom,
        SliderId::ZoneCornerW,
        SliderId::ZoneCornerH,
        SliderId::VolHz,
        SliderId::BriHz,
        SliderId::Deadzone,
        SliderId::TapDuration,
        SliderId::TapInterval,
        SliderId::TapDrift,
        SliderId::Debounce,
        SliderId::ShapeMinSize,
        SliderId::ShapeConfidence,
    ] {
        ui.slider_anim[slider_idx(sid)] = slider_ratio(&ui.cfg, sid);
    }
}

fn slider_ratio(cfg: &EdgeTapConfig, id: SliderId) -> f32 {
    let (lo, hi, _) = slider_spec(id);
    if hi > lo {
        ((slider_value(cfg, id) - lo) / (hi - lo)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn step_animations(ui: &mut AppUiState) -> bool {
    let mut animating = false;
    let nav_t = (NAV_Y0 + ui.active_page as i32 * (NAV_H + NAV_GAP)) as f32;
    let nd = nav_t - ui.nav_anim_y;
    if nd.abs() < 0.4 {
        ui.nav_anim_y = nav_t;
    } else {
        ui.nav_anim_y += nd * 0.30;
        animating = true;
    }

    let en = ui.controller.is_enabled();
    let pa = ui.controller.is_paused();
    for (slot, val) in [
        (0, en),
        (1, pa),
        (2, ui.cfg.app.use_system_osd),
        (3, ui.autostart),
        (4, ui.cfg.app.start_enabled),
        (5, ui.cfg.app.pause_in_fullscreen),
        (6, ui.cfg.app.show_notifications),
        (7, ui.cfg.volume.enabled),
        (8, !ui.cfg.volume.up_increases),
        (9, ui.cfg.brightness.enabled),
        (10, !ui.cfg.brightness.right_increases),
        (11, ui.cfg.extra_edges.bottom_invert),
        (12, ui.cfg.extra_edges.left_invert),
        (13, ui.cfg.extra_edges.top_invert),
        (14, ui.cfg.brightness.allow_dxva2_external),
        (15, ui.cfg.app.allow_screen_edge_auto_fallback),
        (16, ui.cfg.recognition.corner_action_exact_count),
        (17, ui.cfg.recognition.cancel_on_contact_count_change),
        (18, ui.cfg.recognition.require_confident_contacts),
        (19, ui.cfg.app.enable_logging),
        (20, ui.cfg.app.check_updates),
        (21, ui.cfg.shapes.enabled),
    ] {
        let tgt = if val { 1.0 } else { 0.0 };
        let diff = tgt - ui.toggle_anim[slot];
        if diff.abs() < 0.008 {
            ui.toggle_anim[slot] = tgt;
        } else {
            ui.toggle_anim[slot] += diff * 0.28;
            animating = true;
        }
    }

    let seg_targets = [
        match ui.cfg.app.activation_modifier {
            ActivationModifier::Alt => 0.0,
            ActivationModifier::Ctrl => 1.0,
            ActivationModifier::Shift => 2.0,
            ActivationModifier::None => 3.0,
        },
        edge_to_idx(ui.cfg.volume.edge) as f32,
        axis_to_idx(ui.cfg.volume.axis) as f32,
        edge_to_idx(ui.cfg.brightness.edge) as f32,
        axis_to_idx(ui.cfg.brightness.axis) as f32,
    ];
    for (i, tgt) in seg_targets.into_iter().enumerate() {
        let diff = tgt - ui.seg_anim[i];
        if diff.abs() < 0.008 {
            ui.seg_anim[i] = tgt;
        } else {
            ui.seg_anim[i] += diff * 0.28;
            animating = true;
        }
    }

    for sid in [
        SliderId::VolSpeed,
        SliderId::VolMin,
        SliderId::VolMax,
        SliderId::BriSpeed,
        SliderId::BriMin,
        SliderId::BriMax,
        SliderId::StepRatio,
        SliderId::ZoneLeft,
        SliderId::ZoneTop,
        SliderId::ZoneRight,
        SliderId::ZoneBottom,
        SliderId::ZoneCornerW,
        SliderId::ZoneCornerH,
        SliderId::VolHz,
        SliderId::BriHz,
        SliderId::Deadzone,
        SliderId::TapDuration,
        SliderId::TapInterval,
        SliderId::TapDrift,
        SliderId::Debounce,
        SliderId::ShapeMinSize,
        SliderId::ShapeConfidence,
    ] {
        let i = slider_idx(sid);
        let tgt = slider_ratio(&ui.cfg, sid);
        if ui.dragging_slider.is_some_and(|(ds, _)| ds == sid) {
            ui.slider_anim[i] = tgt;
            continue;
        }
        let diff = tgt - ui.slider_anim[i];
        if diff.abs() < 0.004 {
            ui.slider_anim[i] = tgt;
        } else {
            ui.slider_anim[i] += diff * 0.30;
            animating = true;
        }
    }

    if let Some(h) = ui.hover_hit {
        if !ui.hover_anim.iter().any(|(x, _)| *x == h) {
            ui.hover_anim.push((h, 0.0));
        }
    }
    for (id, v) in &mut ui.hover_anim {
        let tgt = if ui.hover_hit == Some(*id) { 1.0 } else { 0.0 };
        let diff = tgt - *v;
        if diff.abs() < 0.02 {
            *v = tgt;
        } else {
            *v += diff * 0.30;
            animating = true;
        }
    }
    ui.hover_anim
        .retain(|(id, v)| ui.hover_hit == Some(*id) || *v > 0.02);
    !animating
}

pub fn active_hwnd() -> Option<HWND> {
    APP_UI.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|u| u.hwnd)))
}

pub fn close_and_dispose() {
    let taken = APP_UI.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take()));
    if let Some(ui) = taken {
        ui.controller.set_update_listener(None);
        let _ = unsafe { KillTimer(Some(ui.hwnd), TIMER_ANIM) };
        let _ = unsafe { DestroyWindow(ui.hwnd) };
        ui.dispose_gdi();
    }
}

pub fn refresh_live_status_from_external() {
    let h = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.cfg = ui.controller.config();
        ui.autostart = is_autostart_enabled();
        Some(ui.hwnd)
    });
    if let Some(hwnd) = h {
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

fn ensure_apps_loaded_unlocked() {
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
    let cmbs = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.installed_apps = apps.clone();
        ui.app_combo_entries = apps.clone();
        ui.apps_loaded = true;
        Some((ui.cmb_app_list, ui.cmb_shape_app_list))
    });
    if let Some((cmb_app, cmb_shape_app)) = cmbs {
        for (label, _) in &apps {
            let lw = wide(label);
            unsafe {
                SendMessageW(
                    cmb_app,
                    CB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(lw.as_ptr() as isize)),
                );
                SendMessageW(
                    cmb_shape_app,
                    CB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(lw.as_ptr() as isize)),
                );
            }
        }
    }
    refresh_slots_listbox_unlocked();
    refresh_shapes_listbox_unlocked();
}

fn select_or_insert_app_for_unlocked(exe: &str, target_cmb: HWND) -> usize {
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
            Some((
                target_cmb,
                ui.cmb_app_list,
                ui.cmb_shape_app_list,
                idx,
                None,
            ))
        } else {
            let label = format!(
                "{} (custom)",
                friendly_app_label(trimmed, &ui.installed_apps)
            );
            let idx = ui.app_combo_entries.len();
            ui.app_combo_entries
                .push((label.clone(), trimmed.to_string()));
            Some((
                target_cmb,
                ui.cmb_app_list,
                ui.cmb_shape_app_list,
                idx,
                Some(label),
            ))
        }
    });
    if let Some((cmb, c_app, s_app, idx, added)) = snap {
        if let Some(label) = added {
            let lw = wide(&label);
            unsafe {
                for target in [c_app, s_app] {
                    SendMessageW(
                        target,
                        CB_ADDSTRING,
                        Some(WPARAM(0)),
                        Some(LPARAM(lw.as_ptr() as isize)),
                    );
                }
            }
        }
        set_sel(cmb, idx);
        idx
    } else {
        0
    }
}

fn select_or_insert_app_unlocked(exe: &str) -> usize {
    let cmb = APP_UI
        .with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|g| g.as_ref().map(|u| u.cmb_app_list))
        })
        .unwrap_or_default();
    select_or_insert_app_for_unlocked(exe, cmb)
}

fn refresh_shapes_listbox_unlocked() {
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        let rows: Vec<String> = ShapeKind::ALL
            .iter()
            .map(|sh| {
                format!(
                    "{}\t→  {}",
                    sh.display_name(),
                    action_short_label(ui.cfg.shapes.actions.get(*sh), &ui.installed_apps)
                )
            })
            .collect();
        Some((ui.lst_shapes, ui.selected_shape, rows))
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

fn sync_shape_editor_ctrls_unlocked() {
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            ui.active_page == 3,
            get_sel(ui.cmb_shape_act_type),
            ui.cmb_shape_hotkey,
            ui.cmb_shape_app_list,
            ui.ed_shape_url,
        ))
    });
    let Some((on, ty, cmb_hk, cmb_app, ed_url)) = snap else {
        return;
    };
    let sw = |v: bool| if v { SW_SHOW } else { SW_HIDE };
    unsafe {
        let _ = ShowWindow(cmb_hk, sw(on && ty == 5));
        let _ = ShowWindow(cmb_app, sw(on && ty == 6));
        let _ = ShowWindow(ed_url, sw(on && ty == 7));
    }
}

fn load_shape_unlocked(shape_idx: usize) {
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        let idx = shape_idx.min(ShapeKind::ALL.len() - 1);
        ui.selected_shape = idx;
        ui.loading_shape = true;
        let shape = ShapeKind::ALL[idx];
        Some((
            ui.apps_loaded,
            ui.cfg.shapes.actions.get(shape).clone(),
            ui.cmb_shape_act_type,
            ui.cmb_shape_hotkey,
            ui.cmb_shape_app_list,
            ui.ed_shape_url,
        ))
    });
    let Some((apps_loaded, act, cmb_t, cmb_hk, cmb_app, ed_url)) = snap else {
        return;
    };
    let (ty, hk, exe, url) = match act {
        ActionConfig::None => (0, 0, String::new(), String::new()),
        ActionConfig::ToggleMute => (1, 0, String::new(), String::new()),
        ActionConfig::ToggleMicMute => (2, 0, String::new(), String::new()),
        ActionConfig::MediaPlayPause => (3, 0, String::new(), String::new()),
        ActionConfig::LockScreen => (4, 0, String::new(), String::new()),
        ActionConfig::RunHotkey { preset } => (
            5,
            HotkeyPreset::ALL
                .iter()
                .position(|p| *p == preset)
                .unwrap_or(0),
            String::new(),
            String::new(),
        ),
        ActionConfig::LaunchApp { exe, .. } => (6, 0, exe, String::new()),
        ActionConfig::OpenUrl { url } => (7, 0, String::new(), url),
    };
    set_sel(cmb_t, ty);
    set_sel(cmb_hk, hk);
    if apps_loaded {
        if ty == 6 {
            select_or_insert_app_for_unlocked(&exe, cmb_app);
        } else {
            set_sel(cmb_app, 0);
        }
    }
    set_txt(ed_url, &url);
    APP_UI.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ui) = g.as_mut() {
                ui.loading_shape = false;
            }
        }
    });
    sync_shape_editor_ctrls_unlocked();
}

fn commit_shape_unlocked(strict: bool, persist: bool) -> Result<(), String> {
    let h = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        if !strict && ui.loading_shape {
            return None;
        }
        let shape = ShapeKind::ALL[ui.selected_shape.min(ShapeKind::ALL.len() - 1)];
        Some((
            ui.selected_shape,
            ui.apps_loaded,
            ui.cmb_shape_act_type,
            ui.cmb_shape_hotkey,
            ui.cmb_shape_app_list,
            ui.app_combo_entries.clone(),
            ui.cfg.shapes.actions.get(shape).clone(),
            ui.ed_shape_url,
            ui.ed_schemes,
        ))
    });
    let Some((slot, apps_loaded, cmb_t, cmb_hk, cmb_app, entries, prev, ed_url, ed_schemes)) = h
    else {
        return Ok(());
    };
    if get_sel(cmb_t) == 6 && (!apps_loaded || entries.is_empty()) {
        return Ok(());
    }
    let action = read_slot_action(cmb_t, cmb_hk, cmb_app, &entries, &prev, ed_url);
    let check = match &action {
        ActionConfig::LaunchApp { exe, args } => crate::config::validate_launch_target(exe, args),
        ActionConfig::OpenUrl { url } => {
            crate::config::validate_url_target(url, &extra_schemes_from_edit(ed_schemes))
                .map(|_| ())
        }
        _ => Ok(()),
    };
    if let Err(e) = check {
        return if strict { Err(e) } else { Ok(()) };
    }
    let shape = ShapeKind::ALL[slot.min(ShapeKind::ALL.len() - 1)];
    let save_pair = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.cfg.shapes.actions.set(shape, action);
        if persist {
            Some((
                Arc::clone(&ui.controller),
                ui.cfg.clone(),
                ui.callbacks.clone(),
            ))
        } else {
            None
        }
    });
    refresh_shapes_listbox_unlocked();
    if let Some((ctrl, cfg, cbs)) = save_pair {
        ctrl.save_config_quiet(cfg)?;
        (cbs.on_saved)();
        set_status_unlocked("Saved", 1);
    }
    Ok(())
}

fn draw_shape_glyph_hdc(hdc: HDC, shape: ShapeKind, cx: i32, cy: i32, r: i32, col: COLORREF) {
    let pen_w = (r / 4).max(1);
    unsafe {
        let pen = CreatePen(PS_SOLID, pen_w, col);
        let op = SelectObject(hdc, HGDIOBJ(pen.0));
        let nb = GetStockObject(NULL_BRUSH);
        let ob = SelectObject(hdc, nb);
        let pt = |px: f32, py: f32| {
            (
                cx + (px * r as f32).round() as i32,
                cy + (py * r as f32).round() as i32,
            )
        };
        let poly = |pts: &[(f32, f32)]| {
            if let Some(&(x0, y0)) = pts.first() {
                let (ix, iy) = pt(x0, y0);
                let _ = MoveToEx(hdc, ix, iy, None);
                for &(px, py) in &pts[1..] {
                    let (qx, qy) = pt(px, py);
                    let _ = LineTo(hdc, qx, qy);
                }
            }
        };
        match shape {
            ShapeKind::Circle => {
                let _ = Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
            }
            ShapeKind::Square => poly(&[
                (-0.8, -0.8),
                (0.8, -0.8),
                (0.8, 0.8),
                (-0.8, 0.8),
                (-0.8, -0.8),
            ]),
            ShapeKind::Triangle => poly(&[(0.0, -0.85), (0.9, 0.8), (-0.9, 0.8), (0.0, -0.85)]),
            ShapeKind::Z => poly(&[(-0.8, -0.8), (0.8, -0.8), (-0.8, 0.8), (0.8, 0.8)]),
            ShapeKind::W => poly(&[
                (-0.95, -0.75),
                (-0.48, 0.78),
                (0.0, -0.1),
                (0.48, 0.78),
                (0.95, -0.75),
            ]),
            ShapeKind::N => poly(&[(-0.75, 0.82), (-0.75, -0.82), (0.75, 0.82), (0.75, -0.82)]),
            ShapeKind::M => poly(&[
                (-0.9, 0.8),
                (-0.9, -0.8),
                (0.0, 0.2),
                (0.9, -0.8),
                (0.9, 0.8),
            ]),
            ShapeKind::V => poly(&[(-0.8, -0.8), (0.0, 0.82), (0.8, -0.8)]),
            ShapeKind::U => poly(&[
                (-0.72, -0.8),
                (-0.72, 0.2),
                (-0.52, 0.65),
                (0.0, 0.84),
                (0.52, 0.65),
                (0.72, 0.2),
                (0.72, -0.8),
            ]),
            ShapeKind::S => poly(&[
                (0.68, -0.68),
                (0.2, -0.85),
                (-0.45, -0.72),
                (-0.65, -0.3),
                (-0.15, 0.0),
                (0.55, 0.25),
                (0.65, 0.65),
                (0.1, 0.86),
                (-0.65, 0.68),
            ]),
        }
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn refresh_slots_listbox_unlocked() {
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        let rows: Vec<String> = SLOT_META
            .iter()
            .map(|(corner, tc, label)| {
                let (cn, tn) = label.split_once(" — ").unwrap_or((label, ""));
                format!(
                    "{cn}\t{tn}\t→  {}",
                    action_short_label(ui.cfg.actions.get(*corner, *tc), &ui.installed_apps)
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

fn sync_corner_editor_ctrls_unlocked() {
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            ui.active_page == 2,
            get_sel(ui.cmb_act_type),
            ui.cmb_hotkey,
            ui.cmb_app_list,
            ui.ed_url,
        ))
    });
    let Some((on, ty, cmb_hk, cmb_app, ed_url)) = snap else {
        return;
    };
    let sw = |v: bool| if v { SW_SHOW } else { SW_HIDE };
    unsafe {
        let _ = ShowWindow(cmb_hk, sw(on && ty == 5));
        let _ = ShowWindow(cmb_app, sw(on && ty == 6));
        let _ = ShowWindow(ed_url, sw(on && ty == 7));
    }
}

fn load_slot_unlocked(slot_idx: usize) {
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        let idx = slot_idx.min(7);
        ui.selected_slot = idx;
        ui.loading_slot = true;
        let (corner, tc, _) = SLOT_META[idx];
        Some((
            ui.apps_loaded,
            ui.cfg.actions.get(corner, tc).clone(),
            ui.cmb_act_type,
            ui.cmb_hotkey,
            ui.cmb_app_list,
            ui.ed_url,
        ))
    });
    let Some((apps_loaded, act, cmb_t, cmb_hk, cmb_app, ed_url)) = snap else {
        return;
    };
    let (ty, hk, exe, url) = match act {
        ActionConfig::None => (0, 0, String::new(), String::new()),
        ActionConfig::ToggleMute => (1, 0, String::new(), String::new()),
        ActionConfig::ToggleMicMute => (2, 0, String::new(), String::new()),
        ActionConfig::MediaPlayPause => (3, 0, String::new(), String::new()),
        ActionConfig::LockScreen => (4, 0, String::new(), String::new()),
        ActionConfig::RunHotkey { preset } => (
            5,
            HotkeyPreset::ALL
                .iter()
                .position(|p| *p == preset)
                .unwrap_or(0),
            String::new(),
            String::new(),
        ),
        ActionConfig::LaunchApp { exe, .. } => (6, 0, exe, String::new()),
        ActionConfig::OpenUrl { url } => (7, 0, String::new(), url),
    };
    set_sel(cmb_t, ty);
    set_sel(cmb_hk, hk);
    if apps_loaded {
        if ty == 6 {
            select_or_insert_app_unlocked(&exe);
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
    sync_corner_editor_ctrls_unlocked();
}

fn read_slot_action(
    cmb_t: HWND,
    cmb_hk: HWND,
    cmb_app: HWND,
    entries: &[(String, String)],
    prev: &ActionConfig,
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
            let exe = entries
                .get(get_sel(cmb_app))
                .map(|(_, e)| e.clone())
                .unwrap_or_default();
            let args = match prev {
                ActionConfig::LaunchApp {
                    exe: old,
                    args: old_args,
                } if old.eq_ignore_ascii_case(&exe) => old_args.clone(),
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

fn extra_schemes_from_edit(ed_schemes: HWND) -> BTreeSet<String> {
    let list: Vec<String> = get_txt(ed_schemes)
        .split([',', ';', '\n', '\r'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    crate::config::normalized_url_schemes(&list)
}

fn commit_slot_unlocked(strict: bool, persist: bool) -> Result<(), String> {
    let h = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        if !strict && ui.loading_slot {
            return None;
        }
        let (corner, tc, _) = SLOT_META[ui.selected_slot.min(7)];
        Some((
            ui.selected_slot,
            ui.apps_loaded,
            ui.cmb_act_type,
            ui.cmb_hotkey,
            ui.cmb_app_list,
            ui.app_combo_entries.clone(),
            ui.cfg.actions.get(corner, tc).clone(),
            ui.ed_url,
            ui.ed_schemes,
        ))
    });
    let Some((slot, apps_loaded, cmb_t, cmb_hk, cmb_app, entries, prev, ed_url, ed_schemes)) = h
    else {
        return Ok(());
    };
    if get_sel(cmb_t) == 6 && (!apps_loaded || entries.is_empty()) {
        return Ok(());
    }
    let action = read_slot_action(cmb_t, cmb_hk, cmb_app, &entries, &prev, ed_url);
    let check = match &action {
        ActionConfig::LaunchApp { exe, args } => crate::config::validate_launch_target(exe, args),
        ActionConfig::OpenUrl { url } => {
            crate::config::validate_url_target(url, &extra_schemes_from_edit(ed_schemes))
                .map(|_| ())
        }
        _ => Ok(()),
    };
    if let Err(e) = check {
        return if strict { Err(e) } else { Ok(()) };
    }
    let (corner, tc, _) = SLOT_META[slot.min(7)];
    let save_pair = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.cfg.actions.set(corner, tc, action);
        if persist {
            Some((
                Arc::clone(&ui.controller),
                ui.cfg.clone(),
                ui.callbacks.clone(),
            ))
        } else {
            None
        }
    });
    refresh_slots_listbox_unlocked();
    if let Some((ctrl, cfg, cbs)) = save_pair {
        ctrl.save_config_quiet(cfg)?;
        (cbs.on_saved)();
        set_status_unlocked("Saved", 1);
    }
    Ok(())
}

fn quick_save_cfg<F: FnOnce(&mut EdgeTapConfig)>(msg: &str, f: F) {
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        f(&mut ui.cfg);
        Some((
            ui.hwnd,
            Arc::clone(&ui.controller),
            ui.cfg.clone(),
            ui.callbacks.clone(),
        ))
    });
    if let Some((hwnd, ctrl, cfg, cbs)) = snap {
        match ctrl.save_config_quiet(cfg) {
            Ok(()) => {
                (cbs.on_saved)();
                set_status_unlocked(msg, 1);
            }
            Err(e) => set_status_unlocked(&e, 2),
        }
        kick_anim(hwnd);
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

fn populate_controls_unlocked() {
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            ui.hwnd,
            ui.cfg.clone(),
            ui.selected_slot,
            ui.cmb_bottom_act,
            ui.cmb_left_act,
            ui.cmb_top_act,
            ui.cmb_mode,
            ui.cmb_pause_hk,
            ui.cmb_bri_backend,
            ui.ed_excluded,
            ui.ed_schemes,
        ))
    });
    let Some((hwnd, cfg, slot, cmb_ba, cmb_la, cmb_ta, cmb_mode, cmb_pk, cmb_bb, ed_ex, ed_sc)) =
        snap
    else {
        return;
    };

    set_sel(cmb_ba, edge_action_to_idx(cfg.extra_edges.bottom_action));
    set_sel(cmb_la, edge_action_to_idx(cfg.extra_edges.left_action));
    set_sel(cmb_ta, edge_action_to_idx(cfg.extra_edges.top_action));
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
        cmb_pk,
        match cfg.app.pause_hotkey {
            PauseHotkey::None => 0,
            PauseHotkey::CtrlAltP => 1,
            PauseHotkey::CtrlAltShiftE => 2,
        },
    );
    set_sel(
        cmb_bb,
        usize::from(cfg.brightness.backend == BrightnessBackendKind::Disabled),
    );
    set_txt(ed_ex, &cfg.app.excluded_apps.join("\r\n"));
    set_txt(ed_sc, &cfg.recognition.allowed_url_schemes.join(", "));
    refresh_slots_listbox_unlocked();
    refresh_shapes_listbox_unlocked();
    load_slot_unlocked(slot);
    let sel_shape = APP_UI
        .with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|g| g.as_ref().map(|u| u.selected_shape))
        })
        .unwrap_or(0);
    load_shape_unlocked(sel_shape);
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn save_all_unlocked() {
    let active_page = APP_UI
        .with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|g| g.as_ref().map(|u| u.active_page))
        })
        .unwrap_or(0);
    if let Err(e) = commit_slot_unlocked(active_page == 2, false) {
        set_status_unlocked(&format!("Corner shortcut: {e}"), 2);
        return;
    }
    if let Err(e) = commit_shape_unlocked(active_page == 3, false) {
        set_status_unlocked(&format!("Shape shortcut: {e}"), 2);
        return;
    }
    let snap = APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        Some((
            Arc::clone(&ui.controller),
            ui.callbacks.clone(),
            ui.cfg.clone(),
            ui.cmb_bottom_act,
            ui.cmb_left_act,
            ui.cmb_top_act,
            ui.cmb_mode,
            ui.cmb_pause_hk,
            ui.cmb_bri_backend,
            ui.ed_excluded,
            ui.ed_schemes,
        ))
    });
    let Some((ctrl, cbs, mut cfg, cmb_ba, cmb_la, cmb_ta, cmb_mode, cmb_pk, cmb_bb, ed_ex, ed_sc)) =
        snap
    else {
        return;
    };

    let res = (|| -> Result<(), String> {
        cfg.extra_edges.bottom_action = idx_to_edge_action(get_sel(cmb_ba));
        cfg.extra_edges.left_action = idx_to_edge_action(get_sel(cmb_la));
        cfg.extra_edges.top_action = idx_to_edge_action(get_sel(cmb_ta));
        cfg.app.input_mode = match get_sel(cmb_mode) {
            1 => InputMode::PtpRawInput,
            2 => InputMode::PtpWmPointer,
            3 => InputMode::ScreenEdgeFallback,
            4 => InputMode::Disabled,
            _ => InputMode::PtpPreferred,
        };
        cfg.app.pause_hotkey = match get_sel(cmb_pk) {
            1 => PauseHotkey::CtrlAltP,
            2 => PauseHotkey::CtrlAltShiftE,
            _ => PauseHotkey::None,
        };
        cfg.brightness.backend = if get_sel(cmb_bb) == 1 {
            BrightnessBackendKind::Disabled
        } else {
            BrightnessBackendKind::WmiInternalFirst
        };
        cfg.app.excluded_apps = get_txt(ed_ex)
            .split([',', ';', '\n', '\r'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        cfg.recognition.allowed_url_schemes = get_txt(ed_sc)
            .split([',', ';', '\n', '\r'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(issue) = cfg.validate().first() {
            return Err(format!("{}: {}", issue.key, issue.message));
        }
        ctrl.save_and_reload_config(cfg.clone())
    })();

    match res {
        Ok(()) => {
            APP_UI.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(ui) = g.as_mut() {
                        ui.cfg = cfg;
                    }
                }
            });
            populate_controls_unlocked();
            (cbs.on_saved)();
            set_status_unlocked("Saved — changes are live.", 1);
        }
        Err(e) => set_status_unlocked(&e, 2),
    }
}

fn switch_page_unlocked(new_page: usize) {
    let p = new_page.min(PAGE_COUNT - 1);
    let snap = APP_UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        ui.active_page = p;
        let target_y = (NAV_Y0 + p as i32 * (NAV_H + NAV_GAP)) as f32;
        let need_anim = (ui.nav_anim_y - target_y).abs() >= 0.5;
        Some((ui.hwnd, ui.page_ctrls.clone(), ui.selected_slot, need_anim))
    });
    let Some((hwnd, lists, slot, need_anim)) = snap else {
        return;
    };
    if p == 2 {
        ensure_apps_loaded_unlocked();
        load_slot_unlocked(slot);
    }
    if p == 3 {
        ensure_apps_loaded_unlocked();
        let sh = APP_UI
            .with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|u| u.selected_shape))
            })
            .unwrap_or(0);
        load_shape_unlocked(sh);
    }
    unsafe {
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    for (idx, ctrls) in lists.iter().enumerate() {
        let cmd = if idx == p { SW_SHOW } else { SW_HIDE };
        for &h in ctrls {
            let _ = unsafe { ShowWindow(h, cmd) };
        }
    }
    sync_corner_editor_ctrls_unlocked();
    sync_shape_editor_ctrls_unlocked();
    unsafe {
        SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(1)), Some(LPARAM(0)));
        let _ = RedrawWindow(
            Some(hwnd),
            None,
            None,
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
        if need_anim {
            let _ = SetTimer(Some(hwnd), TIMER_ANIM, 16, None);
        }
    }
}

// ===== Analytic Sub-Pixel Anti-Aliased SDF Drawing Primitives =====
// Renders silky-smooth curves directly into the WM_PAINT 32-bit DIBSection backbuffer
// with gamma-correct linear blending — zero extra DLLs, zero WebView/Bootstrap bloat.
#[derive(Clone, Copy)]
struct ActiveDib {
    ptr: *mut u32,
    w: i32,
    h: i32,
}

thread_local! {
    static ACTIVE_DIB: std::cell::Cell<Option<ActiveDib>> = const { std::cell::Cell::new(None) };
}

struct DibScope;
impl Drop for DibScope {
    fn drop(&mut self) {
        ACTIVE_DIB.set(None);
    }
}

#[inline]
fn cr_rgb_lin(c: COLORREF) -> (f32, f32, f32) {
    let r = (c.0 & 0xFF) as f32 * (1.0 / 255.0);
    let g = ((c.0 >> 8) & 0xFF) as f32 * (1.0 / 255.0);
    let b = ((c.0 >> 16) & 0xFF) as f32 * (1.0 / 255.0);
    (r * r, g * g, b * b)
}

#[inline]
fn blend_px(dst: u32, src_lin: (f32, f32, f32), cov: f32) -> u32 {
    if cov <= 0.002 {
        return dst;
    }
    if cov >= 0.998 {
        let r = (src_lin.0.sqrt() * 255.0 + 0.5) as u32;
        let g = (src_lin.1.sqrt() * 255.0 + 0.5) as u32;
        let b = (src_lin.2.sqrt() * 255.0 + 0.5) as u32;
        return (r.min(255) << 16) | (g.min(255) << 8) | b.min(255);
    }
    let dr = ((dst >> 16) & 0xFF) as f32 * (1.0 / 255.0);
    let dg = ((dst >> 8) & 0xFF) as f32 * (1.0 / 255.0);
    let db = (dst & 0xFF) as f32 * (1.0 / 255.0);
    let inv = 1.0 - cov;
    let r = ((dr * dr * inv + src_lin.0 * cov).sqrt() * 255.0 + 0.5) as u32;
    let g = ((dg * dg * inv + src_lin.1 * cov).sqrt() * 255.0 + 0.5) as u32;
    let b = ((db * db * inv + src_lin.2 * cov).sqrt() * 255.0 + 0.5) as u32;
    (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}

#[inline]
fn with_dib<F: FnOnce(&mut [u32], i32, i32)>(f: F) -> bool {
    let Some(d) = ACTIVE_DIB.get() else {
        return false;
    };
    if d.ptr.is_null() || d.w <= 0 || d.h <= 0 {
        return false;
    }
    let _ = unsafe { GdiFlush() };
    let len = (d.w as usize).saturating_mul(d.h as usize);
    let pixels = unsafe { std::slice::from_raw_parts_mut(d.ptr, len) };
    f(pixels, d.w, d.h);
    true
}

#[inline]
fn sdf_round_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn fill_round_rect(_hdc: HDC, rc: RECT, r_diam: i32, fill: COLORREF, border: COLORREF, pen_w: i32) {
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let x0 = rc.left as f32;
    let y0 = rc.top as f32;
    let x1 = rc.right as f32;
    let y1 = rc.bottom as f32;
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hw = (x1 - x0) * 0.5;
    let hh = (y1 - y0) * 0.5;
    let r = (r_diam as f32 * 0.5).clamp(0.0, hw.min(hh));
    let has_border = border != fill && pen_w > 0;
    let bw = if has_border { pen_w as f32 } else { 0.0 };
    let fill_lin = cr_rgb_lin(fill);
    let border_lin = cr_rgb_lin(border);

    with_dib(|pixels, w, h| {
        let min_x = (rc.left - 1).max(0);
        let max_x = (rc.right + 1).min(w);
        let min_y = (rc.top - 1).max(0);
        let max_y = (rc.bottom + 1).min(h);
        for iy in min_y..max_y {
            let py = iy as f32 + 0.5;
            let row = iy as usize * w as usize;
            for ix in min_x..max_x {
                let px = ix as f32 + 0.5;
                let dist = sdf_round_box(px, py, cx, cy, hw, hh, r);
                let outer = (0.5 - dist).clamp(0.0, 1.0);
                if outer <= 0.002 {
                    continue;
                }
                let idx = row + ix as usize;
                let dst = pixels[idx];
                if has_border {
                    let inner = (0.5 - (dist + bw)).clamp(0.0, 1.0);
                    let p = blend_px(dst, border_lin, outer);
                    pixels[idx] = blend_px(p, fill_lin, inner);
                } else {
                    pixels[idx] = blend_px(dst, fill_lin, outer);
                }
            }
        }
    });
}

fn fill_circle_aa(cx: f32, cy: f32, r: f32, fill: COLORREF) {
    let fill_lin = cr_rgb_lin(fill);
    with_dib(|pixels, w, h| {
        let min_x = (cx - r - 1.5).floor().max(0.0) as i32;
        let max_x = (cx + r + 1.5).ceil().min(w as f32) as i32;
        let min_y = (cy - r - 1.5).floor().max(0.0) as i32;
        let max_y = (cy + r + 1.5).ceil().min(h as f32) as i32;
        for iy in min_y..max_y {
            let py = iy as f32 + 0.5;
            let dy = py - cy;
            let row = iy as usize * w as usize;
            for ix in min_x..max_x {
                let px = ix as f32 + 0.5;
                let dist = (px - cx).hypot(dy) - r;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.002 {
                    let idx = row + ix as usize;
                    pixels[idx] = blend_px(pixels[idx], fill_lin, cov);
                }
            }
        }
    });
}

fn stroke_circle_aa(cx: f32, cy: f32, r: f32, stroke_w: f32, col: COLORREF) {
    let lin = cr_rgb_lin(col);
    let hw = stroke_w * 0.5;
    with_dib(|pixels, w, h| {
        let min_x = (cx - r - hw - 1.5).floor().max(0.0) as i32;
        let max_x = (cx + r + hw + 1.5).ceil().min(w as f32) as i32;
        let min_y = (cy - r - hw - 1.5).floor().max(0.0) as i32;
        let max_y = (cy + r + hw + 1.5).ceil().min(h as f32) as i32;
        for iy in min_y..max_y {
            let py = iy as f32 + 0.5;
            let dy = py - cy;
            let row = iy as usize * w as usize;
            for ix in min_x..max_x {
                let px = ix as f32 + 0.5;
                let dist = ((px - cx).hypot(dy) - r).abs() - hw;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.002 {
                    let idx = row + ix as usize;
                    pixels[idx] = blend_px(pixels[idx], lin, cov);
                }
            }
        }
    });
}

fn stroke_line_aa(x0: f32, y0: f32, x1: f32, y1: f32, stroke_w: f32, col: COLORREF) {
    let lin = cr_rgb_lin(col);
    let hw = stroke_w * 0.5;
    let vx = x1 - x0;
    let vy = y1 - y0;
    let vlen2 = vx * vx + vy * vy;
    with_dib(|pixels, w, h| {
        let min_x = (x0.min(x1) - hw - 1.5).floor().max(0.0) as i32;
        let max_x = (x0.max(x1) + hw + 1.5).ceil().min(w as f32) as i32;
        let min_y = (y0.min(y1) - hw - 1.5).floor().max(0.0) as i32;
        let max_y = (y0.max(y1) + hw + 1.5).ceil().min(h as f32) as i32;
        for iy in min_y..max_y {
            let py = iy as f32 + 0.5;
            let row = iy as usize * w as usize;
            for ix in min_x..max_x {
                let px = ix as f32 + 0.5;
                let t = if vlen2 > 1e-6 {
                    (((px - x0) * vx + (py - y0) * vy) / vlen2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dist = (px - (x0 + t * vx)).hypot(py - (y0 + t * vy)) - hw;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.002 {
                    let idx = row + ix as usize;
                    pixels[idx] = blend_px(pixels[idx], lin, cov);
                }
            }
        }
    });
}

fn stroke_round_rect_aa(x0: f32, y0: f32, x1: f32, y1: f32, r: f32, stroke_w: f32, col: COLORREF) {
    let lin = cr_rgb_lin(col);
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hw = (x1 - x0) * 0.5;
    let hh = (y1 - y0) * 0.5;
    let rad = r.clamp(0.0, hw.min(hh));
    let sw = stroke_w * 0.5;
    with_dib(|pixels, w, h| {
        let min_x = (x0 - sw - 1.5).floor().max(0.0) as i32;
        let max_x = (x1 + sw + 1.5).ceil().min(w as f32) as i32;
        let min_y = (y0 - sw - 1.5).floor().max(0.0) as i32;
        let max_y = (y1 + sw + 1.5).ceil().min(h as f32) as i32;
        for iy in min_y..max_y {
            let py = iy as f32 + 0.5;
            let row = iy as usize * w as usize;
            for ix in min_x..max_x {
                let px = ix as f32 + 0.5;
                let dist = sdf_round_box(px, py, cx, cy, hw, hh, rad).abs() - sw;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.002 {
                    let idx = row + ix as usize;
                    pixels[idx] = blend_px(pixels[idx], lin, cov);
                }
            }
        }
    });
}

fn draw_text(hdc: HDC, text: &str, mut rc: RECT, font: HFONT, col: COLORREF, flags: u32) {
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, col);
        let of = SelectObject(hdc, HGDIOBJ(font.0));
        let mut buf = draw_w(text);
        let _ = DrawTextW(
            hdc,
            &mut buf,
            &mut rc,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(flags | DT_NOPREFIX.0),
        );
        SelectObject(hdc, of);
    }
}

fn draw_nav_icon(_hdc: HDC, idx: usize, x: i32, y: i32, d: u32, col: COLORREF) {
    let f = |v: f32| v * (d as f32 / 96.0);
    let ox = x as f32;
    let oy = y as f32;
    let sw = f(1.35).max(1.2);
    match idx {
        // General (gear)
        0 => {
            stroke_circle_aa(ox + f(7.5), oy + f(7.5), f(4.6), sw, col);
            stroke_circle_aa(ox + f(7.5), oy + f(7.5), f(1.9), sw, col);
            for deg in 0..8 {
                let ang = deg as f32 * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = ang.sin_cos();
                stroke_line_aa(
                    ox + f(7.5) + cs * f(4.6),
                    oy + f(7.5) + sn * f(4.6),
                    ox + f(7.5) + cs * f(6.4),
                    oy + f(7.5) + sn * f(6.4),
                    sw,
                    col,
                );
            }
        }
        // Sliders (3 horizontal bars + knobs)
        1 => {
            for (ry, kx) in [(3.0, 5.2), (7.5, 10.2), (12.0, 6.4)] {
                stroke_line_aa(ox + f(1.0), oy + f(ry), ox + f(14.0), oy + f(ry), sw, col);
                fill_circle_aa(ox + f(kx), oy + f(ry), f(2.2), COL_BG_SIDEBAR);
                stroke_circle_aa(ox + f(kx), oy + f(ry), f(1.9), sw, col);
            }
        }
        // Corners (4 crisp L-brackets)
        2 => {
            for seg in [
                (1.2, 5.0, 1.2, 2.0),
                (1.2, 2.0, 4.8, 2.0),
                (10.2, 2.0, 13.8, 2.0),
                (13.8, 2.0, 13.8, 5.0),
                (1.2, 10.0, 1.2, 13.0),
                (1.2, 13.0, 4.8, 13.0),
                (10.2, 13.0, 13.8, 13.0),
                (13.8, 13.0, 13.8, 10.0),
            ] {
                stroke_line_aa(
                    ox + f(seg.0),
                    oy + f(seg.1),
                    ox + f(seg.2),
                    oy + f(seg.3),
                    sw,
                    col,
                );
            }
        }
        // Shapes (circle + triangle outline)
        3 => {
            stroke_circle_aa(ox + f(5.2), oy + f(5.2), f(3.5), sw, col);
            stroke_line_aa(
                ox + f(9.8),
                oy + f(6.4),
                ox + f(13.6),
                oy + f(12.8),
                sw,
                col,
            );
            stroke_line_aa(
                ox + f(13.6),
                oy + f(12.8),
                ox + f(6.0),
                oy + f(12.8),
                sw,
                col,
            );
            stroke_line_aa(ox + f(6.0), oy + f(12.8), ox + f(9.8), oy + f(6.4), sw, col);
        }
        // Zones (touchpad outline)
        4 => {
            stroke_round_rect_aa(
                ox + f(1.2),
                oy + f(2.2),
                ox + f(13.8),
                oy + f(12.8),
                f(2.2),
                sw,
                col,
            );
            stroke_line_aa(
                ox + f(4.0),
                oy + f(10.0),
                ox + f(11.0),
                oy + f(10.0),
                sw,
                col,
            );
        }
        // Advanced (vertical tune bars)
        5 => {
            for (lx, ky) in [(3.0, 5.0), (7.5, 10.0), (12.0, 6.2)] {
                stroke_line_aa(ox + f(lx), oy + f(1.8), ox + f(lx), oy + f(13.2), sw, col);
                fill_circle_aa(ox + f(lx), oy + f(ky), f(2.2), COL_BG_SIDEBAR);
                stroke_circle_aa(ox + f(lx), oy + f(ky), f(1.9), sw, col);
            }
        }
        // Privacy (shield)
        6 => {
            let pts = [
                (7.5, 1.2),
                (13.2, 3.3),
                (12.3, 8.8),
                (7.5, 13.8),
                (2.7, 8.8),
                (1.8, 3.3),
                (7.5, 1.2),
            ];
            for w in pts.windows(2) {
                stroke_line_aa(
                    ox + f(w[0].0),
                    oy + f(w[0].1),
                    ox + f(w[1].0),
                    oy + f(w[1].1),
                    sw,
                    col,
                );
            }
        }
        // About (circle with i)
        _ => {
            stroke_circle_aa(ox + f(7.5), oy + f(7.5), f(6.1), sw, col);
            fill_circle_aa(ox + f(7.5), oy + f(4.4), f(0.95), col);
            stroke_line_aa(ox + f(7.5), oy + f(7.0), ox + f(7.5), oy + f(10.8), sw, col);
        }
    }
}

fn draw_toggle(hdc: HDC, d: u32, rx: i32, cy: i32, anim_t: f32, hov_t: f32) -> RECT {
    let w = scale_dpi(46, d);
    let h = scale_dpi(26, d);
    let rc = RECT {
        left: rx - w,
        top: cy - h / 2,
        right: rx,
        bottom: cy + h / 2,
    };
    let t = anim_t.clamp(0.0, 1.0);
    let hv = hov_t.clamp(0.0, 1.0);
    let off_tr = blend_cr(COL_TOGGLE_OFF, COLORREF(0x0045_3831), hv);
    let off_bd = blend_cr(COL_TOGGLE_OFF_BDR, COL_ACCENT, hv * 0.55);
    let on_tr = blend_cr(COL_ACCENT, COL_ACCENT_HOVER, hv);
    let track = blend_cr(off_tr, on_tr, t);
    let border = blend_cr(off_bd, on_tr, t);
    fill_round_rect(hdc, rc, h, track, border, 1);

    let fcy = (rc.top + rc.bottom) as f32 * 0.5;
    let track_r = (rc.bottom - rc.top) as f32 * 0.5;
    let knob_r = track_r - (3.0 * d as f32 / 96.0) + hv * (0.4 * d as f32 / 96.0);
    let x_off = rc.left as f32 + track_r;
    let x_on = rc.right as f32 - track_r;
    let kcx = x_off + (x_on - x_off) * t;
    let knob = blend_cr(COL_KNOB_LIGHT, COL_KNOB_ON, t);
    fill_circle_aa(kcx, fcy, knob_r, knob);
    rc
}

#[allow(clippy::too_many_arguments)]
fn draw_pill_button(
    hdc: HDC,
    ui: &AppUiState,
    rc: RECT,
    label: &str,
    primary: bool,
    danger: bool,
    id: HitId,
) {
    let d = ui.dpi;
    let hv = hover_amount(ui, id);
    let pressed = ui.pressed_hit == Some(id);
    let dy = if pressed { scale_dpi(1, d).max(1) } else { 0 };
    let draw_rc = RECT {
        left: rc.left,
        top: rc.top + dy,
        right: rc.right,
        bottom: rc.bottom + dy,
    };
    let h = draw_rc.bottom - draw_rc.top;
    let (bg, border, fg, font) = if primary {
        let base = if pressed {
            COL_ACCENT_PRESSED
        } else {
            blend_cr(COL_ACCENT, COL_ACCENT_HOVER, hv)
        };
        (base, base, COL_ON_ACCENT, ui.font_row_bold)
    } else if danger {
        let base = if pressed {
            COLORREF(0x0013_0E20)
        } else {
            blend_cr(COL_DANGER_BG, COL_DANGER_HOVER, hv)
        };
        (base, COL_DANGER_BORDER, COL_DANGER_TEXT, ui.font_row)
    } else {
        let base = if pressed {
            COL_BTN_PRESSED
        } else {
            blend_cr(COL_BTN_BG, COL_BTN_HOVER, hv)
        };
        let bdr = blend_cr(COL_BTN_BORDER, COL_ACCENT, hv * 0.65);
        (base, bdr, COL_TEXT_PRIMARY, ui.font_row)
    };
    fill_round_rect(hdc, draw_rc, h, bg, border, scale_dpi(1, d).max(1));
    draw_text(
        hdc,
        label,
        draw_rc,
        font,
        fg,
        DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_segmented(
    hdc: HDC,
    ui: &AppUiState,
    hits: &mut Vec<HitZone>,
    rx: i32,
    cy: i32,
    seg_w: i32,
    labels: &[&str],
    selected: usize,
    anim_pos: f32,
    make_id: impl Fn(usize) -> HitId,
) {
    let d = ui.dpi;
    let h = scale_dpi(32, d);
    let pad = scale_dpi(3, d);
    let sw = scale_dpi(seg_w, d);
    let total_w = sw * labels.len() as i32 + pad * 2;
    let tray = RECT {
        left: rx - total_w,
        top: cy - h / 2,
        right: rx,
        bottom: cy + h / 2,
    };
    fill_round_rect(hdc, tray, h, COL_SEG_BG, COL_CARD_BORDER, 1);

    // Smooth sliding active blue pill indicator
    let pos = anim_pos.clamp(0.0, labels.len().saturating_sub(1) as f32);
    let ind_l = tray.left + pad + (pos * sw as f32).round() as i32;
    let ind_rc = RECT {
        left: ind_l,
        top: tray.top + pad,
        right: ind_l + sw,
        bottom: tray.bottom - pad,
    };
    fill_round_rect(hdc, ind_rc, h - pad * 2, COL_ACCENT, COL_ACCENT, 1);

    for (i, lbl) in labels.iter().enumerate() {
        let rc = RECT {
            left: tray.left + pad + i as i32 * sw,
            top: tray.top + pad,
            right: tray.left + pad + (i + 1) as i32 * sw,
            bottom: tray.bottom - pad,
        };
        let id = make_id(i);
        let is_sel = i == selected;
        let hv = hover_amount(ui, id);
        if !is_sel && hv > 0.02 {
            let hc = blend_cr(COL_SEG_BG, COL_CARD_HOVER, hv);
            fill_round_rect(hdc, rc, h - pad * 2, hc, hc, 1);
        }
        draw_text(
            hdc,
            lbl,
            rc,
            if is_sel {
                ui.font_row_bold
            } else {
                ui.font_small
            },
            if is_sel {
                COL_ON_ACCENT
            } else {
                blend_cr(COL_TEXT_SEC, COL_TEXT_PRIMARY, hv)
            },
            DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );
        hits.push(HitZone { id, rc });
    }
}

fn slider_spec(id: SliderId) -> (f32, f32, f32) {
    match id {
        SliderId::VolSpeed | SliderId::BriSpeed => (10.0, 400.0, 2.0),
        SliderId::VolMin | SliderId::VolMax | SliderId::BriMin | SliderId::BriMax => {
            (0.0, 100.0, 1.0)
        }
        SliderId::StepRatio => (2.0, 25.0, 1.0),
        SliderId::ZoneLeft | SliderId::ZoneTop | SliderId::ZoneRight | SliderId::ZoneBottom => {
            (3.0, 35.0, 1.0)
        }
        SliderId::ZoneCornerW | SliderId::ZoneCornerH => (6.0, 35.0, 1.0),
        SliderId::VolHz | SliderId::BriHz => (1.0, 30.0, 1.0),
        SliderId::Deadzone => (1.0, 20.0, 1.0),
        SliderId::TapDuration => (50.0, 1000.0, 10.0),
        SliderId::TapInterval => (100.0, 1200.0, 10.0),
        SliderId::TapDrift => (1.0, 15.0, 1.0),
        SliderId::Debounce => (0.0, 5000.0, 25.0),
        SliderId::ShapeMinSize => (10.0, 60.0, 1.0),
        SliderId::ShapeConfidence => (50.0, 95.0, 1.0),
    }
}

fn slider_value(cfg: &EdgeTapConfig, id: SliderId) -> f32 {
    match id {
        SliderId::VolSpeed => cfg.volume.percent_per_pad_ratio,
        SliderId::VolMin => cfg.volume.minimum_percent as f32,
        SliderId::VolMax => cfg.volume.maximum_percent as f32,
        SliderId::BriSpeed => cfg.brightness.percent_per_pad_ratio,
        SliderId::BriMin => cfg.brightness.minimum_percent as f32,
        SliderId::BriMax => cfg.brightness.maximum_percent as f32,
        SliderId::StepRatio => cfg.extra_edges.step_ratio * 100.0,
        SliderId::ZoneLeft => cfg.zones.left_edge_ratio * 100.0,
        SliderId::ZoneTop => cfg.zones.top_edge_ratio * 100.0,
        SliderId::ZoneRight => cfg.zones.right_edge_ratio * 100.0,
        SliderId::ZoneBottom => cfg.zones.bottom_edge_ratio * 100.0,
        SliderId::ZoneCornerW => cfg.zones.corner_width_ratio * 100.0,
        SliderId::ZoneCornerH => cfg.zones.corner_height_ratio * 100.0,
        SliderId::VolHz => cfg.volume.update_hz as f32,
        SliderId::BriHz => cfg.brightness.update_hz as f32,
        SliderId::Deadzone => cfg.recognition.drag_deadzone_ratio * 100.0,
        SliderId::TapDuration => cfg.recognition.tap_max_duration_ms as f32,
        SliderId::TapInterval => cfg.recognition.tap_interval_ms as f32,
        SliderId::TapDrift => cfg.recognition.tap_max_drift_ratio * 100.0,
        SliderId::Debounce => cfg.recognition.action_debounce_ms as f32,
        SliderId::ShapeMinSize => cfg.shapes.min_size_ratio * 100.0,
        SliderId::ShapeConfidence => cfg.shapes.min_confidence * 100.0,
    }
}

fn apply_slider_ratio(cfg: &mut EdgeTapConfig, id: SliderId, ratio: f32) {
    let (lo, hi, step) = slider_spec(id);
    let r = ratio.clamp(0.0, 1.0);
    let raw = lo + r * (hi - lo);
    let snapped = (lo + ((raw - lo) / step).round() * step).clamp(lo, hi);
    match id {
        SliderId::VolSpeed => cfg.volume.percent_per_pad_ratio = snapped,
        SliderId::VolMin => {
            cfg.volume.minimum_percent =
                (snapped.round() as u8).min(cfg.volume.maximum_percent.saturating_sub(1));
        }
        SliderId::VolMax => {
            cfg.volume.maximum_percent = (snapped.round() as u8)
                .max(cfg.volume.minimum_percent.saturating_add(1))
                .min(100);
        }
        SliderId::BriSpeed => cfg.brightness.percent_per_pad_ratio = snapped,
        SliderId::BriMin => {
            cfg.brightness.minimum_percent =
                (snapped.round() as u8).min(cfg.brightness.maximum_percent.saturating_sub(1));
        }
        SliderId::BriMax => {
            cfg.brightness.maximum_percent = (snapped.round() as u8)
                .max(cfg.brightness.minimum_percent.saturating_add(1))
                .min(100);
        }
        SliderId::StepRatio => cfg.extra_edges.step_ratio = snapped.round() / 100.0,
        SliderId::ZoneLeft => cfg.zones.left_edge_ratio = snapped.round() / 100.0,
        SliderId::ZoneTop => cfg.zones.top_edge_ratio = snapped.round() / 100.0,
        SliderId::ZoneRight => cfg.zones.right_edge_ratio = snapped.round() / 100.0,
        SliderId::ZoneBottom => cfg.zones.bottom_edge_ratio = snapped.round() / 100.0,
        SliderId::ZoneCornerW => cfg.zones.corner_width_ratio = snapped.round() / 100.0,
        SliderId::ZoneCornerH => cfg.zones.corner_height_ratio = snapped.round() / 100.0,
        SliderId::VolHz => cfg.volume.update_hz = (snapped.round() as u32).clamp(1, 30),
        SliderId::BriHz => cfg.brightness.update_hz = (snapped.round() as u32).clamp(1, 30),
        SliderId::Deadzone => cfg.recognition.drag_deadzone_ratio = snapped.round() / 100.0,
        SliderId::TapDuration => {
            cfg.recognition.tap_max_duration_ms = (snapped.round() as u64).clamp(50, 1000);
        }
        SliderId::TapInterval => {
            cfg.recognition.tap_interval_ms = (snapped.round() as u64).clamp(100, 1200);
        }
        SliderId::TapDrift => cfg.recognition.tap_max_drift_ratio = snapped.round() / 100.0,
        SliderId::Debounce => {
            cfg.recognition.action_debounce_ms = (snapped.round() as u64).min(5000);
        }
        SliderId::ShapeMinSize => cfg.shapes.min_size_ratio = snapped.round() / 100.0,
        SliderId::ShapeConfidence => cfg.shapes.min_confidence = snapped.round() / 100.0,
    }
}

fn slider_value_text(cfg: &EdgeTapConfig, id: SliderId) -> String {
    match id {
        SliderId::VolSpeed
        | SliderId::BriSpeed
        | SliderId::VolMin
        | SliderId::VolMax
        | SliderId::BriMin
        | SliderId::BriMax
        | SliderId::StepRatio
        | SliderId::ZoneLeft
        | SliderId::ZoneTop
        | SliderId::ZoneRight
        | SliderId::ZoneBottom
        | SliderId::ZoneCornerW
        | SliderId::ZoneCornerH
        | SliderId::Deadzone
        | SliderId::TapDrift
        | SliderId::ShapeMinSize
        | SliderId::ShapeConfidence => format!("{:.0}%", slider_value(cfg, id).round()),
        SliderId::VolHz | SliderId::BriHz => format!("{:.0} Hz", slider_value(cfg, id).round()),
        SliderId::TapDuration | SliderId::TapInterval | SliderId::Debounce => {
            format!("{:.0} ms", slider_value(cfg, id).round())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_slider(
    hdc: HDC,
    ui: &AppUiState,
    hits: &mut Vec<HitZone>,
    tracks: &mut Vec<(SliderId, RECT)>,
    rc: RECT,
    label: &str,
    id: SliderId,
    label_col: COLORREF,
) {
    let d = ui.dpi;
    let s = |v: i32| scale_dpi(v, d);
    let ratio = ui.slider_anim[slider_idx(id)].clamp(0.0, 1.0);
    let dragging = ui.dragging_slider.is_some_and(|(sid, _)| sid == id);
    let hv = if dragging {
        1.0
    } else {
        hover_amount(ui, HitId::Slider(id))
    };

    draw_text(
        hdc,
        label,
        RECT {
            left: rc.left,
            top: rc.top,
            right: rc.right - s(48),
            bottom: rc.top + s(18),
        },
        ui.font_small,
        label_col,
        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_NOPREFIX.0,
    );
    draw_text(
        hdc,
        &slider_value_text(&ui.cfg, id),
        RECT {
            left: rc.right - s(64),
            top: rc.top,
            right: rc.right,
            bottom: rc.top + s(18),
        },
        ui.font_small,
        blend_cr(COL_TEXT_PRIMARY, COL_ACCENT_HOVER, hv),
        DT_RIGHT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
    );

    let tl = rc.left + s(7);
    let tr = rc.right - s(7);
    let tcy = rc.top + s(29);
    let half_t = s(3).max(2);
    let track_rc = RECT {
        left: tl,
        top: tcy - half_t,
        right: tr,
        bottom: tcy + half_t,
    };
    let track_w = (tr - tl).max(1);
    let ftx = tl as f32 + track_w as f32 * ratio;
    let tx = ftx.round() as i32;

    fill_round_rect(hdc, track_rc, half_t * 2, COL_TOGGLE_OFF, COL_TOGGLE_OFF, 1);
    let active_col = blend_cr(COL_ACCENT, COL_ACCENT_HOVER, hv);
    if tx > tl {
        fill_round_rect(
            hdc,
            RECT {
                left: tl,
                top: track_rc.top,
                right: tx.max(tl + half_t * 2).min(tr),
                bottom: track_rc.bottom,
            },
            half_t * 2,
            active_col,
            active_col,
            1,
        );
    }
    let kn_r = (6.5 + hv * 1.1) * d as f32 / 96.0;
    let ftcy = tcy as f32;
    if dragging || hv > 0.05 {
        let halo_col = blend_cr(
            COL_CARD_BG,
            COL_ACCENT,
            if dragging { 1.0 } else { hv * 0.65 },
        );
        stroke_circle_aa(
            ftx,
            ftcy,
            kn_r + (2.0 * d as f32 / 96.0),
            (2.0 * d as f32 / 96.0).max(1.4),
            halo_col,
        );
    }
    fill_circle_aa(ftx, ftcy, kn_r, COL_KNOB_ON);
    stroke_circle_aa(
        ftx,
        ftcy,
        kn_r,
        (1.0 * d as f32 / 96.0).max(1.0),
        COL_KNOB_DARK,
    );

    let hit_rc = RECT {
        left: tl - s(8),
        top: tcy - s(12),
        right: tr + s(8),
        bottom: tcy + s(12),
    };
    hits.push(HitZone {
        id: HitId::Slider(id),
        rc: hit_rc,
    });
    tracks.push((id, track_rc));
}

fn edge_effective_color(cfg: &EdgeTapConfig, edge: Edge) -> (COLORREF, &'static str) {
    let extra = match edge {
        Edge::Left => cfg.extra_edges.left_action,
        Edge::Top => cfg.extra_edges.top_action,
        Edge::Bottom => cfg.extra_edges.bottom_action,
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
    if cfg.volume.enabled && cfg.volume.edge == edge {
        return (COL_VOL_FILL, "Vol");
    }
    if cfg.brightness.enabled && cfg.brightness.edge == edge {
        return (COL_BRI_FILL, "Bright");
    }
    (COL_DISABLED_STRIP, "")
}

fn draw_zone_map(hdc: HDC, ui: &AppUiState, rc: RECT) {
    let d = ui.dpi;
    let pw = rc.right - rc.left;
    let ph = rc.bottom - rc.top;
    let pr = scale_dpi(28, d); // diameter -> 14px radius
    fill_round_rect(hdc, rc, pr, COL_PAD_BG, COL_ACCENT, scale_dpi(2, d).max(1));
    let pad_in = scale_dpi(6, d);
    let lw_r = ui.cfg.zones.left_edge_ratio.clamp(0.03, 0.35);
    let tw_r = ui.cfg.zones.top_edge_ratio.clamp(0.03, 0.35);
    let rw_r = ui.cfg.zones.right_edge_ratio.clamp(0.03, 0.35);
    let bw_r = ui.cfg.zones.bottom_edge_ratio.clamp(0.03, 0.35);
    let cw_r = ui.cfg.zones.corner_width_ratio.clamp(0.06, 0.35);
    let ch_r = ui.cfg.zones.corner_height_ratio.clamp(0.06, 0.35);

    let cw = (pw as f32 * cw_r) as i32;
    let ch = (ph as f32 * ch_r) as i32;
    let lw = (pw as f32 * lw_r) as i32;
    let tw = (ph as f32 * tw_r) as i32;
    let rw = (pw as f32 * rw_r) as i32;
    let bh = (ph as f32 * bw_r) as i32;
    let zr = (pr - pad_in * 2).max(scale_dpi(12, d)); // concentric inner radius

    let strips = [
        (
            Edge::Left,
            RECT {
                left: rc.left + pad_in,
                top: rc.top + ch + pad_in,
                right: rc.left + lw,
                bottom: rc.bottom - ch - pad_in,
            },
        ),
        (
            Edge::Top,
            RECT {
                left: rc.left + cw + pad_in,
                top: rc.top + pad_in,
                right: rc.right - cw - pad_in,
                bottom: rc.top + tw,
            },
        ),
        (
            Edge::Right,
            RECT {
                left: rc.right - rw,
                top: rc.top + ch + pad_in,
                right: rc.right - pad_in,
                bottom: rc.bottom - ch - pad_in,
            },
        ),
        (
            Edge::Bottom,
            RECT {
                left: rc.left + cw + pad_in,
                top: rc.bottom - bh,
                right: rc.right - cw - pad_in,
                bottom: rc.bottom - pad_in,
            },
        ),
    ];
    for (edge, s_rc) in strips {
        if s_rc.right <= s_rc.left || s_rc.bottom <= s_rc.top {
            continue;
        }
        let (col, lbl) = edge_effective_color(&ui.cfg, edge);
        if !lbl.is_empty() || edge == Edge::Right || edge == Edge::Bottom {
            fill_round_rect(hdc, s_rc, zr, col, col, 1);
            if !lbl.is_empty()
                && (s_rc.right - s_rc.left) >= scale_dpi(26, d)
                && (s_rc.bottom - s_rc.top) >= scale_dpi(16, d)
            {
                draw_text(
                    hdc,
                    lbl,
                    s_rc,
                    ui.font_small,
                    COL_KNOB_DARK,
                    DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                );
            }
        }
    }
    for (lbl, cr) in [
        (
            "TL",
            RECT {
                left: rc.left + pad_in,
                top: rc.top + pad_in,
                right: rc.left + cw,
                bottom: rc.top + ch,
            },
        ),
        (
            "TR",
            RECT {
                left: rc.right - cw,
                top: rc.top + pad_in,
                right: rc.right - pad_in,
                bottom: rc.top + ch,
            },
        ),
        (
            "BL",
            RECT {
                left: rc.left + pad_in,
                top: rc.bottom - ch,
                right: rc.left + cw,
                bottom: rc.bottom - pad_in,
            },
        ),
        (
            "BR",
            RECT {
                left: rc.right - cw,
                top: rc.bottom - ch,
                right: rc.right - pad_in,
                bottom: rc.bottom - pad_in,
            },
        ),
    ] {
        if cr.right > cr.left && cr.bottom > cr.top {
            fill_round_rect(hdc, cr, zr, COL_CORNER_FILL, COL_CORNER_FILL, 1);
            draw_text(
                hdc,
                lbl,
                cr,
                ui.font_small,
                COL_KNOB_DARK,
                DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
        }
    }
    let center = RECT {
        left: rc.left + lw.max(cw),
        top: rc.top + tw.max(ch),
        right: rc.right - rw.max(cw),
        bottom: rc.bottom - bh.max(ch),
    };
    if center.right > center.left && center.bottom > center.top {
        draw_text(
            hdc,
            "Normal Touchpad",
            center,
            ui.font_row,
            COL_TEXT_SEC,
            DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
        );
    }
}

fn paint_window(ui: &mut AppUiState, hdc: HDC, client: &RECT) {
    let d = ui.dpi;
    let s = |v: i32| scale_dpi(v, d);
    let (cl, cw, oy) = content_metrics(client, d);
    let cy = |v: i32| s(v) + oy;
    let mut hits = Vec::with_capacity(48);
    let mut slider_tracks: Vec<(SliderId, RECT)> = Vec::with_capacity(20);

    unsafe {
        FillRect(hdc, client, ui.br_main);
        // Sidebar backdrop & hairline divider
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: 0,
                right: s(SB_W),
                bottom: client.bottom,
            },
            ui.br_sidebar,
        );
        let br_div = CreateSolidBrush(COL_DIVIDER);
        FillRect(
            hdc,
            &RECT {
                left: s(SB_W),
                top: 0,
                right: s(SB_W) + s(1).max(1),
                bottom: client.bottom,
            },
            br_div,
        );
        let _ = DeleteObject(HGDIOBJ(br_div.0));

        // Sidebar brand header — render native-DPI squircle logo directly into DIB backbuffer
        let logo_sz = s(28).max(16) as usize;
        let logo_bgra = crate::icon::generate_icon_bgra_sized(logo_sz);
        let lx0 = s(20);
        let ly0 = s(22);
        with_dib(|pixels, w, h| {
            for row in 0..logo_sz {
                let dy = ly0 + row as i32;
                if dy < 0 || dy >= h {
                    continue;
                }
                let dst_row = dy as usize * w as usize;
                let src_row = row * logo_sz * 4;
                for col in 0..logo_sz {
                    let dx = lx0 + col as i32;
                    if dx < 0 || dx >= w {
                        continue;
                    }
                    let si = src_row + col * 4;
                    let a = logo_bgra[si + 3] as f32 * (1.0 / 255.0);
                    if a <= 0.002 {
                        continue;
                    }
                    let sr = logo_bgra[si + 2] as f32 * (1.0 / 255.0);
                    let sg = logo_bgra[si + 1] as f32 * (1.0 / 255.0);
                    let sb = logo_bgra[si] as f32 * (1.0 / 255.0);
                    let idx = dst_row + dx as usize;
                    pixels[idx] = blend_px(pixels[idx], (sr * sr, sg * sg, sb * sb), a);
                }
            }
        });
        draw_text(
            hdc,
            "EdgeTap",
            RECT {
                left: s(58),
                top: s(20),
                right: s(SB_W - 16),
                bottom: s(52),
            },
            ui.font_brand,
            COL_TEXT_PRIMARY,
            DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );

        // Smooth sliding electric-blue active nav pill
        let ay1 = s(ui.nav_anim_y.round() as i32);
        let act_rc = RECT {
            left: s(14),
            top: ay1,
            right: s(SB_W - 14),
            bottom: ay1 + s(NAV_H),
        };
        fill_round_rect(
            hdc,
            act_rc,
            s(20),
            COL_ACCENT_BG,
            COL_ACCENT,
            s(1).max(1) + if d >= 120 { 1 } else { 0 },
        );

        for (idx, lbl) in NAV_LABELS.iter().enumerate() {
            let y1 = s(NAV_Y0 + idx as i32 * (NAV_H + NAV_GAP));
            let rc = RECT {
                left: s(14),
                top: y1,
                right: s(SB_W - 14),
                bottom: y1 + s(NAV_H),
            };
            let is_act = idx == ui.active_page;
            let id = HitId::Nav(idx);
            let hv = hover_amount(ui, id);
            if !is_act && hv > 0.02 {
                let hc = blend_cr(COL_BG_SIDEBAR, COL_CARD_HOVER, hv);
                fill_round_rect(hdc, rc, s(20), hc, hc, 1);
            }
            let fg = if is_act {
                COL_TEXT_PRIMARY
            } else {
                blend_cr(COL_TEXT_SEC, COL_TEXT_PRIMARY, hv)
            };
            draw_nav_icon(
                hdc,
                idx,
                s(28),
                y1 + (s(NAV_H) - s(15)) / 2,
                d,
                if is_act { COL_ACCENT_HOVER } else { fg },
            );
            draw_text(
                hdc,
                lbl,
                RECT {
                    left: s(54),
                    top: y1,
                    right: rc.right - s(10),
                    bottom: y1 + s(NAV_H),
                },
                if is_act {
                    ui.font_row_bold
                } else {
                    ui.font_row
                },
                fg,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            hits.push(HitZone { id, rc });
        }

        let br_sb_div = CreateSolidBrush(COL_DIVIDER);
        FillRect(
            hdc,
            &RECT {
                left: s(14),
                top: client.bottom - s(92),
                right: s(SB_W - 14),
                bottom: client.bottom - s(91),
            },
            br_sb_div,
        );
        let _ = DeleteObject(HGDIOBJ(br_sb_div.0));

        let rbtn = RECT {
            left: s(14),
            top: client.bottom - s(78),
            right: s(SB_W - 14),
            bottom: client.bottom - s(42),
        };
        draw_pill_button(hdc, ui, rbtn, "Reset", false, false, HitId::BtnResetPage);
        hits.push(HitZone {
            id: HitId::BtnResetPage,
            rc: rbtn,
        });

        draw_text(
            hdc,
            &format!("v{} · Local", env!("CARGO_PKG_VERSION")),
            RECT {
                left: s(20),
                top: client.bottom - s(33),
                right: s(SB_W - 14),
                bottom: client.bottom - s(11),
            },
            ui.font_small,
            COL_TEXT_MUTED,
            DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );
    }

    // Helper closures for responsive, aligned, concentric-radius cards & rows
    let section_hdr = |y: i32, text: &str| {
        draw_text(
            hdc,
            text,
            RECT {
                left: cl,
                top: cy(y),
                right: cl + cw,
                bottom: cy(y + 22),
            },
            ui.font_sec,
            COL_TEXT_SEC,
            DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );
    };
    let row_card = |y: i32, h: i32, hv: f32| {
        let rc = RECT {
            left: cl,
            top: cy(y),
            right: cl + cw,
            bottom: cy(y + h),
        };
        let fill = blend_cr(COL_CARD_BG, COL_CARD_HOVER, hv);
        let bdr = blend_cr(COL_CARD_BORDER, COL_ACCENT, hv * 0.35);
        fill_round_rect(hdc, rc, s(24), fill, bdr, 1);
        rc
    };
    let row_titles = |rc: RECT, title: &str, subtitle: Option<&str>, right_reserve: i32| {
        if let Some(sub) = subtitle {
            draw_text(
                hdc,
                title,
                RECT {
                    left: rc.left + s(18),
                    top: rc.top + s(6),
                    right: rc.right - s(right_reserve),
                    bottom: rc.top + s(26),
                },
                ui.font_row,
                COL_TEXT_PRIMARY,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );
            draw_text(
                hdc,
                sub,
                RECT {
                    left: rc.left + s(18),
                    top: rc.top + s(25),
                    right: rc.right - s(right_reserve),
                    bottom: rc.bottom - s(5),
                },
                ui.font_sub,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );
        } else {
            draw_text(
                hdc,
                title,
                RECT {
                    left: rc.left + s(18),
                    top: rc.top,
                    right: rc.right - s(right_reserve),
                    bottom: rc.bottom,
                },
                ui.font_row,
                COL_TEXT_PRIMARY,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
        }
    };
    let toggle_row =
        |hits: &mut Vec<HitZone>, y: i32, h: i32, title: &str, sub: Option<&str>, id: HitId| {
            let hv = hover_amount(ui, id);
            let at = toggle_slot(id).map(|i| ui.toggle_anim[i]).unwrap_or(0.0);
            let rc = row_card(y, h, hv);
            row_titles(rc, title, sub, 82);
            let trc = draw_toggle(hdc, d, rc.right - s(18), (rc.top + rc.bottom) / 2, at, hv);
            hits.push(HitZone { id, rc: trc });
        };
    let action_row = |hits: &mut Vec<HitZone>,
                      y: i32,
                      h: i32,
                      title: &str,
                      sub: Option<&str>,
                      btn_lbl: &str,
                      btn_w: i32,
                      primary: bool,
                      danger: bool,
                      id: HitId| {
        let rc = row_card(y, h, 0.0);
        row_titles(rc, title, sub, btn_w + 36);
        let cy_mid = (rc.top + rc.bottom) / 2;
        let brc = RECT {
            left: rc.right - s(18 + btn_w),
            top: cy_mid - s(17),
            right: rc.right - s(18),
            bottom: cy_mid + s(17),
        };
        draw_pill_button(hdc, ui, brc, btn_lbl, primary, danger, id);
        hits.push(HitZone { id, rc: brc });
    };
    let col3_rect = |rc: RECT, i: i32, top_off: i32, h: i32| {
        let inner = cw - s(36);
        let gap = s(16);
        let sw = (inner - gap * 2) / 3;
        let l = rc.left + s(18) + i * (sw + gap);
        let r = if i == 2 { rc.right - s(18) } else { l + sw };
        RECT {
            left: l,
            top: rc.top + s(top_off),
            right: r,
            bottom: rc.top + s(top_off + h),
        }
    };
    let col2_rect = |rc: RECT, i: i32, top_off: i32, h: i32| {
        let inner = cw - s(36);
        let gap = s(16);
        let sw = (inner - gap) / 2;
        let l = rc.left + s(18) + i * (sw + gap);
        let r = if i == 1 { rc.right - s(18) } else { l + sw };
        RECT {
            left: l,
            top: rc.top + s(top_off),
            right: r,
            bottom: rc.top + s(top_off + h),
        }
    };

    // Page title
    draw_text(
        hdc,
        NAV_LABELS[ui.active_page],
        RECT {
            left: cl,
            top: cy(18),
            right: cl + cw,
            bottom: cy(54),
        },
        ui.font_h1,
        COL_TEXT_PRIMARY,
        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
    );

    let enabled = ui.controller.is_enabled();
    let paused = ui.controller.is_paused();
    let input_status = ui.controller.input_status();

    match ui.active_page {
        // ===== PAGE 0: GENERAL =====
        0 => {
            section_hdr(68, "Basics");
            let state_sub = if !enabled {
                "Turned off — touchpad works normally".to_string()
            } else if paused {
                "Paused — gestures temporarily stopped".to_string()
            } else {
                let trig_hint = match ui.cfg.app.activation_modifier {
                    ActivationModifier::Alt => "Hold Alt to use edges",
                    ActivationModifier::Ctrl => "Hold Ctrl to use edges",
                    ActivationModifier::Shift => "Hold Shift to use edges",
                    ActivationModifier::None => "No trigger key needed",
                };
                format!("{} · {trig_hint}", input_status.label)
            };
            toggle_row(
                &mut hits,
                94,
                58,
                "EdgeTap active",
                Some(&state_sub),
                HitId::ToggleEnabled,
            );
            toggle_row(
                &mut hits,
                160,
                54,
                "Pause for now",
                Some("Temporarily stop edge slides and corner taps"),
                HitId::TogglePaused,
            );
            let trig_rc = row_card(222, 56, 0.0);
            row_titles(
                trig_rc,
                "Trigger key",
                Some("Key to hold while using edges or corners"),
                268,
            );
            let trig_idx = match ui.cfg.app.activation_modifier {
                ActivationModifier::Alt => 0,
                ActivationModifier::Ctrl => 1,
                ActivationModifier::Shift => 2,
                ActivationModifier::None => 3,
            };
            draw_segmented(
                hdc,
                ui,
                &mut hits,
                trig_rc.right - s(18),
                (trig_rc.top + trig_rc.bottom) / 2,
                58,
                &TRIG_SHORT,
                trig_idx,
                ui.seg_anim[0],
                HitId::SegTrigger,
            );
            toggle_row(
                &mut hits,
                286,
                54,
                "Windows slider bar",
                Some("Show the built-in Volume and Brightness flyout bars"),
                HitId::ToggleSystemOsd,
            );

            section_hdr(358, "Windows");
            toggle_row(
                &mut hits,
                384,
                48,
                "Start with Windows",
                None,
                HitId::ToggleAutostart,
            );
            toggle_row(
                &mut hits,
                440,
                48,
                "Turn on at launch",
                None,
                HitId::ToggleStartEnabled,
            );
            toggle_row(
                &mut hits,
                496,
                54,
                "Step aside for games",
                Some("Pauses automatically in fullscreen games, videos, and presentations"),
                HitId::ToggleFullscreen,
            );
            toggle_row(
                &mut hits,
                558,
                48,
                "Show tray tips",
                None,
                HitId::ToggleNotifs,
            );
        }
        // ===== PAGE 1: SLIDERS =====
        1 => {
            section_hdr(62, "Volume slider");
            let vcard = row_card(84, 132, 0.0);
            draw_text(
                hdc,
                "Volume",
                RECT {
                    left: vcard.left + s(18),
                    top: vcard.top + s(10),
                    right: vcard.left + s(140),
                    bottom: vcard.top + s(38),
                },
                ui.font_row_bold,
                COL_TEXT_PRIMARY,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let vt = draw_toggle(
                hdc,
                d,
                vcard.right - s(18),
                vcard.top + s(24),
                ui.toggle_anim[7],
                hover_amount(ui, HitId::ToggleVolEnabled),
            );
            hits.push(HitZone {
                id: HitId::ToggleVolEnabled,
                rc: vt,
            });
            draw_segmented(
                hdc,
                ui,
                &mut hits,
                vcard.right - s(80),
                vcard.top + s(24),
                56,
                &EDGE_SHORT,
                edge_to_idx(ui.cfg.volume.edge),
                ui.seg_anim[1],
                HitId::SegVolEdge,
            );
            draw_segmented(
                hdc,
                ui,
                &mut hits,
                vcard.left + s(18 + 148),
                vcard.top + s(60),
                71,
                &AXIS_SHORT,
                axis_to_idx(ui.cfg.volume.axis),
                ui.seg_anim[2],
                HitId::SegVolAxis,
            );
            draw_text(
                hdc,
                "Flip",
                RECT {
                    left: vcard.left + s(186),
                    top: vcard.top + s(46),
                    right: vcard.left + s(226),
                    bottom: vcard.top + s(74),
                },
                ui.font_small,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let vft = draw_toggle(
                hdc,
                d,
                vcard.left + s(272),
                vcard.top + s(60),
                ui.toggle_anim[8],
                hover_amount(ui, HitId::ToggleVolInvert),
            );
            hits.push(HitZone {
                id: HitId::ToggleVolInvert,
                rc: vft,
            });
            for (i, (lbl, sid)) in [
                ("Speed", SliderId::VolSpeed),
                ("Min level", SliderId::VolMin),
                ("Max level", SliderId::VolMax),
            ]
            .into_iter()
            .enumerate()
            {
                draw_slider(
                    hdc,
                    ui,
                    &mut hits,
                    &mut slider_tracks,
                    col3_rect(vcard, i as i32, 84, 40),
                    lbl,
                    sid,
                    COL_TEXT_SEC,
                );
            }

            section_hdr(226, "Brightness slider");
            let bcard = row_card(248, 132, 0.0);
            draw_text(
                hdc,
                "Brightness",
                RECT {
                    left: bcard.left + s(18),
                    top: bcard.top + s(10),
                    right: bcard.left + s(140),
                    bottom: bcard.top + s(38),
                },
                ui.font_row_bold,
                COL_TEXT_PRIMARY,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let bt = draw_toggle(
                hdc,
                d,
                bcard.right - s(18),
                bcard.top + s(24),
                ui.toggle_anim[9],
                hover_amount(ui, HitId::ToggleBriEnabled),
            );
            hits.push(HitZone {
                id: HitId::ToggleBriEnabled,
                rc: bt,
            });
            draw_segmented(
                hdc,
                ui,
                &mut hits,
                bcard.right - s(80),
                bcard.top + s(24),
                56,
                &EDGE_SHORT,
                edge_to_idx(ui.cfg.brightness.edge),
                ui.seg_anim[3],
                HitId::SegBriEdge,
            );
            draw_segmented(
                hdc,
                ui,
                &mut hits,
                bcard.left + s(18 + 148),
                bcard.top + s(60),
                71,
                &AXIS_SHORT,
                axis_to_idx(ui.cfg.brightness.axis),
                ui.seg_anim[4],
                HitId::SegBriAxis,
            );
            draw_text(
                hdc,
                "Flip",
                RECT {
                    left: bcard.left + s(186),
                    top: bcard.top + s(46),
                    right: bcard.left + s(226),
                    bottom: bcard.top + s(74),
                },
                ui.font_small,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let bft = draw_toggle(
                hdc,
                d,
                bcard.left + s(272),
                bcard.top + s(60),
                ui.toggle_anim[10],
                hover_amount(ui, HitId::ToggleBriInvert),
            );
            hits.push(HitZone {
                id: HitId::ToggleBriInvert,
                rc: bft,
            });
            for (i, (lbl, sid)) in [
                ("Speed", SliderId::BriSpeed),
                ("Min level", SliderId::BriMin),
                ("Max level", SliderId::BriMax),
            ]
            .into_iter()
            .enumerate()
            {
                draw_slider(
                    hdc,
                    ui,
                    &mut hits,
                    &mut slider_tracks,
                    col3_rect(bcard, i as i32, 84, 40),
                    lbl,
                    sid,
                    COL_TEXT_SEC,
                );
            }

            section_hdr(390, "Other edges (video seek, scroll, tabs)");
            for (ry, title, sub, slot, inv_id) in [
                (
                    412,
                    "Bottom edge",
                    "Right = forward, Left = back (YouTube, VLC)",
                    11,
                    HitId::ToggleBottomInvert,
                ),
                (
                    466,
                    "Left edge",
                    "Optional extra action (when Brightness moves)",
                    12,
                    HitId::ToggleLeftInvert,
                ),
                (
                    520,
                    "Top edge",
                    "Optional scroll, tab switch, or seek",
                    13,
                    HitId::ToggleTopInvert,
                ),
            ] {
                let rc = row_card(ry, 48, 0.0);
                row_titles(rc, title, Some(sub), 296);
                draw_text(
                    hdc,
                    "Flip",
                    RECT {
                        left: rc.right - s(106),
                        top: rc.top,
                        right: rc.right - s(72),
                        bottom: rc.bottom,
                    },
                    ui.font_small,
                    COL_TEXT_SEC,
                    DT_RIGHT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                );
                let trc = draw_toggle(
                    hdc,
                    d,
                    rc.right - s(18),
                    (rc.top + rc.bottom) / 2,
                    ui.toggle_anim[slot],
                    hover_amount(ui, inv_id),
                );
                hits.push(HitZone {
                    id: inv_id,
                    rc: trc,
                });
            }
            let step_r = (cl + cw / 2).min(cl + s(320));
            draw_slider(
                hdc,
                ui,
                &mut hits,
                &mut slider_tracks,
                RECT {
                    left: cl + s(18),
                    top: cy(576),
                    right: step_r,
                    bottom: cy(616),
                },
                "Step size",
                SliderId::StepRatio,
                COL_TEXT_SEC,
            );
            let sv = RECT {
                left: cl + cw - s(104),
                top: cy(579),
                right: cl + cw,
                bottom: cy(613),
            };
            draw_pill_button(hdc, ui, sv, "Save", true, false, HitId::BtnSave);
            hits.push(HitZone {
                id: HitId::BtnSave,
                rc: sv,
            });
        }
        // ===== PAGE 2: CORNERS =====
        2 => {
            section_hdr(68, "Click a corner shortcut to edit");
            row_card(94, 200, 0.0); // 12px symmetric inset around 176px (8×22) listbox
            let (_, _, label) = SLOT_META[ui.selected_slot.min(7)];
            section_hdr(312, &format!("Editing: {label}"));
            let r1 = row_card(336, 54, 0.0);
            draw_text(
                hdc,
                "Do this",
                RECT {
                    left: r1.left + s(18),
                    top: r1.top,
                    right: r1.left + s(126),
                    bottom: r1.bottom,
                },
                ui.font_row,
                COL_TEXT_PRIMARY,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );

            let ty = get_sel(ui.cmb_act_type);
            let r2 = row_card(400, 94, 0.0);
            match ty {
                5 => {
                    draw_text(
                        hdc,
                        "Shortcut",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(14),
                            right: r2.left + s(126),
                            bottom: r2.top + s(44),
                        },
                        ui.font_row,
                        COL_TEXT_PRIMARY,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                    draw_text(
                        hdc,
                        "Updates immediately when you choose a shortcut.",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(56),
                            right: r2.right - s(18),
                            bottom: r2.bottom - s(10),
                        },
                        ui.font_sub,
                        COL_TEXT_SEC,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                }
                6 => {
                    draw_text(
                        hdc,
                        "Pick an app",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(14),
                            right: r2.left + s(126),
                            bottom: r2.top + s(44),
                        },
                        ui.font_row,
                        COL_TEXT_PRIMARY,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                    let brc = RECT {
                        left: r2.right - s(126),
                        top: r2.top + s(13),
                        right: r2.right - s(18),
                        bottom: r2.top + s(45),
                    };
                    draw_pill_button(
                        hdc,
                        ui,
                        brc,
                        "Other app…",
                        false,
                        false,
                        HitId::BtnBrowseApp,
                    );
                    hits.push(HitZone {
                        id: HitId::BtnBrowseApp,
                        rc: brc,
                    });
                    let cur = ui
                        .app_combo_entries
                        .get(get_sel(ui.cmb_app_list))
                        .map(|(l, _)| l.as_str())
                        .unwrap_or("Pick an app above");
                    draw_text(
                        hdc,
                        &format!(
                            "Selected: {cur} · includes Store apps like Spotify, Chrome, VS Code"
                        ),
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(56),
                            right: r2.right - s(18),
                            bottom: r2.bottom - s(10),
                        },
                        ui.font_sub,
                        COL_TEXT_SEC,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
                    );
                }
                7 => {
                    draw_text(
                        hdc,
                        "Website",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(14),
                            right: r2.left + s(126),
                            bottom: r2.top + s(44),
                        },
                        ui.font_row,
                        COL_TEXT_PRIMARY,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                    draw_text(
                        hdc,
                        "Type a site like youtube.com — https:// is added automatically.",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(56),
                            right: r2.right - s(18),
                            bottom: r2.bottom - s(10),
                        },
                        ui.font_sub,
                        COL_TEXT_SEC,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                }
                _ => {
                    draw_text(
                        hdc,
                        "Applies instantly. Choose Open an App, Open a Website, or Keyboard Shortcut above.",
                        r2,
                        ui.font_sub,
                        COL_TEXT_SEC,
                        DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                }
            }
            draw_text(
                hdc,
                "Light finger taps trigger shortcuts; normal corner clicks still work like a mouse.",
                RECT {
                    left: cl,
                    top: cy(518),
                    right: cl + cw - s(118),
                    bottom: cy(548),
                },
                ui.font_sub,
                COL_TEXT_MUTED,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );
            let sv = RECT {
                left: cl + cw - s(104),
                top: cy(516),
                right: cl + cw,
                bottom: cy(550),
            };
            draw_pill_button(hdc, ui, sv, "Save", true, false, HitId::BtnSave);
            hits.push(HitZone {
                id: HitId::BtnSave,
                rc: sv,
            });
        }
        // ===== PAGE 3: SHAPES =====
        3 => {
            let trig_hint = match ui.cfg.app.activation_modifier {
                ActivationModifier::Alt => "Hold Alt and draw a shape on the touchpad center",
                ActivationModifier::Ctrl => "Hold Ctrl and draw a shape on the touchpad center",
                ActivationModifier::Shift => "Hold Shift and draw a shape on the touchpad center",
                ActivationModifier::None => "Draw a shape on the touchpad center to trigger",
            };
            toggle_row(
                &mut hits,
                64,
                50,
                "Shape gestures",
                Some(trig_hint),
                HitId::ToggleShapesEnabled,
            );
            let sc = row_card(122, 58, 0.0);
            draw_slider(
                hdc,
                ui,
                &mut hits,
                &mut slider_tracks,
                col2_rect(sc, 0, 9, 40),
                "Min size",
                SliderId::ShapeMinSize,
                COL_TEXT_PRIMARY,
            );
            draw_slider(
                hdc,
                ui,
                &mut hits,
                &mut slider_tracks,
                col2_rect(sc, 1, 9, 40),
                "Match strictness",
                SliderId::ShapeConfidence,
                COL_TEXT_PRIMARY,
            );
            row_card(188, 216, 0.0); // 8px top/bottom, 12px left/right inset around 200px (10×20) listbox
            let r1 = row_card(416, 50, 0.0);
            let shape_name =
                ShapeKind::ALL[ui.selected_shape.min(ShapeKind::ALL.len() - 1)].display_name();
            draw_text(
                hdc,
                &format!("Shape {shape_name}"),
                RECT {
                    left: r1.left + s(18),
                    top: r1.top,
                    right: r1.left + s(126),
                    bottom: r1.bottom,
                },
                ui.font_row,
                COL_TEXT_PRIMARY,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );

            let ty = get_sel(ui.cmb_shape_act_type);
            let r2 = row_card(474, 84, 0.0);
            match ty {
                5 => {
                    draw_text(
                        hdc,
                        "Shortcut",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(12),
                            right: r2.left + s(126),
                            bottom: r2.top + s(40),
                        },
                        ui.font_row,
                        COL_TEXT_PRIMARY,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                    draw_text(
                        hdc,
                        "Updates immediately when you choose a shortcut.",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(50),
                            right: r2.right - s(18),
                            bottom: r2.bottom - s(10),
                        },
                        ui.font_sub,
                        COL_TEXT_SEC,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                }
                6 => {
                    draw_text(
                        hdc,
                        "Pick an app",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(12),
                            right: r2.left + s(126),
                            bottom: r2.top + s(40),
                        },
                        ui.font_row,
                        COL_TEXT_PRIMARY,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                    let brc = RECT {
                        left: r2.right - s(126),
                        top: r2.top + s(11),
                        right: r2.right - s(18),
                        bottom: r2.top + s(43),
                    };
                    draw_pill_button(
                        hdc,
                        ui,
                        brc,
                        "Other app…",
                        false,
                        false,
                        HitId::BtnBrowseShapeApp,
                    );
                    hits.push(HitZone {
                        id: HitId::BtnBrowseShapeApp,
                        rc: brc,
                    });
                    let cur = ui
                        .app_combo_entries
                        .get(get_sel(ui.cmb_shape_app_list))
                        .map(|(l, _)| l.as_str())
                        .unwrap_or("Pick an app above");
                    draw_text(
                        hdc,
                        &format!(
                            "Selected: {cur} · includes Store apps like Spotify, Chrome, VS Code"
                        ),
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(50),
                            right: r2.right - s(18),
                            bottom: r2.bottom - s(10),
                        },
                        ui.font_sub,
                        COL_TEXT_SEC,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
                    );
                }
                7 => {
                    draw_text(
                        hdc,
                        "Website",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(12),
                            right: r2.left + s(126),
                            bottom: r2.top + s(40),
                        },
                        ui.font_row,
                        COL_TEXT_PRIMARY,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                    draw_text(
                        hdc,
                        "Type a site like youtube.com — https:// is added automatically.",
                        RECT {
                            left: r2.left + s(18),
                            top: r2.top + s(50),
                            right: r2.right - s(18),
                            bottom: r2.bottom - s(10),
                        },
                        ui.font_sub,
                        COL_TEXT_SEC,
                        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                    );
                }
                _ => {
                    draw_text(
                        hdc,
                        "Choose Open an App, Open a Website, or Keyboard Shortcut above.",
                        r2,
                        ui.font_sub,
                        COL_TEXT_MUTED,
                        DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
                    );
                }
            }
            draw_text(
                hdc,
                "Draw patterns in one smooth stroke and lift. Stroke paths are never saved or logged.",
                RECT {
                    left: cl,
                    top: cy(572),
                    right: cl + cw - s(116),
                    bottom: cy(606),
                },
                ui.font_sub,
                COL_TEXT_MUTED,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );
            let sv = RECT {
                left: cl + cw - s(104),
                top: cy(572),
                right: cl + cw,
                bottom: cy(606),
            };
            draw_pill_button(hdc, ui, sv, "Save", true, false, HitId::BtnSave);
            hits.push(HitZone {
                id: HitId::BtnSave,
                rc: sv,
            });
        }
        // ===== PAGE 4: ZONES =====
        4 => {
            let pz_card = row_card(70, 266, 0.0);
            let pw = (cw - s(140)).clamp(s(380), s(640));
            let pl = pz_card.left + (cw - pw) / 2;
            draw_zone_map(
                hdc,
                ui,
                RECT {
                    left: pl,
                    top: pz_card.top + s(22),
                    right: pl + pw,
                    bottom: pz_card.bottom - s(22),
                },
            );
            section_hdr(348, "Zone sizes (% of touchpad)");
            let zc1 = row_card(374, 74, 0.0);
            let zc2 = row_card(456, 74, 0.0);
            for (rc, items) in [
                (
                    zc1,
                    [
                        ("Left edge", SliderId::ZoneLeft),
                        ("Top edge", SliderId::ZoneTop),
                        ("Right edge", SliderId::ZoneRight),
                    ],
                ),
                (
                    zc2,
                    [
                        ("Bottom edge", SliderId::ZoneBottom),
                        ("Corner width", SliderId::ZoneCornerW),
                        ("Corner height", SliderId::ZoneCornerH),
                    ],
                ),
            ] {
                for (i, (lbl, sid)) in items.into_iter().enumerate() {
                    draw_slider(
                        hdc,
                        ui,
                        &mut hits,
                        &mut slider_tracks,
                        col3_rect(rc, i as i32, 18, 40),
                        lbl,
                        sid,
                        COL_TEXT_PRIMARY,
                    );
                }
            }
            draw_text(
                hdc,
                "Drag sliders to resize zones live (edges 3–35%, corners 6–35%).",
                RECT {
                    left: cl,
                    top: cy(546),
                    right: cl + cw - s(118),
                    bottom: cy(576),
                },
                ui.font_sub,
                COL_TEXT_MUTED,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );
            let sv = RECT {
                left: cl + cw - s(104),
                top: cy(542),
                right: cl + cw,
                bottom: cy(576),
            };
            draw_pill_button(hdc, ui, sv, "Save", true, false, HitId::BtnSave);
            hits.push(HitZone {
                id: HitId::BtnSave,
                rc: sv,
            });
        }
        // ===== PAGE 5: ADVANCED =====
        5 => {
            section_hdr(62, "Detection & backends");
            let c1 = row_card(84, 148, 0.0);
            let half = (cw - s(36 + 16)) / 2;
            draw_text(
                hdc,
                "Input mode",
                RECT {
                    left: c1.left + s(18),
                    top: c1.top + s(12),
                    right: c1.left + s(96),
                    bottom: c1.top + s(40),
                },
                ui.font_small,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            draw_text(
                hdc,
                "Pause key",
                RECT {
                    left: c1.left + s(18) + half + s(16),
                    top: c1.top + s(12),
                    right: c1.left + s(18) + half + s(86),
                    bottom: c1.top + s(40),
                },
                ui.font_small,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            draw_text(
                hdc,
                "Brightness",
                RECT {
                    left: c1.left + s(18),
                    top: c1.top + s(60),
                    right: c1.left + s(86),
                    bottom: c1.top + s(90),
                },
                ui.font_small,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let mid_l = c1.left + s(234);
            let mid_r = c1.right - s(140);
            let hz_w = ((mid_r - mid_l - s(16)) / 2).max(s(88));
            draw_slider(
                hdc,
                ui,
                &mut hits,
                &mut slider_tracks,
                RECT {
                    left: mid_l,
                    top: c1.top + s(54),
                    right: mid_l + hz_w,
                    bottom: c1.top + s(94),
                },
                "Vol Hz",
                SliderId::VolHz,
                COL_TEXT_SEC,
            );
            draw_slider(
                hdc,
                ui,
                &mut hits,
                &mut slider_tracks,
                RECT {
                    left: mid_l + hz_w + s(16),
                    top: c1.top + s(54),
                    right: mid_r,
                    bottom: c1.top + s(94),
                },
                "Bri Hz",
                SliderId::BriHz,
                COL_TEXT_SEC,
            );
            draw_text(
                hdc,
                "DXVA2",
                RECT {
                    left: c1.right - s(122),
                    top: c1.top + s(60),
                    right: c1.right - s(72),
                    bottom: c1.top + s(90),
                },
                ui.font_small,
                COL_TEXT_SEC,
                DT_RIGHT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let dx_t = draw_toggle(
                hdc,
                d,
                c1.right - s(18),
                c1.top + s(75),
                ui.toggle_anim[14],
                hover_amount(ui, HitId::ToggleDxva2),
            );
            hits.push(HitZone {
                id: HitId::ToggleDxva2,
                rc: dx_t,
            });
            draw_text(
                hdc,
                "Auto screen-edge fallback when no touchpad is present",
                RECT {
                    left: c1.left + s(18),
                    top: c1.top + s(106),
                    right: c1.right - s(80),
                    bottom: c1.bottom - s(10),
                },
                ui.font_small,
                COL_TEXT_PRIMARY,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            let fb_t = draw_toggle(
                hdc,
                d,
                c1.right - s(18),
                c1.top + s(121),
                ui.toggle_anim[15],
                hover_amount(ui, HitId::ToggleAutoFallback),
            );
            hits.push(HitZone {
                id: HitId::ToggleAutoFallback,
                rc: fb_t,
            });

            section_hdr(244, "Sensitivity & tap timing");
            let c2 = row_card(266, 172, 0.0);
            for (i, (lbl, sid)) in [
                ("Deadzone", SliderId::Deadzone),
                ("Tap time", SliderId::TapDuration),
                ("Tap gap", SliderId::TapInterval),
            ]
            .into_iter()
            .enumerate()
            {
                draw_slider(
                    hdc,
                    ui,
                    &mut hits,
                    &mut slider_tracks,
                    col3_rect(c2, i as i32, 12, 40),
                    lbl,
                    sid,
                    COL_TEXT_SEC,
                );
            }
            for (i, (lbl, sid)) in [
                ("Finger drift", SliderId::TapDrift),
                ("Repeat delay", SliderId::Debounce),
            ]
            .into_iter()
            .enumerate()
            {
                draw_slider(
                    hdc,
                    ui,
                    &mut hits,
                    &mut slider_tracks,
                    col2_rect(c2, i as i32, 58, 40),
                    lbl,
                    sid,
                    COL_TEXT_SEC,
                );
            }
            for (i, (lbl, slot, id)) in [
                ("Exact count", 16, HitId::ToggleExactCount),
                ("Cancel on 2+", 17, HitId::ToggleCancelMulti),
                ("Palm reject", 18, HitId::TogglePalmReject),
            ]
            .into_iter()
            .enumerate()
            {
                let crc = col3_rect(c2, i as i32, 108, 26);
                draw_text(
                    hdc,
                    lbl,
                    RECT {
                        left: crc.left,
                        top: crc.top,
                        right: crc.right - s(54),
                        bottom: crc.bottom,
                    },
                    ui.font_small,
                    COL_TEXT_PRIMARY,
                    DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
                );
                let trc = draw_toggle(
                    hdc,
                    d,
                    crc.right,
                    (crc.top + crc.bottom) / 2,
                    ui.toggle_anim[slot],
                    hover_amount(ui, id),
                );
                hits.push(HitZone { id, rc: trc });
            }
            let dev = input_status
                .capabilities
                .as_ref()
                .and_then(|c| c.device_summary.first())
                .cloned()
                .unwrap_or_else(|| "No touchpad".to_string());
            let (di, da) = ui.controller.dropped_counts();
            draw_text(
                hdc,
                &format!(
                    "v{} · {} · {} · Dropped: {di}/{da}",
                    env!("CARGO_PKG_VERSION"),
                    input_status.label,
                    dev
                ),
                RECT {
                    left: c2.left + s(18),
                    top: c2.top + s(142),
                    right: c2.right - s(18),
                    bottom: c2.bottom - s(8),
                },
                ui.font_sub,
                COL_TEXT_MUTED,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );

            section_hdr(448, "Exclusions & tools");
            let c3 = row_card(470, 148, 0.0);
            let split_rx = c3.left + s(18) + half + s(16);
            draw_text(
                hdc,
                "Ignore apps (e.g. game.exe)",
                RECT {
                    left: c3.left + s(18),
                    top: c3.top + s(8),
                    right: c3.left + s(18) + half,
                    bottom: c3.top + s(28),
                },
                ui.font_sub,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            draw_text(
                hdc,
                "Extra link types (beyond http/https)",
                RECT {
                    left: split_rx,
                    top: c3.top + s(8),
                    right: c3.right - s(18),
                    bottom: c3.top + s(28),
                },
                ui.font_sub,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            draw_text(
                hdc,
                "e.g. slack, mailto (never logged).",
                RECT {
                    left: split_rx,
                    top: c3.top + s(60),
                    right: c3.right - s(18),
                    bottom: c3.top + s(80),
                },
                ui.font_sub,
                COL_TEXT_MUTED,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
            );
            for (bx, bw, lbl, id) in [
                (18, 96, "Diagnostics", HitId::BtnDiag),
                (122, 74, "DXVA2", HitId::BtnDiagDxva2),
                (204, 96, "Config file", HitId::BtnOpenToml),
                (308, 72, "Folder", HitId::BtnOpenFolder),
                (388, 86, "Reset all", HitId::BtnReset),
            ] {
                let brc = RECT {
                    left: c3.left + s(bx),
                    top: c3.top + s(102),
                    right: c3.left + s(bx + bw),
                    bottom: c3.top + s(136),
                };
                draw_pill_button(hdc, ui, brc, lbl, false, false, id);
                hits.push(HitZone { id, rc: brc });
            }
            let sv = RECT {
                left: c3.right - s(116),
                top: c3.top + s(102),
                right: c3.right - s(18),
                bottom: c3.top + s(136),
            };
            draw_pill_button(hdc, ui, sv, "Save", true, false, HitId::BtnSave);
            hits.push(HitZone {
                id: HitId::BtnSave,
                rc: sv,
            });
        }
        // ===== PAGE 6: PRIVACY =====
        6 => {
            section_hdr(72, "What stays here");
            draw_text(
                hdc,
                "There is no account and no tracking. Your settings, shortcuts, and local logs live in one folder on this PC and are never sent anywhere.",
                RECT {
                    left: cl,
                    top: cy(100),
                    right: cl + cw,
                    bottom: cy(146),
                },
                ui.font_row,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_WORDBREAK.0,
            );
            draw_text(
                hdc,
                "App titles, keystrokes, and excluded app names are never written to logs. Diagnostics only record counts and touchpad dimensions.",
                RECT {
                    left: cl,
                    top: cy(150),
                    right: cl + cw,
                    bottom: cy(192),
                },
                ui.font_row,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_WORDBREAK.0,
            );
            toggle_row(
                &mut hits,
                206,
                62,
                "Keep local error logs",
                Some("Stored only on this PC; turn off to stop writing log files"),
                HitId::ToggleLogging,
            );

            section_hdr(292, "What goes online");
            draw_text(
                hdc,
                "GitHub is asked for new EdgeTap versions only when Look for new versions is switched on (in About). Turn it off for zero internet access at all.",
                RECT {
                    left: cl,
                    top: cy(320),
                    right: cl + cw,
                    bottom: cy(366),
                },
                ui.font_row,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_WORDBREAK.0,
            );
            let dir_str = ui.controller.config_dir().to_string_lossy().to_string();
            action_row(
                &mut hits,
                380,
                58,
                "Your data",
                Some(&dir_str),
                "Open folder",
                122,
                false,
                false,
                HitId::BtnOpenFolder,
            );
            action_row(
                &mut hits,
                448,
                58,
                "Diagnostics report",
                Some("Creates a privacy-safe markdown summary on this PC"),
                "Open report",
                122,
                false,
                false,
                HitId::BtnDiag,
            );
        }
        // ===== PAGE 7: ABOUT =====
        _ => {
            section_hdr(72, "EdgeTap");
            let up_status = ui.controller.update_status();
            let (title, sub, btn_lbl, btn_primary) = match &up_status {
                UpdateStatus::NotChecked => (
                    format!("Version {}", env!("CARGO_PKG_VERSION")),
                    if ui.cfg.app.check_updates {
                        "Not checked yet · click Look again to check GitHub".to_string()
                    } else {
                        "Automatic checks are off · click Look again anytime".to_string()
                    },
                    "Look again",
                    false,
                ),
                UpdateStatus::Checking => (
                    format!("Version {}", env!("CARGO_PKG_VERSION")),
                    "Looking on GitHub for a newer version…".to_string(),
                    "Checking…",
                    false,
                ),
                UpdateStatus::UpToDate { checked_at } => (
                    format!("Version {}", env!("CARGO_PKG_VERSION")),
                    format!("This is the newest version · looked at {checked_at}"),
                    "Look again",
                    false,
                ),
                UpdateStatus::UpdateAvailable { info, checked_at } => {
                    let mb = if info.setup_size > 0 {
                        format!(" · {:.1} MB", info.setup_size as f64 / (1024.0 * 1024.0))
                    } else {
                        String::new()
                    };
                    (
                        format!("Version {} is available", info.version),
                        format!(
                            "You have v{}{} · looked at {checked_at}",
                            env!("CARGO_PKG_VERSION"),
                            mb
                        ),
                        "Update now",
                        true,
                    )
                }
                UpdateStatus::Downloading { version, percent } => (
                    format!("Downloading v{version}…"),
                    format!("Verifying SHA-256 over HTTPS · {percent}%"),
                    "Working…",
                    false,
                ),
                UpdateStatus::ReadyToInstall { version, .. } => (
                    format!("Version {version} verified"),
                    "SHA-256 matched · click Install now to update and relaunch".to_string(),
                    "Install now",
                    true,
                ),
                UpdateStatus::Error { message } => (
                    format!("Version {}", env!("CARGO_PKG_VERSION")),
                    message.clone(),
                    "Look again",
                    false,
                ),
            };
            action_row(
                &mut hits,
                98,
                64,
                &title,
                Some(&sub),
                btn_lbl,
                120,
                btn_primary,
                false,
                HitId::BtnUpdateAction,
            );
            toggle_row(
                &mut hits,
                172,
                62,
                "Look for new versions",
                Some("Asks GitHub a few times a day; nothing is installed by itself"),
                HitId::ToggleCheckUpdates,
            );
            draw_text(
                hdc,
                "Free open-source software under the MIT license. An independent project, not connected with Microsoft.",
                RECT {
                    left: cl,
                    top: cy(252),
                    right: cl + cw,
                    bottom: cy(280),
                },
                ui.font_sub,
                COL_TEXT_SEC,
                DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
            );
            action_row(
                &mut hits,
                288,
                58,
                "GitHub releases",
                Some("github.com/prinsladani7/edgetap"),
                "Open page",
                112,
                false,
                false,
                HitId::BtnOpenGithub,
            );
            action_row(
                &mut hits,
                356,
                62,
                "Quit",
                Some("Stops EdgeTap and restores default touchpad behavior at once"),
                "Quit",
                96,
                false,
                false,
                HitId::BtnQuit,
            );
            action_row(
                &mut hits,
                428,
                62,
                "Uninstall EdgeTap",
                Some("Resets every setting and deletes all app files automatically"),
                "Uninstall…",
                116,
                false,
                true,
                HitId::BtnUninstall,
            );
        }
    }

    // Quiet bottom status feedback
    if !ui.status_text.is_empty() {
        let scol = match ui.status_tone {
            2 => COL_DANGER_TEXT,
            1 => COL_STATUS_OK,
            _ => COL_TEXT_MUTED,
        };
        draw_text(
            hdc,
            &ui.status_text,
            RECT {
                left: cl,
                top: client.bottom - s(38),
                right: cl + cw,
                bottom: client.bottom - s(14),
            },
            ui.font_small,
            scol,
            DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
        );
    }

    ui.hit_zones = hits;
    ui.slider_tracks = slider_tracks;
}

fn handle_hit_click(hwnd: HWND, id: HitId) {
    match id {
        HitId::Slider(_) => {}
        HitId::Nav(p) => switch_page_unlocked(p),
        HitId::ToggleEnabled => {
            let snap = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                Some((Arc::clone(&ui.controller), ui.callbacks.clone()))
            });
            if let Some((ctrl, cbs)) = snap {
                let next = !ctrl.is_enabled();
                ctrl.set_enabled(next);
                (cbs.on_saved)();
                set_status_unlocked(
                    if next {
                        "EdgeTap turned on"
                    } else {
                        "EdgeTap turned off"
                    },
                    u8::from(next),
                );
            }
        }
        HitId::TogglePaused => {
            let snap = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                Some((Arc::clone(&ui.controller), ui.callbacks.clone()))
            });
            if let Some((ctrl, cbs)) = snap {
                let next = !ctrl.is_paused();
                ctrl.set_paused(next);
                (cbs.on_saved)();
                set_status_unlocked(if next { "Paused" } else { "Resumed" }, 0);
            }
        }
        HitId::SegTrigger(i) => {
            let m = match i {
                1 => ActivationModifier::Ctrl,
                2 => ActivationModifier::Shift,
                3 => ActivationModifier::None,
                _ => ActivationModifier::Alt,
            };
            quick_save_cfg("Saved", |c| c.app.activation_modifier = m);
        }
        HitId::ToggleSystemOsd => {
            quick_save_cfg("Saved", |c| c.app.use_system_osd = !c.app.use_system_osd);
        }
        HitId::ToggleAutostart => {
            let snap = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                Some(!ui.autostart)
            });
            if let Some(next) = snap {
                match std::env::current_exe()
                    .map_err(|e| e.to_string())
                    .and_then(|exe| set_autostart_enabled(next, &exe))
                {
                    Ok(()) => {
                        APP_UI.with(|c| {
                            if let Ok(mut g) = c.try_borrow_mut() {
                                if let Some(ui) = g.as_mut() {
                                    ui.autostart = next;
                                    ui.cfg.app.start_with_windows = next;
                                }
                            }
                        });
                        quick_save_cfg(
                            if next {
                                "Will start with Windows"
                            } else {
                                "Startup turned off"
                            },
                            |c| c.app.start_with_windows = next,
                        );
                    }
                    Err(e) => set_status_unlocked(&e, 2),
                }
            }
        }
        HitId::ToggleStartEnabled => {
            quick_save_cfg("Saved", |c| c.app.start_enabled = !c.app.start_enabled);
        }
        HitId::ToggleFullscreen => {
            quick_save_cfg("Saved", |c| {
                c.app.pause_in_fullscreen = !c.app.pause_in_fullscreen;
            });
        }
        HitId::ToggleNotifs => {
            quick_save_cfg("Saved", |c| {
                c.app.show_notifications = !c.app.show_notifications;
            });
        }
        HitId::ToggleVolEnabled => {
            quick_save_cfg("Saved", |c| c.volume.enabled = !c.volume.enabled);
        }
        HitId::SegVolEdge(i) => quick_save_cfg("Saved", |c| c.volume.edge = idx_to_edge(i)),
        HitId::SegVolAxis(i) => quick_save_cfg("Saved", |c| c.volume.axis = idx_to_axis(i)),
        HitId::ToggleVolInvert => {
            quick_save_cfg("Saved", |c| c.volume.up_increases = !c.volume.up_increases);
        }
        HitId::ToggleBriEnabled => {
            quick_save_cfg("Saved", |c| c.brightness.enabled = !c.brightness.enabled);
        }
        HitId::SegBriEdge(i) => quick_save_cfg("Saved", |c| c.brightness.edge = idx_to_edge(i)),
        HitId::SegBriAxis(i) => quick_save_cfg("Saved", |c| c.brightness.axis = idx_to_axis(i)),
        HitId::ToggleBriInvert => {
            quick_save_cfg("Saved", |c| {
                c.brightness.right_increases = !c.brightness.right_increases;
            });
        }
        HitId::ToggleBottomInvert => {
            quick_save_cfg("Saved", |c| {
                c.extra_edges.bottom_invert = !c.extra_edges.bottom_invert;
            });
        }
        HitId::ToggleLeftInvert => {
            quick_save_cfg("Saved", |c| {
                c.extra_edges.left_invert = !c.extra_edges.left_invert;
            });
        }
        HitId::ToggleTopInvert => {
            quick_save_cfg("Saved", |c| {
                c.extra_edges.top_invert = !c.extra_edges.top_invert;
            });
        }
        HitId::BtnBrowseApp => {
            if let Some(chosen) = pick_executable(hwnd) {
                if let Err(e) = crate::config::validate_launch_target(&chosen, &[]) {
                    set_status_unlocked(&e, 2);
                } else {
                    ensure_apps_loaded_unlocked();
                    select_or_insert_app_unlocked(&chosen);
                    let _ = commit_slot_unlocked(false, true);
                }
            }
        }
        HitId::ToggleShapesEnabled => {
            quick_save_cfg("Saved", |c| {
                c.shapes.enabled = !c.shapes.enabled;
            });
        }
        HitId::BtnBrowseShapeApp => {
            if let Some(chosen) = pick_executable(hwnd) {
                if let Err(e) = crate::config::validate_launch_target(&chosen, &[]) {
                    set_status_unlocked(&e, 2);
                } else {
                    ensure_apps_loaded_unlocked();
                    let cmb = APP_UI
                        .with(|c| {
                            c.try_borrow()
                                .ok()
                                .and_then(|g| g.as_ref().map(|u| u.cmb_shape_app_list))
                        })
                        .unwrap_or_default();
                    select_or_insert_app_for_unlocked(&chosen, cmb);
                    let _ = commit_shape_unlocked(false, true);
                }
            }
        }
        HitId::ToggleDxva2 => {
            quick_save_cfg("Saved", |c| {
                c.brightness.allow_dxva2_external = !c.brightness.allow_dxva2_external;
            });
        }
        HitId::ToggleAutoFallback => {
            quick_save_cfg("Saved", |c| {
                c.app.allow_screen_edge_auto_fallback = !c.app.allow_screen_edge_auto_fallback;
            });
        }
        HitId::ToggleExactCount => {
            quick_save_cfg("Saved", |c| {
                c.recognition.corner_action_exact_count = !c.recognition.corner_action_exact_count;
            });
        }
        HitId::ToggleCancelMulti => {
            quick_save_cfg("Saved", |c| {
                c.recognition.cancel_on_contact_count_change =
                    !c.recognition.cancel_on_contact_count_change;
            });
        }
        HitId::TogglePalmReject => {
            quick_save_cfg("Saved", |c| {
                c.recognition.require_confident_contacts =
                    !c.recognition.require_confident_contacts;
            });
        }
        HitId::BtnDiag | HitId::BtnDiagDxva2 => {
            let ctrl = APP_UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|u| Arc::clone(&u.controller)))
            });
            if let Some(ctrl) = ctrl {
                let dx = matches!(id, HitId::BtnDiagDxva2);
                match ctrl.export_diagnostics(dx) {
                    Ok(p) => match open_with_shell(&p.to_string_lossy()) {
                        Ok(()) => set_status_unlocked("Opened diagnostics report", 1),
                        Err(e) => set_status_unlocked(&e, 2),
                    },
                    Err(e) => set_status_unlocked(&e, 2),
                }
            }
        }
        HitId::BtnOpenToml => {
            let snap = APP_UI.with(|c| {
                c.try_borrow().ok().and_then(|g| {
                    g.as_ref()
                        .map(|u| (u.controller.config_path().to_path_buf(), u.cfg.clone()))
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
        HitId::BtnOpenFolder => {
            if let Some(dir) = APP_UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|u| u.controller.config_dir().to_path_buf()))
            }) {
                let _ = std::fs::create_dir_all(&dir);
                if let Err(e) = open_with_shell(&dir.to_string_lossy()) {
                    set_status_unlocked(&e, 2);
                }
            }
        }
        HitId::BtnResetPage => {
            let snap = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                Some((
                    ui.active_page,
                    ui.cfg.clone(),
                    Arc::clone(&ui.controller),
                    ui.callbacks.clone(),
                    ui.dpi,
                ))
            });
            let Some((page, mut cfg, ctrl, cbs, dpi)) = snap else {
                return;
            };
            let page_name = NAV_LABELS[page.min(PAGE_COUNT - 1)];
            if !show_bootstrap_reset_modal(
                hwnd,
                dpi,
                &format!("Reset {page_name}"),
                &format!(
                    "Reset all settings on the {page_name} page back to their defaults? Settings on other pages will not be changed."
                ),
                "Changes apply immediately and cannot be undone.",
                "Reset",
            ) {
                return;
            }
            let def = EdgeTapConfig::default();
            let mut new_autostart = None;
            match page {
                0 => {
                    cfg.app.activation_modifier = def.app.activation_modifier;
                    cfg.app.use_system_osd = def.app.use_system_osd;
                    cfg.app.start_enabled = def.app.start_enabled;
                    cfg.app.start_with_windows = def.app.start_with_windows;
                    cfg.app.pause_in_fullscreen = def.app.pause_in_fullscreen;
                    cfg.app.show_notifications = def.app.show_notifications;
                    new_autostart = Some(false);
                }
                1 => {
                    let vol_hz = cfg.volume.update_hz;
                    let bri_hz = cfg.brightness.update_hz;
                    let bri_backend = cfg.brightness.backend;
                    let bri_dxva2 = cfg.brightness.allow_dxva2_external;
                    cfg.volume = def.volume;
                    cfg.volume.update_hz = vol_hz;
                    cfg.brightness = def.brightness;
                    cfg.brightness.update_hz = bri_hz;
                    cfg.brightness.backend = bri_backend;
                    cfg.brightness.allow_dxva2_external = bri_dxva2;
                    cfg.extra_edges = def.extra_edges;
                }
                2 => cfg.actions = def.actions,
                3 => cfg.shapes = def.shapes,
                4 => cfg.zones = def.zones,
                5 => {
                    cfg.app.input_mode = def.app.input_mode;
                    cfg.app.pause_hotkey = def.app.pause_hotkey;
                    cfg.app.allow_screen_edge_auto_fallback =
                        def.app.allow_screen_edge_auto_fallback;
                    cfg.app.excluded_apps = def.app.excluded_apps;
                    cfg.brightness.backend = def.brightness.backend;
                    cfg.brightness.allow_dxva2_external = def.brightness.allow_dxva2_external;
                    cfg.volume.update_hz = def.volume.update_hz;
                    cfg.brightness.update_hz = def.brightness.update_hz;
                    cfg.recognition = def.recognition;
                }
                6 => cfg.app.enable_logging = def.app.enable_logging,
                _ => cfg.app.check_updates = def.app.check_updates,
            }
            match ctrl.save_and_reload_config(cfg.clone()) {
                Ok(()) => {
                    if page == 0 {
                        ctrl.set_enabled(true);
                        ctrl.set_paused(false);
                        if let Ok(exe) = std::env::current_exe() {
                            let _ = set_autostart_enabled(false, &exe);
                        }
                    }
                    APP_UI.with(|c| {
                        if let Ok(mut g) = c.try_borrow_mut() {
                            if let Some(ui) = g.as_mut() {
                                ui.cfg = cfg;
                                if let Some(a) = new_autostart {
                                    ui.autostart = a;
                                }
                            }
                        }
                    });
                    populate_controls_unlocked();
                    (cbs.on_saved)();
                    set_status_unlocked(&format!("{page_name} settings reset to defaults"), 1);
                }
                Err(e) => set_status_unlocked(&e, 2),
            }
        }
        HitId::BtnReset => {
            let dpi = APP_UI
                .with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|u| u.dpi)))
                .unwrap_or(96);
            if !show_bootstrap_reset_modal(
                hwnd,
                dpi,
                "Reset EdgeTap",
                "Reset all EdgeTap settings and corner shortcuts back to their default values?",
                "Every custom shortcut and preference will be cleared immediately.",
                "Reset",
            ) {
                return;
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
                        APP_UI.with(|c| {
                            if let Ok(mut g) = c.try_borrow_mut() {
                                if let Some(ui) = g.as_mut() {
                                    ui.cfg = def;
                                    ui.autostart = false;
                                }
                            }
                        });
                        populate_controls_unlocked();
                        (cbs.on_saved)();
                        set_status_unlocked("Reset to defaults", 1);
                    }
                    Err(e) => set_status_unlocked(&e, 2),
                }
            }
        }
        HitId::BtnSave => save_all_unlocked(),
        HitId::ToggleLogging => {
            let next = APP_UI
                .with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|u| !u.cfg.app.enable_logging))
                })
                .unwrap_or(true);
            quick_save_cfg(
                if next {
                    "Local error logging turned on"
                } else {
                    "Local error logging turned off"
                },
                |c| c.app.enable_logging = next,
            );
        }
        HitId::ToggleCheckUpdates => {
            let next = APP_UI
                .with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|u| !u.cfg.app.check_updates))
                })
                .unwrap_or(true);
            quick_save_cfg("Saved", |c| c.app.check_updates = next);
            if next {
                if let Some(ctrl) = APP_UI.with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|u| Arc::clone(&u.controller)))
                }) {
                    ctrl.start_update_check(true);
                }
            }
        }
        HitId::BtnUpdateAction => {
            let snap = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                Some((
                    Arc::clone(&ui.controller),
                    ui.controller.update_status(),
                    ui.callbacks.clone(),
                ))
            });
            let Some((ctrl, st, cbs)) = snap else {
                return;
            };
            match st {
                UpdateStatus::Checking | UpdateStatus::Downloading { .. } => {}
                UpdateStatus::UpdateAvailable { info, .. } => {
                    ctrl.start_update_download(info);
                }
                UpdateStatus::ReadyToInstall { version, path } => {
                    let ans = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(
                                wide(&format!(
                                    "Install EdgeTap v{version} now?\r\n\r\nThe installer was verified with SHA-256. Your settings and shortcuts will be kept."
                                ))
                                .as_ptr(),
                            ),
                            PCWSTR(wide("Install EdgeTap Update").as_ptr()),
                            MB_YESNO | MB_ICONQUESTION,
                        )
                    };
                    if ans.0 == IDYES {
                        match launch_verified_update(&path) {
                            Ok(true) => {
                                close_and_dispose();
                                (cbs.on_exit_requested)();
                            }
                            Ok(false) => {
                                set_status_unlocked("Opened Setup wizard for portable copy", 1);
                            }
                            Err(e) => set_status_unlocked(&e, 2),
                        }
                    }
                }
                _ => ctrl.start_update_check(true),
            }
        }
        HitId::BtnOpenGithub => {
            if let Err(e) = open_with_shell(GITHUB_RELEASES_PAGE) {
                set_status_unlocked(&e, 2);
            }
        }
        HitId::BtnQuit => {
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
        HitId::BtnUninstall => {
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
                return;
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
                if let Some(inst_dir) = install_dir {
                    let un_exe = inst_dir.join("Uninstall.exe");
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
                            Err(e) => set_status_unlocked(&format!("Uninstall failed: {e}"), 2),
                        }
                        return;
                    }
                    if let Some(ref exe) = exe_path {
                        let _ = set_autostart_enabled(false, exe);
                    }
                    // Stop file logging BEFORE deleting %LOCALAPPDATA%\EdgeTap so we never recreate it.
                    ctrl.set_file_logging(false);
                    let _ = std::fs::remove_dir_all(&cfg_dir);
                    if let Some(appdata) = std::env::var_os("APPDATA") {
                        let _ = std::fs::remove_dir_all(
                            std::path::PathBuf::from(appdata).join("EdgeTap"),
                        );
                    }
                    let _ = std::fs::remove_file(inst_dir.join("config.toml"));
                    let _ = std::fs::remove_file(inst_dir.join("config.toml.bak"));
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
    }
}

// ===== Bootstrap-Style Dark Modal Dialog (zero WebView/Bootstrap runtime bloat) =====
const TIMER_MODAL_ANIM: usize = 7002;
const VK_ESCAPE_CODE: usize = 0x1B;
const VK_RETURN_CODE: usize = 0x0D;
const COL_MODAL_FOOTER: COLORREF = COLORREF(0x0013_0E0C); // #0C0E13 Bootstrap dark footer tint
const COL_MODAL_BADGE_BG: COLORREF = COLORREF(0x003A_250D); // #0D253A soft light-blue circle
const COL_MODAL_BADGE_BDR: COLORREF = COLORREF(0x007D_5522); // #22557D light-blue badge border

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModalHit {
    Close,
    Cancel,
    Confirm,
}

struct ResetModalState {
    backdrop: HWND,
    dpi: u32,
    base_x: i32,
    base_y: i32,
    modal_w: i32,
    modal_h: i32,
    title: String,
    body: String,
    note: String,
    confirm_lbl: String,
    font_title: HFONT,
    font_body: HFONT,
    font_body_bold: HFONT,
    font_sub: HFONT,
    br_card: HBRUSH,
    br_footer: HBRUSH,
    br_div: HBRUSH,
    progress: f32,
    hover: Option<ModalHit>,
    pressed: Option<ModalHit>,
    tracking: bool,
    hits: Vec<(ModalHit, RECT)>,
    done: bool,
    result: bool,
}

impl ResetModalState {
    fn dispose_gdi(&self) {
        unsafe {
            for h in [
                self.font_title.0,
                self.font_body.0,
                self.font_body_bold.0,
                self.font_sub.0,
                self.br_card.0,
                self.br_footer.0,
                self.br_div.0,
            ] {
                let _ = DeleteObject(HGDIOBJ(h));
            }
        }
    }
}

thread_local! {
    static MODAL_STATE: std::cell::RefCell<Option<ResetModalState>> =
        const { std::cell::RefCell::new(None) };
}

fn draw_reset_arrow_icon(cx: f32, cy: f32, r: f32, sw: f32, col: COLORREF) {
    // Smooth 265-degree counterclockwise arc (120° -> -145°, screen y-down) + tangent arrowhead
    let start_deg: f32 = 120.0;
    let sweep_deg: f32 = -265.0;
    let segs = 20;
    let mut prev = (0.0f32, 0.0f32);
    for i in 0..=segs {
        let ang = (start_deg + sweep_deg * (i as f32 / segs as f32)).to_radians();
        let pt = (cx + ang.cos() * r, cy + ang.sin() * r);
        if i > 0 {
            stroke_line_aa(prev.0, prev.1, pt.0, pt.1, sw, col);
        }
        prev = pt;
    }
    let end_rad = (start_deg + sweep_deg).to_radians();
    let tip_x = cx + end_rad.cos() * r;
    let tip_y = cy + end_rad.sin() * r;
    // Backward unit tangent along decreasing angle (opposite of (sin, -cos))
    let bx = -end_rad.sin();
    let by = end_rad.cos();
    let arm = r * 0.65;
    for spread in [-0.66f32, 0.66f32] {
        let (sn, cs) = spread.sin_cos();
        let dx = bx * cs - by * sn;
        let dy = bx * sn + by * cs;
        stroke_line_aa(tip_x, tip_y, tip_x + dx * arm, tip_y + dy * arm, sw, col);
    }
}

fn modal_find_hit(st: &ResetModalState, x: i32, y: i32) -> Option<ModalHit> {
    st.hits
        .iter()
        .rev()
        .find(|(_, rc)| x >= rc.left && x <= rc.right && y >= rc.top && y <= rc.bottom)
        .map(|(id, _)| *id)
}

fn paint_reset_modal(st: &mut ResetModalState, hdc: HDC, client: &RECT) {
    let d = st.dpi;
    let s = |v: i32| scale_dpi(v, d);
    let w = client.right;
    let h = client.bottom;
    let hdr_h = s(58);
    let ftr_top = h - s(66);
    let mut hits = Vec::with_capacity(3);

    unsafe {
        FillRect(hdc, client, st.br_card);
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: ftr_top,
                right: w,
                bottom: h,
            },
            st.br_footer,
        );
        // Header & footer hairline dividers (Bootstrap .modal-header / .modal-footer)
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: hdr_h,
                right: w,
                bottom: hdr_h + s(1).max(1),
            },
            st.br_div,
        );
        FillRect(
            hdc,
            &RECT {
                left: 0,
                top: ftr_top,
                right: w,
                bottom: ftr_top + s(1).max(1),
            },
            st.br_div,
        );
    }

    // Header badge icon (soft blue circle + SDF reset arrow)
    let badge_cx = s(34) as f32;
    let badge_cy = hdr_h as f32 * 0.5;
    let badge_r = 13.0 * d as f32 / 96.0;
    fill_circle_aa(badge_cx, badge_cy, badge_r, COL_MODAL_BADGE_BG);
    stroke_circle_aa(
        badge_cx,
        badge_cy,
        badge_r,
        (1.0 * d as f32 / 96.0).max(1.0),
        COL_MODAL_BADGE_BDR,
    );
    draw_reset_arrow_icon(
        badge_cx,
        badge_cy,
        6.2 * d as f32 / 96.0,
        (1.5 * d as f32 / 96.0).max(1.2),
        COL_ACCENT_HOVER,
    );

    // Header title
    draw_text(
        hdc,
        &st.title,
        RECT {
            left: s(58),
            top: 0,
            right: w - s(56),
            bottom: hdr_h,
        },
        st.font_title,
        COL_TEXT_PRIMARY,
        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
    );

    // Bootstrap .btn-close (×)
    let close_rc = RECT {
        left: w - s(46),
        top: (hdr_h - s(30)) / 2,
        right: w - s(16),
        bottom: (hdr_h + s(30)) / 2,
    };
    let close_hov = st.hover == Some(ModalHit::Close);
    let close_pre = st.pressed == Some(ModalHit::Close);
    if close_hov || close_pre {
        let bg = if close_pre {
            COL_BTN_PRESSED
        } else {
            COL_CARD_HOVER
        };
        fill_round_rect(hdc, close_rc, s(12), bg, bg, 1);
    }
    let ccx = (close_rc.left + close_rc.right) as f32 * 0.5;
    let ccy = (close_rc.top + close_rc.bottom) as f32 * 0.5
        + if close_pre {
            scale_dpi(1, d).max(1) as f32
        } else {
            0.0
        };
    let xr = 4.8 * d as f32 / 96.0;
    let xcol = if close_hov || close_pre {
        COL_TEXT_PRIMARY
    } else {
        COL_TEXT_SEC
    };
    let xsw = (1.5 * d as f32 / 96.0).max(1.2);
    stroke_line_aa(ccx - xr, ccy - xr, ccx + xr, ccy + xr, xsw, xcol);
    stroke_line_aa(ccx + xr, ccy - xr, ccx - xr, ccy + xr, xsw, xcol);
    hits.push((ModalHit::Close, close_rc));

    // Body copy (.modal-body)
    draw_text(
        hdc,
        &st.body,
        RECT {
            left: s(22),
            top: hdr_h + s(18),
            right: w - s(22),
            bottom: ftr_top - s(30),
        },
        st.font_body,
        COL_TEXT_PRIMARY,
        DT_LEFT.0 | DT_WORDBREAK.0 | DT_NOPREFIX.0,
    );
    draw_text(
        hdc,
        &st.note,
        RECT {
            left: s(22),
            top: ftr_top - s(32),
            right: w - s(22),
            bottom: ftr_top - s(10),
        },
        st.font_sub,
        COL_TEXT_SEC,
        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
    );

    // Footer buttons (.modal-footer: Cancel secondary + Reset primary blue)
    let fcy = (ftr_top + h) / 2;
    let bh = s(36);
    let confirm_rc = RECT {
        left: w - s(20 + 96),
        top: fcy - bh / 2,
        right: w - s(20),
        bottom: fcy + bh / 2,
    };
    let cancel_rc = RECT {
        left: confirm_rc.left - s(10 + 92),
        top: fcy - bh / 2,
        right: confirm_rc.left - s(10),
        bottom: fcy + bh / 2,
    };
    let draw_btn = |rc: RECT, lbl: &str, primary: bool, id: ModalHit| {
        let hov = st.hover == Some(id);
        let pre = st.pressed == Some(id);
        let dy = if pre { scale_dpi(1, d).max(1) } else { 0 };
        let drc = RECT {
            left: rc.left,
            top: rc.top + dy,
            right: rc.right,
            bottom: rc.bottom + dy,
        };
        let (bg, bdr, fg, font) = if primary {
            let c = if pre {
                COL_ACCENT_PRESSED
            } else if hov {
                COL_ACCENT_HOVER
            } else {
                COL_ACCENT
            };
            (c, c, COL_ON_ACCENT, st.font_body_bold)
        } else {
            let c = if pre {
                COL_BTN_PRESSED
            } else if hov {
                COL_BTN_HOVER
            } else {
                COL_BTN_BG
            };
            let b = if hov {
                blend_cr(COL_BTN_BORDER, COL_ACCENT, 0.65)
            } else {
                COL_BTN_BORDER
            };
            (c, b, COL_TEXT_PRIMARY, st.font_body)
        };
        fill_round_rect(hdc, drc, drc.bottom - drc.top, bg, bdr, s(1).max(1));
        draw_text(
            hdc,
            lbl,
            drc,
            font,
            fg,
            DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0,
        );
    };
    draw_btn(cancel_rc, "Cancel", false, ModalHit::Cancel);
    draw_btn(confirm_rc, &st.confirm_lbl, true, ModalHit::Confirm);
    hits.push((ModalHit::Cancel, cancel_rc));
    hits.push((ModalHit::Confirm, confirm_rc));
    st.hits = hits;
}

unsafe extern "system" fn backdrop_wnd_proc(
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
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rc) };
            unsafe {
                let br = CreateSolidBrush(COLORREF(0x0000_0000));
                FillRect(hdc, &rc, br);
                let _ = DeleteObject(HGDIOBJ(br.0));
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            MODAL_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(st) = g.as_mut() {
                        st.result = false;
                        st.done = true;
                    }
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn modal_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            MODAL_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(st) = g.as_mut() {
                        st.result = false;
                        st.done = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE_CODE {
                MODAL_STATE.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut() {
                        if let Some(st) = g.as_mut() {
                            st.result = false;
                            st.done = true;
                        }
                    }
                });
                return LRESULT(0);
            }
            if wparam.0 == VK_RETURN_CODE {
                MODAL_STATE.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut() {
                        if let Some(st) = g.as_mut() {
                            st.result = true;
                            st.done = true;
                        }
                    }
                });
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_TIMER => {
            if wparam.0 == TIMER_MODAL_ANIM {
                let frame = MODAL_STATE.with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    let st = g.as_mut()?;
                    st.progress = (st.progress + 0.14).min(1.0);
                    let inv = 1.0 - st.progress;
                    let ease = 1.0 - inv * inv * inv;
                    let bg_a = (165.0 * ease).round() as u8;
                    let md_a = (255.0 * ease).round() as u8;
                    let dy = ((1.0 - ease) * scale_dpi(10, st.dpi) as f32).round() as i32;
                    Some((
                        st.backdrop,
                        st.base_x,
                        st.base_y + dy,
                        st.modal_w,
                        st.modal_h,
                        bg_a,
                        md_a,
                        st.progress >= 1.0,
                    ))
                });
                if let Some((bk, bx, by, mw, mh, bg_a, md_a, settled)) = frame {
                    unsafe {
                        let _ = SetLayeredWindowAttributes(bk, COLORREF(0), bg_a, LWA_ALPHA);
                        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), md_a, LWA_ALPHA);
                        let _ =
                            SetWindowPos(hwnd, None, bx, by, mw, mh, SWP_NOZORDER | SWP_NOACTIVATE);
                        if settled {
                            let _ = KillTimer(Some(hwnd), TIMER_MODAL_ANIM);
                        }
                    }
                }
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
            let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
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
            let mem_bmp =
                unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) };
            if !mem_dc.is_invalid()
                && let Ok(bmp) = mem_bmp
                && !bmp.is_invalid()
                && !bits.is_null()
            {
                let old_bmp = unsafe { SelectObject(mem_dc, HGDIOBJ(bmp.0)) };
                ACTIVE_DIB.set(Some(ActiveDib {
                    ptr: bits as *mut u32,
                    w,
                    h,
                }));
                let _dib_guard = DibScope;
                MODAL_STATE.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut() {
                        if let Some(st) = g.as_mut() {
                            paint_reset_modal(st, mem_dc, &client);
                        }
                    }
                });
                drop(_dib_guard);
                let _ = unsafe { GdiFlush() };
                let _ = unsafe { BitBlt(hdc, 0, 0, w, h, Some(mem_dc), 0, 0, SRCCOPY) };
                unsafe {
                    SelectObject(mem_dc, old_bmp);
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                    let _ = DeleteDC(mem_dc);
                }
            } else if !mem_dc.is_invalid() {
                unsafe {
                    let _ = DeleteDC(mem_dc);
                }
            }
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let target = HWND(wparam.0 as *mut c_void);
            if target == hwnd {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok()
                    && unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool()
                {
                    let over = MODAL_STATE
                        .with(|c| {
                            c.try_borrow().ok().and_then(|g| {
                                g.as_ref().and_then(|st| modal_find_hit(st, pt.x, pt.y))
                            })
                        })
                        .is_some();
                    if over {
                        if let Ok(cur) = unsafe { LoadCursorW(None, IDC_HAND) } {
                            unsafe { SetCursor(Some(cur)) };
                            return LRESULT(1);
                        }
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let changed = MODAL_STATE
                .with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    let st = g.as_mut()?;
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = unsafe { TrackMouseEvent(&mut tme) };
                        st.tracking = true;
                    }
                    let hit = modal_find_hit(st, x, y);
                    let diff = st.hover != hit;
                    st.hover = hit;
                    Some(diff)
                })
                .unwrap_or(false);
            if changed {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let changed = MODAL_STATE
                .with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    let st = g.as_mut()?;
                    st.tracking = false;
                    let had = st.hover.is_some();
                    st.hover = None;
                    Some(had)
                })
                .unwrap_or(false);
            if changed {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let hit = MODAL_STATE.with(|c| {
                let mut g = c.try_borrow_mut().ok()?;
                let st = g.as_mut()?;
                let h = modal_find_hit(st, x, y);
                if h.is_some() {
                    st.pressed = h;
                }
                h
            });
            if hit.is_some() {
                unsafe { SetCapture(hwnd) };
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let had = MODAL_STATE.with(|c| {
                let Ok(mut g) = c.try_borrow_mut() else {
                    return false;
                };
                let Some(st) = g.as_mut() else {
                    return false;
                };
                let Some(pid) = st.pressed.take() else {
                    return false;
                };
                if modal_find_hit(st, x, y) == Some(pid) {
                    st.result = pid == ModalHit::Confirm;
                    st.done = true;
                }
                true
            });
            if had {
                let _ = unsafe { ReleaseCapture() };
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            MODAL_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    if let Some(st) = g.as_mut() {
                        st.pressed = None;
                    }
                }
            });
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn show_bootstrap_reset_modal(
    parent: HWND,
    dpi: u32,
    title: &str,
    body: &str,
    note: &str,
    confirm_lbl: &str,
) -> bool {
    let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
        return false;
    };
    let bk_cls = wide("EdgeTapResetBackdropV1");
    let md_cls = wide("EdgeTapResetModalV1");
    let wc_bk = WNDCLASSW {
        lpfnWndProc: Some(backdrop_wnd_proc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(bk_cls.as_ptr()),
        ..Default::default()
    };
    let wc_md = WNDCLASSW {
        lpfnWndProc: Some(modal_wnd_proc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(md_cls.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc_bk);
        RegisterClassW(&wc_md);
    }

    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(parent, &mut client) };
    let mut tl = POINT { x: 0, y: 0 };
    let _ = unsafe { ClientToScreen(parent, &mut tl) };
    let parent_w = (client.right - client.left).max(1);
    let parent_h = (client.bottom - client.top).max(1);
    let modal_w = scale_dpi(448, dpi).min((parent_w - scale_dpi(32, dpi)).max(scale_dpi(320, dpi)));
    let modal_h = scale_dpi(218, dpi);
    let base_x = tl.x + (parent_w - modal_w) / 2;
    let base_y = tl.y + (parent_h - modal_h) / 2;
    let start_y = base_y + scale_dpi(10, dpi);

    let bk_title = wide("");
    let Ok(backdrop) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            PCWSTR(bk_cls.as_ptr()),
            PCWSTR(bk_title.as_ptr()),
            WS_POPUP,
            tl.x,
            tl.y,
            parent_w,
            parent_h,
            Some(parent),
            None,
            Some(hinst.into()),
            None,
        )
    }) else {
        return false;
    };

    let md_title = wide(title);
    let Ok(modal) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            PCWSTR(md_cls.as_ptr()),
            PCWSTR(md_title.as_ptr()),
            WS_POPUP,
            base_x,
            start_y,
            modal_w,
            modal_h,
            Some(parent),
            None,
            Some(hinst.into()),
            None,
        )
    }) else {
        unsafe {
            let _ = DestroyWindow(backdrop);
        }
        return false;
    };

    unsafe {
        let round = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(
            modal,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            std::mem::size_of_val(&round) as u32,
        );
        let bdr = COL_CARD_BORDER.0;
        let _ = DwmSetWindowAttribute(
            modal,
            DWMWA_BORDER_COLOR,
            (&raw const bdr).cast(),
            std::mem::size_of_val(&bdr) as u32,
        );
        let _ = SetLayeredWindowAttributes(backdrop, COLORREF(0), 0, LWA_ALPHA);
        let _ = SetLayeredWindowAttributes(modal, COLORREF(0), 0, LWA_ALPHA);
    }

    let font_title = create_font_s("Segoe UI Variable Display", -18, dpi, FW_SEMIBOLD.0 as i32);
    let font_body = create_font_s("Segoe UI Variable Text", -14, dpi, FW_NORMAL.0 as i32);
    let font_body_bold = create_font_s("Segoe UI Variable Text", -14, dpi, FW_SEMIBOLD.0 as i32);
    let font_sub = create_font_s("Segoe UI Variable Text", -12, dpi, FW_NORMAL.0 as i32);
    let br_card = unsafe { CreateSolidBrush(COL_CARD_BG) };
    let br_footer = unsafe { CreateSolidBrush(COL_MODAL_FOOTER) };
    let br_div = unsafe { CreateSolidBrush(COL_CARD_BORDER) };

    MODAL_STATE.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = Some(ResetModalState {
                backdrop,
                dpi,
                base_x,
                base_y,
                modal_w,
                modal_h,
                title: title.to_string(),
                body: body.to_string(),
                note: note.to_string(),
                confirm_lbl: confirm_lbl.to_string(),
                font_title,
                font_body,
                font_body_bold,
                font_sub,
                br_card,
                br_footer,
                br_div,
                progress: 0.0,
                hover: None,
                pressed: None,
                tracking: false,
                hits: Vec::new(),
                done: false,
                result: false,
            });
        }
    });

    unsafe {
        let _ = EnableWindow(parent, false);
        let _ = SetWindowPos(
            backdrop,
            None,
            tl.x,
            tl.y,
            parent_w,
            parent_h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = SetWindowPos(
            modal,
            None,
            base_x,
            start_y,
            modal_w,
            modal_h,
            SWP_NOZORDER | SWP_SHOWWINDOW,
        );
        let _ = SetFocus(Some(modal));
        let _ = SetTimer(Some(modal), TIMER_MODAL_ANIM, 16, None);
    }

    let mut msg = MSG::default();
    let mut repost_quit: Option<i32> = None;
    loop {
        let is_done = MODAL_STATE
            .with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.done)))
            .unwrap_or(true);
        if is_done || !unsafe { IsWindow(Some(parent)) }.as_bool() {
            break;
        }
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            if msg.message == WM_QUIT {
                repost_quit = Some(msg.wParam.0 as i32);
            }
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let confirmed = MODAL_STATE
        .with(|c| {
            let st = c.try_borrow_mut().ok()?.take()?;
            let r = st.result;
            st.dispose_gdi();
            Some(r)
        })
        .unwrap_or(false);

    unsafe {
        let _ = KillTimer(Some(modal), TIMER_MODAL_ANIM);
        let _ = EnableWindow(parent, true);
        let _ = DestroyWindow(modal);
        let _ = DestroyWindow(backdrop);
        if IsWindow(Some(parent)).as_bool() {
            let _ = SetForegroundWindow(parent);
        }
        if let Some(code) = repost_quit {
            PostQuitMessage(code);
        }
    }
    confirmed
}

fn find_hit(x: i32, y: i32) -> Option<HitId> {
    APP_UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        ui.hit_zones
            .iter()
            .rev()
            .find(|z| x >= z.rc.left && x <= z.rc.right && y >= z.rc.top && y <= z.rc.bottom)
            .map(|z| z.id)
    })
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
            let (mw, mh) = calc_win_size(WIN_W, WIN_H, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, dpi);
            unsafe {
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = mw;
                mmi.ptMinTrackSize.y = mh;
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
            let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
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
            let mem_bmp =
                unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) };
            if !mem_dc.is_invalid()
                && let Ok(bmp) = mem_bmp
                && !bmp.is_invalid()
                && !bits.is_null()
            {
                let old_bmp = unsafe { SelectObject(mem_dc, HGDIOBJ(bmp.0)) };
                ACTIVE_DIB.set(Some(ActiveDib {
                    ptr: bits as *mut u32,
                    w,
                    h,
                }));
                let _dib_guard = DibScope;
                APP_UI.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut() {
                        if let Some(ui) = g.as_mut() {
                            paint_window(ui, mem_dc, &client);
                        }
                    }
                });
                drop(_dib_guard);
                let _ = unsafe { GdiFlush() };
                let _ = unsafe { BitBlt(hdc, 0, 0, w, h, Some(mem_dc), 0, 0, SRCCOPY) };
                unsafe {
                    SelectObject(mem_dc, old_bmp);
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                    let _ = DeleteDC(mem_dc);
                }
            } else if !mem_dc.is_invalid() {
                unsafe {
                    let _ = DeleteDC(mem_dc);
                }
            }
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ANIM {
                let done = APP_UI
                    .with(|c| {
                        let mut g = c.try_borrow_mut().ok()?;
                        let ui = g.as_mut()?;
                        Some(step_animations(ui))
                    })
                    .unwrap_or(true);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                if done {
                    let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIM) };
                }
            }
            LRESULT(0)
        }
        WM_UPDATE_REFRESH => {
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let target = HWND(wparam.0 as *mut c_void);
            if target == hwnd {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok()
                    && unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool()
                    && find_hit(pt.x, pt.y).is_some()
                {
                    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_HAND) } {
                        unsafe { SetCursor(Some(cur)) };
                        return LRESULT(1);
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let dragged = APP_UI.with(|c| {
                let mut g = c.try_borrow_mut().ok()?;
                let ui = g.as_mut()?;
                let (sid, trc) = ui.dragging_slider?;
                let ratio = (x - trc.left) as f32 / (trc.right - trc.left).max(1) as f32;
                apply_slider_ratio(&mut ui.cfg, sid, ratio);
                ui.slider_anim[slider_idx(sid)] = slider_ratio(&ui.cfg, sid);
                Some(())
            });
            if dragged.is_some() {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return LRESULT(0);
            }
            let hit = find_hit(x, y);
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
                if ui.hover_hit != hit {
                    ui.hover_hit = hit;
                    Some(())
                } else {
                    None
                }
            });
            if changed.is_some() {
                kick_anim(hwnd);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let changed = APP_UI
                .with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    let ui = g.as_mut()?;
                    ui.tracking_mouse = false;
                    let had = ui.hover_hit.is_some();
                    ui.hover_hit = None;
                    Some(had)
                })
                .unwrap_or(false);
            if changed {
                kick_anim(hwnd);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if let Some(id) = find_hit(x, y) {
                if let HitId::Slider(sid) = id {
                    let started = APP_UI.with(|c| {
                        let mut g = c.try_borrow_mut().ok()?;
                        let ui = g.as_mut()?;
                        let (_, trc) = ui.slider_tracks.iter().copied().find(|(s, _)| *s == sid)?;
                        let ratio = (x - trc.left) as f32 / (trc.right - trc.left).max(1) as f32;
                        apply_slider_ratio(&mut ui.cfg, sid, ratio);
                        ui.dragging_slider = Some((sid, trc));
                        ui.hover_hit = Some(id);
                        Some(())
                    });
                    if started.is_some() {
                        unsafe { SetCapture(hwnd) };
                        kick_anim(hwnd);
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                    return LRESULT(0);
                }
                APP_UI.with(|c| {
                    if let Ok(mut g) = c.try_borrow_mut() {
                        if let Some(ui) = g.as_mut() {
                            ui.pressed_hit = Some(id);
                        }
                    }
                });
                unsafe { SetCapture(hwnd) };
                kick_anim(hwnd);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (dragged, pressed) = APP_UI
                .with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    let ui = g.as_mut()?;
                    Some((ui.dragging_slider.take(), ui.pressed_hit.take()))
                })
                .unwrap_or((None, None));
            if dragged.is_some() || pressed.is_some() {
                let _ = unsafe { ReleaseCapture() };
            }
            if dragged.is_some() {
                quick_save_cfg("Saved", |_| {});
            } else if let Some(pid) = pressed {
                if find_hit(x, y) == Some(pid) {
                    handle_hit_click(hwnd, pid);
                    kick_anim(hwnd);
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let (dragged, pressed) = APP_UI
                .with(|c| {
                    let mut g = c.try_borrow_mut().ok()?;
                    let ui = g.as_mut()?;
                    Some((ui.dragging_slider.take(), ui.pressed_hit.take()))
                })
                .unwrap_or((None, None));
            if dragged.is_some() {
                quick_save_cfg("Saved", |_| {});
            } else if pressed.is_some() {
                kick_anim(hwnd);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        m if (WM_SELECT_PAGE..WM_SELECT_PAGE + PAGE_COUNT as u32).contains(&m) => {
            switch_page_unlocked((m - WM_SELECT_PAGE) as usize);
            LRESULT(0)
        }
        WM_MEASUREITEM => {
            if (wparam.0 == ID_LST_SLOTS || wparam.0 == ID_LST_SHAPES) && lparam.0 != 0 {
                let dpi = APP_UI
                    .with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|u| u.dpi)))
                    .unwrap_or(96);
                let row_h = if wparam.0 == ID_LST_SHAPES { 20 } else { 22 };
                unsafe {
                    let mis = &mut *(lparam.0 as *mut MEASUREITEMSTRUCT);
                    mis.itemHeight = scale_dpi(row_h, dpi).max(18) as u32;
                }
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DRAWITEM => {
            if wparam.0 == ID_LST_SHAPES && lparam.0 != 0 {
                let dis = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
                let snap = APP_UI.with(|c| {
                    let g = c.try_borrow().ok()?;
                    let ui = g.as_ref()?;
                    Some((
                        ui.dpi,
                        ui.font_row,
                        ui.font_row_bold,
                        ui.br_card,
                        ui.lst_shapes,
                    ))
                });
                if let Some((dpi, font_row, font_bold, br_card, lst)) = snap {
                    let hdc = dis.hDC;
                    let rc = dis.rcItem;
                    let selected = (dis.itemState.0 & ODS_SELECTED) != 0;
                    unsafe {
                        let bg = if selected {
                            CreateSolidBrush(COL_LIST_SEL_BG)
                        } else {
                            br_card
                        };
                        FillRect(hdc, &rc, bg);
                        if selected {
                            let _ = DeleteObject(HGDIOBJ(bg.0));
                            let bar = RECT {
                                left: rc.left,
                                top: rc.top + scale_dpi(2, dpi),
                                right: rc.left + scale_dpi(3, dpi),
                                bottom: rc.bottom - scale_dpi(2, dpi),
                            };
                            let br_bar = CreateSolidBrush(COL_ACCENT);
                            FillRect(hdc, &bar, br_bar);
                            let _ = DeleteObject(HGDIOBJ(br_bar.0));
                        }
                        if dis.itemID != u32::MAX {
                            if let Some(&shape) = ShapeKind::ALL.get(dis.itemID as usize) {
                                let glyph_col = if selected {
                                    COL_ACCENT_HOVER
                                } else {
                                    COL_ACCENT
                                };
                                draw_shape_glyph_hdc(
                                    hdc,
                                    shape,
                                    rc.left + scale_dpi(20, dpi),
                                    (rc.top + rc.bottom) / 2,
                                    scale_dpi(6, dpi).max(5),
                                    glyph_col,
                                );
                            }
                            let len = SendMessageW(
                                lst,
                                LB_GETTEXTLEN,
                                Some(WPARAM(dis.itemID as usize)),
                                None,
                            )
                            .0;
                            if len > 0 {
                                let mut buf = vec![0u16; (len + 1) as usize];
                                let got = SendMessageW(
                                    lst,
                                    LB_GETTEXT,
                                    Some(WPARAM(dis.itemID as usize)),
                                    Some(LPARAM(buf.as_mut_ptr() as isize)),
                                )
                                .0;
                                if got > 0 {
                                    let text = String::from_utf16_lossy(&buf[..got as usize]);
                                    let mut parts = text.splitn(2, '\t');
                                    let col0 = parts.next().unwrap_or("");
                                    let col1 = parts.next().unwrap_or("");
                                    let flags = DT_LEFT.0
                                        | DT_VCENTER.0
                                        | DT_SINGLELINE.0
                                        | DT_END_ELLIPSIS.0;
                                    draw_text(
                                        hdc,
                                        col0,
                                        RECT {
                                            left: rc.left + scale_dpi(38, dpi),
                                            top: rc.top,
                                            right: rc.left + scale_dpi(136, dpi),
                                            bottom: rc.bottom,
                                        },
                                        if selected { font_bold } else { font_row },
                                        COL_TEXT_PRIMARY,
                                        flags,
                                    );
                                    draw_text(
                                        hdc,
                                        col1,
                                        RECT {
                                            left: rc.left + scale_dpi(142, dpi),
                                            top: rc.top,
                                            right: rc.right - scale_dpi(8, dpi),
                                            bottom: rc.bottom,
                                        },
                                        if selected { font_bold } else { font_row },
                                        if selected {
                                            COL_ACCENT_HOVER
                                        } else {
                                            COL_TEXT_PRIMARY
                                        },
                                        flags,
                                    );
                                }
                            }
                        }
                    }
                }
                return LRESULT(1);
            }
            if wparam.0 == ID_LST_SLOTS && lparam.0 != 0 {
                let dis = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
                let snap = APP_UI.with(|c| {
                    let g = c.try_borrow().ok()?;
                    let ui = g.as_ref()?;
                    Some((
                        ui.dpi,
                        ui.font_row,
                        ui.font_row_bold,
                        ui.br_card,
                        ui.lst_slots,
                    ))
                });
                if let Some((dpi, font_row, font_bold, br_card, lst)) = snap {
                    let hdc = dis.hDC;
                    let rc = dis.rcItem;
                    let selected = (dis.itemState.0 & ODS_SELECTED) != 0;
                    unsafe {
                        let bg = if selected {
                            CreateSolidBrush(COL_LIST_SEL_BG)
                        } else {
                            br_card
                        };
                        FillRect(hdc, &rc, bg);
                        if selected {
                            let _ = DeleteObject(HGDIOBJ(bg.0));
                            let bar = RECT {
                                left: rc.left,
                                top: rc.top + scale_dpi(2, dpi),
                                right: rc.left + scale_dpi(3, dpi),
                                bottom: rc.bottom - scale_dpi(2, dpi),
                            };
                            let br_bar = CreateSolidBrush(COL_ACCENT);
                            FillRect(hdc, &bar, br_bar);
                            let _ = DeleteObject(HGDIOBJ(br_bar.0));
                        }
                        if dis.itemID != u32::MAX {
                            let len = SendMessageW(
                                lst,
                                LB_GETTEXTLEN,
                                Some(WPARAM(dis.itemID as usize)),
                                None,
                            )
                            .0;
                            if len > 0 {
                                let mut buf = vec![0u16; (len + 1) as usize];
                                let got = SendMessageW(
                                    lst,
                                    LB_GETTEXT,
                                    Some(WPARAM(dis.itemID as usize)),
                                    Some(LPARAM(buf.as_mut_ptr() as isize)),
                                )
                                .0;
                                if got > 0 {
                                    let text = String::from_utf16_lossy(&buf[..got as usize]);
                                    let mut parts = text.splitn(3, '\t');
                                    let col0 = parts.next().unwrap_or("");
                                    let col1 = parts.next().unwrap_or("");
                                    let col2 = parts.next().unwrap_or("");
                                    let flags = DT_LEFT.0
                                        | DT_VCENTER.0
                                        | DT_SINGLELINE.0
                                        | DT_END_ELLIPSIS.0;
                                    draw_text(
                                        hdc,
                                        col0,
                                        RECT {
                                            left: rc.left + scale_dpi(12, dpi),
                                            top: rc.top,
                                            right: rc.left + scale_dpi(126, dpi),
                                            bottom: rc.bottom,
                                        },
                                        if selected { font_bold } else { font_row },
                                        COL_TEXT_PRIMARY,
                                        flags,
                                    );
                                    draw_text(
                                        hdc,
                                        col1,
                                        RECT {
                                            left: rc.left + scale_dpi(130, dpi),
                                            top: rc.top,
                                            right: rc.left + scale_dpi(236, dpi),
                                            bottom: rc.bottom,
                                        },
                                        font_row,
                                        if selected {
                                            COL_TEXT_PRIMARY
                                        } else {
                                            COL_TEXT_SEC
                                        },
                                        flags,
                                    );
                                    draw_text(
                                        hdc,
                                        col2,
                                        RECT {
                                            left: rc.left + scale_dpi(240, dpi),
                                            top: rc.top,
                                            right: rc.right - scale_dpi(8, dpi),
                                            bottom: rc.bottom,
                                        },
                                        if selected { font_bold } else { font_row },
                                        if selected {
                                            COL_ACCENT_HOVER
                                        } else {
                                            COL_TEXT_PRIMARY
                                        },
                                        flags,
                                    );
                                }
                            }
                        }
                    }
                }
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let ctrl = HWND(lparam.0 as *mut c_void);
            let brush = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                if msg == WM_CTLCOLORLISTBOX && (ctrl == ui.lst_slots || ctrl == ui.lst_shapes) {
                    unsafe {
                        SetBkColor(hdc, COL_CARD_BG);
                        SetTextColor(hdc, COL_TEXT_PRIMARY);
                    }
                    Some(ui.br_card)
                } else {
                    unsafe {
                        SetBkColor(hdc, COL_INPUT_BG);
                        SetTextColor(hdc, COL_TEXT_PRIMARY);
                    }
                    Some(ui.br_input)
                }
            });
            match brush {
                Some(b) => LRESULT(b.0 as isize),
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let brush = APP_UI.with(|c| {
                let g = c.try_borrow().ok()?;
                let ui = g.as_ref()?;
                unsafe {
                    SetBkColor(hdc, COL_CARD_BG);
                    SetTextColor(hdc, COL_TEXT_PRIMARY);
                }
                Some(ui.br_card)
            });
            match brush {
                Some(b) => LRESULT(b.0 as isize),
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = (wparam.0 >> 16) & 0xFFFF;
            if code == CBN_SELCHANGE
                && matches!(id, ID_CMB_BOTTOM_ACT | ID_CMB_LEFT_ACT | ID_CMB_TOP_ACT)
            {
                let act = APP_UI.with(|c| {
                    let g = c.try_borrow().ok()?;
                    let ui = g.as_ref()?;
                    let h = match id {
                        ID_CMB_BOTTOM_ACT => ui.cmb_bottom_act,
                        ID_CMB_LEFT_ACT => ui.cmb_left_act,
                        _ => ui.cmb_top_act,
                    };
                    Some(idx_to_edge_action(get_sel(h)))
                });
                if let Some(a) = act {
                    quick_save_cfg("Saved", |c| match id {
                        ID_CMB_BOTTOM_ACT => c.extra_edges.bottom_action = a,
                        ID_CMB_LEFT_ACT => c.extra_edges.left_action = a,
                        _ => c.extra_edges.top_action = a,
                    });
                }
                return LRESULT(0);
            }
            if code == CBN_SELCHANGE && id == ID_CMB_MODE {
                let idx = APP_UI
                    .with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| get_sel(u.cmb_mode)))
                    })
                    .unwrap_or(0);
                let mode = match idx {
                    1 => InputMode::PtpRawInput,
                    2 => InputMode::PtpWmPointer,
                    3 => InputMode::ScreenEdgeFallback,
                    4 => InputMode::Disabled,
                    _ => InputMode::PtpPreferred,
                };
                quick_save_cfg("Input mode updated", |c| c.app.input_mode = mode);
                return LRESULT(0);
            }
            if code == CBN_SELCHANGE && id == ID_CMB_PAUSE_HK {
                let idx = APP_UI
                    .with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| get_sel(u.cmb_pause_hk)))
                    })
                    .unwrap_or(0);
                let hk = match idx {
                    1 => PauseHotkey::CtrlAltP,
                    2 => PauseHotkey::CtrlAltShiftE,
                    _ => PauseHotkey::None,
                };
                quick_save_cfg("Pause hotkey updated", |c| c.app.pause_hotkey = hk);
                return LRESULT(0);
            }
            if code == CBN_SELCHANGE && id == ID_CMB_BRI_BACKEND {
                let idx = APP_UI
                    .with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| get_sel(u.cmb_bri_backend)))
                    })
                    .unwrap_or(0);
                let bb = if idx == 1 {
                    BrightnessBackendKind::Disabled
                } else {
                    BrightnessBackendKind::WmiInternalFirst
                };
                quick_save_cfg("Brightness backend updated", |c| c.brightness.backend = bb);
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
                    if idx != prev_idx {
                        if let Err(e) = commit_slot_unlocked(true, true) {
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
                        load_slot_unlocked(idx);
                        unsafe {
                            SendMessageW(lst, LB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
                        }
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                }
                return LRESULT(0);
            }
            if id == ID_CMB_ACT_TYPE && code == CBN_SELCHANGE {
                let ty = APP_UI
                    .with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| get_sel(u.cmb_act_type)))
                    })
                    .unwrap_or(0);
                if ty == 6 {
                    ensure_apps_loaded_unlocked();
                }
                sync_corner_editor_ctrls_unlocked();
                let _ = commit_slot_unlocked(false, true);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return LRESULT(0);
            }
            if matches!(id, ID_CMB_HOTKEY | ID_CMB_APP_LIST) && code == CBN_SELCHANGE {
                let _ = commit_slot_unlocked(false, true);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return LRESULT(0);
            }
            if id == ID_ED_URL && code == EN_CHANGE {
                let _ = commit_slot_unlocked(false, false);
                return LRESULT(0);
            }
            if id == ID_LST_SHAPES && code == LBN_SELCHANGE {
                let snap = APP_UI.with(|c| {
                    let g = c.try_borrow().ok()?;
                    let ui = g.as_ref()?;
                    let cur = unsafe { SendMessageW(ui.lst_shapes, LB_GETCURSEL, None, None) }.0;
                    if cur >= 0 {
                        Some((ui.lst_shapes, ui.selected_shape, cur as usize))
                    } else {
                        None
                    }
                });
                if let Some((lst, prev_idx, idx)) = snap {
                    if idx != prev_idx {
                        if let Err(e) = commit_shape_unlocked(true, true) {
                            unsafe {
                                SendMessageW(
                                    lst,
                                    LB_SETCURSEL,
                                    Some(WPARAM(prev_idx)),
                                    Some(LPARAM(0)),
                                );
                            }
                            set_status_unlocked(&format!("Fix this shape shortcut first: {e}"), 2);
                            return LRESULT(0);
                        }
                        load_shape_unlocked(idx);
                        unsafe {
                            SendMessageW(lst, LB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
                        }
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                }
                return LRESULT(0);
            }
            if id == ID_CMB_SHAPE_ACT_TYPE && code == CBN_SELCHANGE {
                let ty = APP_UI
                    .with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|u| get_sel(u.cmb_shape_act_type)))
                    })
                    .unwrap_or(0);
                if ty == 6 {
                    ensure_apps_loaded_unlocked();
                }
                sync_shape_editor_ctrls_unlocked();
                let _ = commit_shape_unlocked(false, true);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return LRESULT(0);
            }
            if matches!(id, ID_CMB_SHAPE_HOTKEY | ID_CMB_SHAPE_APP_LIST) && code == CBN_SELCHANGE {
                let _ = commit_shape_unlocked(false, true);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return LRESULT(0);
            }
            if id == ID_ED_SHAPE_URL && code == EN_CHANGE {
                let _ = commit_shape_unlocked(false, false);
                return LRESULT(0);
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

    apply_dark_dwm(hwnd);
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

    let font_brand = create_font_s("Segoe UI Variable Display", -18, dpi, FW_SEMIBOLD.0 as i32);
    let font_h1 = create_font_s("Segoe UI Variable Display", -24, dpi, FW_SEMIBOLD.0 as i32);
    let font_sec = create_font_s("Segoe UI Variable Text", -12, dpi, FW_NORMAL.0 as i32);
    let font_row = create_font_s("Segoe UI Variable Text", -14, dpi, FW_NORMAL.0 as i32);
    let font_row_bold = create_font_s("Segoe UI Variable Text", -14, dpi, FW_SEMIBOLD.0 as i32);
    let font_sub = create_font_s("Segoe UI Variable Text", -12, dpi, FW_NORMAL.0 as i32);
    let font_small = create_font_s("Segoe UI Variable Text", -12, dpi, FW_NORMAL.0 as i32);

    let br_main = unsafe { CreateSolidBrush(COL_BG_MAIN) };
    let br_sidebar = unsafe { CreateSolidBrush(COL_BG_SIDEBAR) };
    let br_card = unsafe { CreateSolidBrush(COL_CARD_BG) };
    let br_input = unsafe { CreateSolidBrush(COL_INPUT_BG) };

    let hid = WS_CHILD.0;
    let ed_st = hid | WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32;
    let cmb_st = hid | WS_TABSTOP.0 | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0;

    CREATING_LAYOUT.with(|c| {
        if let Ok(mut v) = c.try_borrow_mut() {
            v.clear();
        }
    });

    let mut pages: [Vec<HWND>; PAGE_COUNT] = Default::default();

    // Page 1: Sliders controls
    let p1 = &mut pages[1];
    let cmb_bottom_act = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::RightEdge {
            off_r: 120,
            y: 424,
            w: 166,
            h: 200,
        },
        ID_CMB_BOTTOM_ACT,
        font_small,
        Some(p1),
    );
    add_combo_items(cmb_bottom_act, &EDGE_ACTION_LABELS);
    let cmb_left_act = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::RightEdge {
            off_r: 120,
            y: 478,
            w: 166,
            h: 200,
        },
        ID_CMB_LEFT_ACT,
        font_small,
        Some(p1),
    );
    add_combo_items(cmb_left_act, &EDGE_ACTION_LABELS);
    let cmb_top_act = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::RightEdge {
            off_r: 120,
            y: 532,
            w: 166,
            h: 200,
        },
        ID_CMB_TOP_ACT,
        font_small,
        Some(p1),
    );
    add_combo_items(cmb_top_act, &EDGE_ACTION_LABELS);

    // Page 2: Corners controls (12px symmetric inset around 176px = 8×22 listbox!)
    let p2 = &mut pages[2];
    let lst_slots = mk_r(
        hwnd,
        dpi,
        "LISTBOX",
        "",
        hid | WS_TABSTOP.0 | LBS_NOTIFY as u32 | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS,
        LayoutRule::Stretch {
            off_l: 12,
            off_r: 12,
            y: 106,
            h: 176,
        },
        ID_LST_SLOTS,
        font_row,
        Some(p2),
    );
    unsafe {
        SendMessageW(
            lst_slots,
            LB_SETITEMHEIGHT,
            Some(WPARAM(0)),
            Some(LPARAM(scale_dpi(22, dpi).max(20) as isize)),
        );
    }
    let cmb_act_type = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 18,
            y: 350,
            h: 240,
        },
        ID_CMB_ACT_TYPE,
        font_row,
        Some(p2),
    );
    add_combo_items(cmb_act_type, &ACT_TYPE_LABELS);
    let cmb_hotkey = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 18,
            y: 416,
            h: 260,
        },
        ID_CMB_HOTKEY,
        font_row,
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
    let cmb_app_list = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 138,
            y: 416,
            h: 300,
        },
        ID_CMB_APP_LIST,
        font_row,
        Some(p2),
    );
    let ed_url = mk_r(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 18,
            y: 416,
            h: 28,
        },
        ID_ED_URL,
        font_row,
        Some(p2),
    );

    // Page 3: Shapes controls (8px top/bottom, 12px left/right inset around 200px = 10×20 listbox)
    let p3 = &mut pages[3];
    let lst_shapes = mk_r(
        hwnd,
        dpi,
        "LISTBOX",
        "",
        hid | WS_TABSTOP.0 | LBS_NOTIFY as u32 | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS,
        LayoutRule::Stretch {
            off_l: 12,
            off_r: 12,
            y: 196,
            h: 200,
        },
        ID_LST_SHAPES,
        font_row,
        Some(p3),
    );
    unsafe {
        SendMessageW(
            lst_shapes,
            LB_SETITEMHEIGHT,
            Some(WPARAM(0)),
            Some(LPARAM(scale_dpi(20, dpi).max(18) as isize)),
        );
    }
    let cmb_shape_act_type = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 18,
            y: 428,
            h: 240,
        },
        ID_CMB_SHAPE_ACT_TYPE,
        font_row,
        Some(p3),
    );
    add_combo_items(cmb_shape_act_type, &ACT_TYPE_LABELS);
    let cmb_shape_hotkey = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 18,
            y: 486,
            h: 260,
        },
        ID_CMB_SHAPE_HOTKEY,
        font_row,
        Some(p3),
    );
    for p in HotkeyPreset::ALL {
        let lw = wide(hotkey_label(p));
        unsafe {
            SendMessageW(
                cmb_shape_hotkey,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(lw.as_ptr() as isize)),
            );
        }
    }
    let cmb_shape_app_list = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 138,
            y: 486,
            h: 300,
        },
        ID_CMB_SHAPE_APP_LIST,
        font_row,
        Some(p3),
    );
    let ed_shape_url = mk_r(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        LayoutRule::Stretch {
            off_l: 132,
            off_r: 18,
            y: 486,
            h: 28,
        },
        ID_ED_SHAPE_URL,
        font_row,
        Some(p3),
    );

    // Page 5: Advanced controls
    let p4 = &mut pages[5];
    let cmb_mode = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::SplitLeft {
            pad: 18,
            gap: 16,
            lbl_w: 80,
            y: 98,
            h: 180,
        },
        ID_CMB_MODE,
        font_small,
        Some(p4),
    );
    add_combo_items(cmb_mode, &INPUT_MODE_LABELS);
    let cmb_pause_hk = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::SplitRight {
            pad: 18,
            gap: 16,
            lbl_w: 70,
            y: 98,
            h: 140,
        },
        ID_CMB_PAUSE_HK,
        font_small,
        Some(p4),
    );
    add_combo_items(cmb_pause_hk, &PAUSE_HOTKEY_LABELS);
    let cmb_bri_backend = mk_r(
        hwnd,
        dpi,
        "COMBOBOX",
        "",
        cmb_st,
        LayoutRule::LeftFixed {
            off_l: 88,
            y: 148,
            w: 128,
            h: 110,
        },
        ID_CMB_BRI_BACKEND,
        font_small,
        Some(p4),
    );
    add_combo_items(cmb_bri_backend, &["WMI Internal", "Disabled"]);
    let ed_excluded = mk_r(
        hwnd,
        dpi,
        "EDIT",
        "",
        hid | WS_TABSTOP.0
            | WS_BORDER.0
            | ES_AUTOVSCROLL
            | ES_MULTILINE as u32
            | ES_WANTRETURN as u32,
        LayoutRule::SplitLeft {
            pad: 18,
            gap: 16,
            lbl_w: 0,
            y: 500,
            h: 50,
        },
        0,
        font_small,
        Some(p4),
    );
    let ed_schemes = mk_r(
        hwnd,
        dpi,
        "EDIT",
        "",
        ed_st,
        LayoutRule::SplitRight {
            pad: 18,
            gap: 16,
            lbl_w: 0,
            y: 500,
            h: 25,
        },
        0,
        font_small,
        Some(p4),
    );

    let layout = CREATING_LAYOUT.with(|c| {
        c.try_borrow_mut()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    });
    let init_cfg = controller.config();
    APP_UI.with(|c| {
        let mut st = AppUiState {
            hwnd,
            dpi,
            controller: Arc::clone(controller),
            callbacks,
            active_page: 0,
            nav_anim_y: NAV_Y0 as f32,
            toggle_anim: [0.0; TOGGLE_COUNT],
            seg_anim: [0.0; SEG_COUNT],
            slider_anim: [0.0; SLIDER_COUNT],
            hover_anim: Vec::new(),
            hover_hit: None,
            pressed_hit: None,
            dragging_slider: None,
            tracking_mouse: false,
            status_text: String::new(),
            status_tone: 0,
            cfg: init_cfg,
            autostart: is_autostart_enabled(),
            selected_slot: 0,
            loading_slot: false,
            selected_shape: 0,
            loading_shape: false,
            apps_loaded: false,
            installed_apps: Vec::new(),
            app_combo_entries: Vec::new(),
            hit_zones: Vec::new(),
            slider_tracks: Vec::new(),
            page_ctrls: pages,
            layout,
            br_main,
            br_sidebar,
            br_card,
            br_input,
            font_brand,
            font_h1,
            font_sec,
            font_row,
            font_row_bold,
            font_sub,
            font_small,
            cmb_bottom_act,
            cmb_left_act,
            cmb_top_act,
            lst_slots,
            cmb_act_type,
            cmb_hotkey,
            cmb_app_list,
            ed_url,
            lst_shapes,
            cmb_shape_act_type,
            cmb_shape_hotkey,
            cmb_shape_app_list,
            ed_shape_url,
            cmb_mode,
            cmb_pause_hk,
            cmb_bri_backend,
            ed_excluded,
            ed_schemes,
        };
        sync_anim_targets_now(&mut st);
        *c.borrow_mut() = Some(st);
    });

    controller.set_update_listener(Some(on_updater_changed));
    populate_controls_unlocked();
    apply_layout_unlocked(hwnd);
    switch_page_unlocked(0);
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(hwnd) };
}
