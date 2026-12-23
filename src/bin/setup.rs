#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Native Win32 Setup & Uninstall Wizard for EdgeTap (`Setup.exe` / `Uninstall.exe`).
//!
//! - Zero external installer runtime, zero Electron/WebView, zero Admin/UAC required.
//! - Per-user install to `%LOCALAPPDATA%\Programs\EdgeTap` (customizable via Browse...).
//! - Optional Desktop shortcut, Start Menu shortcut, Windows autostart (`HKCU\...\Run\EdgeTap`),
//!   Installed Apps registration (`HKCU\...\Uninstall\EdgeTap`), and Launch after install.
//! - Upgrade-safe: stops running `edgetap.exe` and preserves `%LOCALAPPDATA%\EdgeTap\config.toml`.
//! - When copied as `Uninstall.exe` (or run with `--uninstall`), cleanly removes ONLY its own
//!   shortcuts, registry values, and install folder (preserving user settings unless requested).

#[cfg(not(windows))]
fn main() {
    eprintln!("EdgeTap Setup targets Windows 11 only.");
}

#[cfg(windows)]
mod win_setup {
    use std::ffi::c_void;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::OnceLock;

    use edgetap::icon::{ICON_SIZE, build_ico_bytes, generate_icon_bgra_top_down};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, CreateFontW,
        DIB_RGB_COLORS, DeleteObject, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
        FONT_QUALITY, FW_NORMAL, FW_SEMIBOLD, HBITMAP, HFONT, HGDIOBJ,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegDeleteKeyW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::{
        BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, FOLDERID_Desktop, FOLDERID_Programs,
        IShellLinkW, SHBrowseForFolderW, SHGetKnownFolderPath, SHGetPathFromIDListW, ShellLink,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BS_AUTOCHECKBOX, CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon,
        DestroyWindow, DispatchMessageW, ES_AUTOHSCROLL, GetMessageW, GetWindowTextLengthW,
        GetWindowTextW, HICON, HMENU, ICON_BIG, ICON_SMALL, ICONINFO, MB_ICONERROR,
        MB_ICONINFORMATION, MB_OK, MSG, MessageBoxW, PostQuitMessage, RegisterClassW, SW_SHOW,
        SendMessageW, SetForegroundWindow, SetWindowTextW, ShowWindow, TranslateMessage,
        WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT, WM_SETICON,
        WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };
    use windows::core::{Interface, PCWSTR, PWSTR};

    const APP_NAME: &str = "EdgeTap";
    const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
    const PUBLISHER: &str = "EdgeTap Contributors";
    const REPO_URL: &str = "https://github.com/prinsladani7/edgetap";

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\EdgeTap";
    const UNINSTALL_PARENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    const RUN_VALUE: &str = "EdgeTap";

    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const BST_CHECKED: usize = 1;
    const STM_SETIMAGE: u32 = 0x0172;
    const IMAGE_ICON: usize = 1;
    const SS_ICON: u32 = 0x0000_0003;

    const ID_BTN_BROWSE: usize = 4001;
    const ID_BTN_INSTALL: usize = 4002;
    const ID_BTN_CANCEL: usize = 4003;
    const ID_BTN_UNINSTALL: usize = 4010;

    #[derive(Clone)]
    pub struct InstallOptions {
        pub source_dir: PathBuf,
        pub install_dir: PathBuf,
        pub desktop_shortcut: bool,
        pub start_menu_shortcut: bool,
        pub autostart: bool,
        pub register_app: bool,
        pub launch_after: bool,
        /// Optional override for testing shortcut creation without touching the user's real Desktop.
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

    /// Guard so uninstall can never delete a drive root, Windows dir, or arbitrary unrelated folder.
    pub fn is_safe_uninstall_dir(path: &Path) -> bool {
        if !path.is_absolute() {
            return false;
        }
        let s = path.to_string_lossy().to_ascii_lowercase();
        let trimmed = s.trim_end_matches(['\\', '/']);
        if trimmed.len() < 10 {
            return false;
        }
        if !trimmed.contains("edgetap") {
            return false;
        }
        if path.join("edgetap.exe").is_file() || path.join("Uninstall.exe").is_file() {
            return true;
        }
        false
    }

    fn stop_running_edgetap() {
        let _ = Command::new("taskkill.exe")
            .args(["/F", "/IM", "edgetap.exe"])
            .status();
        std::thread::sleep(std::time::Duration::from_millis(300));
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
                .map_err(|e| format!("Failed to create shortcut folder: {e}"))?;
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
                    .map_err(|e| format!("SetPath failed: {e}"))?;
                link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
                    .map_err(|e| format!("SetWorkingDirectory failed: {e}"))?;
                link.SetDescription(PCWSTR(desc_w.as_ptr()))
                    .map_err(|e| format!("SetDescription failed: {e}"))?;
                link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0)
                    .map_err(|e| format!("SetIconLocation failed: {e}"))?;
                let persist: IPersistFile = link
                    .cast()
                    .map_err(|e| format!("QueryInterface(IPersistFile) failed: {e}"))?;
                persist
                    .Save(PCWSTR(lnk_w.as_ptr()), true)
                    .map_err(|e| format!("IPersistFile::Save failed: {e}"))?;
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
            .map_err(|e| format!("RegSetValueExW({name}) failed: {e}"))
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
            .map_err(|e| format!("RegSetValueExW({name}) failed: {e}"))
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
        .map_err(|e| format!("RegOpenKeyExW(Run) failed: {e}"))?;

        let res = if enable {
            set_reg_sz(hkey, RUN_VALUE, &format!("\"{}\"", exe_path.display()))
        } else {
            let vw = wide(RUN_VALUE);
            let r = unsafe { RegDeleteValueW(hkey, PCWSTR(vw.as_ptr())) };
            if r.is_ok() || r.0 == 2 {
                Ok(())
            } else {
                Err(format!("RegDeleteValueW(Run) failed: {r:?}"))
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
        .map_err(|e| format!("RegCreateKeyExW(Uninstall) failed: {e}"))?;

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
                &format!("\"{}\" --uninstall --silent", uninstall_exe.display()),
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
    }

    pub fn perform_install(opts: &InstallOptions) -> Result<String, String> {
        let src_exe = opts.source_dir.join("edgetap.exe");
        if !src_exe.is_file() {
            return Err(format!(
                "Could not find edgetap.exe next to Setup.exe ({}).\n\nPlease extract the entire ZIP archive before running Setup.exe.",
                opts.source_dir.display()
            ));
        }

        // Stop any running instance so upgrades can replace binaries cleanly.
        stop_running_edgetap();

        fs::create_dir_all(&opts.install_dir)
            .map_err(|e| format!("Failed to create install folder: {e}"))?;

        let mut total_bytes: u64 = 0;
        let files = [
            "edgetap.exe",
            "ptp_probe.exe",
            "default.toml",
            "README.md",
            "LICENSE",
            "THIRD_PARTY_NOTICES.md",
            "checksums.txt",
        ];
        for fname in files {
            let from = opts.source_dir.join(fname);
            if from.is_file() {
                let to = opts.install_dir.join(fname);
                let copied = fs::copy(&from, &to)
                    .map_err(|e| format!("Failed to copy {fname} to {}: {e}", to.display()))?;
                total_bytes = total_bytes.saturating_add(copied);
            }
        }

        // Copy Setup.exe itself as Uninstall.exe so Installed Apps has a native uninstaller.
        let current_exe =
            std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let uninstall_exe = opts.install_dir.join("Uninstall.exe");
        if current_exe != uninstall_exe {
            let copied = fs::copy(&current_exe, &uninstall_exe)
                .map_err(|e| format!("Failed to copy Uninstall.exe: {e}"))?;
            total_bytes = total_bytes.saturating_add(copied);
        }

        // Copy docs/ if present in extracted package.
        let src_docs = opts.source_dir.join("docs");
        if src_docs.is_dir() {
            let dst_docs = opts.install_dir.join("docs");
            let _ = fs::create_dir_all(&dst_docs);
            if let Ok(entries) = fs::read_dir(&src_docs) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_file() {
                        if let Some(name) = p.file_name() {
                            if let Ok(n) = fs::copy(&p, dst_docs.join(name)) {
                                total_bytes = total_bytes.saturating_add(n);
                            }
                        }
                    }
                }
            }
        }

        // Write procedural EdgeTap icon for shortcuts & Installed Apps.
        let icon_path = opts.install_dir.join("edgetap.ico");
        let ico_bytes = build_ico_bytes();
        fs::write(&icon_path, &ico_bytes)
            .map_err(|e| format!("Failed to write edgetap.ico: {e}"))?;
        total_bytes = total_bytes.saturating_add(ico_bytes.len() as u64);

        let installed_exe = opts.install_dir.join("edgetap.exe");
        let mut summary = Vec::new();
        summary.push(format!("Installed to: {}", opts.install_dir.display()));

        if opts.desktop_shortcut {
            if let Some(desk) = desktop_dir(opts.desktop_dir_override.as_deref()) {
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
        }

        if opts.start_menu_shortcut {
            if let Some(progs) = start_menu_programs_dir(opts.programs_dir_override.as_deref()) {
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
        }

        if opts.autostart {
            set_autostart(true, &installed_exe)?;
            summary.push("Autostart enabled (HKCU\\...\\Run\\EdgeTap)".to_string());
        } else {
            let _ = set_autostart(false, &installed_exe);
        }

        if opts.register_app {
            let size_kb = (total_bytes / 1024).max(1).min(u32::MAX as u64) as u32;
            register_installed_app(&opts.install_dir, &icon_path, &uninstall_exe, size_kb)?;
            summary.push("Registered in Windows Installed Apps".to_string());
        }

        if opts.launch_after {
            let _ = Command::new(&installed_exe)
                .current_dir(&opts.install_dir)
                .spawn();
            summary.push("Launched EdgeTap".to_string());
        }

        Ok(summary.join("\r\n"))
    }

    pub fn perform_uninstall(opts: &UninstallOptions) -> Result<String, String> {
        stop_running_edgetap();
        let _ = set_autostart(false, &opts.install_dir.join("edgetap.exe"));
        unregister_installed_app();

        if let Some(desk) = desktop_dir(opts.desktop_dir_override.as_deref()) {
            let _ = fs::remove_file(desk.join("EdgeTap.lnk"));
        }
        if let Some(progs) = start_menu_programs_dir(opts.programs_dir_override.as_deref()) {
            let _ = fs::remove_dir_all(progs.join("EdgeTap"));
        }

        if opts.delete_settings {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let data_dir = PathBuf::from(local).join("EdgeTap");
                if data_dir.is_dir() {
                    let _ = fs::remove_dir_all(&data_dir);
                }
            }
        }

        if is_safe_uninstall_dir(&opts.install_dir) {
            if opts.self_delete {
                // Schedule deferred removal after Uninstall.exe exits (single-quoted PS escaping).
                let escaped = opts.install_dir.to_string_lossy().replace('\'', "''");
                let script = format!(
                    "Start-Sleep -Milliseconds 700; if (Test-Path -LiteralPath '{escaped}') {{ Remove-Item -LiteralPath '{escaped}' -Recurse -Force -ErrorAction SilentlyContinue }}"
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
                    .spawn();
            } else {
                let _ = fs::remove_dir_all(&opts.install_dir);
            }
        }

        Ok("EdgeTap has been uninstalled cleanly.".to_string())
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

    #[allow(clippy::too_many_arguments)]
    fn make_ctrl(
        parent: HWND,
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
        let title = wide("Choose folder to install EdgeTap:");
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
        let _ = unsafe { MessageBoxW(Some(owner), PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), flags) };
    }

    struct SetupUi {
        source_dir: PathBuf,
        ed_dir: HWND,
        chk_desktop: HWND,
        chk_start_menu: HWND,
        chk_autostart: HWND,
        chk_apps_list: HWND,
        chk_launch: HWND,
        status: HWND,
        btn_install: HWND,
    }

    struct UninstallUi {
        install_dir: PathBuf,
        chk_delete_settings: HWND,
    }

    thread_local! {
        static SETUP_UI: std::cell::RefCell<Option<SetupUi>> = const { std::cell::RefCell::new(None) };
        static UNINSTALL_UI: std::cell::RefCell<Option<UninstallUi>> = const { std::cell::RefCell::new(None) };
    }

    fn setup_class_name() -> &'static [u16] {
        static N: OnceLock<Vec<u16>> = OnceLock::new();
        N.get_or_init(|| "EdgeTapSetupWizard\0".encode_utf16().collect())
    }

    fn uninstall_class_name() -> &'static [u16] {
        static N: OnceLock<Vec<u16>> = OnceLock::new();
        N.get_or_init(|| "EdgeTapUninstallWizard\0".encode_utf16().collect())
    }

    unsafe extern "system" fn setup_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                match id {
                    ID_BTN_BROWSE => {
                        if let Some(chosen) = browse_folder(hwnd) {
                            SETUP_UI.with(|c| {
                                if let Some(ui) = c.borrow().as_ref() {
                                    let w = wide(&chosen.to_string_lossy());
                                    let _ =
                                        unsafe { SetWindowTextW(ui.ed_dir, PCWSTR(w.as_ptr())) };
                                }
                            });
                        }
                    }
                    ID_BTN_INSTALL => {
                        let opts = SETUP_UI.with(|c| {
                            c.borrow().as_ref().map(|ui| InstallOptions {
                                source_dir: ui.source_dir.clone(),
                                install_dir: PathBuf::from(get_text(ui.ed_dir).trim()),
                                desktop_shortcut: is_checked(ui.chk_desktop),
                                start_menu_shortcut: is_checked(ui.chk_start_menu),
                                autostart: is_checked(ui.chk_autostart),
                                register_app: is_checked(ui.chk_apps_list),
                                launch_after: is_checked(ui.chk_launch),
                                desktop_dir_override: None,
                                programs_dir_override: None,
                            })
                        });
                        if let Some(opts) = opts {
                            if opts.install_dir.as_os_str().is_empty() {
                                msg_box(
                                    hwnd,
                                    "EdgeTap Setup",
                                    "Please choose an install folder.",
                                    true,
                                );
                                return LRESULT(0);
                            }
                            SETUP_UI.with(|c| {
                                if let Some(ui) = c.borrow().as_ref() {
                                    let s = wide("Installing EdgeTap...");
                                    let _ =
                                        unsafe { SetWindowTextW(ui.status, PCWSTR(s.as_ptr())) };
                                    let _ = unsafe {
                                        windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                                            ui.btn_install,
                                            false,
                                        )
                                    };
                                }
                            });
                            match perform_install(&opts) {
                                Ok(summary) => {
                                    msg_box(
                                        hwnd,
                                        "EdgeTap Setup Complete",
                                        &format!(
                                            "EdgeTap v{APP_VERSION} installed successfully!\r\n\r\n{summary}"
                                        ),
                                        false,
                                    );
                                    let _ = unsafe { DestroyWindow(hwnd) };
                                }
                                Err(e) => {
                                    SETUP_UI.with(|c| {
                                        if let Some(ui) = c.borrow().as_ref() {
                                            let s = wide("Setup failed. Review error message.");
                                            let _ = unsafe {
                                                SetWindowTextW(ui.status, PCWSTR(s.as_ptr()))
                                            };
                                            let _ = unsafe {
                                                windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                                                    ui.btn_install,
                                                    true,
                                                )
                                            };
                                        }
                                    });
                                    msg_box(hwnd, "EdgeTap Setup Error", &e, true);
                                }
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

    unsafe extern "system" fn uninstall_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                match id {
                    ID_BTN_UNINSTALL => {
                        let opts = UNINSTALL_UI.with(|c| {
                            c.borrow().as_ref().map(|ui| UninstallOptions {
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

    pub fn run_setup_gui(source_dir: PathBuf) -> Result<(), String> {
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

        let title = wide(&format!("EdgeTap v{APP_VERSION} Setup"));
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cname,
                PCWSTR(title.as_ptr()),
                WS_CAPTION | WS_SYSMENU,
                260,
                160,
                500,
                405,
                None,
                None,
                Some(hinst.into()),
                None,
            )
        }
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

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

        let f_title = create_font(-20, FW_SEMIBOLD.0 as i32);
        let f_bold = create_font(-14, FW_SEMIBOLD.0 as i32);
        let f_reg = create_font(-14, FW_NORMAL.0 as i32);
        let base = (WS_CHILD | WS_VISIBLE).0;

        let pic = make_ctrl(hwnd, "STATIC", "", base | SS_ICON, 20, 18, 32, 32, 0, f_reg);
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
            "STATIC",
            &format!("Install EdgeTap v{APP_VERSION}"),
            base,
            64,
            16,
            400,
            26,
            0,
            f_title,
        );
        make_ctrl(
            hwnd,
            "STATIC",
            "Native Windows 11 touchpad edge & corner gesture utility (no admin required).",
            base,
            64,
            42,
            410,
            20,
            0,
            f_reg,
        );

        make_ctrl(
            hwnd,
            "STATIC",
            "Install location:",
            base,
            20,
            80,
            160,
            20,
            0,
            f_bold,
        );
        let ed_dir = make_ctrl(
            hwnd,
            "EDIT",
            &default_install_dir().to_string_lossy(),
            base | WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
            20,
            102,
            356,
            25,
            0,
            f_reg,
        );
        make_ctrl(
            hwnd,
            "BUTTON",
            "Browse...",
            base | WS_TABSTOP.0,
            384,
            101,
            82,
            27,
            ID_BTN_BROWSE,
            f_reg,
        );

        make_ctrl(
            hwnd,
            "STATIC",
            "Setup options:",
            base,
            20,
            142,
            200,
            20,
            0,
            f_bold,
        );
        let chk_desktop = make_ctrl(
            hwnd,
            "BUTTON",
            "Create Desktop shortcut",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            24,
            168,
            420,
            22,
            0,
            f_reg,
        );
        let chk_start_menu = make_ctrl(
            hwnd,
            "BUTTON",
            "Create Start Menu shortcut (shows in Windows Apps search)",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            24,
            194,
            440,
            22,
            0,
            f_reg,
        );
        let chk_apps_list = make_ctrl(
            hwnd,
            "BUTTON",
            "Register in Windows Installed Apps (Add/Remove Programs)",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            24,
            220,
            440,
            22,
            0,
            f_reg,
        );
        let chk_autostart = make_ctrl(
            hwnd,
            "BUTTON",
            "Start EdgeTap automatically when I sign in to Windows",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            24,
            246,
            440,
            22,
            0,
            f_reg,
        );
        let chk_launch = make_ctrl(
            hwnd,
            "BUTTON",
            "Launch EdgeTap immediately after setup finishes",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            24,
            272,
            440,
            22,
            0,
            f_reg,
        );

        set_checked(chk_desktop, true);
        set_checked(chk_start_menu, true);
        set_checked(chk_apps_list, true);
        set_checked(chk_autostart, false);
        set_checked(chk_launch, true);

        let status = make_ctrl(
            hwnd,
            "STATIC",
            "Ready to install. Existing settings in %LOCALAPPDATA%\\EdgeTap are preserved.",
            base,
            20,
            306,
            450,
            20,
            0,
            f_reg,
        );

        let btn_install = make_ctrl(
            hwnd,
            "BUTTON",
            "Install",
            base | WS_TABSTOP.0,
            276,
            332,
            94,
            28,
            ID_BTN_INSTALL,
            f_bold,
        );
        make_ctrl(
            hwnd,
            "BUTTON",
            "Cancel",
            base | WS_TABSTOP.0,
            378,
            332,
            88,
            28,
            ID_BTN_CANCEL,
            f_reg,
        );

        SETUP_UI.with(|c| {
            *c.borrow_mut() = Some(SetupUi {
                source_dir,
                ed_dir,
                chk_desktop,
                chk_start_menu,
                chk_autostart,
                chk_apps_list,
                chk_launch,
                status,
                btn_install,
            });
        });

        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        let _ = unsafe { SetForegroundWindow(hwnd) };

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            let _ = unsafe { TranslateMessage(&msg) };
            unsafe { DispatchMessageW(&msg) };
        }

        SETUP_UI.with(|c| *c.borrow_mut() = None);
        if !icon.is_invalid() {
            let _ = unsafe { DestroyIcon(icon) };
        }
        let _ = unsafe { DeleteObject(HGDIOBJ(f_title.0)) };
        let _ = unsafe { DeleteObject(HGDIOBJ(f_bold.0)) };
        let _ = unsafe { DeleteObject(HGDIOBJ(f_reg.0)) };
        Ok(())
    }

    pub fn run_uninstall_gui(install_dir: PathBuf) -> Result<(), String> {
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

        let title = wide("Uninstall EdgeTap");
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cname,
                PCWSTR(title.as_ptr()),
                WS_CAPTION | WS_SYSMENU,
                300,
                220,
                440,
                215,
                None,
                None,
                Some(hinst.into()),
                None,
            )
        }
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        let f_bold = create_font(-16, FW_SEMIBOLD.0 as i32);
        let f_reg = create_font(-14, FW_NORMAL.0 as i32);
        let base = (WS_CHILD | WS_VISIBLE).0;

        make_ctrl(
            hwnd,
            "STATIC",
            "Uninstall EdgeTap",
            base,
            20,
            18,
            380,
            24,
            0,
            f_bold,
        );
        make_ctrl(
            hwnd,
            "STATIC",
            &format!(
                "Removes binaries, shortcuts, autostart, and Installed Apps entry from:\r\n{}",
                install_dir.display()
            ),
            base,
            20,
            48,
            395,
            38,
            0,
            f_reg,
        );
        let chk_delete_settings = make_ctrl(
            hwnd,
            "BUTTON",
            "Also delete saved settings and logs (%LOCALAPPDATA%\\EdgeTap)",
            base | WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            20,
            96,
            395,
            22,
            0,
            f_reg,
        );
        make_ctrl(
            hwnd,
            "BUTTON",
            "Uninstall",
            base | WS_TABSTOP.0,
            224,
            134,
            96,
            28,
            ID_BTN_UNINSTALL,
            f_bold,
        );
        make_ctrl(
            hwnd,
            "BUTTON",
            "Cancel",
            base | WS_TABSTOP.0,
            328,
            134,
            88,
            28,
            ID_BTN_CANCEL,
            f_reg,
        );

        UNINSTALL_UI.with(|c| {
            *c.borrow_mut() = Some(UninstallUi {
                install_dir,
                chk_delete_settings,
            });
        });

        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        let _ = unsafe { SetForegroundWindow(hwnd) };

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            let _ = unsafe { TranslateMessage(&msg) };
            unsafe { DispatchMessageW(&msg) };
        }

        UNINSTALL_UI.with(|c| *c.borrow_mut() = None);
        if !icon.is_invalid() {
            let _ = unsafe { DestroyIcon(icon) };
        }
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
            args.windows(2)
                .find(|w| w[0] == f)
                .map(|w| PathBuf::from(&w[1]))
        };

        let uninstall_mode = invoked_as_uninstaller || has_flag("--uninstall");
        let silent = has_flag("--silent");

        if uninstall_mode {
            let install_dir = flag_val("--install-dir").unwrap_or_else(|| {
                if invoked_as_uninstaller {
                    exe_dir.clone()
                } else {
                    default_install_dir()
                }
            });
            if silent {
                let opts = UninstallOptions {
                    install_dir,
                    delete_settings: has_flag("--delete-settings"),
                    desktop_dir_override: flag_val("--desktop-dir"),
                    programs_dir_override: flag_val("--programs-dir"),
                    self_delete: invoked_as_uninstaller && !has_flag("--no-self-delete"),
                };
                if let Err(e) = perform_uninstall(&opts) {
                    eprintln!("Uninstall failed: {e}");
                    std::process::exit(1);
                }
                return;
            }
            if let Err(e) = run_uninstall_gui(install_dir) {
                msg_box(HWND::default(), "EdgeTap Uninstall Error", &e, true);
                std::process::exit(1);
            }
            return;
        }

        if silent {
            let opts = InstallOptions {
                source_dir: flag_val("--source-dir").unwrap_or(exe_dir),
                install_dir: flag_val("--install-dir").unwrap_or_else(default_install_dir),
                desktop_shortcut: !has_flag("--no-desktop-shortcut"),
                start_menu_shortcut: !has_flag("--no-start-menu"),
                autostart: has_flag("--autostart"),
                register_app: !has_flag("--no-register-app"),
                launch_after: has_flag("--launch"),
                desktop_dir_override: flag_val("--desktop-dir"),
                programs_dir_override: flag_val("--programs-dir"),
            };
            if let Err(e) = perform_install(&opts) {
                eprintln!("Install failed: {e}");
                std::process::exit(1);
            }
            return;
        }

        if let Err(e) = run_setup_gui(exe_dir) {
            msg_box(HWND::default(), "EdgeTap Setup Error", &e, true);
            std::process::exit(1);
        }
    }
}

#[cfg(windows)]
fn main() {
    win_setup::entry();
}
