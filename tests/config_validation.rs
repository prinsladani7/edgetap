use edgetap::config::{ConfigError, EdgeTapConfig, save_config_atomic};

#[test]
fn default_toml_file_parses_strictly_with_zero_issues() {
    let raw = std::fs::read_to_string("config/default.toml").expect("config/default.toml exists");
    let cfg = EdgeTapConfig::from_toml_strict(&raw).expect("default.toml must be valid");
    assert!(cfg.validate().is_empty());
    assert_eq!(cfg.schema_version, 1);
}

#[test]
fn g12_rejects_nan_negative_too_large_and_unknown_action() {
    let mut cfg = EdgeTapConfig::default();
    cfg.zones.right_edge_ratio = f32::NAN;
    assert!(
        cfg.validate()
            .iter()
            .any(|i| i.key == "zones.right_edge_ratio")
    );

    let mut cfg = EdgeTapConfig::default();
    cfg.zones.bottom_edge_ratio = -0.1;
    assert!(
        cfg.validate()
            .iter()
            .any(|i| i.key == "zones.bottom_edge_ratio")
    );

    let mut cfg = EdgeTapConfig::default();
    cfg.zones.corner_width_ratio = 0.50;
    assert!(
        cfg.validate()
            .iter()
            .any(|i| i.key == "zones.corner_width_ratio")
    );

    let mut cfg = EdgeTapConfig::default();
    cfg.volume.update_hz = 1000;
    assert!(cfg.validate().iter().any(|i| i.key == "volume.update_hz"));

    let bad_action_toml = r#"
schema_version = 1
[actions.top_left.double]
type = "run_shell_string"
command = "whoami"
"#;
    assert!(matches!(
        EdgeTapConfig::from_toml_strict(bad_action_toml),
        Err(ConfigError::Parse(_))
    ));
}

#[test]
fn atomic_save_and_reload_roundtrip_creates_backup() {
    let dir = std::env::temp_dir().join(format!("edgetap_cfg_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("config.toml");

    let mut cfg = EdgeTapConfig::default();
    save_config_atomic(&path, &cfg).expect("first save");
    assert!(path.exists());

    cfg.volume.update_hz = 15;
    save_config_atomic(&path, &cfg).expect("second save");
    assert!(dir.join("config.toml.bak").exists());

    let loaded = EdgeTapConfig::load_or_create(&path);
    assert!(!loaded.used_fallback_defaults);
    assert_eq!(loaded.config.volume.update_hz, 15);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_file_falls_back_safely_without_overwriting_user_file() {
    let dir = std::env::temp_dir().join(format!("edgetap_cfg_bad_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    let raw = "schema_version = 1\n[zones]\nright_edge_ratio = 0.99\n";
    std::fs::write(&path, raw).unwrap();

    let report = EdgeTapConfig::load_or_create(&path);
    assert!(report.used_fallback_defaults);
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.key == "zones.right_edge_ratio")
    );
    // User file must remain intact so user can inspect/fix it.
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v051_config_parses_with_new_v060_defaults_and_validates_new_actions() {
    let legacy = r#"
schema_version = 1
[app]
input_mode = "ptp_preferred"
[zones]
right_edge_ratio = 0.14
[actions.top_left.double]
type = "toggle_mic_mute"
[actions.top_right.triple]
type = "lock_screen"
[actions.bottom_right.double]
type = "run_hotkey"
preset = "Win+Tab"
"#;
    let cfg = EdgeTapConfig::from_toml_strict(legacy).expect("legacy config stays valid");
    assert!(cfg.app.show_osd);
    assert!(!cfg.app.pause_in_fullscreen);
    assert_eq!(cfg.zones.top_edge_ratio, 0.12);
    assert_eq!(cfg.extra_edges.step_ratio, 0.06);

    let mut bad = EdgeTapConfig::default();
    bad.extra_edges.step_ratio = 0.90;
    assert!(
        bad.validate()
            .iter()
            .any(|i| i.key == "extra_edges.step_ratio")
    );

    let mut bad_ex = EdgeTapConfig::default();
    bad_ex.app.excluded_apps = vec!["game.exe\n".to_string()];
    assert!(
        bad_ex
            .validate()
            .iter()
            .any(|i| i.key == "app.excluded_apps")
    );
}

#[test]
fn activation_modifier_and_system_osd_defaults_and_parsing() {
    use edgetap::config::ActivationModifier;
    let def = EdgeTapConfig::default();
    assert_eq!(def.app.activation_modifier, ActivationModifier::Alt);
    assert!(def.app.use_system_osd);

    for (raw, expected) in [
        ("alt", ActivationModifier::Alt),
        ("ctrl", ActivationModifier::Ctrl),
        ("shift", ActivationModifier::Shift),
        ("none", ActivationModifier::None),
    ] {
        let toml = format!(
            "schema_version = 1\n[app]\nactivation_modifier = \"{raw}\"\nuse_system_osd = false\n"
        );
        let parsed = EdgeTapConfig::from_toml_strict(&toml).expect("valid activation_modifier");
        assert_eq!(parsed.app.activation_modifier, expected);
        assert!(!parsed.app.use_system_osd);
    }

    // Legacy configs missing new fields default cleanly to Hold Alt + system slider bar.
    let legacy = "schema_version = 1\n[app]\ninput_mode = \"ptp_preferred\"\n";
    let parsed_legacy = EdgeTapConfig::from_toml_strict(legacy).expect("legacy config valid");
    assert_eq!(
        parsed_legacy.app.activation_modifier,
        ActivationModifier::Alt
    );
    assert!(parsed_legacy.app.use_system_osd);
}
