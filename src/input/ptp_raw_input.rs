use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidP_GetButtonCaps,
    HidP_GetCaps, HidP_GetUsageValue, HidP_GetUsages, HidP_GetValueCaps, HidP_Input,
    PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, HRAWINPUT, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RID_DEVICE_INFO, RID_INPUT,
    RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICEINFO, RIDI_DEVICENAME,
    RIDI_PREPARSEDDATA, RIM_TYPEHID, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
    MSG, PostMessageW, RegisterClassW, TranslateMessage, WM_APP, WM_DESTROY, WM_INPUT,
    WM_INPUT_DEVICE_CHANGE, WNDCLASSW,
};
use windows::core::PCWSTR;

use crate::events::{
    ContactPhase, ContactSample, CoordinateSpace, InputCapabilities, InputEvent, InputSource,
    PhysicalRect, ResetReason,
};
use crate::input::adapter::{InputAdapter, try_send_nonblocking};
use crate::input::ptp::{
    DiscoveredPtpDevice, HID_USAGE_BUTTON_1, HID_USAGE_DIG_CONFIDENCE, HID_USAGE_DIG_CONTACT_COUNT,
    HID_USAGE_DIG_CONTACT_ID, HID_USAGE_DIG_FINGER, HID_USAGE_DIG_SCAN_TIME,
    HID_USAGE_DIG_TIP_SWITCH, HID_USAGE_DIG_TOUCH_PAD, HID_USAGE_GD_X, HID_USAGE_GD_Y,
    HID_USAGE_PAGE_BUTTON, HID_USAGE_PAGE_DIGITIZERS, HID_USAGE_PAGE_GENERIC_DESKTOP,
    hid_physical_span_mm, normalize_logical,
};

const WM_STOP_THREAD: u32 = WM_APP + 42;
const GIDC_ARRIVAL: usize = 1;
const GIDC_REMOVAL: usize = 2;

#[derive(Debug, Clone, Copy)]
struct ValueRange {
    logical_min: i32,
    logical_max: i32,
    physical_min: i32,
    physical_max: i32,
    bit_size: u16,
    units: u32,
    units_exp: u32,
}

/// Sign-extend raw HID bitfields when the descriptor specifies negative `LogicalMin`.
fn hid_raw_to_i32(raw: u32, bit_size: u16, logical_min: i32) -> i32 {
    if logical_min < 0 && bit_size > 0 && bit_size < 32 {
        let sign_bit = 1u32 << (bit_size - 1);
        let mask = (1u32 << bit_size) - 1;
        let masked = raw & mask;
        if masked & sign_bit != 0 {
            (masked | !mask) as i32
        } else {
            masked as i32
        }
    } else {
        raw as i32
    }
}

/// Pure single-slot observation extracted from a HID Precision Touchpad report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PtpSlotObservation {
    pub contact_id: u32,
    pub x: f32,
    pub y: f32,
    pub tip_down: bool,
    pub confidence: bool,
}

#[derive(Debug, Clone)]
struct FingerSlotSchema {
    link_collection: u16,
    report_id: u8,
    x: ValueRange,
    y: ValueRange,
    has_contact_id: bool,
    has_tip_switch: bool,
    has_confidence: bool,
}

#[derive(Debug, Clone)]
pub struct PtpActiveContact {
    pub contact_id: u32,
    pub x: f32,
    pub y: f32,
}

/// Pure parallel/hybrid-mode Precision Touchpad frame decoder.
/// Prevents zero-padded trailing slots (`ContactID=0, TipSwitch=0`) from killing active contacts,
/// guards against duplicate contact IDs in the same packet, and emits `Cancel` for dropped contacts.
#[allow(clippy::too_many_arguments)]
pub fn decode_ptp_frame(
    frame_count: u8,
    slots: &[PtpSlotObservation],
    button_pressed: bool,
    device_id: Option<&str>,
    physical_rect: Option<PhysicalRect>,
    now_ms: u64,
    active_contacts: &mut HashMap<u32, PtpActiveContact>,
    expected_frame_contacts: &mut u8,
    seen_frame_contacts: &mut u8,
    frame_seen_ids: &mut Vec<u32>,
    out: &mut Vec<InputEvent>,
) {
    if frame_count > 0 {
        *expected_frame_contacts = frame_count;
        *seen_frame_contacts = 0;
        frame_seen_ids.clear();
    } else if *expected_frame_contacts == 0 && !slots.iter().any(|s| s.tip_down) {
        // Idle 0-count packet with no continuation frame: firmware dropped tip-off packet(s).
        // Emit Cancel instead of matching zero-padded slot 0 (id=0, tip=0) as a valid Up tap.
        if !active_contacts.is_empty() {
            let stale: Vec<PtpActiveContact> = active_contacts.drain().map(|(_, c)| c).collect();
            for prev in stale {
                out.push(InputEvent::Contact(ContactSample {
                    source: InputSource::RawInputPtp,
                    device_id: device_id.map(str::to_string),
                    contact_id: prev.contact_id,
                    x: prev.x,
                    y: prev.y,
                    coordinate_space: CoordinateSpace::TouchpadNormalized,
                    device_rect: physical_rect,
                    contact_count: 1,
                    confidence: true,
                    button_pressed,
                    phase: ContactPhase::Cancel,
                    timestamp_ms: now_ms,
                }));
            }
            frame_seen_ids.clear();
        }
        return;
    }

    // Per Microsoft PTP spec, when ContactCount is reported, only the first `remaining` slots
    // in a report contain valid contacts; trailing slots are zero-padded garbage (often id=0, tip=0!).
    let slot_limit = if *expected_frame_contacts > 0 {
        (*expected_frame_contacts).saturating_sub(*seen_frame_contacts) as usize
    } else {
        slots.len()
    }
    .min(slots.len());

    let report_contact_count = if *expected_frame_contacts > 0 {
        *expected_frame_contacts
    } else {
        active_contacts.len().min(u8::MAX as usize) as u8
    };

    let mut down_ids_this_packet: Vec<u32> = Vec::with_capacity(slot_limit);
    let mut frame_down_or_move = Vec::new();
    let mut frame_up_events = Vec::new();

    for obs in slots.iter().take(slot_limit) {
        if obs.tip_down {
            down_ids_this_packet.push(obs.contact_id);
        }
    }

    for obs in slots.iter().take(slot_limit) {
        if obs.tip_down {
            let phase = if active_contacts.contains_key(&obs.contact_id) {
                ContactPhase::Move
            } else {
                ContactPhase::Down
            };
            active_contacts.insert(
                obs.contact_id,
                PtpActiveContact {
                    contact_id: obs.contact_id,
                    x: obs.x,
                    y: obs.y,
                },
            );
            *seen_frame_contacts = seen_frame_contacts.saturating_add(1);
            if !frame_seen_ids.contains(&obs.contact_id) {
                frame_seen_ids.push(obs.contact_id);
            }
            frame_down_or_move.push(ContactSample {
                source: InputSource::RawInputPtp,
                device_id: device_id.map(str::to_string),
                contact_id: obs.contact_id,
                x: obs.x,
                y: obs.y,
                coordinate_space: CoordinateSpace::TouchpadNormalized,
                device_rect: physical_rect,
                contact_count: report_contact_count.max(1),
                confidence: obs.confidence,
                button_pressed,
                phase,
                timestamp_ms: now_ms,
            });
        } else {
            // Never let a padding/duplicate tip-off slot cancel a contact reported down in this packet.
            if down_ids_this_packet.contains(&obs.contact_id) {
                continue;
            }
            if let Some(prev) = active_contacts.remove(&obs.contact_id) {
                *seen_frame_contacts = seen_frame_contacts.saturating_add(1);
                if !frame_seen_ids.contains(&obs.contact_id) {
                    frame_seen_ids.push(obs.contact_id);
                }
                frame_up_events.push(ContactSample {
                    source: InputSource::RawInputPtp,
                    device_id: device_id.map(str::to_string),
                    contact_id: prev.contact_id,
                    x: prev.x,
                    y: prev.y,
                    coordinate_space: CoordinateSpace::TouchpadNormalized,
                    device_rect: physical_rect,
                    contact_count: report_contact_count.max(1),
                    confidence: obs.confidence,
                    button_pressed,
                    phase: ContactPhase::Up,
                    timestamp_ms: now_ms,
                });
            }
        }
    }

    if report_contact_count > 1 {
        out.push(InputEvent::FrameSync {
            source: InputSource::RawInputPtp,
            contact_count: report_contact_count,
            timestamp_ms: now_ms,
        });
    }

    let had_down_or_move = !frame_down_or_move.is_empty();
    for s in frame_down_or_move {
        out.push(InputEvent::Contact(s));
    }
    for s in frame_up_events {
        out.push(InputEvent::Contact(s));
    }

    if *expected_frame_contacts > 0 && *seen_frame_contacts >= *expected_frame_contacts {
        // Cancel any previously tracked contact missing from a completed multi-slot frame.
        let stale: Vec<PtpActiveContact> = active_contacts
            .iter()
            .filter(|(id, _)| !frame_seen_ids.contains(id))
            .map(|(_, c)| c.clone())
            .collect();
        for prev in stale {
            active_contacts.remove(&prev.contact_id);
            out.push(InputEvent::Contact(ContactSample {
                source: InputSource::RawInputPtp,
                device_id: device_id.map(str::to_string),
                contact_id: prev.contact_id,
                x: prev.x,
                y: prev.y,
                coordinate_space: CoordinateSpace::TouchpadNormalized,
                device_rect: physical_rect,
                contact_count: report_contact_count.max(1),
                confidence: true,
                button_pressed,
                phase: ContactPhase::Cancel,
                timestamp_ms: now_ms,
            }));
        }
        *expected_frame_contacts = 0;
        *seen_frame_contacts = 0;
        frame_seen_ids.clear();
    } else if frame_count == 0
        && *expected_frame_contacts == 0
        && !had_down_or_move
        && !active_contacts.is_empty()
    {
        // Emit Cancel so GestureEngine never stays latched if firmware omitted a tip-off packet.
        let stale: Vec<PtpActiveContact> = active_contacts.drain().map(|(_, c)| c).collect();
        for prev in stale {
            out.push(InputEvent::Contact(ContactSample {
                source: InputSource::RawInputPtp,
                device_id: device_id.map(str::to_string),
                contact_id: prev.contact_id,
                x: prev.x,
                y: prev.y,
                coordinate_space: CoordinateSpace::TouchpadNormalized,
                device_rect: physical_rect,
                contact_count: 1,
                confidence: true,
                button_pressed,
                phase: ContactPhase::Cancel,
                timestamp_ms: now_ms,
            }));
        }
        frame_seen_ids.clear();
    }
}

struct ParsedPtpDevice {
    meta: DiscoveredPtpDevice,
    preparsed: Vec<u8>,
    report_id: u8,
    slots: Vec<FingerSlotSchema>,
    contact_count_link: Option<u16>,
    has_button_1: bool,
    active_contacts: HashMap<u32, PtpActiveContact>,
    expected_frame_contacts: u8,
    seen_frame_contacts: u8,
    frame_seen_ids: Vec<u32>,
    obs_scratch: Vec<PtpSlotObservation>,
}

impl ParsedPtpDevice {
    fn from_hdevice(hdevice: HANDLE) -> Option<Self> {
        let info = query_device_info(hdevice)?;
        if info.dwType != RIM_TYPEHID {
            return None;
        }
        // SAFETY: `dwType == RIM_TYPEHID` guarantees `Anonymous.hid` is the active union arm.
        let hid = unsafe { info.Anonymous.hid };
        if hid.usUsagePage != HID_USAGE_PAGE_DIGITIZERS || hid.usUsage != HID_USAGE_DIG_TOUCH_PAD {
            return None;
        }

        let device_path = query_device_name(hdevice).unwrap_or_default();
        let preparsed = query_preparsed_data(hdevice)?;
        let ppd = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);

        let mut caps = HIDP_CAPS::default();
        // SAFETY: `preparsed` holds the buffer returned by `GetRawInputDeviceInfoW(RIDI_PREPARSEDDATA)`.
        if unsafe { HidP_GetCaps(ppd, &mut caps) } != HIDP_STATUS_SUCCESS {
            return None;
        }

        let mut val_caps_len = caps.NumberInputValueCaps;
        let mut val_caps = vec![HIDP_VALUE_CAPS::default(); val_caps_len as usize];
        if val_caps_len > 0 {
            // SAFETY: `val_caps` has capacity `val_caps_len`.
            let st = unsafe {
                HidP_GetValueCaps(HidP_Input, val_caps.as_mut_ptr(), &mut val_caps_len, ppd)
            };
            if st != HIDP_STATUS_SUCCESS {
                return None;
            }
            val_caps.truncate(val_caps_len as usize);
        }

        let mut btn_caps_len = caps.NumberInputButtonCaps;
        let mut btn_caps = vec![HIDP_BUTTON_CAPS::default(); btn_caps_len as usize];
        if btn_caps_len > 0 {
            // SAFETY: `btn_caps` has capacity `btn_caps_len`.
            let st = unsafe {
                HidP_GetButtonCaps(HidP_Input, btn_caps.as_mut_ptr(), &mut btn_caps_len, ppd)
            };
            if st != HIDP_STATUS_SUCCESS {
                return None;
            }
            btn_caps.truncate(btn_caps_len as usize);
        }

        // Group capabilities by finger link collection (LinkUsagePage=0x0D, LinkUsage=0x22).
        let mut x_map: HashMap<u16, (u8, ValueRange)> = HashMap::new();
        let mut y_map: HashMap<u16, (u8, ValueRange)> = HashMap::new();
        let mut id_links: HashMap<u16, u8> = HashMap::new();
        let mut contact_count_link: Option<(u16, u8)> = None;
        let mut has_scan_time = false;

        for vc in &val_caps {
            // SAFETY: non-range usages populate `Anonymous.NotRange`.
            let usage = if vc.IsRange {
                unsafe { vc.Anonymous.Range.UsageMin }
            } else {
                unsafe { vc.Anonymous.NotRange.Usage }
            };
            let range = ValueRange {
                logical_min: vc.LogicalMin,
                logical_max: vc.LogicalMax,
                physical_min: vc.PhysicalMin,
                physical_max: vc.PhysicalMax,
                bit_size: vc.BitSize,
                units: vc.Units,
                units_exp: vc.UnitsExp,
            };

            if vc.LinkUsagePage == HID_USAGE_PAGE_DIGITIZERS && vc.LinkUsage == HID_USAGE_DIG_FINGER
            {
                if vc.UsagePage == HID_USAGE_PAGE_GENERIC_DESKTOP && usage == HID_USAGE_GD_X {
                    x_map.insert(vc.LinkCollection, (vc.ReportID, range));
                } else if vc.UsagePage == HID_USAGE_PAGE_GENERIC_DESKTOP && usage == HID_USAGE_GD_Y
                {
                    y_map.insert(vc.LinkCollection, (vc.ReportID, range));
                } else if vc.UsagePage == HID_USAGE_PAGE_DIGITIZERS
                    && usage == HID_USAGE_DIG_CONTACT_ID
                {
                    id_links.insert(vc.LinkCollection, vc.ReportID);
                }
            } else if vc.UsagePage == HID_USAGE_PAGE_DIGITIZERS
                && usage == HID_USAGE_DIG_CONTACT_COUNT
            {
                contact_count_link = Some((vc.LinkCollection, vc.ReportID));
            } else if vc.UsagePage == HID_USAGE_PAGE_DIGITIZERS && usage == HID_USAGE_DIG_SCAN_TIME
            {
                has_scan_time = true;
            }
        }

        let mut tip_links: HashMap<u16, bool> = HashMap::new();
        let mut conf_links: HashMap<u16, bool> = HashMap::new();
        let mut has_button_1 = false;

        for bc in &btn_caps {
            let usage = if bc.IsRange {
                unsafe { bc.Anonymous.Range.UsageMin }
            } else {
                unsafe { bc.Anonymous.NotRange.Usage }
            };
            if bc.LinkUsagePage == HID_USAGE_PAGE_DIGITIZERS
                && bc.LinkUsage == HID_USAGE_DIG_FINGER
                && bc.UsagePage == HID_USAGE_PAGE_DIGITIZERS
            {
                if usage == HID_USAGE_DIG_TIP_SWITCH {
                    tip_links.insert(bc.LinkCollection, true);
                } else if usage == HID_USAGE_DIG_CONFIDENCE {
                    conf_links.insert(bc.LinkCollection, true);
                }
            } else if bc.UsagePage == HID_USAGE_PAGE_BUTTON && usage == HID_USAGE_BUTTON_1 {
                has_button_1 = true;
            }
        }

        let mut links: Vec<u16> = x_map.keys().copied().collect();
        links.sort_unstable();

        let mut slots = Vec::new();
        let mut report_id = contact_count_link.map(|(_, rid)| rid).unwrap_or(0);
        let mut logical_x = None;
        let mut logical_y = None;
        let mut width_mm = None;
        let mut height_mm = None;

        for link in links {
            let (rid_x, rx) = match x_map.get(&link) {
                Some(v) => *v,
                None => continue,
            };
            let (_, ry) = match y_map.get(&link) {
                Some(v) => *v,
                None => continue,
            };
            if report_id == 0 {
                report_id = rid_x;
            }
            if logical_x.is_none() {
                logical_x = Some((rx.logical_min, rx.logical_max));
                width_mm =
                    hid_physical_span_mm(rx.physical_min, rx.physical_max, rx.units, rx.units_exp);
            }
            if logical_y.is_none() {
                logical_y = Some((ry.logical_min, ry.logical_max));
                height_mm =
                    hid_physical_span_mm(ry.physical_min, ry.physical_max, ry.units, ry.units_exp);
            }
            slots.push(FingerSlotSchema {
                link_collection: link,
                report_id: rid_x,
                x: rx,
                y: ry,
                has_contact_id: id_links.contains_key(&link),
                has_tip_switch: tip_links.contains_key(&link),
                has_confidence: conf_links.contains_key(&link),
            });
        }

        if slots.is_empty() {
            return None;
        }

        let physical_rect = match (width_mm, height_mm) {
            (Some(w), Some(h)) => {
                let r = PhysicalRect {
                    width_mm: w,
                    height_mm: h,
                };
                if r.is_valid() { Some(r) } else { None }
            }
            _ => None,
        };

        let meta = DiscoveredPtpDevice {
            device_path,
            vendor_id: hid.dwVendorId,
            product_id: hid.dwProductId,
            version_number: hid.dwVersionNumber,
            usage_page: hid.usUsagePage,
            usage: hid.usUsage,
            input_report_len: caps.InputReportByteLength,
            feature_report_len: caps.FeatureReportByteLength,
            link_collection_count: caps.NumberLinkCollectionNodes,
            finger_slots: slots.len(),
            logical_x,
            logical_y,
            physical_rect,
            has_confidence_bit: slots.iter().any(|s| s.has_confidence),
            has_contact_count: contact_count_link.is_some(),
            has_scan_time,
            has_button_1,
        };

        Some(Self {
            meta,
            preparsed,
            report_id,
            slots,
            contact_count_link: contact_count_link.map(|(l, _)| l),
            has_button_1,
            active_contacts: HashMap::new(),
            expected_frame_contacts: 0,
            seen_frame_contacts: 0,
            frame_seen_ids: Vec::with_capacity(8),
            obs_scratch: Vec::with_capacity(8),
        })
    }

    fn parse_report(&mut self, report: &mut [u8], now_ms: u64, out: &mut Vec<InputEvent>) {
        if report.is_empty() {
            return;
        }
        if self.report_id != 0 && report[0] != self.report_id {
            return;
        }

        let ppd = PHIDP_PREPARSED_DATA(self.preparsed.as_ptr() as isize);

        // Read frame contact count if provided (non-zero indicates start of a multi-packet frame).
        let mut frame_count: u8 = 0;
        if let Some(link) = self.contact_count_link {
            let mut val: u32 = 0;
            // SAFETY: `ppd` and `report` are valid mutable slices for the HID report length.
            let st = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    HID_USAGE_PAGE_DIGITIZERS,
                    Some(link),
                    HID_USAGE_DIG_CONTACT_COUNT,
                    &mut val,
                    ppd,
                    report,
                )
            };
            if st == HIDP_STATUS_SUCCESS {
                frame_count = val.min(u8::MAX as u32) as u8;
            }
        }
        // Physical clickpad Button 1 press state.
        let mut button_pressed = false;
        if self.has_button_1 {
            let mut usages = [0u16; 8];
            let mut usage_len = usages.len() as u32;
            let st = unsafe {
                HidP_GetUsages(
                    HidP_Input,
                    HID_USAGE_PAGE_BUTTON,
                    Some(0),
                    usages.as_mut_ptr(),
                    &mut usage_len,
                    ppd,
                    report,
                )
            };
            if st == HIDP_STATUS_SUCCESS {
                button_pressed = usages[..usage_len as usize].contains(&HID_USAGE_BUTTON_1);
            }
        }

        self.obs_scratch.clear();
        for (slot_idx, slot) in self.slots.iter().enumerate() {
            if slot.report_id != 0 && report[0] != slot.report_id {
                continue;
            }
            let contact_id = if slot.has_contact_id {
                let mut raw_id = 0u32;
                let st = unsafe {
                    HidP_GetUsageValue(
                        HidP_Input,
                        HID_USAGE_PAGE_DIGITIZERS,
                        Some(slot.link_collection),
                        HID_USAGE_DIG_CONTACT_ID,
                        &mut raw_id,
                        ppd,
                        report,
                    )
                };
                if st != HIDP_STATUS_SUCCESS {
                    continue;
                }
                raw_id
            } else {
                slot_idx as u32
            };

            let mut raw_x = 0u32;
            let mut raw_y = 0u32;
            let st_x = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    HID_USAGE_PAGE_GENERIC_DESKTOP,
                    Some(slot.link_collection),
                    HID_USAGE_GD_X,
                    &mut raw_x,
                    ppd,
                    report,
                )
            };
            let st_y = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    HID_USAGE_PAGE_GENERIC_DESKTOP,
                    Some(slot.link_collection),
                    HID_USAGE_GD_Y,
                    &mut raw_y,
                    ppd,
                    report,
                )
            };
            if st_x != HIDP_STATUS_SUCCESS || st_y != HIDP_STATUS_SUCCESS {
                continue;
            }

            let mut dig_usages = [0u16; 8];
            let mut dig_len = dig_usages.len() as u32;
            let st_b = unsafe {
                HidP_GetUsages(
                    HidP_Input,
                    HID_USAGE_PAGE_DIGITIZERS,
                    Some(slot.link_collection),
                    dig_usages.as_mut_ptr(),
                    &mut dig_len,
                    ppd,
                    report,
                )
            };
            let active_btns = if st_b == HIDP_STATUS_SUCCESS {
                &dig_usages[..dig_len as usize]
            } else {
                &[]
            };
            let tip_down = if slot.has_tip_switch {
                active_btns.contains(&HID_USAGE_DIG_TIP_SWITCH)
            } else {
                true
            };
            let confidence = if slot.has_confidence {
                active_btns.contains(&HID_USAGE_DIG_CONFIDENCE)
            } else {
                true
            };

            let sx = hid_raw_to_i32(raw_x, slot.x.bit_size, slot.x.logical_min);
            let sy = hid_raw_to_i32(raw_y, slot.y.bit_size, slot.y.logical_min);
            let nx = match normalize_logical(sx, slot.x.logical_min, slot.x.logical_max) {
                Some(v) => v,
                None => continue,
            };
            let ny = match normalize_logical(sy, slot.y.logical_min, slot.y.logical_max) {
                Some(v) => v,
                None => continue,
            };

            self.obs_scratch.push(PtpSlotObservation {
                contact_id,
                x: nx,
                y: ny,
                tip_down,
                confidence,
            });
        }

        decode_ptp_frame(
            frame_count,
            &self.obs_scratch,
            button_pressed,
            Some(&self.meta.device_path),
            self.meta.physical_rect,
            now_ms,
            &mut self.active_contacts,
            &mut self.expected_frame_contacts,
            &mut self.seen_frame_contacts,
            &mut self.frame_seen_ids,
            out,
        );
    }
}

/// Enumerate all Precision Touchpad (`0x0D/0x05`) HID collections exposed via Win32 Raw Input.
pub fn discover_ptp_devices() -> Vec<DiscoveredPtpDevice> {
    let mut devices = Vec::new();
    let mut count = 0u32;
    let elem_size = size_of::<RAWINPUTDEVICELIST>() as u32;
    // SAFETY: passing `None` queries the required device list count.
    if unsafe { GetRawInputDeviceList(None, &mut count, elem_size) } == u32::MAX || count == 0 {
        return devices;
    }
    let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize];
    let got = unsafe { GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut count, elem_size) };
    if got == u32::MAX {
        return devices;
    }
    list.truncate(got as usize);

    for item in list {
        if item.dwType == RIM_TYPEHID {
            if let Some(parsed) = ParsedPtpDevice::from_hdevice(item.hDevice) {
                devices.push(parsed.meta);
            }
        }
    }
    devices
}

fn query_device_info(hdevice: HANDLE) -> Option<RID_DEVICE_INFO> {
    let mut info = RID_DEVICE_INFO {
        cbSize: size_of::<RID_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    let mut size = info.cbSize;
    // SAFETY: `info.cbSize` is initialized to the exact struct size.
    let rc = unsafe {
        GetRawInputDeviceInfoW(
            Some(hdevice),
            RIDI_DEVICEINFO,
            Some((&mut info as *mut RID_DEVICE_INFO).cast::<c_void>()),
            &mut size,
        )
    };
    if rc == u32::MAX { None } else { Some(info) }
}

fn query_device_name(hdevice: HANDLE) -> Option<String> {
    let mut len = 0u32;
    let rc = unsafe { GetRawInputDeviceInfoW(Some(hdevice), RIDI_DEVICENAME, None, &mut len) };
    if rc == u32::MAX || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let rc = unsafe {
        GetRawInputDeviceInfoW(
            Some(hdevice),
            RIDI_DEVICENAME,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            &mut len,
        )
    };
    if rc == u32::MAX {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn query_preparsed_data(hdevice: HANDLE) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let rc = unsafe { GetRawInputDeviceInfoW(Some(hdevice), RIDI_PREPARSEDDATA, None, &mut size) };
    if rc == u32::MAX || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let rc = unsafe {
        GetRawInputDeviceInfoW(
            Some(hdevice),
            RIDI_PREPARSEDDATA,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            &mut size,
        )
    };
    if rc == u32::MAX { None } else { Some(buf) }
}

struct ThreadCtx {
    tx: SyncSender<InputEvent>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    devices: HashMap<isize, ParsedPtpDevice>,
    raw_buf: Vec<u8>,
    report_scratch: Vec<u8>,
    events_scratch: Vec<InputEvent>,
}

impl ThreadCtx {
    fn new(tx: SyncSender<InputEvent>, dropped: Arc<AtomicU64>, epoch: Instant) -> Self {
        Self {
            tx,
            dropped,
            epoch,
            devices: HashMap::new(),
            raw_buf: Vec::with_capacity(64),
            report_scratch: Vec::with_capacity(32),
            events_scratch: Vec::with_capacity(4),
        }
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    fn handle_device_change(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let hdev = HANDLE(lparam.0 as *mut c_void);
        let key = hdev.0 as isize;
        match wparam.0 {
            GIDC_ARRIVAL => {
                if let Some(dev) = ParsedPtpDevice::from_hdevice(hdev) {
                    self.devices.insert(key, dev);
                }
            }
            GIDC_REMOVAL if self.devices.remove(&key).is_some() => {
                let _ =
                    try_send_nonblocking(&self.tx, InputEvent::Reset(ResetReason::DeviceRemoved));
            }
            _ => {}
        }
    }
}

thread_local! {
    static RAW_INPUT_CTX: std::cell::RefCell<Option<ThreadCtx>> = const { std::cell::RefCell::new(None) };
}

fn class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| {
        "EdgeTapRawInputPtpWindow\0"
            .encode_utf16()
            .collect::<Vec<u16>>()
    })
}

unsafe extern "system" fn raw_input_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INPUT => {
            RAW_INPUT_CTX.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        // Safe non-panicking wrapper matching only already-validated PTP handles.
                        handle_wm_input_safe(ctx, lparam);
                    }
                }
            });
            LRESULT(0)
        }
        WM_INPUT_DEVICE_CHANGE => {
            RAW_INPUT_CTX.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        ctx.handle_device_change(wparam, lparam);
                    }
                }
            });
            LRESULT(0)
        }
        WM_STOP_THREAD => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn handle_wm_input_safe(ctx: &mut ThreadCtx, lparam: LPARAM) {
    let hraw = HRAWINPUT(lparam.0 as *mut c_void);
    let mut size = 0u32;
    let header_size = size_of::<RAWINPUTHEADER>() as u32;
    if unsafe { GetRawInputData(hraw, RID_INPUT, None, &mut size, header_size) } != 0 || size == 0 {
        return;
    }
    if ctx.raw_buf.len() < size as usize {
        ctx.raw_buf.resize(size as usize, 0);
    }
    let read = unsafe {
        GetRawInputData(
            hraw,
            RID_INPUT,
            Some(ctx.raw_buf.as_mut_ptr().cast::<c_void>()),
            &mut size,
            header_size,
        )
    };
    if read == u32::MAX || read < header_size {
        return;
    }
    let header = unsafe { std::ptr::read_unaligned(ctx.raw_buf.as_ptr().cast::<RAWINPUTHEADER>()) };
    if header.dwType != RIM_TYPEHID.0 {
        return;
    }
    let dev_key = header.hDevice.0 as isize;
    if let std::collections::hash_map::Entry::Vacant(entry) = ctx.devices.entry(dev_key) {
        if let Some(dev) = ParsedPtpDevice::from_hdevice(header.hDevice) {
            entry.insert(dev);
        } else {
            return;
        }
    }

    let hid_offset = std::mem::offset_of!(RAWINPUT, data);
    if (read as usize) < hid_offset + 8 {
        return;
    }
    let (dw_size_hid, dw_count) = unsafe {
        let p = ctx.raw_buf.as_ptr().add(hid_offset);
        let s = u32::from_ne_bytes([p.read(), p.add(1).read(), p.add(2).read(), p.add(3).read()]);
        let c = u32::from_ne_bytes([
            p.add(4).read(),
            p.add(5).read(),
            p.add(6).read(),
            p.add(7).read(),
        ]);
        (s as usize, c as usize)
    };
    let data_start = hid_offset + 8;
    let total = dw_size_hid.saturating_mul(dw_count);
    if dw_size_hid == 0 || data_start.saturating_add(total) > read as usize {
        return;
    }

    let now_ms = ctx.now_ms();
    ctx.events_scratch.clear();
    if let Some(parsed) = ctx.devices.get_mut(&dev_key) {
        for i in 0..dw_count {
            let s = data_start + i * dw_size_hid;
            let e = s + dw_size_hid;
            ctx.report_scratch.clear();
            ctx.report_scratch.extend_from_slice(&ctx.raw_buf[s..e]);
            parsed.parse_report(&mut ctx.report_scratch, now_ms, &mut ctx.events_scratch);
        }
    }
    for ev in ctx.events_scratch.drain(..) {
        if !try_send_nonblocking(&ctx.tx, ev) {
            ctx.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Passive, observe-only Win32 Raw Input Precision Touchpad adapter (`0x0D/0x05`, `RIDEV_INPUTSINK`).
/// Never swallows, rewrites, or blocks user input.
pub struct RawInputPtpAdapter {
    running: Arc<AtomicBool>,
    hwnd_raw: Arc<AtomicU64>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    thread: Option<JoinHandle<()>>,
    caps: InputCapabilities,
}

impl RawInputPtpAdapter {
    pub fn new() -> Self {
        Self::with_epoch(Instant::now())
    }

    pub fn with_epoch(epoch: Instant) -> Self {
        let discovered = discover_ptp_devices();
        let rect = discovered.iter().find_map(|d| d.physical_rect);
        let confidence = discovered.iter().any(|d| d.has_confidence_bit);
        let summaries = discovered
            .iter()
            .map(|d| {
                let sz = d
                    .physical_rect
                    .map(|r| format!("{:.1}x{:.1}mm", r.width_mm, r.height_mm))
                    .unwrap_or_else(|| "unknown size".to_string());
                format!(
                    "VID:{:04X} PID:{:04X} ({}, {} slots, conf={})",
                    d.vendor_id, d.product_id, sz, d.finger_slots, d.has_confidence_bit
                )
            })
            .collect();
        let caps = InputCapabilities {
            source: InputSource::RawInputPtp,
            coordinate_space: CoordinateSpace::TouchpadNormalized,
            global_background_delivery: !discovered.is_empty(),
            single_finger_contacts: !discovered.is_empty(),
            multi_finger_contacts: discovered.iter().any(|d| d.finger_slots > 1),
            confidence_palm_bit: confidence,
            physical_rect: rect,
            device_count: discovered.len(),
            device_summary: summaries,
            notes: if discovered.is_empty() {
                "No HID Precision Touchpad (UsagePage 0x0D, Usage 0x05) detected.".to_string()
            } else {
                "Passive RIDEV_INPUTSINK listener on HID Digitizer 0x0D/0x05 (observe-only; verify physical background delivery with ptp_probe.exe --interactive).".to_string()
            },
        };
        Self {
            running: Arc::new(AtomicBool::new(false)),
            hwnd_raw: Arc::new(AtomicU64::new(0)),
            dropped: Arc::new(AtomicU64::new(0)),
            epoch,
            thread: None,
            caps,
        }
    }

    pub fn has_device(&self) -> bool {
        self.caps.device_count > 0
    }
}

impl Default for RawInputPtpAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputAdapter for RawInputPtpAdapter {
    fn start(&mut self, tx: SyncSender<InputEvent>) -> Result<(), String> {
        if self.running.load(Ordering::Acquire) {
            return Ok(());
        }
        if self.caps.device_count == 0 {
            return Err("No Precision Touchpad (0x0D/0x05) found for RawInput adapter".to_string());
        }

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<u64, String>>(1);
        let running = Arc::clone(&self.running);
        let hwnd_raw = Arc::clone(&self.hwnd_raw);
        let dropped = Arc::clone(&self.dropped);
        let epoch = self.epoch;

        let handle = thread::Builder::new()
            .name("edgetap-rawinput-ptp".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                let hinstance = match unsafe { GetModuleHandleW(None) } {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {e}")));
                        return;
                    }
                };
                let cname = PCWSTR(class_name().as_ptr());
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(raw_input_wnd_proc),
                    hInstance: hinstance.into(),
                    lpszClassName: cname,
                    ..Default::default()
                };
                // Ignore ERROR_CLASS_ALREADY_EXISTS on adapter restart.
                unsafe { RegisterClassW(&wc) };

                let hwnd = match unsafe {
                    CreateWindowExW(
                        Default::default(),
                        cname,
                        PCWSTR::null(),
                        Default::default(),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                } {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {e}")));
                        return;
                    }
                };

                // Pre-populate already-connected PTP descriptors before registering.
                let mut ctx = ThreadCtx::new(tx, dropped, epoch);
                let mut count = 0u32;
                let elem_size = size_of::<RAWINPUTDEVICELIST>() as u32;
                if unsafe { GetRawInputDeviceList(None, &mut count, elem_size) } != u32::MAX
                    && count > 0
                {
                    let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize];
                    let got = unsafe {
                        GetRawInputDeviceList(Some(list.as_mut_ptr()), &mut count, elem_size)
                    };
                    if got != u32::MAX {
                        for item in &list[..got as usize] {
                            if item.dwType == RIM_TYPEHID {
                                if let Some(dev) = ParsedPtpDevice::from_hdevice(item.hDevice) {
                                    ctx.devices.insert(item.hDevice.0 as isize, dev);
                                }
                            }
                        }
                    }
                }

                RAW_INPUT_CTX.with(|cell| {
                    *cell.borrow_mut() = Some(ctx);
                });

                let rid = [RAWINPUTDEVICE {
                    usUsagePage: HID_USAGE_PAGE_DIGITIZERS,
                    usUsage: HID_USAGE_DIG_TOUCH_PAD,
                    dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
                    hwndTarget: hwnd,
                }];
                if let Err(e) =
                    unsafe { RegisterRawInputDevices(&rid, size_of::<RAWINPUTDEVICE>() as u32) }
                {
                    RAW_INPUT_CTX.with(|cell| {
                        *cell.borrow_mut() = None;
                    });
                    let _ = unsafe { DestroyWindow(hwnd) };
                    let _ = ready_tx.send(Err(format!("RegisterRawInputDevices failed: {e}")));
                    return;
                }

                hwnd_raw.store(hwnd.0 as usize as u64, Ordering::Release);
                running.store(true, Ordering::Release);
                let _ = ready_tx.send(Ok(hwnd.0 as usize as u64));

                let mut msg = MSG::default();
                // SAFETY: event-driven blocking GetMessageW loop (0% CPU while idle).
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                    let _ = unsafe { TranslateMessage(&msg) };
                    unsafe { DispatchMessageW(&msg) };
                }

                // Deregister cleanly before exiting thread.
                let remove = [RAWINPUTDEVICE {
                    usUsagePage: HID_USAGE_PAGE_DIGITIZERS,
                    usUsage: HID_USAGE_DIG_TOUCH_PAD,
                    dwFlags: RIDEV_REMOVE,
                    hwndTarget: HWND::default(),
                }];
                let _ =
                    unsafe { RegisterRawInputDevices(&remove, size_of::<RAWINPUTDEVICE>() as u32) };
                RAW_INPUT_CTX.with(|cell| {
                    *cell.borrow_mut() = None;
                });
                hwnd_raw.store(0, Ordering::Release);
                running.store(false, Ordering::Release);
            })
            .map_err(|e| format!("failed to spawn rawinput thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(_)) => {
                self.thread = Some(handle);
                Ok(())
            }
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = handle.join();
                Err("rawinput thread terminated before signaling ready".to_string())
            }
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        let hwnd_val = self.hwnd_raw.swap(0, Ordering::AcqRel);
        if hwnd_val != 0 {
            let hwnd = HWND(hwnd_val as usize as *mut c_void);
            // SAFETY: posting WM_STOP_THREAD triggers DestroyWindow + PostQuitMessage on owner thread.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_STOP_THREAD, WPARAM(0), LPARAM(0)) };
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.running.store(false, Ordering::Release);
        Ok(())
    }

    fn capabilities(&self) -> InputCapabilities {
        self.caps.clone()
    }

    fn dropped_events(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for RawInputPtpAdapter {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
