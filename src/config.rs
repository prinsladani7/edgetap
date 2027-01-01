use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::events::{Corner, ShapeKind, TapCount};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub const MIN_ZONE_RATIO: f32 = 0.03;
pub const MAX_ZONE_RATIO: f32 = 0.35;
pub const MIN_CORNER_RATIO: f32 = 0.06;
pub const MAX_CORNER_RATIO: f32 = 0.35;
pub const MAX_UPDATE_HZ: u32 = 30;
pub const MAX_PERCENT_PER_PAD_RATIO: f32 = 400.0;
pub const MAX_TAP_DURATION_MS: u64 = 1000;
pub const MIN_TAP_DURATION_MS: u64 = 50;
pub const MAX_TAP_INTERVAL_MS: u64 = 1200;
pub const MIN_TAP_INTERVAL_MS: u64 = 100;
pub const MAX_ACTION_DEBOUNCE_MS: u64 = 5000;

/// Shell executables forbidden as direct `launch_app` targets to avoid arbitrary shell execution.
const FORBIDDEN_SHELL_EXES: &[&str] = &[
    "cmd",
    "cmd.exe",
    "powershell",
    "powershell.exe",
    "powershell_ise",
    "powershell_ise.exe",
    "pwsh",
    "pwsh.exe",
    "wscript",
    "wscript.exe",
    "cscript",
    "cscript.exe",
    "mshta",
    "mshta.exe",
    "bash",
    "bash.exe",
    "sh",
    "sh.exe",
];

/// Named hotkey presets allowed in EdgeTap (avoids arbitrary key injection).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HotkeyPreset {
    #[serde(rename = "Win+Shift+S")]
    WinShiftS,
    #[serde(rename = "Ctrl+Shift+Esc")]
    CtrlShiftEsc,
    #[serde(rename = "Win+D")]
    WinD,
    #[serde(rename = "Win+E")]
    WinE,
    #[serde(rename = "Alt+Tab")]
    AltTab,
    #[serde(rename = "VolumeMute")]
    VolumeMute,
    #[serde(rename = "MediaPlayPause")]
    MediaPlayPause,
    #[serde(rename = "MediaNext")]
    MediaNext,
    #[serde(rename = "MediaPrev")]
    MediaPrev,
    #[serde(rename = "MediaStop")]
    MediaStop,
    #[serde(rename = "Win+Tab")]
    TaskView,
    #[serde(rename = "Win+V")]
    ClipboardHistory,
    #[serde(rename = "Win+.")]
    EmojiPicker,
    #[serde(rename = "Ctrl+Shift+Tab")]
    PrevTab,
    #[serde(rename = "Ctrl+Tab")]
    NextTab,
    #[serde(rename = "Ctrl+W")]
    CloseTab,
    #[serde(rename = "Ctrl+Shift+T")]
    ReopenTab,
    #[serde(rename = "Ctrl+Win+Left")]
    PrevDesktop,
    #[serde(rename = "Ctrl+Win+Right")]
    NextDesktop,
    #[serde(rename = "Ctrl+Plus")]
    ZoomIn,
    #[serde(rename = "Ctrl+Minus")]
    ZoomOut,
}

impl HotkeyPreset {
    pub const ALL: [Self; 21] = [
        Self::WinShiftS,
        Self::CtrlShiftEsc,
        Self::WinD,
        Self::WinE,
        Self::AltTab,
        Self::VolumeMute,
        Self::MediaPlayPause,
        Self::MediaNext,
        Self::MediaPrev,
        Self::MediaStop,
        Self::TaskView,
        Self::ClipboardHistory,
        Self::EmojiPicker,
        Self::PrevTab,
        Self::NextTab,
        Self::CloseTab,
        Self::ReopenTab,
        Self::PrevDesktop,
        Self::NextDesktop,
        Self::ZoomIn,
        Self::ZoomOut,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::WinShiftS => "Win+Shift+S",
            Self::CtrlShiftEsc => "Ctrl+Shift+Esc",
            Self::WinD => "Win+D",
            Self::WinE => "Win+E",
            Self::AltTab => "Alt+Tab",
            Self::VolumeMute => "VolumeMute",
            Self::MediaPlayPause => "MediaPlayPause",
            Self::MediaNext => "MediaNext",
            Self::MediaPrev => "MediaPrev",
            Self::MediaStop => "MediaStop",
            Self::TaskView => "Win+Tab",
            Self::ClipboardHistory => "Win+V",
            Self::EmojiPicker => "Win+.",
            Self::PrevTab => "Ctrl+Shift+Tab",
            Self::NextTab => "Ctrl+Tab",
            Self::CloseTab => "Ctrl+W",
            Self::ReopenTab => "Ctrl+Shift+T",
            Self::PrevDesktop => "Ctrl+Win+Left",
            Self::NextDesktop => "Ctrl+Win+Right",
            Self::ZoomIn => "Ctrl+Plus",
            Self::ZoomOut => "Ctrl+Minus",
        }
    }
}

/// Optional modifier key that must be held to activate EdgeTap touchpad navigation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivationModifier {
    /// No modifier required — edge slides and corner taps are always active.
    None,
    /// Hold either Alt key to use EdgeTap navigation (default).
    #[default]
    Alt,
    /// Hold either Ctrl key to use EdgeTap navigation.
    Ctrl,
    /// Hold either Shift key to use EdgeTap navigation.
    Shift,
}

impl ActivationModifier {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None (Always Active)",
            Self::Alt => "Hold Alt",
            Self::Ctrl => "Hold Ctrl",
            Self::Shift => "Hold Shift",
        }
    }
}

/// Optional global pause/resume hotkey preset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PauseHotkey {
    #[default]
    #[serde(rename = "none")]
    None,
    #[serde(rename = "Ctrl+Alt+P")]
    CtrlAltP,
    #[serde(rename = "Ctrl+Alt+Shift+E")]
    CtrlAltShiftE,
}

/// Requested input adapter mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    /// Prefer verified Precision Touchpad input; never silently pretend screen edges are touchpad edges.
    #[default]
    PtpPreferred,
    /// Use only passive Raw Input Precision Touchpad (`0x0D/0x05`, `RIDEV_INPUTSINK`).
    PtpRawInput,
    /// Use only `RegisterTouchpadCapableWindow` + `WM_POINTER` (`GetPointerTouchpadInfo`).
    PtpWmPointer,
    /// Explicit display-screen edge fallback via `WH_MOUSE_LL` (`ScreenPixels`).
    ScreenEdgeFallback,
    /// Capture completely disabled.
    Disabled,
}

impl InputMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::PtpPreferred => "PTP Preferred",
            Self::PtpRawInput => "PTP RawInput (0x0D/0x05)",
            Self::PtpWmPointer => "PTP WM_POINTER (scoped)",
            Self::ScreenEdgeFallback => "Screen-Edge Fallback (display edges)",
            Self::Disabled => "Disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    #[default]
    Right,
    Bottom,
    Left,
    Top,
}

/// Customizable slide action for optional Left and Top touchpad edges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeAction {
    #[default]
    None,
    Volume,
    Brightness,
    ScrollVertical,
    ScrollHorizontal,
    TabSwitch,
    MediaSeek,
}

impl EdgeAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Disabled",
            Self::Volume => "Volume",
            Self::Brightness => "Brightness",
            Self::ScrollVertical => "Scroll (Vertical)",
            Self::ScrollHorizontal => "Scroll (Horizontal)",
            Self::TabSwitch => "Switch Tabs",
            Self::MediaSeek => "Media Seek",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrightnessBackendKind {
    #[default]
    WmiInternalFirst,
    Disabled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionConfig {
    #[default]
    None,
    ToggleMute,
    ToggleMicMute,
    MediaPlayPause,
    LockScreen,
    LaunchApp {
        exe: String,
        #[serde(default)]
        args: Vec<String>,
    },
    OpenUrl {
        url: String,
    },
    RunHotkey {
        preset: HotkeyPreset,
    },
}

impl ActionConfig {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    pub fn summary(&self) -> String {
        match self {
            Self::None => "none".to_string(),
            Self::ToggleMute => "toggle_mute".to_string(),
            Self::ToggleMicMute => "toggle_mic_mute".to_string(),
            Self::MediaPlayPause => "media_play_pause".to_string(),
            Self::LockScreen => "lock_screen".to_string(),
            Self::LaunchApp { exe, .. } => format!("launch_app({exe})"),
            Self::OpenUrl { url } => format!("open_url({url})"),
            Self::RunHotkey { preset } => format!("run_hotkey({})", preset.name()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSection {
    pub start_enabled: bool,
    pub start_with_windows: bool,
    pub show_notifications: bool,
    pub show_osd: bool,
    pub use_system_osd: bool,
    pub enable_logging: bool,
    pub check_updates: bool,
    pub last_update_check_unix: u64,
    pub activation_modifier: ActivationModifier,
    pub pause_in_fullscreen: bool,
    pub excluded_apps: Vec<String>,
    pub input_mode: InputMode,
    pub allow_screen_edge_auto_fallback: bool,
    pub pause_hotkey: PauseHotkey,
}

impl Default for AppSection {
    fn default() -> Self {
        Self {
            start_enabled: true,
            start_with_windows: false,
            show_notifications: true,
            show_osd: true,
            use_system_osd: true,
            enable_logging: true,
            check_updates: true,
            last_update_check_unix: 0,
            activation_modifier: ActivationModifier::Alt,
            pause_in_fullscreen: false,
            excluded_apps: Vec::new(),
            input_mode: InputMode::PtpPreferred,
            allow_screen_edge_auto_fallback: false,
            pause_hotkey: PauseHotkey::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtraEdgesSection {
    pub left_action: EdgeAction,
    pub top_action: EdgeAction,
    pub bottom_action: EdgeAction,
    pub left_invert: bool,
    pub top_invert: bool,
    pub bottom_invert: bool,
    pub step_ratio: f32,
}

impl Default for ExtraEdgesSection {
    fn default() -> Self {
        Self {
            left_action: EdgeAction::None,
            top_action: EdgeAction::None,
            bottom_action: EdgeAction::MediaSeek,
            left_invert: false,
            top_invert: false,
            bottom_invert: false,
            step_ratio: 0.06,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZonesSection {
    pub right_edge_ratio: f32,
    pub bottom_edge_ratio: f32,
    pub left_edge_ratio: f32,
    pub top_edge_ratio: f32,
    pub corner_width_ratio: f32,
    pub corner_height_ratio: f32,
}

impl Default for ZonesSection {
    fn default() -> Self {
        Self {
            right_edge_ratio: 0.12,
            bottom_edge_ratio: 0.12,
            left_edge_ratio: 0.12,
            top_edge_ratio: 0.12,
            corner_width_ratio: 0.18,
            corner_height_ratio: 0.18,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeSection {
    pub enabled: bool,
    pub edge: Edge,
    pub axis: Axis,
    pub up_increases: bool,
    pub percent_per_pad_ratio: f32,
    pub minimum_percent: u8,
    pub maximum_percent: u8,
    pub update_hz: u32,
}

impl Default for VolumeSection {
    fn default() -> Self {
        Self {
            enabled: true,
            edge: Edge::Right,
            axis: Axis::Vertical,
            up_increases: true,
            percent_per_pad_ratio: 66.0,
            minimum_percent: 0,
            maximum_percent: 100,
            update_hz: 12,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrightnessSection {
    pub enabled: bool,
    pub edge: Edge,
    pub axis: Axis,
    pub right_increases: bool,
    pub percent_per_pad_ratio: f32,
    pub minimum_percent: u8,
    pub maximum_percent: u8,
    pub update_hz: u32,
    pub backend: BrightnessBackendKind,
    pub allow_dxva2_external: bool,
}

impl Default for BrightnessSection {
    fn default() -> Self {
        Self {
            enabled: true,
            edge: Edge::Left,
            axis: Axis::Vertical,
            right_increases: true,
            percent_per_pad_ratio: 66.0,
            minimum_percent: 0,
            maximum_percent: 100,
            update_hz: 8,
            backend: BrightnessBackendKind::WmiInternalFirst,
            allow_dxva2_external: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecognitionSection {
    pub drag_deadzone_ratio: f32,
    pub tap_max_duration_ms: u64,
    pub tap_interval_ms: u64,
    pub tap_max_drift_ratio: f32,
    pub corner_action_exact_count: bool,
    pub cancel_on_contact_count_change: bool,
    pub require_confident_contacts: bool,
    pub action_debounce_ms: u64,
    pub allowed_url_schemes: Vec<String>,
}

impl Default for RecognitionSection {
    fn default() -> Self {
        Self {
            drag_deadzone_ratio: 0.03,
            tap_max_duration_ms: 250,
            tap_interval_ms: 350,
            tap_max_drift_ratio: 0.04,
            corner_action_exact_count: true,
            cancel_on_contact_count_change: true,
            require_confident_contacts: true,
            action_debounce_ms: 250,
            allowed_url_schemes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CornerActions {
    pub double: ActionConfig,
    pub triple: ActionConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionsSection {
    pub top_left: CornerActions,
    pub top_right: CornerActions,
    pub bottom_left: CornerActions,
    pub bottom_right: CornerActions,
}

impl Default for ActionsSection {
    fn default() -> Self {
        Self {
            top_left: CornerActions {
                double: ActionConfig::ToggleMute,
                triple: ActionConfig::LaunchApp {
                    exe: "notepad.exe".to_string(),
                    args: Vec::new(),
                },
            },
            top_right: CornerActions {
                double: ActionConfig::MediaPlayPause,
                triple: ActionConfig::None,
            },
            bottom_left: CornerActions {
                double: ActionConfig::LaunchApp {
                    exe: "calc.exe".to_string(),
                    args: Vec::new(),
                },
                triple: ActionConfig::None,
            },
            bottom_right: CornerActions {
                double: ActionConfig::None,
                triple: ActionConfig::None,
            },
        }
    }
}

impl ActionsSection {
    pub fn get(&self, corner: Corner, tap_count: TapCount) -> &ActionConfig {
        let c = match corner {
            Corner::TopLeft => &self.top_left,
            Corner::TopRight => &self.top_right,
            Corner::BottomLeft => &self.bottom_left,
            Corner::BottomRight => &self.bottom_right,
        };
        match tap_count {
            TapCount::Double => &c.double,
            TapCount::Triple => &c.triple,
        }
    }

    pub fn set(&mut self, corner: Corner, tap_count: TapCount, action: ActionConfig) {
        let c = match corner {
            Corner::TopLeft => &mut self.top_left,
            Corner::TopRight => &mut self.top_right,
            Corner::BottomLeft => &mut self.bottom_left,
            Corner::BottomRight => &mut self.bottom_right,
        };
        match tap_count {
            TapCount::Double => c.double = action,
            TapCount::Triple => c.triple = action,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapeActions {
    pub circle: ActionConfig,
    pub square: ActionConfig,
    pub triangle: ActionConfig,
    pub z: ActionConfig,
    pub w: ActionConfig,
    pub n: ActionConfig,
    pub m: ActionConfig,
    pub v: ActionConfig,
    pub u: ActionConfig,
    pub s: ActionConfig,
}

impl ShapeActions {
    pub fn get(&self, shape: ShapeKind) -> &ActionConfig {
        match shape {
            ShapeKind::Circle => &self.circle,
            ShapeKind::Square => &self.square,
            ShapeKind::Triangle => &self.triangle,
            ShapeKind::Z => &self.z,
            ShapeKind::W => &self.w,
            ShapeKind::N => &self.n,
            ShapeKind::M => &self.m,
            ShapeKind::V => &self.v,
            ShapeKind::U => &self.u,
            ShapeKind::S => &self.s,
        }
    }

    pub fn set(&mut self, shape: ShapeKind, action: ActionConfig) {
        match shape {
            ShapeKind::Circle => self.circle = action,
            ShapeKind::Square => self.square = action,
            ShapeKind::Triangle => self.triangle = action,
            ShapeKind::Z => self.z = action,
            ShapeKind::W => self.w = action,
            ShapeKind::N => self.n = action,
            ShapeKind::M => self.m = action,
            ShapeKind::V => self.v = action,
            ShapeKind::U => self.u = action,
            ShapeKind::S => self.s = action,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapesSection {
    pub enabled: bool,
    pub min_size_ratio: f32,
    pub min_confidence: f32,
    pub actions: ShapeActions,
}

impl Default for ShapesSection {
    fn default() -> Self {
        Self {
            enabled: true,
            min_size_ratio: 0.18,
            min_confidence: 0.72,
            actions: ShapeActions::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EdgeTapConfig {
    pub schema_version: u32,
    pub app: AppSection,
    pub zones: ZonesSection,
    pub extra_edges: ExtraEdgesSection,
    pub volume: VolumeSection,
    pub brightness: BrightnessSection,
    pub recognition: RecognitionSection,
    pub actions: ActionsSection,
    pub shapes: ShapesSection,
}

impl Default for EdgeTapConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            app: AppSection::default(),
            zones: ZonesSection::default(),
            extra_edges: ExtraEdgesSection::default(),
            volume: VolumeSection::default(),
            brightness: BrightnessSection::default(),
            recognition: RecognitionSection::default(),
            actions: ActionsSection::default(),
            shapes: ShapesSection::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub key: String,
    pub message: String,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to parse TOML configuration: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("failed to serialize TOML configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("configuration I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("configuration path rejected for safety: {0}")]
    UnsafePath(String),
    #[error("unsupported schema_version {found}; expected <= {max_supported}")]
    UnsupportedSchemaVersion { found: u32, max_supported: u32 },
    #[error("configuration validation failed with {} issue(s)", .0.len())]
    Validation(Vec<ValidationIssue>),
}

/// Result of loading config from disk, preserving exact diagnostics even when falling back.
#[derive(Debug, Clone)]
pub struct ConfigLoadReport {
    pub config: EdgeTapConfig,
    pub path: PathBuf,
    pub created_default: bool,
    pub used_fallback_defaults: bool,
    pub issues: Vec<ValidationIssue>,
}

impl EdgeTapConfig {
    /// Parse and strictly validate a TOML string. Rejects invalid values with exact keys.
    pub fn from_toml_strict(input: &str) -> Result<Self, ConfigError> {
        let mut cfg: Self = toml::from_str(input)?;
        if cfg.schema_version == 0 {
            // Migrate legacy unversioned config cleanly to v1.
            cfg.schema_version = CURRENT_SCHEMA_VERSION;
        } else if cfg.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(ConfigError::UnsupportedSchemaVersion {
                found: cfg.schema_version,
                max_supported: CURRENT_SCHEMA_VERSION,
            });
        }
        let issues = cfg.validate();
        if !issues.is_empty() {
            return Err(ConfigError::Validation(issues));
        }
        Ok(cfg)
    }

    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Validate every field and return exact offending keys.
    pub fn validate(&self) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();

        check_ratio(
            &mut issues,
            "zones.right_edge_ratio",
            self.zones.right_edge_ratio,
            MIN_ZONE_RATIO,
            MAX_ZONE_RATIO,
        );
        check_ratio(
            &mut issues,
            "zones.bottom_edge_ratio",
            self.zones.bottom_edge_ratio,
            MIN_ZONE_RATIO,
            MAX_ZONE_RATIO,
        );
        check_ratio(
            &mut issues,
            "zones.left_edge_ratio",
            self.zones.left_edge_ratio,
            MIN_ZONE_RATIO,
            MAX_ZONE_RATIO,
        );
        check_ratio(
            &mut issues,
            "zones.top_edge_ratio",
            self.zones.top_edge_ratio,
            MIN_ZONE_RATIO,
            MAX_ZONE_RATIO,
        );
        check_ratio(
            &mut issues,
            "extra_edges.step_ratio",
            self.extra_edges.step_ratio,
            0.02,
            0.25,
        );
        check_ratio(
            &mut issues,
            "zones.corner_width_ratio",
            self.zones.corner_width_ratio,
            MIN_CORNER_RATIO,
            MAX_CORNER_RATIO,
        );
        check_ratio(
            &mut issues,
            "zones.corner_height_ratio",
            self.zones.corner_height_ratio,
            MIN_CORNER_RATIO,
            MAX_CORNER_RATIO,
        );

        if self.zones.corner_width_ratio * 2.0 >= 0.90 {
            issues.push(ValidationIssue {
                key: "zones.corner_width_ratio".to_string(),
                message: "left and right corners overlap (2 * corner_width_ratio must be < 0.90)"
                    .to_string(),
            });
        }
        if self.zones.corner_height_ratio * 2.0 >= 0.90 {
            issues.push(ValidationIssue {
                key: "zones.corner_height_ratio".to_string(),
                message: "top and bottom corners overlap (2 * corner_height_ratio must be < 0.90)"
                    .to_string(),
            });
        }

        // Volume validation
        if !self.volume.percent_per_pad_ratio.is_finite()
            || self.volume.percent_per_pad_ratio <= 0.0
            || self.volume.percent_per_pad_ratio > MAX_PERCENT_PER_PAD_RATIO
        {
            issues.push(ValidationIssue {
                key: "volume.percent_per_pad_ratio".to_string(),
                message: format!("must be finite and in (0.0, {MAX_PERCENT_PER_PAD_RATIO}]"),
            });
        }
        if self.volume.maximum_percent > 100
            || self.volume.minimum_percent >= self.volume.maximum_percent
        {
            issues.push(ValidationIssue {
                key: "volume.minimum_percent/maximum_percent".to_string(),
                message: "must satisfy 0 <= minimum_percent < maximum_percent <= 100".to_string(),
            });
        }
        if self.volume.update_hz == 0 || self.volume.update_hz > MAX_UPDATE_HZ {
            issues.push(ValidationIssue {
                key: "volume.update_hz".to_string(),
                message: format!("must be in 1..={MAX_UPDATE_HZ}"),
            });
        }

        // Brightness validation
        if !self.brightness.percent_per_pad_ratio.is_finite()
            || self.brightness.percent_per_pad_ratio <= 0.0
            || self.brightness.percent_per_pad_ratio > MAX_PERCENT_PER_PAD_RATIO
        {
            issues.push(ValidationIssue {
                key: "brightness.percent_per_pad_ratio".to_string(),
                message: format!("must be finite and in (0.0, {MAX_PERCENT_PER_PAD_RATIO}]"),
            });
        }
        if self.brightness.maximum_percent > 100
            || self.brightness.minimum_percent >= self.brightness.maximum_percent
        {
            issues.push(ValidationIssue {
                key: "brightness.minimum_percent/maximum_percent".to_string(),
                message: "must satisfy 0 <= minimum_percent < maximum_percent <= 100".to_string(),
            });
        }
        if self.brightness.update_hz == 0 || self.brightness.update_hz > MAX_UPDATE_HZ {
            issues.push(ValidationIssue {
                key: "brightness.update_hz".to_string(),
                message: format!("must be in 1..={MAX_UPDATE_HZ}"),
            });
        }
        if self.volume.enabled
            && self.brightness.enabled
            && self.volume.edge == self.brightness.edge
        {
            issues.push(ValidationIssue {
                key: "brightness.edge".to_string(),
                message: "cannot assign volume and brightness to the same edge strip".to_string(),
            });
        }

        // Recognition validation
        check_ratio(
            &mut issues,
            "recognition.drag_deadzone_ratio",
            self.recognition.drag_deadzone_ratio,
            0.005,
            0.20,
        );
        if !(MIN_TAP_DURATION_MS..=MAX_TAP_DURATION_MS)
            .contains(&self.recognition.tap_max_duration_ms)
        {
            issues.push(ValidationIssue {
                key: "recognition.tap_max_duration_ms".to_string(),
                message: format!("must be in {MIN_TAP_DURATION_MS}..={MAX_TAP_DURATION_MS}"),
            });
        }
        if !(MIN_TAP_INTERVAL_MS..=MAX_TAP_INTERVAL_MS).contains(&self.recognition.tap_interval_ms)
        {
            issues.push(ValidationIssue {
                key: "recognition.tap_interval_ms".to_string(),
                message: format!("must be in {MIN_TAP_INTERVAL_MS}..={MAX_TAP_INTERVAL_MS}"),
            });
        }
        check_ratio(
            &mut issues,
            "recognition.tap_max_drift_ratio",
            self.recognition.tap_max_drift_ratio,
            0.002,
            0.15,
        );
        if self.recognition.action_debounce_ms > MAX_ACTION_DEBOUNCE_MS {
            issues.push(ValidationIssue {
                key: "recognition.action_debounce_ms".to_string(),
                message: format!("must be <= {MAX_ACTION_DEBOUNCE_MS}"),
            });
        }

        let extra_schemes = normalized_url_schemes(&self.recognition.allowed_url_schemes);
        for scheme in &self.recognition.allowed_url_schemes {
            if !is_valid_scheme_token(scheme) {
                issues.push(ValidationIssue {
                    key: "recognition.allowed_url_schemes".to_string(),
                    message: format!("invalid URL scheme token '{scheme}'"),
                });
            }
        }
        for app in &self.app.excluded_apps {
            if app.trim().is_empty() || app.chars().any(|c| c.is_control()) {
                issues.push(ValidationIssue {
                    key: "app.excluded_apps".to_string(),
                    message: format!("invalid executable name entry '{app}'"),
                });
            }
        }

        // Validate every corner action
        for corner in Corner::ALL {
            for tap_count in [TapCount::Double, TapCount::Triple] {
                let key = format!(
                    "actions.{}.{}",
                    corner.label(),
                    match tap_count {
                        TapCount::Double => "double",
                        TapCount::Triple => "triple",
                    }
                );
                validate_action(
                    &mut issues,
                    &key,
                    self.actions.get(corner, tap_count),
                    &extra_schemes,
                );
            }
        }

        // Validate shape gesture settings and every bound shape action
        if !self.shapes.min_size_ratio.is_finite()
            || !(0.10..=0.60).contains(&self.shapes.min_size_ratio)
        {
            issues.push(ValidationIssue {
                key: "shapes.min_size_ratio".to_string(),
                message: "must be between 0.10 and 0.60".to_string(),
            });
        }
        if !self.shapes.min_confidence.is_finite()
            || !(0.50..=0.95).contains(&self.shapes.min_confidence)
        {
            issues.push(ValidationIssue {
                key: "shapes.min_confidence".to_string(),
                message: "must be between 0.50 and 0.95".to_string(),
            });
        }
        for shape in ShapeKind::ALL {
            let key = format!("shapes.actions.{}", shape.label());
            validate_action(
                &mut issues,
                &key,
                self.shapes.actions.get(shape),
                &extra_schemes,
            );
        }

        issues
    }

    /// Return the default configuration directory: `%LOCALAPPDATA%\EdgeTap`.
    pub fn default_config_dir() -> PathBuf {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            PathBuf::from(local_app_data).join("EdgeTap")
        } else {
            PathBuf::from("EdgeTap")
        }
    }

    pub fn default_config_path() -> PathBuf {
        Self::default_config_dir().join("config.toml")
    }

    /// Load config from `path`, creating `default.toml` content if missing.
    /// If the file is invalid, preserves the user's file untouched and falls back safely
    /// to defaults while returning the exact validation/parse issues.
    pub fn load_or_create(path: &Path) -> ConfigLoadReport {
        if let Err(err) = ensure_not_reparse_point(path) {
            return ConfigLoadReport {
                config: Self::default(),
                path: path.to_path_buf(),
                created_default: false,
                used_fallback_defaults: true,
                issues: vec![ValidationIssue {
                    key: "config.path".to_string(),
                    message: err.to_string(),
                }],
            };
        }

        if !path.exists() {
            let cfg = Self::default();
            let mut issues = Vec::new();
            let created = match save_config_atomic(path, &cfg) {
                Ok(()) => true,
                Err(err) => {
                    issues.push(ValidationIssue {
                        key: "config.save".to_string(),
                        message: err.to_string(),
                    });
                    false
                }
            };
            return ConfigLoadReport {
                config: cfg,
                path: path.to_path_buf(),
                created_default: created,
                used_fallback_defaults: false,
                issues,
            };
        }

        match fs::read_to_string(path) {
            Ok(raw) => match Self::from_toml_strict(&raw) {
                Ok(cfg) => ConfigLoadReport {
                    config: cfg,
                    path: path.to_path_buf(),
                    created_default: false,
                    used_fallback_defaults: false,
                    issues: Vec::new(),
                },
                Err(ConfigError::Validation(issues)) => ConfigLoadReport {
                    config: Self::default(),
                    path: path.to_path_buf(),
                    created_default: false,
                    used_fallback_defaults: true,
                    issues,
                },
                Err(err) => ConfigLoadReport {
                    config: Self::default(),
                    path: path.to_path_buf(),
                    created_default: false,
                    used_fallback_defaults: true,
                    issues: vec![ValidationIssue {
                        key: "config.toml".to_string(),
                        message: err.to_string(),
                    }],
                },
            },
            Err(err) => ConfigLoadReport {
                config: Self::default(),
                path: path.to_path_buf(),
                created_default: false,
                used_fallback_defaults: true,
                issues: vec![ValidationIssue {
                    key: "config.io".to_string(),
                    message: err.to_string(),
                }],
            },
        }
    }
}

/// Prefix used for Windows Start Menu / Microsoft Store (MSIX/UWP) apps in `shell:AppsFolder`.
pub const APPS_FOLDER_PREFIX: &str = "shell:AppsFolder\\";

/// Extract the AppUserModelID if `exe` refers to a `shell:AppsFolder\<AppID>` target.
pub fn strip_apps_folder_prefix(exe: &str) -> Option<&str> {
    let trimmed = exe.trim();
    let head = trimmed.get(..APPS_FOLDER_PREFIX.len())?;
    if head.eq_ignore_ascii_case(APPS_FOLDER_PREFIX) {
        Some(&trimmed[APPS_FOLDER_PREFIX.len()..])
    } else {
        None
    }
}

/// Validate an executable path or `shell:AppsFolder\<AppID>` + argument array without allowing shell command strings.
pub fn validate_launch_target(exe: &str, args: &[String]) -> Result<(), String> {
    let trimmed = exe.trim();
    if trimmed.is_empty() {
        return Err("executable path cannot be empty".to_string());
    }
    if trimmed.contains('\0') || trimmed.contains('\r') || trimmed.contains('\n') {
        return Err("executable path contains control characters".to_string());
    }
    if trimmed.contains('|') || trimmed.contains('&') || trimmed.contains(';') {
        return Err(
            "executable path must not contain shell command chaining characters".to_string(),
        );
    }

    if let Some(app_id) = strip_apps_folder_prefix(trimmed) {
        let id = app_id.trim();
        if id.is_empty() {
            return Err("AppsFolder app ID cannot be empty".to_string());
        }
        if id.contains("..")
            || id
                .chars()
                .any(|c| matches!(c, '"' | '\'' | '<' | '>' | '*' | '?'))
        {
            return Err("AppsFolder app ID contains disallowed characters".to_string());
        }
        let leaf = id
            .rsplit(['\\', '!'])
            .next()
            .unwrap_or(id)
            .trim_end_matches(['.', ' '])
            .to_ascii_lowercase();
        if FORBIDDEN_SHELL_EXES.contains(&leaf.as_str()) {
            return Err(format!(
                "direct shell/script host '{leaf}' is disallowed by EdgeTap action policy"
            ));
        }
        for ext in [
            ".bat", ".cmd", ".ps1", ".vbs", ".js", ".hta", ".jse", ".wsf", ".msc", ".url", ".txt",
            ".html", ".htm", ".ini", ".chm", ".pdf",
        ] {
            if leaf.ends_with(ext) {
                return Err(format!(
                    "non-app target '{leaf}' ({ext}) is disallowed in AppsFolder launch policy"
                ));
            }
        }
        for (idx, arg) in args.iter().enumerate() {
            if arg.contains('\0') {
                return Err(format!("args[{idx}] contains a NUL byte"));
            }
        }
        return Ok(());
    }

    // Strip trailing dots and spaces because Windows normalizes e.g. `cmd.exe.` -> `cmd.exe`.
    let file_name = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed)
        .trim_end_matches(['.', ' '])
        .to_ascii_lowercase();

    if FORBIDDEN_SHELL_EXES.contains(&file_name.as_str()) {
        return Err(format!(
            "direct shell/script host '{file_name}' is disallowed by EdgeTap action policy"
        ));
    }

    // Reject script extensions that implicitly invoke shell interpreters.
    for ext in [
        ".bat", ".cmd", ".ps1", ".vbs", ".js", ".hta", ".jse", ".wsf",
    ] {
        if file_name.ends_with(ext) {
            return Err(format!(
                "script target '{file_name}' ({ext}) is disallowed; specify a compiled executable"
            ));
        }
    }

    for (idx, arg) in args.iter().enumerate() {
        if arg.contains('\0') {
            return Err(format!("args[{idx}] contains a NUL byte"));
        }
    }

    Ok(())
}

/// Everyday built-in Windows apps offered at the top of the Corner app picker.
pub const BUILT_IN_APPS: [(&str, &str); 5] = [
    ("Calculator", "calc.exe"),
    ("Notepad", "notepad.exe"),
    ("Paint", "mspaint.exe"),
    ("File Explorer", "explorer.exe"),
    ("Task Manager", "Taskmgr.exe"),
];

/// Turn a user-typed website like `youtube.com` into `https://youtube.com` while leaving
/// explicit schemes (including disallowed ones like `javascript:` or `file:`) untouched so
/// `validate_url_target` still enforces the strict allowlist.
pub fn normalize_website_input(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        return trimmed.to_string();
    }
    if let Some((left, right)) = trimmed.split_once(':') {
        let is_host_port = !right.is_empty()
            && right.chars().next().is_some_and(|c| c.is_ascii_digit())
            && (left.contains('.') || left.eq_ignore_ascii_case("localhost"));
        if is_host_port && !trimmed.chars().any(char::is_whitespace) {
            return format!("https://{trimmed}");
        }
        return trimmed.to_string();
    }
    if !trimmed.chars().any(char::is_whitespace) && trimmed.contains('.') {
        return format!("https://{trimmed}");
    }
    trimmed.to_string()
}

/// Format an executable path or name as a short, friendly label (e.g. `Google Chrome`, `Notepad`).
pub fn friendly_app_label(exe: &str, known_apps: &[(String, String)]) -> String {
    let trimmed = exe.trim();
    if trimmed.is_empty() {
        return "No app chosen".to_string();
    }
    if let Some((name, _)) = known_apps
        .iter()
        .find(|(_, k_exe)| k_exe.eq_ignore_ascii_case(trimmed))
    {
        return name.clone();
    }
    if let Some(app_id) = strip_apps_folder_prefix(trimmed) {
        let id = app_id.trim();
        if let Some((pkg, entry)) = id.split_once('!') {
            if !entry.eq_ignore_ascii_case("app") && !entry.is_empty() {
                return entry.to_string();
            }
            let base = pkg.split('_').next().unwrap_or(pkg);
            let seg = base.rsplit('.').next().unwrap_or(base);
            let clean = seg.strip_prefix("Windows").unwrap_or(seg);
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
        if !id.contains('\\') && !id.is_empty() {
            return id.rsplit('.').next().unwrap_or(id).to_string();
        }
    }
    let file_name = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed);
    if let Some((name, _)) = BUILT_IN_APPS
        .iter()
        .find(|(_, b_exe)| b_exe.eq_ignore_ascii_case(file_name))
    {
        return (*name).to_string();
    }
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .trim();
    if stem.is_empty() {
        return trimmed.to_string();
    }
    if stem
        .chars()
        .all(|c| !c.is_ascii_alphabetic() || c.is_ascii_lowercase())
    {
        let mut chars = stem.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
        }
    }
    stem.to_string()
}

/// Validate a URL against `http`, `https`, and any configured extra scheme allowlist.
pub fn validate_url_target(url: &str, extra_schemes: &BTreeSet<String>) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("URL contains whitespace or control characters".to_string());
    }
    let Some((raw_scheme, rest)) = trimmed.split_once(':') else {
        return Err("URL is missing a scheme (expected http:// or https://)".to_string());
    };
    let scheme = raw_scheme.to_ascii_lowercase();
    if !is_valid_scheme_token(&scheme) {
        return Err(format!("invalid URL scheme '{raw_scheme}'"));
    }
    let allowed = scheme == "http" || scheme == "https" || extra_schemes.contains(&scheme);
    if !allowed {
        return Err(format!(
            "URL scheme '{scheme}' is not allowlisted (allowed: http, https{})",
            if extra_schemes.is_empty() {
                String::new()
            } else {
                format!(
                    ", {}",
                    extra_schemes.iter().cloned().collect::<Vec<_>>().join(", ")
                )
            }
        ));
    }
    if (scheme == "http" || scheme == "https") && !rest.starts_with("//") {
        return Err("http/https URL must start with '://'".to_string());
    }
    if scheme == "http" || scheme == "https" {
        let authority = rest[2..].split(['/', '?', '#']).next().unwrap_or("").trim();
        if authority.is_empty() {
            return Err("http/https URL must contain a host".to_string());
        }
    }
    Ok(trimmed.to_string())
}

pub fn normalized_url_schemes(extra: &[String]) -> BTreeSet<String> {
    extra
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| is_valid_scheme_token(s))
        .collect()
}

fn is_valid_scheme_token(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn validate_action(
    issues: &mut Vec<ValidationIssue>,
    key: &str,
    action: &ActionConfig,
    extra_schemes: &BTreeSet<String>,
) {
    match action {
        ActionConfig::None
        | ActionConfig::ToggleMute
        | ActionConfig::ToggleMicMute
        | ActionConfig::MediaPlayPause
        | ActionConfig::LockScreen
        | ActionConfig::RunHotkey { .. } => {}
        ActionConfig::LaunchApp { exe, args } => {
            if let Err(msg) = validate_launch_target(exe, args) {
                issues.push(ValidationIssue {
                    key: key.to_string(),
                    message: msg,
                });
            }
        }
        ActionConfig::OpenUrl { url } => {
            if let Err(msg) = validate_url_target(url, extra_schemes) {
                issues.push(ValidationIssue {
                    key: key.to_string(),
                    message: msg,
                });
            }
        }
    }
}

fn check_ratio(issues: &mut Vec<ValidationIssue>, key: &str, value: f32, min: f32, max: f32) {
    if !value.is_finite() || value < min || value > max {
        issues.push(ValidationIssue {
            key: key.to_string(),
            message: format!("must be finite and in [{min:.3}, {max:.3}], got {value}"),
        });
    }
}

/// Atomically write config: write temp file, flush & sync, keep `.bak` backup, replace target.
pub fn save_config_atomic(path: &Path, config: &EdgeTapConfig) -> Result<(), ConfigError> {
    let issues = config.validate();
    if !issues.is_empty() {
        return Err(ConfigError::Validation(issues));
    }

    ensure_not_reparse_point(path)?;
    let raw_parent = path
        .parent()
        .ok_or_else(|| ConfigError::UnsafePath("config path has no parent directory".into()))?;
    let parent = if raw_parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        raw_parent
    };
    ensure_not_reparse_point(parent)?;
    fs::create_dir_all(parent)?;
    ensure_not_reparse_point(parent)?;

    let body = config.to_toml_string()?;
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.toml");
    let tmp_path = parent.join(format!("{file_name}.{}.tmp", std::process::id()));
    let bak_path = parent.join(format!("{file_name}.bak"));

    ensure_not_reparse_point(&tmp_path)?;
    ensure_not_reparse_point(&bak_path)?;

    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
    }

    if path.exists() {
        let _ = fs::copy(path, &bak_path);
    }

    // Replace existing target safely on Windows via remove+rename fallback if needed.
    #[cfg(windows)]
    let rename_res = replace_file_windows(&tmp_path, path);
    #[cfg(not(windows))]
    let rename_res = fs::rename(&tmp_path, path);
    if let Err(e) = rename_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(ConfigError::Io(e));
    }

    Ok(())
}

#[cfg(windows)]
fn replace_file_windows(tmp: &Path, dst: &Path) -> Result<(), std::io::Error> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    use windows::core::PCWSTR;

    let tmp_w: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both buffers are NUL-terminated UTF-16 strings valid for the call duration.
    let res = unsafe {
        MoveFileExW(
            PCWSTR(tmp_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    res.map_err(|e| std::io::Error::from_raw_os_error(e.code().0))
}

/// Guard against following symlinks / NTFS reparse points for config/log paths.
pub fn ensure_not_reparse_point(path: &Path) -> Result<(), ConfigError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(ConfigError::UnsafePath(format!(
                    "'{}' is a symlink",
                    path.display()
                )));
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(ConfigError::UnsafePath(format!(
                        "'{}' is an NTFS reparse point",
                        path.display()
                    )));
                }
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(ConfigError::Io(err)),
    }
}
