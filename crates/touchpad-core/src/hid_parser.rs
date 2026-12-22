use crate::types::{PtpDescriptorMeta, PtpDeviceCaps, TouchContact, TouchFrame};
use std::collections::BTreeMap;
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidP_GetButtonCaps, HidP_GetCaps, HidP_GetScaledUsageValue, HidP_GetUsageValue, HidP_GetUsages,
    HidP_GetValueCaps, HidP_Input, HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS,
    HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::NTSTATUS;

const USAGE_PAGE_GENERIC_DESKTOP: u16 = 0x01;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;

const USAGE_PAGE_DIGITIZER: u16 = 0x0D;
const USAGE_TIP_SWITCH: u16 = 0x42;
const USAGE_CONFIDENCE: u16 = 0x47;
const USAGE_CONTACT_ID: u16 = 0x51;
const USAGE_CONTACT_COUNT: u16 = 0x54;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HidError {
    Status(i32),
    MissingUsage(&'static str),
    EmptyPreparsedData,
}

impl std::fmt::Display for HidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HidError::Status(code) => write!(f, "HID API error status: 0x{code:08X}"),
            HidError::MissingUsage(name) => write!(f, "missing required HID usage: {name}"),
            HidError::EmptyPreparsedData => write!(f, "empty HID preparsed data"),
        }
    }
}

impl std::error::Error for HidError {}

pub fn normalize_coord(raw: i32, min: i32, max: i32) -> f32 {
    if max <= min {
        return 0.0;
    }
    let span = (max - min) as f32;
    ((raw - min) as f32 / span).clamp(0.0, 1.0)
}

#[derive(Debug, Clone)]
struct ContactSlot {
    link_collection: u16,
    report_id: u8,
    has_contact_id: bool,
    has_tip_switch: bool,
    has_confidence: bool,
    x_signed: bool,
    y_signed: bool,
    x_min: i32,
    x_max: i32,
    y_min: i32,
    y_max: i32,
}

#[derive(Debug, Clone)]
struct ContactCountField {
    link_collection: u16,
    report_id: u8,
}

#[derive(Debug, Clone)]
pub struct PtpReportDecoder {
    caps: PtpDeviceCaps,
    physical_x_min: i32,
    physical_x_max: i32,
    physical_y_min: i32,
    physical_y_max: i32,
    input_report_byte_length: u16,
    link_collection_count: u16,
    contact_count_field: Option<ContactCountField>,
    slots: Vec<ContactSlot>,
}

fn value_caps_has_usage(cap: &HIDP_VALUE_CAPS, usage: u16) -> bool {
    if cap.IsRange != 0 {
        let range = unsafe { cap.Anonymous.Range };
        usage >= range.UsageMin && usage <= range.UsageMax
    } else {
        let not_range = unsafe { cap.Anonymous.NotRange };
        not_range.Usage == usage
    }
}

fn button_caps_has_usage(cap: &HIDP_BUTTON_CAPS, usage: u16) -> bool {
    if cap.IsRange != 0 {
        let range = unsafe { cap.Anonymous.Range };
        usage >= range.UsageMin && usage <= range.UsageMax
    } else {
        let not_range = unsafe { cap.Anonymous.NotRange };
        not_range.Usage == usage
    }
}

fn check_status(status: NTSTATUS) -> Result<(), HidError> {
    if status == HIDP_STATUS_SUCCESS {
        Ok(())
    } else {
        Err(HidError::Status(status.0))
    }
}

fn read_usage_value_i32(
    preparsed: PHIDP_PREPARSED_DATA,
    report: &[u8],
    usage_page: u16,
    link_collection: u16,
    usage: u16,
    signed: bool,
) -> Option<i32> {
    let lc = if link_collection == 0 {
        None
    } else {
        Some(link_collection)
    };
    if signed {
        let mut val: i32 = 0;
        let status = unsafe {
            HidP_GetScaledUsageValue(
                HidP_Input,
                usage_page,
                lc,
                usage,
                &mut val,
                preparsed,
                report,
            )
        };
        if status == HIDP_STATUS_SUCCESS {
            return Some(val);
        }
    }
    let mut val: u32 = 0;
    let status = unsafe {
        HidP_GetUsageValue(
            HidP_Input,
            usage_page,
            lc,
            usage,
            &mut val,
            preparsed,
            report,
        )
    };
    if status == HIDP_STATUS_SUCCESS {
        Some(val as i32)
    } else {
        None
    }
}

fn read_button_set(
    preparsed: PHIDP_PREPARSED_DATA,
    report: &mut [u8],
    usage_page: u16,
    link_collection: u16,
    usages_buf: &mut [u16],
) -> usize {
    let lc = if link_collection == 0 {
        None
    } else {
        Some(link_collection)
    };
    let mut len = usages_buf.len() as u32;
    let status = unsafe {
        HidP_GetUsages(
            HidP_Input,
            usage_page,
            lc,
            usages_buf.as_mut_ptr(),
            &mut len,
            preparsed,
            report,
        )
    };
    if status == HIDP_STATUS_SUCCESS {
        (len as usize).min(usages_buf.len())
    } else {
        0
    }
}

impl PtpReportDecoder {
    pub fn from_preparsed_data(preparsed: &[u8]) -> Result<Self, HidError> {
        if preparsed.is_empty() {
            return Err(HidError::EmptyPreparsedData);
        }
        let preparsed_ptr = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);

        let mut hid_caps = HIDP_CAPS::default();
        check_status(unsafe { HidP_GetCaps(preparsed_ptr, &mut hid_caps) })?;

        let mut value_caps_len = hid_caps.NumberInputValueCaps;
        let mut value_caps = vec![HIDP_VALUE_CAPS::default(); value_caps_len as usize];
        if value_caps_len > 0 {
            check_status(unsafe {
                HidP_GetValueCaps(
                    HidP_Input,
                    value_caps.as_mut_ptr(),
                    &mut value_caps_len,
                    preparsed_ptr,
                )
            })?;
            value_caps.truncate(value_caps_len as usize);
        }

        let mut button_caps_len = hid_caps.NumberInputButtonCaps;
        let mut button_caps = vec![HIDP_BUTTON_CAPS::default(); button_caps_len as usize];
        if button_caps_len > 0 {
            check_status(unsafe {
                HidP_GetButtonCaps(
                    HidP_Input,
                    button_caps.as_mut_ptr(),
                    &mut button_caps_len,
                    preparsed_ptr,
                )
            })?;
            button_caps.truncate(button_caps_len as usize);
        }

        #[derive(Default)]
        struct PartialSlot {
            report_id: u8,
            has_x: bool,
            has_y: bool,
            has_contact_id: bool,
            has_tip_switch: bool,
            has_confidence: bool,
            x_min: i32,
            x_max: i32,
            y_min: i32,
            y_max: i32,
            phys_x_min: i32,
            phys_x_max: i32,
            phys_y_min: i32,
            phys_y_max: i32,
        }

        let mut partials: BTreeMap<u16, PartialSlot> = BTreeMap::new();
        let mut contact_count_field: Option<ContactCountField> = None;

        for vc in &value_caps {
            if vc.UsagePage == USAGE_PAGE_DIGITIZER && value_caps_has_usage(vc, USAGE_CONTACT_COUNT)
            {
                contact_count_field = Some(ContactCountField {
                    link_collection: vc.LinkCollection,
                    report_id: vc.ReportID,
                });
                continue;
            }
            let entry = partials.entry(vc.LinkCollection).or_default();
            entry.report_id = vc.ReportID;
            if vc.UsagePage == USAGE_PAGE_GENERIC_DESKTOP && value_caps_has_usage(vc, USAGE_X) {
                entry.has_x = true;
                entry.x_min = vc.LogicalMin;
                entry.x_max = vc.LogicalMax;
                entry.phys_x_min = vc.PhysicalMin;
                entry.phys_x_max = vc.PhysicalMax;
            } else if vc.UsagePage == USAGE_PAGE_GENERIC_DESKTOP
                && value_caps_has_usage(vc, USAGE_Y)
            {
                entry.has_y = true;
                entry.y_min = vc.LogicalMin;
                entry.y_max = vc.LogicalMax;
                entry.phys_y_min = vc.PhysicalMin;
                entry.phys_y_max = vc.PhysicalMax;
            } else if vc.UsagePage == USAGE_PAGE_DIGITIZER
                && value_caps_has_usage(vc, USAGE_CONTACT_ID)
            {
                entry.has_contact_id = true;
            }
        }

        for bc in &button_caps {
            if bc.UsagePage != USAGE_PAGE_DIGITIZER {
                continue;
            }
            let entry = partials.entry(bc.LinkCollection).or_default();
            if entry.report_id == 0 {
                entry.report_id = bc.ReportID;
            }
            if button_caps_has_usage(bc, USAGE_TIP_SWITCH) {
                entry.has_tip_switch = true;
            }
            if button_caps_has_usage(bc, USAGE_CONFIDENCE) {
                entry.has_confidence = true;
            }
        }

        let mut slots = Vec::new();
        let mut phys_x_min = 0;
        let mut phys_x_max = 0;
        let mut phys_y_min = 0;
        let mut phys_y_max = 0;

        for (lc, p) in partials {
            if p.has_x && p.has_y {
                if slots.is_empty() {
                    phys_x_min = p.phys_x_min;
                    phys_x_max = p.phys_x_max;
                    phys_y_min = p.phys_y_min;
                    phys_y_max = p.phys_y_max;
                }
                slots.push(ContactSlot {
                    link_collection: lc,
                    report_id: p.report_id,
                    has_contact_id: p.has_contact_id,
                    has_tip_switch: p.has_tip_switch,
                    has_confidence: p.has_confidence,
                    x_signed: p.x_min < 0,
                    y_signed: p.y_min < 0,
                    x_min: p.x_min,
                    x_max: p.x_max,
                    y_min: p.y_min,
                    y_max: p.y_max,
                });
            }
        }

        if slots.is_empty() {
            return Err(HidError::MissingUsage("Digitizer X/Y contact collection"));
        }

        let first = &slots[0];
        let caps = PtpDeviceCaps {
            x_min: first.x_min,
            x_max: first.x_max,
            y_min: first.y_min,
            y_max: first.y_max,
        };

        Ok(Self {
            caps,
            physical_x_min: phys_x_min,
            physical_x_max: phys_x_max,
            physical_y_min: phys_y_min,
            physical_y_max: phys_y_max,
            input_report_byte_length: hid_caps.InputReportByteLength,
            link_collection_count: hid_caps.NumberLinkCollectionNodes,
            contact_count_field,
            slots,
        })
    }

    pub fn caps(&self) -> PtpDeviceCaps {
        self.caps
    }

    pub fn descriptor_meta(&self, device_id: &str) -> PtpDescriptorMeta {
        PtpDescriptorMeta {
            device_id: device_id.to_string(),
            caps: self.caps,
            physical_x_min: self.physical_x_min,
            physical_x_max: self.physical_x_max,
            physical_y_min: self.physical_y_min,
            physical_y_max: self.physical_y_max,
            input_report_byte_length: self.input_report_byte_length,
            link_collection_count: self.link_collection_count,
            contact_slot_count: self.slots.len(),
            supports_confidence: self.slots.iter().any(|s| s.has_confidence),
            supports_contact_count: self.contact_count_field.is_some(),
        }
    }

    pub fn decode_report(
        &self,
        preparsed: &[u8],
        raw_report: &[u8],
        timestamp_us: u64,
    ) -> Result<TouchFrame, HidError> {
        if preparsed.is_empty() {
            return Err(HidError::EmptyPreparsedData);
        }
        let preparsed_ptr = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);
        let report_id = raw_report.first().copied().unwrap_or(0);

        let contact_count = match &self.contact_count_field {
            Some(field) if field.report_id == 0 || field.report_id == report_id => {
                read_usage_value_i32(
                    preparsed_ptr,
                    raw_report,
                    USAGE_PAGE_DIGITIZER,
                    field.link_collection,
                    USAGE_CONTACT_COUNT,
                    false,
                )
                .unwrap_or(0)
                .max(0) as u32
            }
            _ => 0,
        };

        let mut report_mut = raw_report.to_vec();
        let mut usages_buf = [0u16; 16];
        let mut contacts = Vec::with_capacity(self.slots.len());

        for (slot_idx, slot) in self.slots.iter().enumerate() {
            if slot.report_id != 0 && slot.report_id != report_id {
                continue;
            }

            let count = if slot.has_tip_switch || slot.has_confidence {
                read_button_set(
                    preparsed_ptr,
                    &mut report_mut,
                    USAGE_PAGE_DIGITIZER,
                    slot.link_collection,
                    &mut usages_buf,
                )
            } else {
                0
            };
            let active_usages = &usages_buf[..count];

            let tip_switch = if slot.has_tip_switch {
                active_usages.contains(&USAGE_TIP_SWITCH)
            } else {
                true
            };
            let confidence = if slot.has_confidence {
                active_usages.contains(&USAGE_CONFIDENCE)
            } else {
                true
            };

            let x_raw = match read_usage_value_i32(
                preparsed_ptr,
                raw_report,
                USAGE_PAGE_GENERIC_DESKTOP,
                slot.link_collection,
                USAGE_X,
                slot.x_signed,
            ) {
                Some(v) => v,
                None => continue,
            };
            let y_raw = match read_usage_value_i32(
                preparsed_ptr,
                raw_report,
                USAGE_PAGE_GENERIC_DESKTOP,
                slot.link_collection,
                USAGE_Y,
                slot.y_signed,
            ) {
                Some(v) => v,
                None => continue,
            };

            let contact_id = if slot.has_contact_id {
                read_usage_value_i32(
                    preparsed_ptr,
                    raw_report,
                    USAGE_PAGE_DIGITIZER,
                    slot.link_collection,
                    USAGE_CONTACT_ID,
                    false,
                )
                .unwrap_or(slot_idx as i32)
                .max(0) as u32
            } else {
                slot_idx as u32
            };

            contacts.push(TouchContact {
                contact_id,
                x_raw,
                y_raw,
                x_norm: normalize_coord(x_raw, slot.x_min, slot.x_max),
                y_norm: normalize_coord(y_raw, slot.y_min, slot.y_max),
                tip_switch,
                confidence,
            });
        }

        Ok(TouchFrame {
            timestamp_us,
            contact_count,
            contacts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_coord_clamps_and_scales_logical_bounds() {
        assert!((normalize_coord(0, 0, 1200) - 0.0).abs() < 1e-6);
        assert!((normalize_coord(600, 0, 1200) - 0.5).abs() < 1e-6);
        assert!((normalize_coord(1300, 0, 1200) - 1.0).abs() < 1e-6);
        assert!((normalize_coord(-50, 0, 1200) - 0.0).abs() < 1e-6);
        assert!((normalize_coord(100, 500, 500) - 0.0).abs() < 1e-6);
    }
}
