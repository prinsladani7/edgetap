//! Native Win32 System Tray Icon, Popup Menu, Floating OSD & App Window Coordinator.
//!
//! - Launches the 8-page `settings_ui` app window on interactive start (hidden in tray under `--background`).
//! - Second instance focuses the already-running app window via `WM_OPEN_SETTINGS`.
//! - Destroys window HWNDs/GDI objects on Hide to Tray and trims working set for minimal idle RAM.
//! - Zero `RefCell` borrows held across `TrackPopupMenu`, `MessageBoxW`, `ShellExecuteW`, or UI calls.

pub mod osd;
pub mod settings_ui;

use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HBITMAP, HGDIOBJ,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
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
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, HICON,
    ICONINFO, IsDialogMessageW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MF_CHECKED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_SHOWNORMAL, SetForegroundWindow,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE, WM_HOTKEY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_POWERBROADCAST, WM_RBUTTONUP, WNDCLASSW,
};
use windows::core::PCWSTR;

use crate::app::{
    AppController, OsdEvent, is_autostart_enabled, set_autostart_enabled, trim_working_set,
};
use crate::config::{InputMode, PauseHotkey};

const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_OSD_NOTIFY: u32 = WM_APP + 2;
const WM_OPEN_SETTINGS: u32 = WM_APP + 3;
const TRAY_ICON_ID: u32 = 1001;
const PAUSE_HOTKEY_ID: i32 = 5001;

static PENDING_OSD: OnceLock<Mutex<Option<OsdEvent>>> = OnceLock::new();

// Tray menu command IDs
const CMD_OPEN_APP: usize = 2020;
const CMD_TOGGLE_ENABLED: usize = 2001;
const CMD_TOGGLE_PAUSE: usize = 2002;
const CMD_TOGGLE_SPEAKER_MUTE: usize = 2003;
const CMD_TOGGLE_MIC_MUTE: usize = 2004;
const CMD_MODE_PTP_PREFERRED: usize = 2010;
const CMD_MODE_PTP_RAW: usize = 2011;
const CMD_MODE_PTP_PTR: usize = 2012;
const CMD_MODE_SCREEN_EDGE: usize = 2013;
const CMD_MODE_DISABLED: usize = 2014;
const CMD_OPEN_CONFIG: usize = 2021;
const CMD_OPEN_FOLDER: usize = 2022;
const CMD_RUN_DIAGNOSTICS: usize = 2023;
const CMD_TOGGLE_AUTOSTART: usize = 2024;
const CMD_EXIT: usize = 2099;

struct TrayState {
    controller: Arc<AppController>,
    hwnd: HWND,
    icon: HICON,
    taskbar_created_msg: u32,
}

thread_local! {
    static TRAY_STATE: std::cell::RefCell<Option<TrayState>> = const { std::cell::RefCell::new(None) };
}

fn tray_class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| "EdgeTapTrayWindow\0".encode_utf16().collect())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Signal an already-running EdgeTap instance to open & focus its app window.
pub fn focus_existing_instance() -> bool {
    let cls = wide("EdgeTapTrayWindow");
    let title = wide("EdgeTap");
    let hwnd =
        unsafe { FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR(title.as_ptr())) }.unwrap_or_default();
    if hwnd.0.is_null() {
        return false;
    }
    unsafe { PostMessageW(Some(hwnd), WM_OPEN_SETTINGS, WPARAM(0), LPARAM(0)) }.is_ok()
}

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

fn on_ui_saved() {
    let snap = TRAY_STATE.with(|c| {
        let g = c.try_borrow().ok()?;
        let st = g.as_ref()?;
        Some((st.hwnd, Arc::clone(&st.controller)))
    });
    if let Some((hwnd, ctrl)) = snap {
        if let Err(e) = sync_pause_hotkey(hwnd, ctrl.config().app.pause_hotkey) {
            ctrl.log_warn("hotkey", &e);
        }
        TRAY_STATE.with(|c| {
            if let Ok(g) = c.try_borrow() {
                if let Some(st) = g.as_ref() {
                    add_or_update_tray_icon(st, true);
                }
            }
        });
    }
}

fn on_ui_exit() {
    TRAY_STATE.with(|c| {
        if let Ok(g) = c.try_borrow() {
            if let Some(st) = g.as_ref() {
                remove_tray_icon(st);
            }
        }
    });
    unsafe { PostQuitMessage(0) };
}

fn open_app_window_unlocked() {
    let snap = TRAY_STATE.with(|c| {
        let g = c.try_borrow().ok()?;
        let st = g.as_ref()?;
        Some((Arc::clone(&st.controller), st.icon))
    });
    if let Some((ctrl, icon)) = snap {
        settings_ui::open_or_focus(
            &ctrl,
            icon,
            settings_ui::UiCallbacks {
                on_saved: on_ui_saved,
                on_exit_requested: on_ui_exit,
            },
        );
    }
}

struct PopupSnap {
    hwnd: HWND,
    controller: Arc<AppController>,
}

fn show_context_menu(snap: &PopupSnap) -> usize {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return 0;
    };
    let enabled = snap.controller.is_enabled();
    let paused = snap.controller.is_paused();
    let cfg = snap.controller.config();

    let open_lbl = wide("Open EdgeTap");
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_OPEN_APP, PCWSTR(open_lbl.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };

    let hdr = wide(if paused {
        "Status: Paused"
    } else if !enabled {
        "Status: Off"
    } else {
        "Status: On"
    });
    let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(hdr.as_ptr())) };
    let feat = wide(&format!(
        "Sound: {}  |  Brightness: {}",
        snap.controller.audio_menu_status(),
        snap.controller.brightness_menu_status()
    ));
    let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(feat.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };

    let en_txt = wide("Turn EdgeTap On");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING | if enabled { MF_CHECKED } else { MF_UNCHECKED },
            CMD_TOGGLE_ENABLED,
            PCWSTR(en_txt.as_ptr()),
        )
    };
    let pa_txt = wide("Pause for Now");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING | if paused { MF_CHECKED } else { MF_UNCHECKED },
            CMD_TOGGLE_PAUSE,
            PCWSTR(pa_txt.as_ptr()),
        )
    };
    let spk_txt = wide("Mute / Unmute Sound");
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_TOGGLE_SPEAKER_MUTE,
            PCWSTR(spk_txt.as_ptr()),
        )
    };
    let mic_txt = wide("Mute / Unmute Microphone");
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
    let exit_lbl = wide("Quit EdgeTap");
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
    let _ = unsafe { PostMessageW(Some(snap.hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    let _ = unsafe { DestroyMenu(menu) };
    cmd.0.max(0) as usize
}

fn dispatch_tray_command_unlocked(snap: &PopupSnap, cmd_id: usize) {
    match cmd_id {
        CMD_OPEN_APP => open_app_window_unlocked(),
        CMD_TOGGLE_ENABLED => {
            snap.controller.set_enabled(!snap.controller.is_enabled());
            on_ui_saved();
            settings_ui::refresh_live_status_from_external();
        }
        CMD_TOGGLE_PAUSE => {
            snap.controller.set_paused(!snap.controller.is_paused());
            on_ui_saved();
            settings_ui::refresh_live_status_from_external();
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
        CMD_MODE_PTP_PREFERRED => switch_mode(snap, InputMode::PtpPreferred),
        CMD_MODE_PTP_RAW => switch_mode(snap, InputMode::PtpRawInput),
        CMD_MODE_PTP_PTR => switch_mode(snap, InputMode::PtpWmPointer),
        CMD_MODE_SCREEN_EDGE => switch_mode(snap, InputMode::ScreenEdgeFallback),
        CMD_MODE_DISABLED => switch_mode(snap, InputMode::Disabled),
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
                Ok(exe) => match set_autostart_enabled(target, &exe) {
                    Ok(()) => {
                        let mut cfg = snap.controller.config();
                        cfg.app.start_with_windows = target;
                        if let Err(e) = snap.controller.save_config_quiet(cfg) {
                            snap.controller.log_warn("config", &e);
                        }
                        settings_ui::refresh_live_status_from_external();
                    }
                    Err(e) => show_msg(snap.hwnd, "EdgeTap Autostart", &e, true),
                },
                Err(e) => show_msg(snap.hwnd, "EdgeTap Autostart", &e.to_string(), true),
            }
        }
        CMD_EXIT => on_ui_exit(),
        _ => {}
    }
}

fn switch_mode(snap: &PopupSnap, mode: InputMode) {
    if let Err(e) = snap.controller.set_input_mode(mode) {
        show_msg(snap.hwnd, "EdgeTap Input Mode", &e, true);
    }
    on_ui_saved();
    settings_ui::refresh_live_status_from_external();
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_OPEN_SETTINGS => {
            open_app_window_unlocked();
            return LRESULT(0);
        }
        WM_TRAY_CALLBACK => {
            let ev = lparam.0 as u32;
            let snap = TRAY_STATE.with(|c| {
                let g = c.try_borrow().ok()?;
                let st = g.as_ref()?;
                Some(PopupSnap {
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
                } else if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    open_app_window_unlocked();
                }
            }
            return LRESULT(0);
        }
        WM_HOTKEY if wparam.0 as i32 == PAUSE_HOTKEY_ID => {
            let ctrl = TRAY_STATE.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| Arc::clone(&s.controller)))
            });
            if let Some(ctrl) = ctrl {
                let next = !ctrl.is_paused();
                ctrl.set_paused(next);
                on_ui_saved();
                settings_ui::refresh_live_status_from_external();
                if ctrl.config().app.show_osd {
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
            }
            return LRESULT(0);
        }
        WM_OSD_NOTIFY => {
            if let Some(ev) = PENDING_OSD
                .get()
                .and_then(|m| m.lock().ok().and_then(|mut g| g.take()))
            {
                osd::show_osd(&ev.label, ev.percent, ev.accent_rgb);
            }
            return LRESULT(0);
        }
        _ => {}
    }

    let handled = TRAY_STATE.with(|cell| {
        let Ok(guard) = cell.try_borrow() else {
            return false;
        };
        let Some(state) = guard.as_ref() else {
            return false;
        };
        if msg == state.taskbar_created_msg && state.taskbar_created_msg != 0 {
            add_or_update_tray_icon(state, false);
            return true;
        }
        match msg {
            WM_POWERBROADCAST => {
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

/// Run the native Win32 tray + optional interactive app window message loop until Exit.
pub fn run_tray_loop(
    controller: Arc<AppController>,
    open_window_on_start: bool,
) -> Result<(), String> {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // STA COM keeps ShellExecuteW and common file dialogs reliable on the UI/tray thread.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let need_com_uninit = com_hr.is_ok();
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
    };
    add_or_update_tray_icon(&state, false);
    TRAY_STATE.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });

    if open_window_on_start {
        open_app_window_unlocked();
    } else {
        trim_working_set();
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let handled = settings_ui::active_hwnd()
            .is_some_and(|sh| unsafe { IsDialogMessageW(sh, &msg) }.as_bool());
        if !handled {
            let _ = unsafe { TranslateMessage(&msg) };
            unsafe { DispatchMessageW(&msg) };
        }
    }

    settings_ui::close_and_dispose();
    let taken = TRAY_STATE.with(|cell| cell.try_borrow_mut().ok().and_then(|mut g| g.take()));
    if let Some(st) = taken {
        st.controller.set_osd_hook(None);
        let _ = unsafe { UnregisterHotKey(Some(st.hwnd), PAUSE_HOTKEY_ID) };
        osd::destroy_osd();
        remove_tray_icon(&st);
        let _ = unsafe { DestroyWindow(st.hwnd) };
        if !st.icon.is_invalid() {
            let _ = unsafe { DestroyIcon(st.icon) };
        }
    }
    if need_com_uninit {
        unsafe { CoUninitialize() };
    }

    Ok(())
}
