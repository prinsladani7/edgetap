use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_EXPAND_SZ, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_D, VK_E, VK_ESCAPE, VK_LCONTROL,
    VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
    VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_RIGHT,
    VK_RMENU, VK_S, VK_T, VK_TAB, VK_V, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP, VK_W,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use crate::actions::volume::VolumeControl;
use crate::config::{
    APPS_FOLDER_PREFIX, ActionConfig, HotkeyPreset, normalized_url_schemes,
    strip_apps_folder_prefix, validate_launch_target, validate_url_target,
};
use crate::events::ActionResult;

/// Lookup bare executable names in Windows App Paths (e.g. `chrome.exe`, `msedge.exe`, `winword.exe`).
fn resolve_app_paths_registry(exe_name: &str) -> Option<PathBuf> {
    let subkey = format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe_name}");
    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if let Some(p) = query_default_reg_path(root, &subkey_w) {
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn query_default_reg_path(root: HKEY, subkey_w: &[u16]) -> Option<PathBuf> {
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    }
    .is_err()
    {
        return None;
    }
    let mut size = 0u32;
    let mut reg_type = REG_VALUE_TYPE(0);
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR::null(),
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
    }
    .is_ok()
        && (reg_type == REG_SZ || reg_type == REG_EXPAND_SZ)
        && size >= 4;
    let result = if ok {
        let mut buf = vec![0u8; size as usize];
        if unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::null(),
                None,
                Some(&mut reg_type),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
        }
        .is_ok()
        {
            let words: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let raw = String::from_utf16_lossy(&words);
            let unexpanded = raw.trim_end_matches('\0').trim();
            let expanded = if reg_type == REG_EXPAND_SZ && unexpanded.contains('%') {
                expand_env_vars(unexpanded)
            } else {
                unexpanded.to_string()
            };
            let s = expanded.trim().trim_matches('"');
            if s.is_empty() {
                None
            } else {
                Some(PathBuf::from(s))
            }
        } else {
            None
        }
    } else {
        None
    };
    let _ = unsafe { RegCloseKey(hkey) };
    result
}

fn expand_env_vars(input: &str) -> String {
    let src: Vec<u16> = input.encode_utf16().chain(Some(0)).collect();
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), None) };
    if needed == 0 || needed > 32_768 {
        return input.to_string();
    }
    let mut dst = vec![0u16; needed as usize];
    let written = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut dst)) };
    if written == 0 || written as usize > dst.len() {
        return input.to_string();
    }
    String::from_utf16_lossy(&dst[..(written as usize).saturating_sub(1)])
}

/// Resolve an explicit executable path or a bare name against `%SystemRoot%\System32`, `%PATH%`,
/// or Windows App Paths registry entries. Never invokes `cmd.exe` or PowerShell to locate or run programs.
pub fn resolve_executable_path(exe: &str) -> Result<PathBuf, String> {
    let trimmed = exe.trim();
    let p = Path::new(trimmed);
    if p.is_absolute() || trimmed.contains('\\') || trimmed.contains('/') {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        return Err(format!("executable not found: '{trimmed}'"));
    }

    // Bare name: check %SystemRoot%\System32 first, then PATH directories, then App Paths registry.
    if let Some(sys_root) = std::env::var_os("SystemRoot") {
        let candidate = PathBuf::from(&sys_root).join("System32").join(trimmed);
        if candidate.is_file() {
            return Ok(candidate);
        }
        let sys_candidate = PathBuf::from(&sys_root).join(trimmed);
        if sys_candidate.is_file() {
            return Ok(sys_candidate);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(trimmed);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(found) = resolve_app_paths_registry(trimmed) {
        return Ok(found);
    }
    Err(format!(
        "executable '{trimmed}' not found in System32, PATH, or App Paths"
    ))
}

/// Safe action registry enforcing allowlists, explicit exe+args execution, and debouncing.
pub struct SafeActionExecutor {
    debounce: Duration,
    extra_schemes: BTreeSet<String>,
    last_dispatch: Mutex<Option<Instant>>,
    volume: Option<Arc<dyn VolumeControl>>,
}

impl SafeActionExecutor {
    pub fn new(
        debounce_ms: u64,
        allowed_url_schemes: &[String],
        volume: Option<Arc<dyn VolumeControl>>,
    ) -> Self {
        Self {
            debounce: Duration::from_millis(debounce_ms),
            extra_schemes: normalized_url_schemes(allowed_url_schemes),
            last_dispatch: Mutex::new(None),
            volume,
        }
    }

    pub fn execute(&self, action: &ActionConfig) -> ActionResult {
        if action.is_none() {
            return ActionResult::Skipped {
                reason: "action set to none".to_string(),
            };
        }

        // Enforce cooldown to prevent accidental rapid launches.
        {
            let mut guard = match self.last_dispatch.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            let now = Instant::now();
            if let Some(prev) = *guard {
                if now.saturating_duration_since(prev) < self.debounce {
                    return ActionResult::Skipped {
                        reason: "debounced".to_string(),
                    };
                }
            }
            *guard = Some(now);
        }

        match action {
            ActionConfig::None => ActionResult::Skipped {
                reason: "action set to none".to_string(),
            },
            ActionConfig::ToggleMute => match &self.volume {
                Some(vol) => match vol.toggle_mute() {
                    Ok(muted) => ActionResult::Executed {
                        action: format!("toggle_mute(muted={muted})"),
                    },
                    Err(e) => ActionResult::Unavailable {
                        reason: format!("audio mute failed: {e}"),
                    },
                },
                None => ActionResult::Unavailable {
                    reason: "audio backend unavailable".to_string(),
                },
            },
            ActionConfig::ToggleMicMute => match &self.volume {
                Some(vol) => match vol.toggle_mic_mute() {
                    Ok(muted) => ActionResult::Executed {
                        action: format!("toggle_mic_mute(muted={muted})"),
                    },
                    Err(e) => ActionResult::Unavailable {
                        reason: format!("mic mute failed: {e}"),
                    },
                },
                None => ActionResult::Unavailable {
                    reason: "audio backend unavailable".to_string(),
                },
            },
            ActionConfig::LockScreen => match unsafe { LockWorkStation() } {
                Ok(()) => ActionResult::Executed {
                    action: "lock_screen".to_string(),
                },
                Err(e) => ActionResult::Unavailable {
                    reason: format!("LockWorkStation failed: {e}"),
                },
            },
            ActionConfig::MediaPlayPause => {
                if send_key_chords_without_alt(&[], VK_MEDIA_PLAY_PAUSE, 1) {
                    ActionResult::Executed {
                        action: "media_play_pause".to_string(),
                    }
                } else {
                    ActionResult::Unavailable {
                        reason: "SendInput(VK_MEDIA_PLAY_PAUSE) failed".to_string(),
                    }
                }
            }
            ActionConfig::LaunchApp { exe, args } => {
                if let Err(reason) = validate_launch_target(exe, args) {
                    return ActionResult::Rejected { reason };
                }
                if let Some(app_id) = strip_apps_folder_prefix(exe) {
                    let target_str = format!("{APPS_FOLDER_PREFIX}{}", app_id.trim());
                    let verb: Vec<u16> = "open\0".encode_utf16().collect();
                    let target: Vec<u16> = target_str.encode_utf16().chain(Some(0)).collect();
                    let h = unsafe {
                        ShellExecuteW(
                            None,
                            PCWSTR(verb.as_ptr()),
                            PCWSTR(target.as_ptr()),
                            PCWSTR::null(),
                            PCWSTR::null(),
                            SW_SHOWNORMAL,
                        )
                    };
                    return if h.0 as isize > 32 {
                        ActionResult::Executed {
                            action: format!("launch_app({target_str})"),
                        }
                    } else {
                        ActionResult::Unavailable {
                            reason: format!(
                                "ShellExecuteW failed for '{target_str}' (code {})",
                                h.0 as isize
                            ),
                        }
                    };
                }
                let resolved = match resolve_executable_path(exe) {
                    Ok(p) => p,
                    Err(reason) => return ActionResult::Unavailable { reason },
                };
                let mut cmd = Command::new(&resolved);
                cmd.args(args);
                if let Some(parent) = resolved.parent() {
                    if parent.is_dir() {
                        cmd.current_dir(parent);
                    }
                }
                match cmd.spawn() {
                    Ok(_) => ActionResult::Executed {
                        action: format!("launch_app({})", resolved.display()),
                    },
                    Err(e) => ActionResult::Unavailable {
                        reason: format!("failed to start '{}': {e}", resolved.display()),
                    },
                }
            }
            ActionConfig::OpenUrl { url } => {
                let validated = match validate_url_target(url, &self.extra_schemes) {
                    Ok(u) => u,
                    Err(reason) => return ActionResult::Rejected { reason },
                };
                let verb: Vec<u16> = "open\0".encode_utf16().collect();
                let target: Vec<u16> = validated.encode_utf16().chain(Some(0)).collect();
                let h = unsafe {
                    ShellExecuteW(
                        None,
                        PCWSTR(verb.as_ptr()),
                        PCWSTR(target.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    )
                };
                if h.0 as isize > 32 {
                    ActionResult::Executed {
                        action: format!("open_url({validated})"),
                    }
                } else {
                    ActionResult::Unavailable {
                        reason: format!("ShellExecuteW failed (code {})", h.0 as isize),
                    }
                }
            }
            ActionConfig::RunHotkey { preset } => {
                if dispatch_hotkey(*preset) {
                    ActionResult::Executed {
                        action: format!("run_hotkey({})", preset.name()),
                    }
                } else {
                    ActionResult::Unavailable {
                        reason: format!("SendInput failed for preset {}", preset.name()),
                    }
                }
            }
        }
    }
}

fn dispatch_hotkey(preset: HotkeyPreset) -> bool {
    match preset {
        HotkeyPreset::WinShiftS => send_key_chords_without_alt(&[VK_LWIN, VK_LSHIFT], VK_S, 1),
        HotkeyPreset::CtrlShiftEsc => {
            send_key_chords_without_alt(&[VK_LCONTROL, VK_LSHIFT], VK_ESCAPE, 1)
        }
        HotkeyPreset::WinD => send_key_chords_without_alt(&[VK_LWIN], VK_D, 1),
        HotkeyPreset::WinE => send_key_chords_without_alt(&[VK_LWIN], VK_E, 1),
        HotkeyPreset::AltTab => send_key_chords_without_alt(&[VK_LMENU], VK_TAB, 1),
        HotkeyPreset::VolumeMute => send_key_chords_without_alt(&[], VK_VOLUME_MUTE, 1),
        HotkeyPreset::MediaPlayPause => send_key_chords_without_alt(&[], VK_MEDIA_PLAY_PAUSE, 1),
        HotkeyPreset::MediaNext => send_key_chords_without_alt(&[], VK_MEDIA_NEXT_TRACK, 1),
        HotkeyPreset::MediaPrev => send_key_chords_without_alt(&[], VK_MEDIA_PREV_TRACK, 1),
        HotkeyPreset::MediaStop => send_key_chords_without_alt(&[], VK_MEDIA_STOP, 1),
        HotkeyPreset::TaskView => send_key_chords_without_alt(&[VK_LWIN], VK_TAB, 1),
        HotkeyPreset::ClipboardHistory => send_key_chords_without_alt(&[VK_LWIN], VK_V, 1),
        HotkeyPreset::EmojiPicker => send_key_chords_without_alt(&[VK_LWIN], VK_OEM_PERIOD, 1),
        HotkeyPreset::PrevTab => send_key_chords_without_alt(&[VK_LCONTROL, VK_LSHIFT], VK_TAB, 1),
        HotkeyPreset::NextTab => send_key_chords_without_alt(&[VK_LCONTROL], VK_TAB, 1),
        HotkeyPreset::CloseTab => send_key_chords_without_alt(&[VK_LCONTROL], VK_W, 1),
        HotkeyPreset::ReopenTab => send_key_chords_without_alt(&[VK_LCONTROL, VK_LSHIFT], VK_T, 1),
        HotkeyPreset::PrevDesktop => {
            send_key_chords_without_alt(&[VK_LCONTROL, VK_LWIN], VK_LEFT, 1)
        }
        HotkeyPreset::NextDesktop => {
            send_key_chords_without_alt(&[VK_LCONTROL, VK_LWIN], VK_RIGHT, 1)
        }
        HotkeyPreset::ZoomIn => send_key_chords_without_alt(&[VK_LCONTROL], VK_OEM_PLUS, 1),
        HotkeyPreset::ZoomOut => send_key_chords_without_alt(&[VK_LCONTROL], VK_OEM_MINUS, 1),
    }
}

/// Emit a single hardware volume step key (`VK_VOLUME_UP` / `VK_VOLUME_DOWN`) to trigger
/// Windows 11's native bottom-center system volume slider flyout.
pub fn send_volume_step_key(up: bool) -> bool {
    let vk = if up { VK_VOLUME_UP } else { VK_VOLUME_DOWN };
    send_key_chord(&[], vk)
}

/// Emit smooth mouse-wheel scroll notches (positive = up / right).
pub fn send_scroll_notches(vertical: bool, notches: i32) -> bool {
    if notches == 0 {
        return true;
    }
    let delta = notches.clamp(-12, 12) * 120; // WHEEL_DELTA = 120
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: delta as u32,
                dwFlags: if vertical {
                    MOUSEEVENTF_WHEEL
                } else {
                    MOUSEEVENTF_HWHEEL
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe { SendInput(&[inp], std::mem::size_of::<INPUT>() as i32) == 1 }
}

static SYNTHETIC_ALT_RELEASE: AtomicBool = AtomicBool::new(false);

/// Returns `true` while `send_media_seek` or `send_tab_switch` atomically lifts a held `Alt`
/// key so the activation-modifier gate does not reset an active edge-slide mid-scrub.
pub fn is_synthetic_alt_release() -> bool {
    SYNTHETIC_ALT_RELEASE.load(Ordering::Acquire)
}

/// Dispatch key chords without letting a held `Alt` activation modifier turn `Left`/`Right`
/// into browser Back/Forward history navigation (or `Ctrl+Tab` into `Ctrl+Alt+Tab`).
fn send_key_chords_without_alt(modifiers: &[VIRTUAL_KEY], key: VIRTUAL_KEY, count: u32) -> bool {
    let lalt = (unsafe { GetAsyncKeyState(VK_LMENU.0 as i32) } as u16) & 0x8000 != 0;
    let ralt = (unsafe { GetAsyncKeyState(VK_RMENU.0 as i32) } as u16) & 0x8000 != 0;
    let need_unalt = lalt || ralt;

    let mut inputs = Vec::with_capacity((modifiers.len() * 2 + 2) * count as usize + 8);
    if need_unalt {
        // Unassigned key mask (0xE8) prevents bare-Alt menu-bar activation when Alt lifts.
        let mask = VIRTUAL_KEY(0xE8);
        inputs.push(key_input(mask, false));
        inputs.push(key_input(mask, true));
        if lalt {
            inputs.push(key_input(VK_LMENU, true));
        }
        if ralt {
            inputs.push(key_input(VK_RMENU, true));
        }
    }
    for _ in 0..count {
        for &m in modifiers {
            inputs.push(key_input(m, false));
        }
        inputs.push(key_input(key, false));
        inputs.push(key_input(key, true));
        for &m in modifiers.iter().rev() {
            inputs.push(key_input(m, true));
        }
    }
    if need_unalt {
        if lalt {
            inputs.push(key_input(VK_LMENU, false));
        }
        if ralt {
            inputs.push(key_input(VK_RMENU, false));
        }
    }

    if need_unalt {
        SYNTHETIC_ALT_RELEASE.store(true, Ordering::Release);
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if need_unalt {
        SYNTHETIC_ALT_RELEASE.store(false, Ordering::Release);
    }
    sent as usize == inputs.len()
}

/// Switch browser/editor tab cleanly (`Ctrl+Tab` or `Ctrl+Shift+Tab`).
pub fn send_tab_switch(steps: i32) -> bool {
    let count = steps.unsigned_abs().min(6);
    if count == 0 {
        return true;
    }
    if steps > 0 {
        send_key_chords_without_alt(&[VK_LCONTROL], VK_TAB, count)
    } else {
        send_key_chords_without_alt(&[VK_LCONTROL, VK_LSHIFT], VK_TAB, count)
    }
}

/// Scrub video/media timeline cleanly using Left/Right arrow taps (safe even while holding Alt).
pub fn send_media_seek(steps: i32) -> bool {
    let count = steps.unsigned_abs().min(6);
    if count == 0 {
        return true;
    }
    if steps > 0 {
        send_key_chords_without_alt(&[], VK_RIGHT, count)
    } else {
        send_key_chords_without_alt(&[], VK_LEFT, count)
    }
}

fn send_key_chord(modifiers: &[VIRTUAL_KEY], key: VIRTUAL_KEY) -> bool {
    let mut inputs = Vec::with_capacity(modifiers.len() * 2 + 2);
    for &m in modifiers {
        inputs.push(key_input(m, false));
    }
    inputs.push(key_input(key, false));
    inputs.push(key_input(key, true));
    for &m in modifiers.iter().rev() {
        inputs.push(key_input(m, true));
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

fn is_extended_key(vk: VIRTUAL_KEY) -> bool {
    matches!(
        vk,
        VK_LWIN
            | VK_RMENU
            | VK_LEFT
            | VK_RIGHT
            | VK_VOLUME_MUTE
            | VK_VOLUME_DOWN
            | VK_VOLUME_UP
            | VK_MEDIA_PLAY_PAUSE
            | VK_MEDIA_NEXT_TRACK
            | VK_MEDIA_PREV_TRACK
            | VK_MEDIA_STOP
    )
}

fn key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    let mut flags = if key_up {
        KEYEVENTF_KEYUP
    } else {
        Default::default()
    };
    if is_extended_key(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}
