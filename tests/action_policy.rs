use std::collections::BTreeSet;

use edgetap::config::{validate_launch_target, validate_url_target};

#[test]
fn rejects_shell_interpreters_scripts_and_chaining() {
    assert!(validate_launch_target("cmd.exe", &["/c".into(), "echo hi".into()]).is_err());
    assert!(validate_launch_target("cmd.exe.", &[]).is_err());
    assert!(validate_launch_target("powershell.exe ", &[]).is_err());
    assert!(validate_launch_target("powershell_ise.exe", &[]).is_err());
    assert!(validate_launch_target("C:\\Windows\\System32\\powershell.exe", &[]).is_err());
    assert!(validate_launch_target("pwsh.exe", &[]).is_err());
    assert!(validate_launch_target("script.bat", &[]).is_err());
    assert!(validate_launch_target("script.bat.", &[]).is_err());
    assert!(validate_launch_target("evil.ps1", &[]).is_err());
    assert!(validate_launch_target("notepad.exe & calc.exe", &[]).is_err());
    assert!(validate_launch_target("notepad.exe\0bad", &[]).is_err());
    assert!(validate_launch_target("notepad.exe", &["ok.txt\0bad".into()]).is_err());
    assert!(validate_launch_target("", &[]).is_err());
}

#[test]
fn allows_safe_explicit_executables() {
    assert!(validate_launch_target("notepad.exe", &[]).is_ok());
    assert!(validate_launch_target("calc.exe", &[]).is_ok());
    assert!(validate_launch_target("C:\\Windows\\System32\\Taskmgr.exe", &[]).is_ok());
}

#[test]
fn enforces_url_scheme_allowlist() {
    let empty = BTreeSet::new();
    assert!(validate_url_target("https://learn.microsoft.com/", &empty).is_ok());
    assert!(validate_url_target("http://localhost:8080/status", &empty).is_ok());
    assert!(validate_url_target("javascript:alert(1)", &empty).is_err());
    assert!(validate_url_target("file:///C:/Windows/win.ini", &empty).is_err());
    assert!(validate_url_target("ms-settings:devices-touchpad", &empty).is_err());

    let mut extra = BTreeSet::new();
    extra.insert("ms-settings".to_string());
    assert!(validate_url_target("ms-settings:devices-touchpad", &extra).is_ok());
}

#[cfg(windows)]
#[test]
fn brightness_level_snapping_respects_panel_levels() {
    use edgetap::actions::brightness::snap_to_supported_level;
    let coarse = [0, 10, 25, 50, 75, 100];
    assert_eq!(snap_to_supported_level(0, &coarse), 0);
    assert_eq!(snap_to_supported_level(22, &coarse), 25);
    assert_eq!(snap_to_supported_level(88, &coarse), 100);
    assert_eq!(snap_to_supported_level(255, &coarse), 100);
    assert_eq!(snap_to_supported_level(42, &[]), 42);
}
