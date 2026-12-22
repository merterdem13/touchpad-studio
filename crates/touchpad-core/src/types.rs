use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeId {
    Left,
    Top,
    Right,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerId {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtpDeviceCaps {
    pub x_min: i32,
    pub x_max: i32,
    pub y_min: i32,
    pub y_max: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtpDescriptorMeta {
    pub device_id: String,
    pub caps: PtpDeviceCaps,
    pub physical_x_min: i32,
    pub physical_x_max: i32,
    pub physical_y_min: i32,
    pub physical_y_max: i32,
    pub input_report_byte_length: u16,
    pub link_collection_count: u16,
    pub contact_slot_count: usize,
    pub supports_confidence: bool,
    pub supports_contact_count: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TouchContact {
    pub contact_id: u32,
    pub x_raw: i32,
    pub y_raw: i32,
    pub x_norm: f32,
    pub y_norm: f32,
    pub tip_switch: bool,
    pub confidence: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TouchFrame {
    pub timestamp_us: u64,
    pub contact_count: u32,
    pub contacts: Vec<TouchContact>,
}
