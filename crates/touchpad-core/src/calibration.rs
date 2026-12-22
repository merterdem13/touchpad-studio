use crate::hid_parser::normalize_coord;
use crate::types::PtpDeviceCaps;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const SAFETY_MARGIN: f32 = 0.015;
const LOW_CONFIDENCE_THRESHOLD: f32 = 0.10;
const TARGET_STEPS_PER_FULL_SWEEP: f32 = 20.0;
const DEFAULT_ACTIVATION_DELTA: f32 = 0.025;
const MIN_ACTIVATION_DELTA: f32 = 0.020;
const MAX_ACTIVATION_DELTA: f32 = 0.060;
const MIN_STEP_DELTA: f32 = 0.015;
const MAX_STEP_DELTA: f32 = 0.080;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeSample {
    pub timestamp_us: u64,
    pub contact_count: u32,
    pub contact_id: u32,
    pub x_raw: i32,
    pub y_raw: i32,
    pub tip_switch: bool,
    pub confidence: bool,
    pub cursor_x: i32,
    pub cursor_y: i32,
}

impl ProbeSample {
    pub fn contact(
        timestamp_us: u64,
        contact_id: u32,
        x_raw: i32,
        y_raw: i32,
        tip_switch: bool,
        confidence: bool,
    ) -> Self {
        Self {
            timestamp_us,
            contact_count: 1,
            contact_id,
            x_raw,
            y_raw,
            tip_switch,
            confidence,
            cursor_x: 0,
            cursor_y: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgeCalibration {
    pub band_min: f32,
    pub band_max: f32,
    pub bezel_min: f32,
    pub bezel_max: f32,
    pub allow_low_confidence: bool,
    pub low_confidence_ratio: f32,
    pub activation_delta: f32,
    pub step_delta: f32,
    pub sample_count: usize,
}

pub fn default_corner_inset() -> f32 {
    0.03
}

pub fn default_direction_deadzone() -> f32 {
    0.03
}

fn default_accel_enabled() -> bool {
    true
}

fn default_volume_max_mult() -> f32 {
    3.0
}

fn default_brightness_max_mult() -> f32 {
    3.0
}

fn default_video_seek_max_mult() -> f32 {
    4.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccelerationConfig {
    #[serde(default = "default_accel_enabled")]
    pub enabled: bool,
    #[serde(default = "default_volume_max_mult")]
    pub volume_max_mult: f32,
    #[serde(default = "default_brightness_max_mult")]
    pub brightness_max_mult: f32,
    #[serde(default = "default_video_seek_max_mult")]
    pub video_seek_max_mult: f32,
}

impl Default for AccelerationConfig {
    fn default() -> Self {
        Self {
            enabled: default_accel_enabled(),
            volume_max_mult: default_volume_max_mult(),
            brightness_max_mult: default_brightness_max_mult(),
            video_seek_max_mult: default_video_seek_max_mult(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationSpec {
    pub device_id: String,
    pub caps: PtpDeviceCaps,
    pub left: EdgeCalibration,
    pub top: EdgeCalibration,
    pub right: EdgeCalibration,
    pub bottom: EdgeCalibration,
    #[serde(default = "default_corner_inset")]
    pub corner_inset: f32,
    #[serde(default = "default_direction_deadzone")]
    pub direction_deadzone: f32,
    #[serde(default)]
    pub acceleration: AccelerationConfig,
}

impl CalibrationSpec {
    pub fn embedded_default() -> Self {
        const RAW: &str = include_str!("../../../config/default_calibration.json");
        serde_json::from_str(RAW).expect("embedded config/default_calibration.json must be valid")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalibrationError {
    InvalidCaps,
    EmptyEdgeSamples(&'static str),
}

impl std::fmt::Display for CalibrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CalibrationError::InvalidCaps => write!(f, "invalid touchpad logical bounds"),
            CalibrationError::EmptyEdgeSamples(edge) => {
                write!(f, "no tip-active samples recorded for edge: {edge}")
            }
        }
    }
}

impl std::error::Error for CalibrationError {}

#[derive(Clone, Copy)]
enum EdgeSide {
    Left,
    Top,
    Right,
    Bottom,
}

fn percentile_sorted(sorted: &[f32], pct: f32) -> f32 {
    debug_assert!(!sorted.is_empty());
    if sorted.len() == 1 {
        return sorted[0];
    }
    let idx = (pct.clamp(0.0, 1.0) * (sorted.len() - 1) as f32).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn median_mut(values: &mut [f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        Some(values[mid])
    } else {
        Some((values[mid - 1] + values[mid]) * 0.5)
    }
}

fn analyze_single_edge(
    name: &'static str,
    side: EdgeSide,
    caps: PtpDeviceCaps,
    samples: &[ProbeSample],
) -> Result<EdgeCalibration, CalibrationError> {
    let active: Vec<&ProbeSample> = samples.iter().filter(|s| s.tip_switch).collect();
    if active.is_empty() {
        return Err(CalibrationError::EmptyEdgeSamples(name));
    }

    let mut perp_coords = Vec::with_capacity(active.len());
    let mut axis_coords = Vec::with_capacity(active.len());
    let mut low_conf_count = 0usize;

    let mut last_by_contact: HashMap<u32, (f32, f32)> = HashMap::new();
    let mut perp_jitters = Vec::new();

    for s in &active {
        let xn = normalize_coord(s.x_raw, caps.x_min, caps.x_max);
        let yn = normalize_coord(s.y_raw, caps.y_min, caps.y_max);
        let (perp, axis) = match side {
            EdgeSide::Left | EdgeSide::Right => (xn, yn),
            EdgeSide::Top | EdgeSide::Bottom => (yn, xn),
        };
        perp_coords.push(perp);
        axis_coords.push(axis);

        if !s.confidence {
            low_conf_count += 1;
        }

        if let Some((prev_perp, prev_axis)) = last_by_contact.insert(s.contact_id, (perp, axis)) {
            let d_perp = (perp - prev_perp).abs();
            let d_axis = (axis - prev_axis).abs();
            // Include small frame-to-frame motion to estimate baseline jitter without counting large jumps.
            let step = d_perp.max(d_axis);
            if step > 0.0 && step < 0.25 {
                perp_jitters.push(d_perp);
            }
        }
    }

    perp_coords.sort_by(|a, b| a.total_cmp(b));
    axis_coords.sort_by(|a, b| a.total_cmp(b));

    let bezel_min = perp_coords[0];
    let bezel_max = perp_coords[perp_coords.len() - 1];

    let (band_min, band_max) = match side {
        EdgeSide::Left => {
            let p95 = percentile_sorted(&perp_coords, 0.95);
            (0.0, (p95 + SAFETY_MARGIN).clamp(0.085, 0.30))
        }
        EdgeSide::Top => {
            let p95 = percentile_sorted(&perp_coords, 0.95);
            (0.0, (p95 + SAFETY_MARGIN).clamp(0.03, 0.30))
        }
        EdgeSide::Right => {
            let p05 = percentile_sorted(&perp_coords, 0.05);
            ((p05 - SAFETY_MARGIN).clamp(0.70, 0.915), 1.0)
        }
        EdgeSide::Bottom => {
            let p05 = percentile_sorted(&perp_coords, 0.05);
            ((p05 - SAFETY_MARGIN).clamp(0.70, 0.97), 1.0)
        }
    };

    let low_confidence_ratio = low_conf_count as f32 / active.len() as f32;
    let allow_low_confidence = low_confidence_ratio >= LOW_CONFIDENCE_THRESHOLD;

    let median_jitter = median_mut(&mut perp_jitters).unwrap_or(0.0);
    let activation_delta = if median_jitter > 0.0 {
        (median_jitter * 2.5).clamp(MIN_ACTIVATION_DELTA, MAX_ACTIVATION_DELTA)
    } else {
        DEFAULT_ACTIVATION_DELTA
    };

    let sweep_span = (axis_coords[axis_coords.len() - 1] - axis_coords[0]).max(0.45);
    let step_delta = (sweep_span / TARGET_STEPS_PER_FULL_SWEEP).clamp(MIN_STEP_DELTA, MAX_STEP_DELTA);

    Ok(EdgeCalibration {
        band_min,
        band_max,
        bezel_min,
        bezel_max,
        allow_low_confidence,
        low_confidence_ratio,
        activation_delta,
        step_delta,
        sample_count: active.len(),
    })
}

pub fn analyze_four_edge_logs(
    caps: PtpDeviceCaps,
    device_id: &str,
    left: &[ProbeSample],
    top: &[ProbeSample],
    right: &[ProbeSample],
    bottom: &[ProbeSample],
) -> Result<CalibrationSpec, CalibrationError> {
    if caps.x_max <= caps.x_min || caps.y_max <= caps.y_min {
        return Err(CalibrationError::InvalidCaps);
    }

    Ok(CalibrationSpec {
        device_id: device_id.to_string(),
        caps,
        left: analyze_single_edge("left_edge", EdgeSide::Left, caps, left)?,
        top: analyze_single_edge("top_edge", EdgeSide::Top, caps, top)?,
        right: analyze_single_edge("right_edge", EdgeSide::Right, caps, right)?,
        bottom: analyze_single_edge("bottom_edge", EdgeSide::Bottom, caps, bottom)?,
        corner_inset: default_corner_inset(),
        direction_deadzone: default_direction_deadzone(),
        acceleration: AccelerationConfig::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_analyze_four_edge_logs_derives_distinct_bands_and_confidence_flags() {
        let caps = PtpDeviceCaps {
            x_min: 0,
            x_max: 1000,
            y_min: 0,
            y_max: 700,
        };
        let left = vec![
            ProbeSample::contact(1000, 0, 20, 120, true, false),
            ProbeSample::contact(8000, 0, 52, 260, true, true),
            ProbeSample::contact(16000, 0, 74, 410, true, false),
        ];
        let right = vec![
            ProbeSample::contact(1000, 0, 935, 140, true, true),
            ProbeSample::contact(8000, 0, 982, 390, true, true),
        ];
        let top = vec![
            ProbeSample::contact(1000, 0, 220, 15, true, true),
            ProbeSample::contact(8000, 0, 540, 62, true, true),
        ];
        let bottom = vec![
            ProbeSample::contact(1000, 0, 250, 640, true, true),
            ProbeSample::contact(8000, 0, 610, 690, true, true),
        ];

        let spec =
            analyze_four_edge_logs(caps, "HID\\UNIW0001&COL02", &left, &top, &right, &bottom)
                .unwrap();
        assert!(
            spec.left.allow_low_confidence,
            "left edge had >10% low-confidence valid stroke packets"
        );
        assert!(!spec.right.allow_low_confidence);
        assert!(spec.left.band_max >= 0.074 && spec.left.band_max < 0.15);
        assert!(spec.right.band_min <= 0.935 && spec.right.band_min > 0.85);
        assert!(spec.top.band_max >= 0.088 && spec.top.band_max < 0.18);
        assert!(spec.bottom.band_min <= 0.914 && spec.bottom.band_min > 0.82);
    }

    #[test]
    fn test_analyze_four_edge_logs_rejects_invalid_caps_and_empty_edge() {
        let bad_caps = PtpDeviceCaps {
            x_min: 100,
            x_max: 100,
            y_min: 0,
            y_max: 500,
        };
        assert_eq!(
            analyze_four_edge_logs(bad_caps, "dev", &[], &[], &[], &[]),
            Err(CalibrationError::InvalidCaps)
        );
        let caps = PtpDeviceCaps {
            x_min: 0,
            x_max: 1000,
            y_min: 0,
            y_max: 700,
        };
        assert_eq!(
            analyze_four_edge_logs(caps, "dev", &[], &[], &[], &[]),
            Err(CalibrationError::EmptyEdgeSamples("left_edge"))
        );
    }
}
