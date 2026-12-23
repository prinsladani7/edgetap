use crate::events::{CoordinateSpace, InputCapabilities, InputSource, PhysicalRect};

/// Shared Precision Touchpad constants (HID Digitizers Usage Page 0x0D).
pub const HID_USAGE_PAGE_GENERIC_DESKTOP: u16 = 0x01;
pub const HID_USAGE_PAGE_BUTTON: u16 = 0x09;
pub const HID_USAGE_PAGE_DIGITIZERS: u16 = 0x0D;

pub const HID_USAGE_GD_X: u16 = 0x30;
pub const HID_USAGE_GD_Y: u16 = 0x31;
pub const HID_USAGE_DIG_TOUCH_SCREEN: u16 = 0x04;
pub const HID_USAGE_DIG_TOUCH_PAD: u16 = 0x05;
pub const HID_USAGE_DIG_FINGER: u16 = 0x22;
pub const HID_USAGE_DIG_TIP_SWITCH: u16 = 0x42;
pub const HID_USAGE_DIG_CONFIDENCE: u16 = 0x47;
pub const HID_USAGE_DIG_CONTACT_ID: u16 = 0x51;
pub const HID_USAGE_DIG_CONTACT_COUNT: u16 = 0x54;
pub const HID_USAGE_DIG_SCAN_TIME: u16 = 0x56;
pub const HID_USAGE_BUTTON_1: u16 = 0x01;

/// Convert a HID logical range + physical range + SI/English linear length unit into millimeters.
/// Returns `None` if physical bounds or units are unspecified/invalid.
pub fn hid_physical_span_mm(
    physical_min: i32,
    physical_max: i32,
    units: u32,
    units_exp: u32,
) -> Option<f32> {
    if physical_max <= physical_min {
        return None;
    }
    let span = (physical_max as i64 - physical_min as i64) as f64;
    if !span.is_finite() || span <= 0.0 {
        return None;
    }

    // HID Unit Exponent is a 4-bit signed two's complement value in the low nibble.
    let exp_nibble = (units_exp & 0x0F) as i32;
    let exp = if exp_nibble >= 8 {
        exp_nibble - 16
    } else {
        exp_nibble
    };
    let scale = 10f64.powi(exp);

    // Lower nibble is measurement system: 0x1 = SI Linear, 0x3 = English Linear.
    // Second nibble is length exponent: 0x1 = cm (for SI) or inch (for English).
    let base_mm_per_unit = match units & 0xFF {
        0x11 => 10.0, // 1 cm = 10 mm
        0x13 => 25.4, // 1 inch = 25.4 mm
        _ => return None,
    };

    let mm = (span * scale * base_mm_per_unit) as f32;
    if mm.is_finite() && mm > 1.0 && mm < 1000.0 {
        Some(mm)
    } else {
        None
    }
}

/// Normalize a raw HID logical coordinate strictly to `[0.0, 1.0]`.
pub fn normalize_logical(value: i32, logical_min: i32, logical_max: i32) -> Option<f32> {
    if logical_max <= logical_min {
        return None;
    }
    let span = (logical_max as i64 - logical_min as i64) as f64;
    let norm = ((value as i64 - logical_min as i64) as f64 / span) as f32;
    if norm.is_finite() {
        Some(norm.clamp(0.0, 1.0))
    } else {
        None
    }
}

/// Summary of the currently selected input mode, shown truthfully in tray, settings, and diagnostics.
#[derive(Debug, Clone)]
pub struct ActiveInputStatus {
    pub label: String,
    pub detail: String,
    pub coordinate_space: Option<CoordinateSpace>,
    pub source: Option<InputSource>,
    pub global_single_finger: bool,
    pub is_screen_edge_fallback: bool,
    pub capabilities: Option<InputCapabilities>,
    pub physical_rect: Option<PhysicalRect>,
}

impl ActiveInputStatus {
    pub fn disabled(reason: impl Into<String>) -> Self {
        Self {
            label: "Disabled".to_string(),
            detail: reason.into(),
            coordinate_space: None,
            source: None,
            global_single_finger: false,
            is_screen_edge_fallback: false,
            capabilities: None,
            physical_rect: None,
        }
    }

    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            label: "Touchpad mode unavailable".to_string(),
            detail: reason.into(),
            coordinate_space: None,
            source: None,
            global_single_finger: false,
            is_screen_edge_fallback: false,
            capabilities: None,
            physical_rect: None,
        }
    }
}

/// Metadata summary of a discovered HID Precision Touchpad collection.
#[derive(Debug, Clone)]
pub struct DiscoveredPtpDevice {
    pub device_path: String,
    pub vendor_id: u32,
    pub product_id: u32,
    pub version_number: u32,
    pub usage_page: u16,
    pub usage: u16,
    pub input_report_len: u16,
    pub feature_report_len: u16,
    pub link_collection_count: u16,
    pub finger_slots: usize,
    pub logical_x: Option<(i32, i32)>,
    pub logical_y: Option<(i32, i32)>,
    pub physical_rect: Option<PhysicalRect>,
    pub has_confidence_bit: bool,
    pub has_contact_count: bool,
    pub has_scan_time: bool,
    pub has_button_1: bool,
}
