#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Professional Standalone Single-File Smooth App & Uninstall Wizard for EdgeTap (`EdgeTap.exe`).
//!
//! - Common Controls v6 + Per-Monitor DPI Awareness V2 + `asInvoker` manifest (no UAC Installer Detection!)
//! - CRC-32-verified appended payload overlay (standalone single `.exe` — no ZIP extraction needed!)
//! - Non-blocking background install thread (window stays responsive, guards against mid-install close)
//! - Zero console flashes (`CREATE_NO_WINDOW` on `taskkill.exe` and deferred uninstall cleanup)
//! - Comprehensive validation: corrupt/truncated overlay check, path safety guard, free disk space
//!   check, explicit `PermissionDenied` hints, warning reporting, and `%LOCALAPPDATA%\EdgeTap\logs\setup.log`
//! - Full keyboard navigation (`IsDialogMessageW`), dark slate header + teal accent + crisp white card

#[cfg(not(windows))]
fn main() {
    eprintln!("EdgeTap Setup targets Windows 11 only.");
}

#[cfg(windows)]
mod win_setup {
    use std::ffi::c_void;
    use std::fs::{self, File, OpenOptions};
    use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::{Mutex, OnceLock};
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    use edgetap::icon::{ICON_SIZE, build_multi_ico_bytes, generate_icon_bgra_top_down};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateBitmap, CreateDIBSection,
        CreateFontW, CreateSolidBrush, DIB_RGB_COLORS, DeleteObject, EndPaint, FONT_CHARSET,
        FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FONT_QUALITY, FW_BOLD, FW_NORMAL, FW_SEMIBOLD,
        FillRect, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect, PAINTSTRUCT,
        ScreenToClient, SetBkColor, SetTextColor,
    };
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile,
    };
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegDeleteKeyW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::Controls::{
        ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
    };
    use windows::Win32::UI::HiDpi::{
        AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
        GetDpiForWindow, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows::Win32::UI::Shell::{
        BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, FOLDERID_Desktop, FOLDERID_Programs,
        IShellLinkW, SHBrowseForFolderW, SHGetKnownFolderPath, SHGetPathFromIDListW, ShellLink,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON, CreateIconIndirect, CreateWindowExW,
        DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, ES_AUTOHSCROLL,
        GetClientRect, GetMessageW, GetSystemMetrics, GetWindowRect, GetWindowTextLengthW,
        GetWindowTextW, HICON, HMENU, ICON_BIG, ICON_SMALL, ICONINFO, IsDialogMessageW,
        MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MSG, MessageBoxW, PostMessageW,
        PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW,
        SetForegroundWindow, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
        WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DESTROY,
        WM_ERASEBKGND, WM_PAINT, WM_SETFONT, WM_SETICON, WNDCLASSW, WS_BORDER, WS_CAPTION,
        WS_CHILD, WS_GROUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };
    use windows::core::{Interface, PCWSTR, PWSTR};

    const APP_NAME: &str = "EdgeTap";
    const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
    const PUBLISHER: &str = "EdgeTap Contributors";
    const REPO_URL: &str = "https://github.com/prinsladani7/edgetap";

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const MIN_FREE_DISK_BYTES: u64 = 10 * 1024 * 1024; // 10 MB safety margin

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\EdgeTap";
    const UNINSTALL_PARENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    const RUN_VALUE: &str = "EdgeTap";

    const OVERLAY_MAGIC: &[u8; 8] = b"EDGETP04";
    const OVERLAY_FOOTER_LEN: u64 = 28;

    // Color palette (COLORREF = 0x00BBGGRR)
    const COL_HEADER_BG: COLORREF = COLORREF(0x002A_170F); // #0F172A
    const COL_ACCENT_TEAL: COLORREF = COLORREF(0x00A6_B814); // #14B8A6
    const COL_BODY_BG: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF
    const COL_FOOTER_BG: COLORREF = COLORREF(0x00FC_FAF8); // #F8FAFC
    const COL_DIVIDER: COLORREF = COLORREF(0x00F0_E8E2); // #E2E8F0
    const COL_TEXT_DARK: COLORREF = COLORREF(0x002A_170F); // #0F172A
    const COL_TEXT_MUTED: COLORREF = COLORREF(0x008B_7464); // #64748B
    const COL_TEXT_LIGHT: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF
    const COL_TEXT_TEAL_LIGHT: COLORREF = COLORREF(0x00D4_EA5E); // #5EEAD4
    const COL_STATUS_OK: COLORREF = COLORREF(0x0057_7A04); // #047A57
    const COL_STATUS_ERR: COLORREF = COLORREF(0x0026_26DC); // #DC2626

    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const BST_CHECKED: usize = 1;
    const STM_SETIMAGE: u32 = 0x0172;
    const IMAGE_ICON: usize = 1;
    const SS_ICON: u32 = 0x0000_0003;
    const PBM_SETRANGE32: u32 = 0x0406;
    const PBM_SETPOS: u32 = 0x0402;
    const EM_SETMARGINS: u32 = 0x00D3;
    const EC_LEFTMARGIN_RIGHTMARGIN: usize = 0x0003;
    const MAX_SETUP_LOG_BYTES: u64 = 1_048_576;

    const WM_SETUP_PROGRESS: u32 = WM_APP + 10;
    const WM_SETUP_DONE: u32 = WM_APP + 11;

    const ID_OK: usize = 1;
    const ID_CANCEL: usize = 2;
    const ID_RADIO_STANDARD: usize = 4000;
    const ID_RADIO_PORTABLE: usize = 4001;
    const ID_BTN_BROWSE: usize = 4002;
    const ID_BTN_INSTALL: usize = ID_OK;
    const ID_BTN_CANCEL: usize = ID_CANCEL;
    const ID_BTN_UNINSTALL: usize = ID_OK;

    type InstallOutcome = Result<(String, bool), String>;
    static SHARED_PROGRESS_MSG: OnceLock<Mutex<String>> = OnceLock::new();
    static SHARED_DONE_RESULT: OnceLock<Mutex<Option<InstallOutcome>>> = OnceLock::new();

    fn log_setup(msg: &str) {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let dir = PathBuf::from(local).join("EdgeTap").join("logs");
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let log_file = dir.join("setup.log");
        if let Ok(meta) = fs::metadata(&log_file) {
            if meta.len() >= MAX_SETUP_LOG_BYTES {
                let _ = fs::rename(&log_file, dir.join("setup.log.1"));
            }
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_file) {
            let clean: String = msg
                .chars()
                .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
                .collect();
            let _ = writeln!(f, "[{ts}] {clean}");
        }
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    struct EmbeddedEntry {
        rel_path: String,
        offset: u64,
        len: u64,
    }

    struct EmbeddedOverlay {
        payload_offset: u64,
        entries: Vec<EmbeddedEntry>,
    }

    enum OverlayState {
        Absent,
        Valid(EmbeddedOverlay),
        Corrupt(String),
    }

    fn read_embedded_overlay(exe_path: &Path) -> OverlayState {
        let mut f = match File::open(exe_path) {
            Ok(file) => file,
            Err(e) => return OverlayState::Corrupt(format!("Cannot read installer file: {e}")),
        };
        let file_len = match f.metadata() {
            Ok(m) => m.len(),
            Err(e) => return OverlayState::Corrupt(format!("Cannot stat installer file: {e}")),
        };
        if file_len < OVERLAY_FOOTER_LEN {
            return OverlayState::Absent;
        }
        if f.seek(SeekFrom::End(-(OVERLAY_FOOTER_LEN as i64))).is_err() {
            return OverlayState::Absent;
        }
        let mut footer = [0u8; OVERLAY_FOOTER_LEN as usize];
        if f.read_exact(&mut footer).is_err() {
            return OverlayState::Absent;
        }
        if &footer[20..28] != OVERLAY_MAGIC {
            return OverlayState::Absent;
        }

        let Ok(po_bytes) = footer[0..8].try_into() else {
            return OverlayState::Corrupt("Malformed installer footer offset.".to_string());
        };
        let Ok(ml_bytes) = footer[8..16].try_into() else {
            return OverlayState::Corrupt("Malformed installer footer length.".to_string());
        };
        let Ok(crc_bytes) = footer[16..20].try_into() else {
            return OverlayState::Corrupt("Malformed installer checksum.".to_string());
        };
        let payload_offset = u64::from_le_bytes(po_bytes);
        let manifest_len = u64::from_le_bytes(ml_bytes);
        let expected_crc = u32::from_le_bytes(crc_bytes);

        let Some(manifest_start) = file_len.checked_sub(OVERLAY_FOOTER_LEN + manifest_len) else {
            return OverlayState::Corrupt(
                "Installer file appears truncated or corrupted. Please re-download EdgeTap.exe."
                    .to_string(),
            );
        };
        if payload_offset >= manifest_start || manifest_len > 1024 * 1024 {
            return OverlayState::Corrupt(
                "Installer metadata is invalid or corrupted. Please re-download EdgeTap.exe."
                    .to_string(),
            );
        }
        if f.seek(SeekFrom::Start(payload_offset)).is_err() {
            return OverlayState::Corrupt("Failed to seek embedded payload.".to_string());
        }
        let body_len = (manifest_start + manifest_len - payload_offset) as usize;
        let mut body = vec![0u8; body_len];
        if f.read_exact(&mut body).is_err() {
            return OverlayState::Corrupt(
                "Installer payload could not be read completely. Please re-download EdgeTap.exe."
                    .to_string(),
            );
        }
        if crc32(&body) != expected_crc {
            return OverlayState::Corrupt(
                "Installer integrity check failed (CRC-32 mismatch). The download may be corrupted or incomplete — please re-download EdgeTap.exe.".to_string(),
            );
        }

        let payload_len = manifest_start - payload_offset;
        let Ok(manifest_str) = std::str::from_utf8(&body[payload_len as usize..]) else {
            return OverlayState::Corrupt("Embedded manifest is not valid UTF-8.".to_string());
        };
        let mut entries = Vec::new();
        for line in manifest_str.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let mut parts = line.splitn(3, '|');
            let (Some(o_s), Some(l_s), Some(rel)) = (parts.next(), parts.next(), parts.next())
            else {
                return OverlayState::Corrupt("Malformed manifest entry.".to_string());
            };
            let (Ok(off), Ok(len)) = (o_s.parse::<u64>(), l_s.parse::<u64>()) else {
                return OverlayState::Corrupt("Non-numeric manifest entry.".to_string());
            };
            if rel.is_empty()
                || rel.contains("..")
                || rel.starts_with('/')
                || rel.starts_with('\\')
                || rel.contains(':')
            {
                return OverlayState::Corrupt(format!("Unsafe manifest path rejected: '{rel}'"));
            }
            if off.checked_add(len).is_none_or(|end| end > payload_len) {
                return OverlayState::Corrupt(format!("Manifest entry out of bounds: '{rel}'"));
            }
            entries.push(EmbeddedEntry {
                rel_path: rel.to_string(),
                offset: payload_offset + off,
                len,
            });
        }
        if entries.is_empty() {
            OverlayState::Corrupt("Installer payload contains zero files.".to_string())
        } else {
            OverlayState::Valid(EmbeddedOverlay {
                payload_offset,
                entries,
            })
        }
    }

    fn format_io_err(action: &str, path: &Path, e: &std::io::Error) -> String {
        if e.kind() == ErrorKind::PermissionDenied {
            format!(
                "Permission denied while {action} '{}'. Choose a user-writable folder such as {} (no admin needed).",
                path.display(),
                default_install_dir().display()
            )
        } else {
            format!("Failed while {action} '{}': {e}", path.display())
        }
    }

    fn validate_install_dir(dir: &Path) -> Result<(), String> {
        let s = dir.to_string_lossy();
        if s.trim().is_empty() {
            return Err("Please choose a destination folder.".to_string());
        }
        if !dir.is_absolute() {
            return Err(
                "Destination folder must be a full absolute path (e.g. C:\\Users\\...\\EdgeTap)."
                    .to_string(),
            );
        }
        if dir
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("Destination folder cannot contain '..' path segments.".to_string());
        }
        let lower = s.trim_end_matches(['\\', '/']).to_ascii_lowercase();
        if lower.len() <= 3 && lower.ends_with(':') {
            return Err(
                "Cannot install directly to a drive root. Choose a subfolder such as EdgeTap."
                    .to_string(),
            );
        }
        let sys_root = std::env::var("SystemRoot")
            .unwrap_or_else(|_| "C:\\Windows".to_string())
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase();
        if lower == sys_root || lower.starts_with(&format!("{sys_root}\\")) {
            return Err(format!(
                "Cannot install into a protected Windows system folder ('{}'). Choose a user folder.",
                dir.display()
            ));
        }
        if s.chars()
            .any(|c| matches!(c, '*' | '?' | '"' | '<' | '>' | '|' | '\0'))
        {
            return Err("Destination folder contains invalid characters.".to_string());
        }
        if dir.is_file() {
            return Err(
                "Destination path points to an existing file. Choose a folder.".to_string(),
            );
        }
        Ok(())
    }

    fn check_free_disk_space(dir: &Path) -> Result<(), String> {
        // Walk up to the nearest existing ancestor so GetDiskFreeSpaceExW succeeds before mkdir.
        let mut probe = dir;
        while !probe.exists() {
            match probe.parent() {
                Some(p) => probe = p,
                None => return Ok(()),
            }
        }
        let w = wide(&probe.to_string_lossy());
        let mut avail = 0u64;
        if unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut avail), None, None) }.is_ok()
            && avail < MIN_FREE_DISK_BYTES
        {
            return Err(format!(
                "Insufficient free disk space on '{}' ({:.1} MB available; at least 10 MB required).",
                probe.display(),
                avail as f64 / (1024.0 * 1024.0)
            ));
        }
        Ok(())
    }

    fn copy_clean_stub(
        current_exe: &Path,
        stub_len: Option<u64>,
        dst: &Path,
    ) -> Result<u64, String> {
        match stub_len {
            Some(len) => {
                let mut src = File::open(current_exe)
                    .map_err(|e| format_io_err("opening installer stub", current_exe, &e))?;
                let mut out = File::create(dst)
                    .map_err(|e| format_io_err("creating Uninstall.exe", dst, &e))?;
                let mut limited = (&mut src).take(len);
                std::io::copy(&mut limited, &mut out)
                    .map_err(|e| format_io_err("writing Uninstall.exe", dst, &e))
            }
            None => fs::copy(current_exe, dst)
                .map_err(|e| format_io_err("copying Uninstall.exe", dst, &e)),
        }
    }

    #[derive(Clone)]
    pub struct InstallOptions {
        pub source_dir: PathBuf,
        pub install_dir: PathBuf,
        pub portable: bool,
        pub desktop_shortcut: bool,
        pub start_menu_shortcut: bool,
        pub autostart: bool,
        pub register_app: bool,
        pub launch_after: bool,
        pub desktop_dir_override: Option<PathBuf>,
        pub programs_dir_override: Option<PathBuf>,
    }

    #[derive(Clone)]
    pub struct UninstallOptions {
        pub install_dir: PathBuf,
        pub delete_settings: bool,
        pub desktop_dir_override: Option<PathBuf>,
        pub programs_dir_override: Option<PathBuf>,
        pub self_delete: bool,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn scale_dpi(px: i32, dpi: u32) -> i32 {
        ((px as i64 * dpi as i64) + 48) as i32 / 96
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

    pub fn default_install_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Programs")
            .join("EdgeTap")
    }

    fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
        let p: PWSTR = unsafe { SHGetKnownFolderPath(id, Default::default(), None) }.ok()?;
        let s = unsafe { p.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(p.0.cast())) };
        s.map(PathBuf::from)
    }

    fn desktop_dir(override_dir: Option<&Path>) -> Option<PathBuf> {
        override_dir
            .map(Path::to_path_buf)
            .or_else(|| known_folder(&FOLDERID_Desktop))
    }

    fn start_menu_programs_dir(override_dir: Option<&Path>) -> Option<PathBuf> {
        override_dir
            .map(Path::to_path_buf)
            .or_else(|| known_folder(&FOLDERID_Programs))
    }

    fn read_reg_sz_hkcu(subkey: &str, value_name: &str) -> Option<String> {
        use windows::Win32::System::Registry::{KEY_QUERY_VALUE, REG_VALUE_TYPE, RegQueryValueExW};
        let sub = wide(subkey);
        let mut hkey = Default::default();
        if unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                Some(0),
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        }
        .is_err()
        {
            return None;
        }
        let name = wide(value_name);
        let mut size = 0u32;
        let mut rtype = REG_VALUE_TYPE(0);
        let ok = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut rtype),
                None,
                Some(&mut size),
            )
        }
        .is_ok()
            && rtype == REG_SZ
            && size >= 4;
        let out = if ok {
            let mut buf = vec![0u8; size as usize];
            if unsafe {
                RegQueryValueExW(
                    hkey,
                    PCWSTR(name.as_ptr()),
                    None,
                    Some(&mut rtype),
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
                let s = String::from_utf16_lossy(&words);
                let trimmed = s.trim_end_matches('\0').trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            } else {
                None
            }
        } else {
            None
        };
        let _ = unsafe { RegCloseKey(hkey) };
        out
    }

    fn read_registered_install_location() -> Option<PathBuf> {
        read_reg_sz_hkcu(UNINSTALL_KEY, "InstallLocation").map(PathBuf::from)
    }

    fn read_registered_version() -> Option<String> {
        read_reg_sz_hkcu(UNINSTALL_KEY, "DisplayVersion")
    }

    fn is_autostart_registered() -> bool {
        read_reg_sz_hkcu(RUN_KEY, RUN_VALUE).is_some()
    }

    fn parse_semver_triple(raw: &str) -> Option<(u32, u32, u32)> {
        let s = raw.trim().trim_start_matches(['v', 'V']);
        let mut parts = s.split(['.', '-', '+']);
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
        let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
        Some((major, minor, patch))
    }

    fn launch_installed_settings(install_dir: &Path) -> Result<(), String> {
        let exe = install_dir.join("edgetap.exe");
        let mut cmd = Command::new(&exe);
        cmd.current_dir(install_dir);
        cmd.creation_flags(0x0000_0208); // CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to launch EdgeTap: {e}"))
    }

    pub fn is_safe_uninstall_dir(path: &Path) -> bool {
        if !path.is_absolute() || validate_install_dir(path).is_err() {
            return false;
        }
        let has_marker = path.join("edgetap.exe").is_file() || path.join("Uninstall.exe").is_file();
        if !has_marker {
            return false;
        }
        let lower = path.to_string_lossy().to_ascii_lowercase();
        let trimmed = lower.trim_end_matches(['\\', '/']);
        if trimmed.len() >= 10 && trimmed.contains("edgetap") {
            return true;
        }
        // Also allow removing custom-named folders when they match the registered InstallLocation.
        read_registered_install_location().is_some_and(|reg| {
            reg.to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .eq_ignore_ascii_case(trimmed)
        })
    }

    /// Stop any other running `edgetap.exe` or `ptp_probe.exe` silently (CREATE_NO_WINDOW prevents
    /// console flashes; excludes `self_pid` because the standalone smooth launcher is named `EdgeTap.exe`).
    fn stop_running_edgetap() {
        let pid_filter = format!("PID ne {}", std::process::id());
        for img in ["edgetap.exe", "ptp_probe.exe"] {
            let _ = Command::new("taskkill.exe")
                .args(["/F", "/FI", &pid_filter, "/IM", img])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        thread::sleep(std::time::Duration::from_millis(350));
    }

    fn remove_dir_all_with_retry(path: &Path, attempts: u32) -> Result<(), std::io::Error> {
        let mut last_err = None;
        for i in 0..attempts {
            if !path.exists() {
                return Ok(());
            }
            match fs::remove_dir_all(path) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    last_err = Some(e);
                    if i + 1 < attempts {
                        thread::sleep(std::time::Duration::from_millis(150));
                    }
                }
            }
        }
        match last_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn create_shortcut(
        lnk_path: &Path,
        target_exe: &Path,
        working_dir: &Path,
        icon_path: &Path,
        description: &str,
    ) -> Result<(), String> {
        if let Some(parent) = lnk_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format_io_err("creating shortcut folder", parent, &e))?;
        }
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let need_uninit = hr.is_ok();
        let res = (|| -> Result<(), String> {
            let link: IShellLinkW =
                unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                    .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;
            let target_w = wide(&target_exe.to_string_lossy());
            let dir_w = wide(&working_dir.to_string_lossy());
            let icon_w = wide(&icon_path.to_string_lossy());
            let desc_w = wide(description);
            let lnk_w = wide(&lnk_path.to_string_lossy());
            unsafe {
                link.SetPath(PCWSTR(target_w.as_ptr()))
                    .map_err(|e| format!("Shortcut SetPath failed: {e}"))?;
                link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
                    .map_err(|e| format!("Shortcut SetWorkingDirectory failed: {e}"))?;
                link.SetDescription(PCWSTR(desc_w.as_ptr()))
                    .map_err(|e| format!("Shortcut SetDescription failed: {e}"))?;
                link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0)
                    .map_err(|e| format!("Shortcut SetIconLocation failed: {e}"))?;
                let persist: IPersistFile = link
                    .cast()
                    .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;
                persist
                    .Save(PCWSTR(lnk_w.as_ptr()), true)
                    .map_err(|e| format!("Saving shortcut '{}' failed: {e}", lnk_path.display()))?;
            }
            Ok(())
        })();
        if need_uninit {
            unsafe { CoUninitialize() };
        }
        res
    }

    fn set_reg_sz(
        hkey: windows::Win32::System::Registry::HKEY,
        name: &str,
        value: &str,
    ) -> Result<(), String> {
        let nw = wide(name);
        let vw = wide(value);
        let bytes = unsafe { std::slice::from_raw_parts(vw.as_ptr().cast::<u8>(), vw.len() * 2) };
        unsafe { RegSetValueExW(hkey, PCWSTR(nw.as_ptr()), Some(0), REG_SZ, Some(bytes)) }
            .ok()
            .map_err(|e| format!("Registry write '{name}' failed: {e}"))
    }

    fn set_reg_dword(
        hkey: windows::Win32::System::Registry::HKEY,
        name: &str,
        value: u32,
    ) -> Result<(), String> {
        let nw = wide(name);
        let bytes = value.to_le_bytes();
        unsafe { RegSetValueExW(hkey, PCWSTR(nw.as_ptr()), Some(0), REG_DWORD, Some(&bytes)) }
            .ok()
            .map_err(|e| format!("Registry write '{name}' failed: {e}"))
    }

    fn set_autostart(enable: bool, exe_path: &Path) -> Result<(), String> {
        let sub = wide(RUN_KEY);
        let mut hkey = Default::default();
        unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        }
        .ok()
        .map_err(|e| format!("Opening autostart registry key failed: {e}"))?;
        let res = if enable {
            set_reg_sz(
                hkey,
                RUN_VALUE,
                &format!("\"{}\" --background", exe_path.display()),
            )
        } else {
            let vw = wide(RUN_VALUE);
            let r = unsafe { RegDeleteValueW(hkey, PCWSTR(vw.as_ptr())) };
            if r.is_ok() || r.0 == 2 {
                Ok(())
            } else {
                Err(format!("Removing autostart registry value failed: {r:?}"))
            }
        };
        let _ = unsafe { RegCloseKey(hkey) };
        res
    }

    fn register_installed_app(
        install_dir: &Path,
        icon_path: &Path,
        uninstall_exe: &Path,
        size_kb: u32,
    ) -> Result<(), String> {
        let sub = wide(UNINSTALL_KEY);
        let mut hkey = Default::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                Some(0),
                None,
                Default::default(),
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        }
        .ok()
        .map_err(|e| format!("Registering in Installed Apps failed: {e}"))?;
        let res = (|| {
            set_reg_sz(hkey, "DisplayName", APP_NAME)?;
            set_reg_sz(hkey, "DisplayVersion", APP_VERSION)?;
            set_reg_sz(hkey, "Publisher", PUBLISHER)?;
            set_reg_sz(hkey, "InstallLocation", &install_dir.to_string_lossy())?;
            set_reg_sz(hkey, "DisplayIcon", &icon_path.to_string_lossy())?;
            set_reg_sz(
                hkey,
                "UninstallString",
                &format!("\"{}\" --uninstall", uninstall_exe.display()),
            )?;
            set_reg_sz(
                hkey,
                "QuietUninstallString",
                &format!(
                    "\"{}\" --uninstall --silent --delete-settings",
                    uninstall_exe.display()
                ),
            )?;
            set_reg_sz(hkey, "URLInfoAbout", REPO_URL)?;
            set_reg_dword(hkey, "EstimatedSize", size_kb)?;
            set_reg_dword(hkey, "NoModify", 1)?;
            set_reg_dword(hkey, "NoRepair", 1)?;
            Ok(())
        })();
        let _ = unsafe { RegCloseKey(hkey) };
        res
    }

    fn unregister_installed_app() {
        let parent_w = wide(UNINSTALL_PARENT);
        let mut hkey = Default::default();
        if unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(parent_w.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        }
        .is_ok()
        {
            let child_w = wide("EdgeTap");
            let _ = unsafe { RegDeleteKeyW(hkey, PCWSTR(child_w.as_ptr())) };
            let _ = unsafe { RegCloseKey(hkey) };
        }
        // Clean up any optional per-user software settings key if present.
        let sw_w = wide("Software");
        let mut sw_key = Default::default();
        if unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sw_w.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut sw_key,
            )
        }
        .is_ok()
        {
            let child_w = wide("EdgeTap");
            let _ = unsafe { RegDeleteKeyW(sw_key, PCWSTR(child_w.as_ptr())) };
            let _ = unsafe { RegCloseKey(sw_key) };
        }
    }

    pub fn perform_install<F>(
        opts: &InstallOptions,
        mut on_progress: F,
    ) -> Result<(String, bool), String>
    where
        F: FnMut(u32, &str),
    {
        log_setup(&format!(
            "Start install v{APP_VERSION}: dir='{}' portable={}",
            opts.install_dir.display(),
            opts.portable
        ));
        validate_install_dir(&opts.install_dir)?;
        check_free_disk_space(&opts.install_dir)?;

        let current_exe =
            std::env::current_exe().map_err(|e| format!("Cannot resolve installer path: {e}"))?;
        let overlay = match read_embedded_overlay(&current_exe) {
            OverlayState::Valid(ov) => Some(ov),
            OverlayState::Corrupt(msg) => {
                log_setup(&format!("CORRUPT OVERLAY: {msg}"));
                return Err(msg);
            }
            OverlayState::Absent => None,
        };

        if overlay.is_none() && !opts.source_dir.join("edgetap.exe").is_file() {
            let msg = format!(
                "No embedded payload or edgetap.exe was found next to Setup.exe ('{}').\r\nPlease download EdgeTap.exe directly or extract the full ZIP archive.",
                opts.source_dir.display()
            );
            log_setup(&msg);
            return Err(msg);
        }

        on_progress(5, "Checking for running EdgeTap instance...");
        stop_running_edgetap();

        fs::create_dir_all(&opts.install_dir)
            .map_err(|e| format_io_err("creating install folder", &opts.install_dir, &e))?;

        let mut total_bytes: u64 = 0;
        let mut warnings: Vec<String> = Vec::new();

        if let Some(ov) = &overlay {
            let mut f = File::open(&current_exe)
                .map_err(|e| format_io_err("reading installer payload", &current_exe, &e))?;
            let count = ov.entries.len().max(1);
            for (idx, entry) in ov.entries.iter().enumerate() {
                let pct = 10 + ((idx as u32 * 64) / count as u32);
                on_progress(pct, &format!("Extracting {}...", entry.rel_path));
                let dest = opts.install_dir.join(entry.rel_path.replace('/', "\\"));
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format_io_err("creating subfolder", parent, &e))?;
                }
                f.seek(SeekFrom::Start(entry.offset))
                    .map_err(|e| format!("Failed seeking payload for '{}': {e}", entry.rel_path))?;
                let mut limited = (&mut f).take(entry.len);
                let mut out =
                    File::create(&dest).map_err(|e| format_io_err("creating file", &dest, &e))?;
                let written = std::io::copy(&mut limited, &mut out)
                    .map_err(|e| format_io_err("writing file", &dest, &e))?;
                out.flush()
                    .map_err(|e| format_io_err("flushing file", &dest, &e))?;
                total_bytes = total_bytes.saturating_add(written);
            }
        } else {
            let files = [
                "edgetap.exe",
                "ptp_probe.exe",
                "default.toml",
                "README.md",
                "LICENSE",
                "THIRD_PARTY_NOTICES.md",
                "checksums.txt",
            ];
            for (idx, fname) in files.iter().enumerate() {
                let pct = 10 + ((idx as u32 * 56) / files.len() as u32);
                let from = opts.source_dir.join(fname);
                if from.is_file() {
                    on_progress(pct, &format!("Copying {fname}..."));
                    let to = opts.install_dir.join(fname);
                    total_bytes = total_bytes.saturating_add(
                        fs::copy(&from, &to).map_err(|e| format_io_err("copying", &to, &e))?,
                    );
                }
            }
            let src_docs = opts.source_dir.join("docs");
            if src_docs.is_dir() {
                let dst_docs = opts.install_dir.join("docs");
                if let Err(e) = fs::create_dir_all(&dst_docs) {
                    warnings.push(format!("Could not create docs folder: {e}"));
                } else if let Ok(entries) = fs::read_dir(&src_docs) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file() {
                            if let Some(name) = p.file_name() {
                                match fs::copy(&p, dst_docs.join(name)) {
                                    Ok(n) => total_bytes = total_bytes.saturating_add(n),
                                    Err(e) => warnings.push(format!(
                                        "Skipped doc '{}': {e}",
                                        name.to_string_lossy()
                                    )),
                                }
                            }
                        }
                    }
                }
            }
        }

        let uninstall_exe = opts.install_dir.join("Uninstall.exe");
        if !opts.portable && current_exe != uninstall_exe {
            on_progress(78, "Installing native uninstaller...");
            let stub_len = overlay.as_ref().map(|o| o.payload_offset);
            total_bytes = total_bytes.saturating_add(copy_clean_stub(
                &current_exe,
                stub_len,
                &uninstall_exe,
            )?);
        }

        let icon_path = opts.install_dir.join("edgetap.ico");
        let ico_bytes = build_multi_ico_bytes();
        fs::write(&icon_path, &ico_bytes)
            .map_err(|e| format_io_err("writing edgetap.ico", &icon_path, &e))?;
        total_bytes = total_bytes.saturating_add(ico_bytes.len() as u64);

        let installed_exe = opts.install_dir.join("edgetap.exe");
        let mut summary = Vec::new();
        summary.push(format!(
            "{} to: {}",
            if opts.portable {
                "Extracted (portable)"
            } else {
                "Installed"
            },
            opts.install_dir.display()
        ));

        if !opts.portable {
            if opts.desktop_shortcut {
                on_progress(84, "Creating Desktop shortcut...");
                match desktop_dir(opts.desktop_dir_override.as_deref()) {
                    Some(desk) => {
                        let lnk = desk.join("EdgeTap.lnk");
                        create_shortcut(
                            &lnk,
                            &installed_exe,
                            &opts.install_dir,
                            &icon_path,
                            "EdgeTap — Touchpad Edge Customizer",
                        )?;
                        summary.push(format!("Desktop shortcut: {}", lnk.display()));
                    }
                    None => warnings.push("Desktop folder path could not be resolved.".to_string()),
                }
            }

            if opts.start_menu_shortcut {
                on_progress(88, "Creating Start Menu shortcuts...");
                match start_menu_programs_dir(opts.programs_dir_override.as_deref()) {
                    Some(progs) => {
                        let folder = progs.join("EdgeTap");
                        let app_lnk = folder.join("EdgeTap.lnk");
                        create_shortcut(
                            &app_lnk,
                            &installed_exe,
                            &opts.install_dir,
                            &icon_path,
                            "EdgeTap — Touchpad Edge Customizer",
                        )?;
                        let un_lnk = folder.join("Uninstall EdgeTap.lnk");
                        create_shortcut(
                            &un_lnk,
                            &uninstall_exe,
                            &opts.install_dir,
                            &icon_path,
                            "Uninstall EdgeTap",
                        )?;
                        summary.push(format!("Start Menu shortcuts: {}", folder.display()));
                    }
                    None => {
                        warnings.push("Start Menu folder path could not be resolved.".to_string())
                    }
                }
            }

            if opts.autostart {
                on_progress(92, "Enabling Start with Windows...");
                set_autostart(true, &installed_exe)?;
                summary.push("Autostart enabled (HKCU\\...\\Run\\EdgeTap)".to_string());
            } else if let Err(e) = set_autostart(false, &installed_exe) {
                warnings.push(format!("Could not clear previous autostart entry: {e}"));
            }

            if opts.register_app {
                on_progress(95, "Registering in Windows Installed Apps...");
                let size_kb = (total_bytes / 1024).max(1).min(u32::MAX as u64) as u32;
                register_installed_app(&opts.install_dir, &icon_path, &uninstall_exe, size_kb)?;
                summary.push("Registered in Windows Installed Apps".to_string());
            }
        } else {
            summary.push("Portable mode: no registry entries or shortcuts added.".to_string());
        }

        if opts.launch_after {
            on_progress(98, "Launching EdgeTap...");
            let mut cmd = Command::new(&installed_exe);
            cmd.current_dir(&opts.install_dir);
            // Detach launched GUI app so callers waiting on Setup.exe (e.g. Start-Process -Wait) return cleanly.
            cmd.creation_flags(0x0000_0208); // CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS
            if opts.portable {
                cmd.arg("--config")
                    .arg(opts.install_dir.join("config.toml"));
            }
            match cmd.spawn() {
                Ok(_) => summary.push("Launched EdgeTap (look for the tray icon).".to_string()),
                Err(e) => warnings.push(format!("Installed OK, but auto-launch failed: {e}")),
            }
        }

        let has_warnings = !warnings.is_empty();
        if has_warnings {
            summary.push(String::new());
            summary.push("Warnings:".to_string());
            for w in &warnings {
                summary.push(format!("  - {w}"));
                log_setup(&format!("WARN: {w}"));
            }
        }

        on_progress(100, "Complete.");
        let out = summary.join("\r\n");
        log_setup(&format!(
            "Install finished (warnings={has_warnings}): {out}"
        ));
        Ok((out, has_warnings))
    }

    pub fn perform_uninstall(opts: &UninstallOptions) -> Result<String, String> {
        // Never create setup.log inside %LOCALAPPDATA%\EdgeTap when resetting & deleting all data.
        if !opts.delete_settings {
            log_setup(&format!(
                "Start uninstall: dir='{}' delete_settings=false",
                opts.install_dir.display()
            ));
        }
        // Read registered InstallLocation before unregistering so custom-named folders can be removed safely.
        let safe_to_remove = is_safe_uninstall_dir(&opts.install_dir);
        stop_running_edgetap();
        if let Err(e) = set_autostart(false, &opts.install_dir.join("edgetap.exe")) {
            if !opts.delete_settings {
                log_setup(&format!("WARN uninstall autostart: {e}"));
            }
        }
        unregister_installed_app();

        if let Some(desk) = desktop_dir(opts.desktop_dir_override.as_deref()) {
            let _ = fs::remove_file(desk.join("EdgeTap.lnk"));
        }
        if let Some(progs) = start_menu_programs_dir(opts.programs_dir_override.as_deref()) {
            let _ = remove_dir_all_with_retry(&progs.join("EdgeTap"), 5);
        }

        let mut extra_cleanup_dirs: Vec<PathBuf> = Vec::new();
        if opts.delete_settings {
            for env_key in ["LOCALAPPDATA", "APPDATA"] {
                if let Some(base) = std::env::var_os(env_key) {
                    let data_dir = PathBuf::from(base).join("EdgeTap");
                    if data_dir.exists() {
                        let _ = remove_dir_all_with_retry(&data_dir, 8);
                        if data_dir.exists() {
                            extra_cleanup_dirs.push(data_dir);
                        }
                    }
                }
            }
            // Also wipe any portable config files inside the install folder.
            for name in ["config.toml", "config.toml.bak"] {
                let p = opts.install_dir.join(name);
                if p.is_file() {
                    let _ = fs::remove_file(&p);
                }
            }
        }

        if safe_to_remove {
            if opts.self_delete {
                let mut targets = vec![opts.install_dir.clone()];
                targets.append(&mut extra_cleanup_dirs);
                let quoted_list: Vec<String> = targets
                    .iter()
                    .map(|p| format!("'{}'", p.to_string_lossy().replace('\'', "''")))
                    .collect();
                let script = format!(
                    "$dirs=@({}); for($i=0;$i -lt 12;$i++){{ $left=$false; foreach($d in $dirs){{ if(Test-Path -LiteralPath $d){{ Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue; if(Test-Path -LiteralPath $d){{ $left=$true }} }} }} if(-not $left){{ break }}; Start-Sleep -Milliseconds 300 }}",
                    quoted_list.join(",")
                );
                let _ = Command::new("powershell.exe")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-Command",
                        &script,
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            } else {
                remove_dir_all_with_retry(&opts.install_dir, 8)
                    .map_err(|e| format_io_err("removing install folder", &opts.install_dir, &e))?;
            }
        } else if opts.self_delete && !extra_cleanup_dirs.is_empty() {
            let quoted_list: Vec<String> = extra_cleanup_dirs
                .iter()
                .map(|p| format!("'{}'", p.to_string_lossy().replace('\'', "''")))
                .collect();
            let script = format!(
                "$dirs=@({}); for($i=0;$i -lt 10;$i++){{ $left=$false; foreach($d in $dirs){{ if(Test-Path -LiteralPath $d){{ Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue; if(Test-Path -LiteralPath $d){{ $left=$true }} }} }} if(-not $left){{ break }}; Start-Sleep -Milliseconds 300 }}",
                quoted_list.join(",")
            );
            let _ = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &script,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }

        if !opts.delete_settings {
            log_setup("Uninstall completed (settings preserved).");
        }
        if safe_to_remove {
            if opts.delete_settings {
                Ok("EdgeTap has been completely uninstalled.\r\n\r\nAll settings, logs, backups, shortcuts, autostart entries, and app files have been reset and removed automatically.".to_string())
            } else {
                Ok("EdgeTap app files, shortcuts, and registry entries were removed.\r\nSaved settings were kept as requested.".to_string())
            }
        } else {
            Ok(format!(
                "EdgeTap settings, shortcuts, and registry entries were reset and removed.\r\n\r\nNote: folder '{}' was left untouched for safety (did not match EdgeTap install path).",
                opts.install_dir.display()
            ))
        }
    }

    fn create_hicon() -> Option<HICON> {
        let w = ICON_SIZE;
        let h = ICON_SIZE;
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
        let src = generate_icon_bgra_top_down();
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

    fn create_font(height_96: i32, dpi: u32, weight: i32) -> HFONT {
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
                FONT_QUALITY(5), // CLEARTYPE_QUALITY
                0,
                PCWSTR(face.as_ptr()),
            )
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
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
        hwnd
    }

    fn get_text(hwnd: HWND) -> String {
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let got = unsafe { GetWindowTextW(hwnd, &mut buf) };
        String::from_utf16_lossy(&buf[..got as usize])
    }

    fn is_checked(hwnd: HWND) -> bool {
        unsafe { SendMessageW(hwnd, BM_GETCHECK, None, None) }.0 as usize == BST_CHECKED
    }

    fn set_checked(hwnd: HWND, checked: bool) {
        unsafe {
            SendMessageW(
                hwnd,
                BM_SETCHECK,
                Some(WPARAM(usize::from(checked))),
                Some(LPARAM(0)),
            );
        }
    }

    fn browse_folder(owner: HWND) -> Option<PathBuf> {
        let title = wide("Choose destination folder for EdgeTap:");
        let bi = BROWSEINFOW {
            hwndOwner: owner,
            lpszTitle: PCWSTR(title.as_ptr()),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            ..Default::default()
        };
        let pidl = unsafe { SHBrowseForFolderW(&bi) };
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 260];
        let ok = unsafe { SHGetPathFromIDListW(pidl, &mut buf) }.as_bool();
        unsafe { CoTaskMemFree(Some(pidl.cast())) };
        if !ok {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let mut chosen = PathBuf::from(String::from_utf16_lossy(&buf[..end]));
        if !chosen
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("EdgeTap"))
        {
            chosen = chosen.join("EdgeTap");
        }
        Some(chosen)
    }

    fn msg_box(owner: HWND, title: &str, body: &str, error: bool) {
        let t = wide(title);
        let b = wide(body);
        let flags = if error {
            MB_OK | MB_ICONERROR
        } else {
            MB_OK | MB_ICONINFORMATION
        };
        let _ = unsafe {
            MessageBoxW(
                if owner.0.is_null() { None } else { Some(owner) },
                PCWSTR(b.as_ptr()),
                PCWSTR(t.as_ptr()),
                flags,
            )
        };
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
        if unsafe { AdjustWindowRectExForDpi(&mut rc, style, false, WINDOW_EX_STYLE(0), dpi) }
            .is_ok()
        {
            (rc.right - rc.left, rc.bottom - rc.top)
        } else {
            (
                scale_dpi(client_w_96 + 16, dpi),
                scale_dpi(client_h_96 + 39, dpi),
            )
        }
    }

    struct SetupUi {
        dpi: u32,
        source_dir: PathBuf,
        installing: bool,
        status_tone: u8, // 0 = neutral muted, 1 = success green, 2 = error red
        rad_portable: HWND,
        ed_dir: HWND,
        chk_desktop: HWND,
        chk_start_menu: HWND,
        chk_apps_list: HWND,
        chk_autostart: HWND,
        chk_launch: HWND,
        progress: HWND,
        status: HWND,
        btn_install: HWND,
        btn_cancel: HWND,
        btn_browse: HWND,
        header_sub: HWND,
        br_header: HBRUSH,
        br_body: HBRUSH,
        br_footer: HBRUSH,
    }

    struct UninstallUi {
        dpi: u32,
        install_dir: PathBuf,
        chk_delete_settings: HWND,
        br_header: HBRUSH,
        br_body: HBRUSH,
        br_footer: HBRUSH,
    }

    thread_local! {
        static SETUP_UI: std::cell::RefCell<Option<SetupUi>> = const { std::cell::RefCell::new(None) };
        static UNINSTALL_UI: std::cell::RefCell<Option<UninstallUi>> = const { std::cell::RefCell::new(None) };
    }

    fn setup_class_name() -> &'static [u16] {
        static N: OnceLock<Vec<u16>> = OnceLock::new();
        N.get_or_init(|| "EdgeTapSetupWizardV5\0".encode_utf16().collect())
    }

    fn uninstall_class_name() -> &'static [u16] {
        static N: OnceLock<Vec<u16>> = OnceLock::new();
        N.get_or_init(|| "EdgeTapUninstallWizardV5\0".encode_utf16().collect())
    }

    fn set_status_hwnd(status_hwnd: HWND, text: &str) {
        let w = wide(text);
        unsafe {
            let _ = SetWindowTextW(status_hwnd, PCWSTR(w.as_ptr()));
            let _ = InvalidateRect(Some(status_hwnd), None, true);
        }
    }

    fn set_setup_status(text: &str, tone: u8) {
        // Update tone BEFORE releasing the borrow so synchronous WM_CTLCOLORSTATIC sees it immediately.
        let status_hwnd = SETUP_UI.with(|c| {
            let mut b = c.try_borrow_mut().ok()?;
            let ui = b.as_mut()?;
            ui.status_tone = tone;
            Some(ui.status)
        });
        if let Some(h) = status_hwnd {
            set_status_hwnd(h, text);
        }
    }

    fn sync_mode_checkboxes() {
        let handles = SETUP_UI.with(|c| {
            let b = c.try_borrow().ok()?;
            let ui = b.as_ref()?;
            Some((
                ui.rad_portable,
                ui.chk_desktop,
                ui.chk_start_menu,
                ui.chk_apps_list,
                ui.chk_autostart,
                ui.btn_install,
            ))
        });
        if let Some((rad_p, chk_d, chk_s, chk_a, chk_auto, btn_i)) = handles {
            let std_mode = !is_checked(rad_p);
            unsafe {
                let _ = EnableWindow(chk_d, std_mode);
                let _ = EnableWindow(chk_s, std_mode);
                let _ = EnableWindow(chk_a, std_mode);
                let _ = EnableWindow(chk_auto, std_mode);
                let lbl = wide(if std_mode { "Install" } else { "Extract" });
                let _ = SetWindowTextW(btn_i, PCWSTR(lbl.as_ptr()));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_card_chrome(
        hdc: HDC,
        client: &RECT,
        dpi: u32,
        hdr_h_96: i32,
        ftr_y_96: i32,
        br_header: HBRUSH,
        br_body: HBRUSH,
        br_footer: HBRUSH,
    ) {
        let hdr_h = scale_dpi(hdr_h_96, dpi);
        let acc_h = scale_dpi(3, dpi);
        let ftr_y = scale_dpi(ftr_y_96, dpi);
        unsafe {
            FillRect(hdc, client, br_body);
            let hdr_rc = RECT {
                left: 0,
                top: 0,
                right: client.right,
                bottom: hdr_h,
            };
            FillRect(hdc, &hdr_rc, br_header);
            let br_acc = CreateSolidBrush(COL_ACCENT_TEAL);
            let acc_rc = RECT {
                left: 0,
                top: hdr_h,
                right: client.right,
                bottom: hdr_h + acc_h,
            };
            FillRect(hdc, &acc_rc, br_acc);
            let _ = DeleteObject(HGDIOBJ(br_acc.0));

            let ftr_rc = RECT {
                left: 0,
                top: ftr_y,
                right: client.right,
                bottom: client.bottom,
            };
            FillRect(hdc, &ftr_rc, br_footer);
            let br_div = CreateSolidBrush(COL_DIVIDER);
            let div_rc = RECT {
                left: 0,
                top: ftr_y,
                right: client.right,
                bottom: ftr_y + scale_dpi(1, dpi).max(1),
            };
            FillRect(hdc, &div_rc, br_div);
            let _ = DeleteObject(HGDIOBJ(br_div.0));
        }
    }

    unsafe extern "system" fn setup_wnd_proc(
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
                SETUP_UI.with(|c| {
                    if let Ok(b) = c.try_borrow() {
                        if let Some(ui) = b.as_ref() {
                            paint_card_chrome(
                                hdc,
                                &client,
                                ui.dpi,
                                72,
                                416,
                                ui.br_header,
                                ui.br_body,
                                ui.br_footer,
                            );
                        }
                    }
                });
                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let hdc = HDC(wparam.0 as *mut c_void);
                let ctrl = HWND(lparam.0 as *mut c_void);
                let brush = SETUP_UI.with(|c| {
                    let b = c.try_borrow().ok()?;
                    let ui = b.as_ref()?;
                    let mut rc = RECT::default();
                    let _ = unsafe { GetWindowRect(ctrl, &mut rc) };
                    let mut pt = POINT {
                        x: rc.left,
                        y: rc.top,
                    };
                    let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
                    let hdr_h = scale_dpi(72, ui.dpi);
                    let ftr_y = scale_dpi(416, ui.dpi);
                    if pt.y < hdr_h {
                        unsafe {
                            SetBkColor(hdc, COL_HEADER_BG);
                            SetTextColor(
                                hdc,
                                if ctrl == ui.header_sub {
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
                            SetTextColor(hdc, COL_TEXT_DARK);
                        }
                        Some(ui.br_footer)
                    } else if ctrl == ui.status {
                        unsafe {
                            SetBkColor(hdc, COL_BODY_BG);
                            SetTextColor(
                                hdc,
                                match ui.status_tone {
                                    2 => COL_STATUS_ERR,
                                    1 => COL_STATUS_OK,
                                    _ => COL_TEXT_MUTED,
                                },
                            );
                        }
                        Some(ui.br_body)
                    } else {
                        unsafe {
                            SetBkColor(hdc, COL_BODY_BG);
                            SetTextColor(hdc, COL_TEXT_DARK);
                        }
                        Some(ui.br_body)
                    }
                });
                match brush {
                    Some(br) => LRESULT(br.0 as isize),
                    None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
                }
            }
            WM_SETUP_PROGRESS => {
                let pct = wparam.0.min(100);
                let text = SHARED_PROGRESS_MSG
                    .get()
                    .and_then(|m| m.lock().ok().map(|s| s.clone()))
                    .unwrap_or_default();
                let progress_hwnd = SETUP_UI.with(|c| {
                    let b = c.try_borrow().ok()?;
                    b.as_ref().map(|ui| ui.progress)
                });
                if let Some(p) = progress_hwnd {
                    unsafe {
                        SendMessageW(p, PBM_SETPOS, Some(WPARAM(pct)), Some(LPARAM(0)));
                    }
                }
                set_setup_status(&text, 0);
                LRESULT(0)
            }
            WM_SETUP_DONE => {
                let res = SHARED_DONE_RESULT
                    .get()
                    .and_then(|m| m.lock().ok().and_then(|mut o| o.take()));
                let handles = SETUP_UI.with(|c| {
                    let mut b = c.try_borrow_mut().ok()?;
                    let ui = b.as_mut()?;
                    ui.installing = false;
                    Some((ui.btn_install, ui.btn_cancel, ui.btn_browse, ui.progress))
                });
                if let Some((btn_i, btn_c, btn_b, _)) = handles {
                    unsafe {
                        let _ = EnableWindow(btn_i, true);
                        let _ = EnableWindow(btn_c, true);
                        let _ = EnableWindow(btn_b, true);
                    }
                }
                match res {
                    Some(Ok((summary, has_warnings))) => {
                        if has_warnings {
                            let _ = unsafe {
                                MessageBoxW(
                                    Some(hwnd),
                                    PCWSTR(
                                        wide(&format!(
                                            "EdgeTap v{APP_VERSION} installed with warnings.\r\n\r\n{summary}"
                                        ))
                                        .as_ptr(),
                                    ),
                                    PCWSTR(wide("EdgeTap Setup Completed with Warnings").as_ptr()),
                                    MB_OK | MB_ICONWARNING,
                                )
                            };
                        } else {
                            msg_box(
                                hwnd,
                                "EdgeTap Setup Complete",
                                &format!("EdgeTap v{APP_VERSION} is ready!\r\n\r\n{summary}"),
                                false,
                            );
                        }
                        let _ = unsafe { DestroyWindow(hwnd) };
                    }
                    Some(Err(err)) => {
                        if let Some((_, _, _, prog)) = handles {
                            unsafe {
                                SendMessageW(prog, PBM_SETPOS, Some(WPARAM(0)), Some(LPARAM(0)));
                            }
                        }
                        set_setup_status("Setup failed. See details in dialog.", 2);
                        msg_box(hwnd, "EdgeTap Setup Error", &err, true);
                    }
                    None => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                match id {
                    ID_RADIO_STANDARD | ID_RADIO_PORTABLE => {
                        sync_mode_checkboxes();
                    }
                    ID_BTN_BROWSE => {
                        if let Some(chosen) = browse_folder(hwnd) {
                            let ed = SETUP_UI.with(|c| {
                                c.try_borrow()
                                    .ok()
                                    .and_then(|b| b.as_ref().map(|u| u.ed_dir))
                            });
                            if let Some(ed_dir) = ed {
                                let w = wide(&chosen.to_string_lossy());
                                let _ = unsafe { SetWindowTextW(ed_dir, PCWSTR(w.as_ptr())) };
                            }
                        }
                    }
                    ID_BTN_INSTALL => {
                        // Snapshot handles and drop RefCell borrow BEFORE any Win32 call that can re-enter WndProc!
                        let snap = SETUP_UI.with(|c| {
                            let b = c.try_borrow().ok()?;
                            let ui = b.as_ref()?;
                            if ui.installing {
                                return None;
                            }
                            Some((
                                ui.source_dir.clone(),
                                ui.ed_dir,
                                ui.rad_portable,
                                ui.chk_desktop,
                                ui.chk_start_menu,
                                ui.chk_autostart,
                                ui.chk_apps_list,
                                ui.chk_launch,
                                ui.btn_install,
                                ui.btn_cancel,
                                ui.btn_browse,
                            ))
                        });
                        if let Some((
                            source_dir,
                            ed_dir,
                            rad_portable,
                            chk_desktop,
                            chk_start_menu,
                            chk_autostart,
                            chk_apps_list,
                            chk_launch,
                            btn_install,
                            btn_cancel,
                            btn_browse,
                        )) = snap
                        {
                            let opts = InstallOptions {
                                source_dir,
                                install_dir: PathBuf::from(get_text(ed_dir).trim()),
                                portable: is_checked(rad_portable),
                                desktop_shortcut: is_checked(chk_desktop),
                                start_menu_shortcut: is_checked(chk_start_menu),
                                autostart: is_checked(chk_autostart),
                                register_app: is_checked(chk_apps_list),
                                launch_after: is_checked(chk_launch),
                                desktop_dir_override: None,
                                programs_dir_override: None,
                            };
                            if let Err(err) = validate_install_dir(&opts.install_dir) {
                                set_setup_status(&err, 2);
                                return LRESULT(0);
                            }
                            let claimed = SETUP_UI.with(|c| {
                                if let Ok(mut b) = c.try_borrow_mut() {
                                    if let Some(ui) = b.as_mut() {
                                        if !ui.installing {
                                            ui.installing = true;
                                            return true;
                                        }
                                    }
                                }
                                false
                            });
                            if !claimed {
                                return LRESULT(0);
                            }
                            unsafe {
                                let _ = EnableWindow(btn_install, false);
                                let _ = EnableWindow(btn_cancel, false);
                                let _ = EnableWindow(btn_browse, false);
                            }
                            set_setup_status("Starting setup...", 0);

                            let hwnd_raw = hwnd.0 as usize;
                            let _ = SHARED_PROGRESS_MSG.get_or_init(|| Mutex::new(String::new()));
                            let _ = SHARED_DONE_RESULT.get_or_init(|| Mutex::new(None));
                            thread::spawn(move || {
                                let target_hwnd = HWND(hwnd_raw as *mut c_void);
                                let res = perform_install(&opts, |pct, msg_txt| {
                                    if let Some(m) = SHARED_PROGRESS_MSG.get() {
                                        if let Ok(mut g) = m.lock() {
                                            *g = msg_txt.to_string();
                                        }
                                    }
                                    let _ = unsafe {
                                        PostMessageW(
                                            Some(target_hwnd),
                                            WM_SETUP_PROGRESS,
                                            WPARAM(pct as usize),
                                            LPARAM(0),
                                        )
                                    };
                                });
                                if let Some(m) = SHARED_DONE_RESULT.get() {
                                    if let Ok(mut g) = m.lock() {
                                        *g = Some(res);
                                    }
                                }
                                let _ = unsafe {
                                    PostMessageW(
                                        Some(target_hwnd),
                                        WM_SETUP_DONE,
                                        WPARAM(0),
                                        LPARAM(0),
                                    )
                                };
                            });
                        }
                    }
                    ID_BTN_CANCEL => {
                        let busy = SETUP_UI.with(|c| {
                            c.try_borrow()
                                .ok()
                                .is_some_and(|b| b.as_ref().is_some_and(|u| u.installing))
                        });
                        if !busy {
                            let _ = unsafe { DestroyWindow(hwnd) };
                        }
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let busy = SETUP_UI.with(|c| {
                    c.try_borrow()
                        .ok()
                        .is_some_and(|b| b.as_ref().is_some_and(|u| u.installing))
                });
                if busy {
                    let _ = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(wide("Please wait until setup finishes.").as_ptr()),
                            PCWSTR(wide("EdgeTap Setup").as_ptr()),
                            MB_OK | MB_ICONWARNING,
                        )
                    };
                } else {
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe extern "system" fn uninstall_wnd_proc(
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
                UNINSTALL_UI.with(|c| {
                    if let Ok(b) = c.try_borrow() {
                        if let Some(ui) = b.as_ref() {
                            paint_card_chrome(
                                hdc,
                                &client,
                                ui.dpi,
                                64,
                                166,
                                ui.br_header,
                                ui.br_body,
                                ui.br_footer,
                            );
                        }
                    }
                });
                let _ = unsafe { EndPaint(hwnd, &ps) };
                LRESULT(0)
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let hdc = HDC(wparam.0 as *mut c_void);
                let ctrl = HWND(lparam.0 as *mut c_void);
                let brush = UNINSTALL_UI.with(|c| {
                    let b = c.try_borrow().ok()?;
                    let ui = b.as_ref()?;
                    let mut rc = RECT::default();
                    let _ = unsafe { GetWindowRect(ctrl, &mut rc) };
                    let mut pt = POINT {
                        x: rc.left,
                        y: rc.top,
                    };
                    let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
                    let ftr_y = scale_dpi(166, ui.dpi);
                    if pt.y < scale_dpi(64, ui.dpi) {
                        unsafe {
                            SetBkColor(hdc, COL_HEADER_BG);
                            SetTextColor(hdc, COL_TEXT_LIGHT);
                        }
                        Some(ui.br_header)
                    } else if pt.y >= ftr_y {
                        unsafe {
                            SetBkColor(hdc, COL_FOOTER_BG);
                            SetTextColor(hdc, COL_TEXT_DARK);
                        }
                        Some(ui.br_footer)
                    } else {
                        unsafe {
                            SetBkColor(hdc, COL_BODY_BG);
                            SetTextColor(hdc, COL_TEXT_DARK);
                        }
                        Some(ui.br_body)
                    }
                });
                match brush {
                    Some(br) => LRESULT(br.0 as isize),
                    None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
                }
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                match id {
                    ID_BTN_UNINSTALL => {
                        let opts = UNINSTALL_UI.with(|c| {
                            let b = c.try_borrow().ok()?;
                            b.as_ref().map(|ui| UninstallOptions {
                                install_dir: ui.install_dir.clone(),
                                delete_settings: is_checked(ui.chk_delete_settings),
                                desktop_dir_override: None,
                                programs_dir_override: None,
                                self_delete: true,
                            })
                        });
                        if let Some(opts) = opts {
                            match perform_uninstall(&opts) {
                                Ok(msg) => {
                                    msg_box(hwnd, "EdgeTap Uninstall", &msg, false);
                                    let _ = unsafe { DestroyWindow(hwnd) };
                                }
                                Err(e) => msg_box(hwnd, "EdgeTap Uninstall Error", &e, true),
                            }
                        }
                    }
                    ID_BTN_CANCEL => {
                        let _ = unsafe { DestroyWindow(hwnd) };
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = unsafe { DestroyWindow(hwnd) };
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn init_win11_ui() {
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
        };
        let _ = unsafe { InitCommonControlsEx(&icc) };
    }

    pub fn run_setup_gui(source_dir: PathBuf) -> Result<(), String> {
        init_win11_ui();
        let hinst =
            unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let cname = PCWSTR(setup_class_name().as_ptr());
        let icon = create_hicon().unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(setup_wnd_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            lpszClassName: cname,
            ..Default::default()
        };
        unsafe { RegisterClassW(&wc) };

        let dpi = unsafe { GetDpiForSystem() }.max(96);
        let style = WS_CAPTION | WS_SYSMENU;
        let (win_w, win_h) = calc_window_size_for_client(518, 470, style, dpi);
        let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        let title = wide(&format!("EdgeTap v{APP_VERSION} Setup"));
        let hwnd = unsafe {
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
        }
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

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

        let f_title = create_font(-22, dpi, FW_BOLD.0 as i32);
        let f_bold = create_font(-13, dpi, FW_SEMIBOLD.0 as i32);
        let f_reg = create_font(-13, dpi, FW_NORMAL.0 as i32);
        let f_small = create_font(-12, dpi, FW_NORMAL.0 as i32);
        let br_header = unsafe { CreateSolidBrush(COL_HEADER_BG) };
        let br_body = unsafe { CreateSolidBrush(COL_BODY_BG) };
        let br_footer = unsafe { CreateSolidBrush(COL_FOOTER_BG) };
        let base = (WS_CHILD | WS_VISIBLE).0;

        let pic = make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            "",
            base | SS_ICON,
            22,
            20,
            32,
            32,
            0,
            f_reg,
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
        make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            &format!("EdgeTap v{APP_VERSION}"),
            base,
            66,
            14,
            400,
            26,
            0,
            f_title,
        );
        let header_sub = make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            "Windows 11 Touchpad Edge Customizer  |  ~2 MB private RAM  |  No admin",
            base,
            66,
            42,
            435,
            18,
            0,
            f_small,
        );

        make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            "INSTALLATION TYPE",
            base,
            24,
            90,
            240,
            18,
            0,
            f_bold,
        );
        let rad_standard = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Standard installation (Installed Apps, Start Menu && uninstaller)",
            base | WS_GROUP.0 | WS_TABSTOP.0 | BS_AUTORADIOBUTTON as u32,
            28,
            112,
            468,
            22,
            ID_RADIO_STANDARD,
            f_reg,
        );
        let rad_portable = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Portable installation (self-contained folder, zero registry changes)",
            base | WS_TABSTOP.0 | BS_AUTORADIOBUTTON as u32,
            28,
            136,
            468,
            22,
            ID_RADIO_PORTABLE,
            f_reg,
        );
        set_checked(rad_standard, true);

        make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            "DESTINATION FOLDER  (requires ~2 MB free)",
            base,
            24,
            170,
            340,
            18,
            0,
            f_bold,
        );
        let ed_dir = make_ctrl(
            hwnd,
            dpi,
            "EDIT",
            &default_install_dir().to_string_lossy(),
            base | WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
            24,
            192,
            378,
            25,
            0,
            f_reg,
        );
        unsafe {
            let pad = scale_dpi(6, dpi) as usize;
            SendMessageW(
                ed_dir,
                EM_SETMARGINS,
                Some(WPARAM(EC_LEFTMARGIN_RIGHTMARGIN)),
                Some(LPARAM(((pad << 16) | pad) as isize)),
            );
        }
        let btn_browse = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Browse...",
            base | WS_TABSTOP.0,
            410,
            191,
            84,
            27,
            ID_BTN_BROWSE,
            f_reg,
        );

        make_ctrl(
            hwnd, dpi, "STATIC", "OPTIONS", base, 24, 230, 200, 18, 0, f_bold,
        );
        let chk_desktop = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Create Desktop shortcut",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            28,
            252,
            460,
            22,
            0,
            f_reg,
        );
        let chk_start_menu = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Create Start Menu shortcut (shows in Windows Apps search)",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            28,
            276,
            460,
            22,
            0,
            f_reg,
        );
        let chk_apps_list = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Register in Windows Installed Apps (Settings > Apps > Installed apps)",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            28,
            300,
            466,
            22,
            0,
            f_reg,
        );
        let chk_autostart = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Start EdgeTap automatically when I sign in to Windows",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            28,
            324,
            460,
            22,
            0,
            f_reg,
        );
        let chk_launch = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Launch EdgeTap immediately after setup finishes",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            28,
            348,
            460,
            22,
            0,
            f_reg,
        );

        set_checked(chk_desktop, true);
        set_checked(chk_start_menu, true);
        set_checked(chk_apps_list, true);
        set_checked(chk_autostart, false);
        set_checked(chk_launch, true);

        let progress = make_ctrl(
            hwnd,
            dpi,
            "msctls_progress32",
            "",
            base,
            24,
            378,
            470,
            12,
            0,
            f_reg,
        );
        unsafe {
            SendMessageW(progress, PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(100)));
        }

        let status = make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            "Ready. Existing settings under %LOCALAPPDATA%\\EdgeTap are preserved.",
            base,
            24,
            394,
            470,
            18,
            0,
            f_small,
        );

        let btn_cancel = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Cancel",
            base | WS_TABSTOP.0,
            302,
            428,
            88,
            30,
            ID_BTN_CANCEL,
            f_reg,
        );
        let btn_install = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Install",
            base | WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
            398,
            428,
            96,
            30,
            ID_BTN_INSTALL,
            f_bold,
        );

        SETUP_UI.with(|c| {
            *c.borrow_mut() = Some(SetupUi {
                dpi,
                source_dir,
                installing: false,
                status_tone: 0,
                rad_portable,
                ed_dir,
                chk_desktop,
                chk_start_menu,
                chk_apps_list,
                chk_autostart,
                chk_launch,
                progress,
                status,
                btn_install,
                btn_cancel,
                btn_browse,
                header_sub,
                br_header,
                br_body,
                br_footer,
            });
        });

        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        let _ = unsafe { SetForegroundWindow(hwnd) };

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            if !unsafe { IsDialogMessageW(hwnd, &msg) }.as_bool() {
                let _ = unsafe { TranslateMessage(&msg) };
                unsafe { DispatchMessageW(&msg) };
            }
        }

        SETUP_UI.with(|c| {
            if let Some(ui) = c.borrow_mut().take() {
                let _ = unsafe { DeleteObject(HGDIOBJ(ui.br_header.0)) };
                let _ = unsafe { DeleteObject(HGDIOBJ(ui.br_body.0)) };
                let _ = unsafe { DeleteObject(HGDIOBJ(ui.br_footer.0)) };
            }
        });
        if !icon.is_invalid() {
            let _ = unsafe { DestroyIcon(icon) };
        }
        let _ = unsafe { DeleteObject(HGDIOBJ(f_title.0)) };
        let _ = unsafe { DeleteObject(HGDIOBJ(f_bold.0)) };
        let _ = unsafe { DeleteObject(HGDIOBJ(f_reg.0)) };
        let _ = unsafe { DeleteObject(HGDIOBJ(f_small.0)) };
        Ok(())
    }

    pub fn run_uninstall_gui(install_dir: PathBuf) -> Result<(), String> {
        init_win11_ui();
        let hinst =
            unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let cname = PCWSTR(uninstall_class_name().as_ptr());
        let icon = create_hicon().unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(uninstall_wnd_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            lpszClassName: cname,
            ..Default::default()
        };
        unsafe { RegisterClassW(&wc) };

        let dpi = unsafe { GetDpiForSystem() }.max(96);
        let style = WS_CAPTION | WS_SYSMENU;
        let (win_w, win_h) = calc_window_size_for_client(454, 218, style, dpi);
        let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        let title = wide("Uninstall EdgeTap");
        let hwnd = unsafe {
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
        }
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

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

        let f_title = create_font(-19, dpi, FW_BOLD.0 as i32);
        let f_bold = create_font(-13, dpi, FW_SEMIBOLD.0 as i32);
        let f_reg = create_font(-13, dpi, FW_NORMAL.0 as i32);
        let br_header = unsafe { CreateSolidBrush(COL_HEADER_BG) };
        let br_body = unsafe { CreateSolidBrush(COL_BODY_BG) };
        let br_footer = unsafe { CreateSolidBrush(COL_FOOTER_BG) };
        let base = (WS_CHILD | WS_VISIBLE).0;

        let pic = make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            "",
            base | SS_ICON,
            20,
            16,
            32,
            32,
            0,
            f_reg,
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
        make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            "Uninstall EdgeTap",
            base,
            62,
            19,
            360,
            26,
            0,
            f_title,
        );
        make_ctrl(
            hwnd,
            dpi,
            "STATIC",
            &format!(
                "Removes app files, shortcuts, autostart, and Installed Apps entry from:\r\n{}",
                install_dir.display()
            ),
            base,
            22,
            82,
            414,
            38,
            0,
            f_reg,
        );
        let chk_delete_settings = make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Reset all settings && delete data, logs, and backups (recommended)",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            22,
            128,
            418,
            22,
            0,
            f_reg,
        );
        // Default ON so uninstalling resets every setting and removes all app files automatically.
        set_checked(chk_delete_settings, true);
        make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Cancel",
            base | WS_TABSTOP.0,
            246,
            178,
            88,
            28,
            ID_BTN_CANCEL,
            f_reg,
        );
        make_ctrl(
            hwnd,
            dpi,
            "BUTTON",
            "Uninstall",
            base | WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
            342,
            178,
            96,
            28,
            ID_BTN_UNINSTALL,
            f_bold,
        );

        UNINSTALL_UI.with(|c| {
            *c.borrow_mut() = Some(UninstallUi {
                dpi,
                install_dir,
                chk_delete_settings,
                br_header,
                br_body,
                br_footer,
            });
        });

        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        let _ = unsafe { SetForegroundWindow(hwnd) };

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            if !unsafe { IsDialogMessageW(hwnd, &msg) }.as_bool() {
                let _ = unsafe { TranslateMessage(&msg) };
                unsafe { DispatchMessageW(&msg) };
            }
        }

        UNINSTALL_UI.with(|c| {
            if let Some(ui) = c.borrow_mut().take() {
                let _ = unsafe { DeleteObject(HGDIOBJ(ui.br_header.0)) };
                let _ = unsafe { DeleteObject(HGDIOBJ(ui.br_body.0)) };
                let _ = unsafe { DeleteObject(HGDIOBJ(ui.br_footer.0)) };
            }
        });
        if !icon.is_invalid() {
            let _ = unsafe { DestroyIcon(icon) };
        }
        let _ = unsafe { DeleteObject(HGDIOBJ(f_title.0)) };
        let _ = unsafe { DeleteObject(HGDIOBJ(f_bold.0)) };
        let _ = unsafe { DeleteObject(HGDIOBJ(f_reg.0)) };
        Ok(())
    }

    pub fn entry() {
        let args: Vec<String> = std::env::args().collect();
        let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
        let exe_dir = exe_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let invoked_as_uninstaller = exe_path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("Uninstall.exe"));

        let has_flag = |f: &str| args.iter().any(|a| a == f);
        let flag_val = |f: &str| -> Option<PathBuf> {
            args.iter()
                .position(|a| a == f)
                .and_then(|idx| args.get(idx + 1))
                .filter(|v| !v.starts_with('-'))
                .map(PathBuf::from)
        };

        let uninstall_mode = invoked_as_uninstaller || has_flag("--uninstall");
        let silent = has_flag("--silent");
        if silent {
            let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        }

        if uninstall_mode {
            let install_dir = flag_val("--install-dir").unwrap_or_else(|| {
                if invoked_as_uninstaller {
                    exe_dir.clone()
                } else {
                    default_install_dir()
                }
            });
            if silent {
                let delete_settings = !has_flag("--keep-settings");
                let opts = UninstallOptions {
                    install_dir,
                    delete_settings,
                    desktop_dir_override: flag_val("--desktop-dir"),
                    programs_dir_override: flag_val("--programs-dir"),
                    self_delete: invoked_as_uninstaller && !has_flag("--no-self-delete"),
                };
                if let Err(e) = perform_uninstall(&opts) {
                    if !delete_settings {
                        log_setup(&format!("Silent uninstall error: {e}"));
                    }
                    eprintln!("Uninstall failed: {e}");
                    std::process::exit(1);
                }
                return;
            }
            if let Err(e) = run_uninstall_gui(install_dir) {
                log_setup(&format!("Uninstall GUI error: {e}"));
                msg_box(HWND::default(), "EdgeTap Uninstall Error", &e, true);
                std::process::exit(1);
            }
            return;
        }

        if silent {
            let opts = InstallOptions {
                source_dir: flag_val("--source-dir").unwrap_or(exe_dir),
                install_dir: flag_val("--install-dir").unwrap_or_else(default_install_dir),
                portable: has_flag("--portable"),
                desktop_shortcut: !has_flag("--no-desktop-shortcut"),
                start_menu_shortcut: !has_flag("--no-start-menu"),
                autostart: if has_flag("--autostart") {
                    true
                } else if has_flag("--preserve-autostart") {
                    is_autostart_registered()
                } else {
                    false
                },
                register_app: !has_flag("--no-register-app"),
                launch_after: has_flag("--launch"),
                desktop_dir_override: flag_val("--desktop-dir"),
                programs_dir_override: flag_val("--programs-dir"),
            };
            if let Err(e) = perform_install(&opts, |_, _| {}) {
                log_setup(&format!("Silent install error: {e}"));
                eprintln!("Install failed: {e}");
                std::process::exit(1);
            }
            return;
        }

        if has_flag("--wizard") {
            if let Err(e) = run_setup_gui(exe_dir) {
                log_setup(&format!("Setup GUI error: {e}"));
                msg_box(HWND::default(), "EdgeTap Setup Error", &e, true);
                std::process::exit(1);
            }
            return;
        }

        // Smooth single-file double-click UX (`EdgeTap.exe`):
        // - Already installed at this version (or newer): open/focus EdgeTap Settings immediately.
        // - Not installed yet (or older version installed): auto-install/upgrade silently at default
        //   settings (preserving config & autostart on upgrades) and launch EdgeTap Settings right away.
        let reg_dir = read_registered_install_location();
        let reg_ver = read_registered_version().and_then(|s| parse_semver_triple(&s));
        let cur_ver = parse_semver_triple(APP_VERSION);
        if let (Some(inst_dir), Some(iv), Some(cv)) = (&reg_dir, reg_ver, cur_ver)
            && inst_dir.join("edgetap.exe").is_file()
            && iv >= cv
        {
            if let Err(e) = launch_installed_settings(inst_dir) {
                log_setup(&format!("Reopen settings error: {e}"));
                msg_box(HWND::default(), "EdgeTap Error", &e, true);
                std::process::exit(1);
            }
            return;
        }

        let is_upgrade = reg_dir
            .as_ref()
            .is_some_and(|d| d.join("edgetap.exe").is_file());
        let install_dir = if is_upgrade {
            reg_dir.unwrap_or_else(default_install_dir)
        } else {
            default_install_dir()
        };
        let keep_autostart = if is_upgrade {
            is_autostart_registered()
        } else {
            false
        };
        let opts = InstallOptions {
            source_dir: exe_dir,
            install_dir,
            portable: false,
            desktop_shortcut: true,
            start_menu_shortcut: true,
            autostart: keep_autostart,
            register_app: true,
            launch_after: true,
            desktop_dir_override: None,
            programs_dir_override: None,
        };
        if let Err(e) = perform_install(&opts, |_, _| {}) {
            log_setup(&format!("Auto-setup error: {e}"));
            msg_box(HWND::default(), "EdgeTap Setup Error", &e, true);
            std::process::exit(1);
        }
    }
}

#[cfg(windows)]
fn main() {
    win_setup::entry();
}
