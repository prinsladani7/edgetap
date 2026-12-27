use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Explicit coordinate space carried with every input sample.
/// Screen pixels MUST NEVER be relabeled as physical touchpad coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CoordinateSpace {
    /// Physical touchpad coordinates normalized to `0.0..=1.0` (`x=0` left, `x=1` right, `y=0` top, `y=1` bottom).
    TouchpadNormalized,
    /// Physical touchpad coordinates in millimeters plus reported device rectangle.
    TouchpadPhysical,
    /// Display screen coordinates in pixels (used ONLY by the screen-edge fallback adapter).
    ScreenPixels,
}

impl CoordinateSpace {
    pub fn is_touchpad(self) -> bool {
        matches!(self, Self::TouchpadNormalized | Self::TouchpadPhysical)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TouchpadNormalized => "Touchpad surface (normalized 0..1)",
            Self::TouchpadPhysical => "Touchpad surface (physical mm)",
            Self::ScreenPixels => "Display screen pixels (fallback only)",
        }
    }
}

/// Origin adapter that produced an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputSource {
    /// Passive Win32 Raw Input HID (`UsagePage 0x0D`, `Usage 0x05`, `RIDEV_INPUTSINK`).
    RawInputPtp,
    /// Opt-in Win32 `RegisterTouchpadCapableWindow` + `WM_POINTER` + `GetPointerTouchpadInfo`.
    WmPointerPtp,
    /// Global `WH_MOUSE_LL` hook observing display cursor coordinates only.
    MouseHookScreenEdge,
    /// Deterministic synthetic event used in unit/integration tests.
    Synthetic,
}

impl InputSource {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::RawInputPtp => "Touchpad Surface (RawInput PTP 0x0D/0x05)",
            Self::WmPointerPtp => "Touchpad Scoped (WM_POINTER)",
            Self::MouseHookScreenEdge => "Screen-Edge Fallback (WH_MOUSE_LL, display edges)",
            Self::Synthetic => "Synthetic Test Adapter",
        }
    }
}

/// Phase of a contact or pointer lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContactPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// Reported physical rectangle of a touchpad digitizer (in millimeters).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysicalRect {
    pub width_mm: f32,
    pub height_mm: f32,
}

impl PhysicalRect {
    pub fn is_valid(self) -> bool {
        self.width_mm.is_finite()
            && self.height_mm.is_finite()
            && self.width_mm > 0.0
            && self.height_mm > 0.0
    }
}

/// Normalized contact sample emitted by input adapters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactSample {
    pub source: InputSource,
    pub device_id: Option<String>,
    pub contact_id: u32,
    pub x: f32,
    pub y: f32,
    pub coordinate_space: CoordinateSpace,
    pub device_rect: Option<PhysicalRect>,
    pub contact_count: u8,
    /// True when the Precision Touchpad firmware reports confident finger contact
    /// (false for suspected palm contacts). Always true when the source lacks this flag.
    pub confidence: bool,
    /// True when the physical clickpad button is pressed.
    pub button_pressed: bool,
    pub phase: ContactPhase,
    pub timestamp_ms: u64,
}

impl ContactSample {
    /// Validate coordinate integrity without silently fabricating values.
    pub fn validate(&self) -> Result<(), EventError> {
        if !self.x.is_finite() || !self.y.is_finite() {
            return Err(EventError::NonFiniteCoordinate {
                x: self.x,
                y: self.y,
            });
        }

        // Reject source/coordinate mismatches so screen coordinates can never masquerade as touchpad.
        if self.source == InputSource::MouseHookScreenEdge
            && self.coordinate_space != CoordinateSpace::ScreenPixels
        {
            return Err(EventError::MismatchedCoordinateSpace {
                input_source: self.source,
                space: self.coordinate_space,
            });
        }
        if matches!(
            self.source,
            InputSource::RawInputPtp | InputSource::WmPointerPtp
        ) && !self.coordinate_space.is_touchpad()
        {
            return Err(EventError::MismatchedCoordinateSpace {
                input_source: self.source,
                space: self.coordinate_space,
            });
        }

        match self.coordinate_space {
            CoordinateSpace::TouchpadNormalized => {
                if !(0.0..=1.0).contains(&self.x) || !(0.0..=1.0).contains(&self.y) {
                    return Err(EventError::OutOfNormalizedRange {
                        x: self.x,
                        y: self.y,
                    });
                }
            }
            CoordinateSpace::TouchpadPhysical => {
                let rect = self.device_rect.ok_or(EventError::MissingPhysicalRect)?;
                if !rect.is_valid() {
                    return Err(EventError::InvalidPhysicalRect(rect));
                }
                if self.x < 0.0 || self.y < 0.0 || self.x > rect.width_mm || self.y > rect.height_mm
                {
                    return Err(EventError::OutOfPhysicalRange {
                        x: self.x,
                        y: self.y,
                        width_mm: rect.width_mm,
                        height_mm: rect.height_mm,
                    });
                }
            }
            CoordinateSpace::ScreenPixels => {
                // Multi-monitor virtual desktop coordinates can be negative (e.g., monitor to the left).
            }
        }

        Ok(())
    }

    /// Convert a validated `TouchpadNormalized` or `TouchpadPhysical` sample into normalized `(0..=1, 0..=1)`.
    /// Returns `None` for `ScreenPixels` so display pixels never enter touchpad normalization.
    pub fn as_touchpad_normalized(&self) -> Option<(f32, f32)> {
        if self.validate().is_err() {
            return None;
        }
        match self.coordinate_space {
            CoordinateSpace::TouchpadNormalized => Some((self.x, self.y)),
            CoordinateSpace::TouchpadPhysical => {
                let rect = self.device_rect?;
                Some((
                    (self.x / rect.width_mm).clamp(0.0, 1.0),
                    (self.y / rect.height_mm).clamp(0.0, 1.0),
                ))
            }
            CoordinateSpace::ScreenPixels => None,
        }
    }
}

/// Reason why active gesture tracking was reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResetReason {
    Paused,
    Disabled,
    DeviceRemoved,
    DisplayChanged,
    PowerSuspendOrResume,
    AdapterRestart,
    PointerCanceled,
    ConfigReloaded,
    Shutdown,
}

/// Normalized input event delivered from adapters to the core engine worker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InputEvent {
    Contact(ContactSample),
    /// Cursor event in display pixels (screen-edge fallback only).
    ScreenPointer {
        x: f32,
        y: f32,
        screen_width: f32,
        screen_height: f32,
        button_down: bool,
        timestamp_ms: u64,
    },
    /// Frame boundary with active contact count (used to cancel on unexpected multi-touch).
    FrameSync {
        source: InputSource,
        contact_count: u8,
        timestamp_ms: u64,
    },
    Reset(ResetReason),
}

/// Capabilities honestly reported by an `InputAdapter`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputCapabilities {
    pub source: InputSource,
    pub coordinate_space: CoordinateSpace,
    pub global_background_delivery: bool,
    pub single_finger_contacts: bool,
    pub multi_finger_contacts: bool,
    pub confidence_palm_bit: bool,
    pub physical_rect: Option<PhysicalRect>,
    pub device_count: usize,
    pub device_summary: Vec<String>,
    pub notes: String,
}

/// Physical touchpad corner identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
        }
    }
}

/// Exact tap count dispatched by corner recognition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TapCount {
    Double,
    Triple,
}

/// Drawn single-finger shape patterns recognized on the touchpad surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Circle,
    Square,
    Triangle,
    Z,
    W,
    N,
    M,
    V,
    U,
    S,
}

impl ShapeKind {
    pub const ALL: [Self; 10] = [
        Self::Circle,
        Self::Square,
        Self::Triangle,
        Self::Z,
        Self::W,
        Self::N,
        Self::M,
        Self::V,
        Self::U,
        Self::S,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Square => "square",
            Self::Triangle => "triangle",
            Self::Z => "z",
            Self::W => "w",
            Self::N => "n",
            Self::M => "m",
            Self::V => "v",
            Self::U => "u",
            Self::S => "s",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Circle => "Circle",
            Self::Square => "Square",
            Self::Triangle => "Triangle",
            Self::Z => "Z",
            Self::W => "W",
            Self::N => "N",
            Self::M => "M",
            Self::V => "V",
            Self::U => "U",
            Self::S => "S",
        }
    }
}

/// Snapshot of current system levels supplied at gesture begin so deltas
/// are always computed relative to the latched baseline (zero rounding drift).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SystemSnapshot {
    pub volume_percent: Option<f32>,
    pub brightness_percent: Option<f32>,
}

/// Stepped relative gesture action emitted by optional Left/Top edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeStepKind {
    ScrollVertical,
    ScrollHorizontal,
    TabSwitch,
    MediaSeek,
}

/// Pure output commands emitted by `GestureEngine`.
#[derive(Debug, Clone, PartialEq)]
pub enum GestureCommand {
    SetVolumePercent {
        percent: f32,
        source: InputSource,
        timestamp_ms: u64,
    },
    SetBrightnessPercent {
        percent: f32,
        source: InputSource,
        timestamp_ms: u64,
    },
    StepEdge {
        kind: EdgeStepKind,
        steps: i32,
        source: InputSource,
        timestamp_ms: u64,
    },
    CornerTap {
        corner: Corner,
        tap_count: TapCount,
        timestamp_ms: u64,
    },
    ShapeDrawn {
        shape: ShapeKind,
        score: f32,
        timestamp_ms: u64,
    },
    /// Informational state transition for diagnostics (never persisted as raw touch paths).
    StateChanged {
        state: &'static str,
        timestamp_ms: u64,
    },
}

/// Typed result of executing a system action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionResult {
    Executed { action: String },
    Skipped { reason: String },
    Unavailable { reason: String },
    Rejected { reason: String },
}

/// Error categories for input events.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum EventError {
    #[error("coordinate contains non-finite value (x={x}, y={y})")]
    NonFiniteCoordinate { x: f32, y: f32 },
    #[error("source {input_source:?} cannot emit coordinate space {space:?}")]
    MismatchedCoordinateSpace {
        input_source: InputSource,
        space: CoordinateSpace,
    },
    #[error("normalized touchpad coordinate out of [0.0, 1.0]: (x={x}, y={y})")]
    OutOfNormalizedRange { x: f32, y: f32 },
    #[error("physical touchpad coordinate missing device_rect")]
    MissingPhysicalRect,
    #[error("invalid physical touchpad rect: {0:?}")]
    InvalidPhysicalRect(PhysicalRect),
    #[error(
        "physical touchpad coordinate ({x}, {y}) outside device rect ({width_mm}x{height_mm} mm)"
    )]
    OutOfPhysicalRange {
        x: f32,
        y: f32,
        width_mm: f32,
        height_mm: f32,
    },
}

/// Error categories shared by backend adapters.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum BackendError {
    #[error("hardware capability unavailable: {0}")]
    Unavailable(String),
    #[error("COM/Win32 failure ({code:#010x}): {context}")]
    Platform { code: i32, context: String },
    #[error("invalid argument: {0}")]
    InvalidInput(String),
    #[error("device was invalidated or removed: {0}")]
    DeviceLost(String),
    #[error("worker channel closed")]
    WorkerClosed,
}
