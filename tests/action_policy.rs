use std::collections::BTreeSet;

use edgetap::config::{
    friendly_app_label, normalize_website_input, validate_launch_target, validate_url_target,
};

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
    assert!(validate_url_target("https:///", &empty).is_err());
    assert!(validate_url_target("https://?x=1", &empty).is_err());
    assert!(validate_url_target("https://#frag", &empty).is_err());
    assert!(validate_url_target("javascript:alert(1)", &empty).is_err());
    assert!(validate_url_target("file:///C:/Windows/win.ini", &empty).is_err());
    assert!(validate_url_target("ms-settings:devices-touchpad", &empty).is_err());

    let mut extra = BTreeSet::new();
    extra.insert("ms-settings".to_string());
    assert!(validate_url_target("ms-settings:devices-touchpad", &extra).is_ok());
}

#[test]
fn normalizes_bare_domains_without_bypassing_scheme_allowlist() {
    let empty = BTreeSet::new();
    assert_eq!(
        normalize_website_input("youtube.com"),
        "https://youtube.com"
    );
    assert_eq!(
        normalize_website_input("  www.github.com/org/repo  "),
        "https://www.github.com/org/repo"
    );
    assert_eq!(
        normalize_website_input("localhost:8080"),
        "https://localhost:8080"
    );
    assert_eq!(
        normalize_website_input("http://example.com"),
        "http://example.com"
    );
    assert_eq!(normalize_website_input(""), "");
    assert_eq!(
        normalize_website_input("javascript:alert(1)"),
        "javascript:alert(1)"
    );
    assert!(validate_url_target(&normalize_website_input("youtube.com"), &empty).is_ok());
    assert!(validate_url_target(&normalize_website_input("javascript:alert(1)"), &empty).is_err());
    assert!(validate_url_target(&normalize_website_input("file:///C:/a"), &empty).is_err());
    assert!(validate_url_target(&normalize_website_input("not a url"), &empty).is_err());
}

#[test]
fn formats_friendly_app_labels() {
    let known = vec![(
        "Google Chrome".to_string(),
        r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
    )];
    assert_eq!(
        friendly_app_label(
            r"c:\program files\google\chrome\application\chrome.exe",
            &known
        ),
        "Google Chrome"
    );
    assert_eq!(friendly_app_label("notepad.exe", &known), "Notepad");
    assert_eq!(friendly_app_label("calc.exe", &[]), "Calculator");
    assert_eq!(friendly_app_label(r"D:\Apps\mytool.exe", &[]), "Mytool");
    assert_eq!(friendly_app_label(r"D:\Apps\MyEditor.exe", &[]), "MyEditor");
    assert_eq!(friendly_app_label("", &[]), "No app chosen");
    assert_eq!(
        friendly_app_label(
            r"shell:AppsFolder\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            &[]
        ),
        "Spotify"
    );
    assert_eq!(
        friendly_app_label(
            r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            &[]
        ),
        "Calculator"
    );
}

#[test]
fn validates_apps_folder_targets_safely() {
    assert!(
        validate_launch_target(
            r"shell:AppsFolder\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            &[]
        )
        .is_ok()
    );
    assert!(validate_launch_target(r"shell:AppsFolder\Brave", &[]).is_ok());
    assert!(
        validate_launch_target(
            r"shell:AppsFolder\{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe",
            &[]
        )
        .is_err()
    );
    assert!(validate_launch_target(r"shell:AppsFolder\", &[]).is_err());
    assert!(validate_launch_target(r"shell:AppsFolder\..\evil.exe", &[]).is_err());
    assert!(validate_launch_target(r"shell:AppsFolder\foo.url", &[]).is_err());
    assert!(validate_launch_target(r"shell:AppsFolder\bad&calc.exe", &[]).is_err());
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
