use crate::calibration::{AccelerationConfig, CalibrationSpec, EdgeCalibration};
use crate::config::{ActionKind, TriggerKind, ZoneBinding};
use crate::types::{CornerId, EdgeId, TouchContact, TouchFrame};

const TAP_MAX_DURATION_US: u64 = 220_000;
const DOUBLE_TAP_MAX_GAP_US: u64 = 350_000;
const INWARD_ABORT_MULTIPLIER: f32 = 2.5;
const CORNER_AXIS_DOMINANCE: f32 = 1.15;
const VELOCITY_EMA_ALPHA: f32 = 0.35;
const VELOCITY_PAUSE_RESET_US: u64 = 150_000;
const ACCEL_VEL_LOW: f32 = 0.6;
const ACCEL_VEL_HIGH: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrubEvent {
    Delta(f32),
    End,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GestureOutput {
    pub lock_cursor: bool,
    pub actions: Vec<ActionKind>,
    pub scrub_event: Option<ScrubEvent>,
}

#[derive(Debug, Clone)]
enum GestureState {
    Idle,
    Candidate {
        contact_id: u32,
        edges: Vec<EdgeId>,
        corner: Option<CornerId>,
        start_x: f32,
        start_y: f32,
        last_x: f32,
        last_y: f32,
        start_us: u64,
        has_corner_binding: bool,
    },
    ActiveEdge {
        contact_id: u32,
        edge: EdgeId,
        accum_delta: f32,
        last_axis: f32,
        last_timestamp_us: u64,
        ema_velocity: f32,
        last_delta_sign: i8,
        is_video_seek: bool,
    },
    AbortedPassthrough,
}

pub struct GestureEngine {
    calibration: CalibrationSpec,
    state: GestureState,
    pending_corner_tap: Option<(CornerId, u64)>,
}

impl GestureEngine {
    pub fn new(calibration: CalibrationSpec) -> Self {
        Self {
            calibration,
            state: GestureState::Idle,
            pending_corner_tap: None,
        }
    }

    pub fn update_calibration(&mut self, calibration: CalibrationSpec) {
        self.calibration = calibration;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.state = GestureState::Idle;
        self.pending_corner_tap = None;
    }

    fn edge_cal(&self, edge: EdgeId) -> &EdgeCalibration {
        match edge {
            EdgeId::Left => &self.calibration.left,
            EdgeId::Top => &self.calibration.top,
            EdgeId::Right => &self.calibration.right,
            EdgeId::Bottom => &self.calibration.bottom,
        }
    }

    fn detect_corner(&self, x: f32, y: f32) -> Option<CornerId> {
        let in_left = x <= self.calibration.left.band_max;
        let in_right = x >= self.calibration.right.band_min;
        let in_top = y <= self.calibration.top.band_max;
        let in_bottom = y >= self.calibration.bottom.band_min;

        if in_left && in_top {
            Some(CornerId::TopLeft)
        } else if in_right && in_top {
            Some(CornerId::TopRight)
        } else if in_left && in_bottom {
            Some(CornerId::BottomLeft)
        } else if in_right && in_bottom {
            Some(CornerId::BottomRight)
        } else {
            None
        }
    }

    fn detect_edges(&self, x: f32, y: f32, bindings: &[ZoneBinding]) -> Vec<EdgeId> {
        let candidates = [
            (EdgeId::Left, x <= self.calibration.left.band_max),
            (EdgeId::Right, x >= self.calibration.right.band_min),
            (EdgeId::Top, y <= self.calibration.top.band_max),
            (EdgeId::Bottom, y >= self.calibration.bottom.band_min),
        ];

        candidates
            .into_iter()
            .filter(|(edge, matched)| *matched && find_edge_binding(*edge, bindings).is_some())
            .map(|(edge, _)| edge)
            .collect()
    }

    fn confidence_allowed(&self, contact: &TouchContact, edges: &[EdgeId], corner: Option<CornerId>) -> bool {
        if contact.confidence {
            return true;
        }
        if !edges.is_empty() {
            return edges.iter().any(|e| self.edge_cal(*e).allow_low_confidence);
        }
        if let Some(c) = corner {
            let (e1, e2) = match c {
                CornerId::TopLeft => (EdgeId::Left, EdgeId::Top),
                CornerId::TopRight => (EdgeId::Right, EdgeId::Top),
                CornerId::BottomLeft => (EdgeId::Left, EdgeId::Bottom),
                CornerId::BottomRight => (EdgeId::Right, EdgeId::Bottom),
            };
            return self.edge_cal(e1).allow_low_confidence || self.edge_cal(e2).allow_low_confidence;
        }
        false
    }

    fn edge_axes(edge: EdgeId, x: f32, y: f32, start_x: f32, start_y: f32) -> (f32, f32) {
        // Returns (signed_along_edge_delta, positive_inward_delta)
        match edge {
            EdgeId::Left => (-(y - start_y), x - start_x),
            EdgeId::Right => (-(y - start_y), start_x - x),
            EdgeId::Top => (x - start_x, y - start_y),
            EdgeId::Bottom => (x - start_x, start_y - y),
        }
    }

    fn edge_axis_pos(edge: EdgeId, x: f32, y: f32) -> f32 {
        match edge {
            EdgeId::Left | EdgeId::Right => y,
            EdgeId::Top | EdgeId::Bottom => x,
        }
    }

    fn axis_signed_step_delta(edge: EdgeId, current: f32, last: f32) -> f32 {
        match edge {
            EdgeId::Left | EdgeId::Right => -(current - last),
            EdgeId::Top | EdgeId::Bottom => current - last,
        }
    }

    pub fn process_frame(&mut self, frame: &TouchFrame, bindings: &[ZoneBinding]) -> GestureOutput {
        // Filter strictly to tip-active contacts (Uniwill UNIW0001 sends inactive slots with tip_switch=false).
        let active: Vec<&TouchContact> = frame.contacts.iter().filter(|c| c.tip_switch).collect();

        if active.is_empty() {
            let mut output = GestureOutput::default();
            if matches!(
                self.state,
                GestureState::ActiveEdge {
                    is_video_seek: true,
                    ..
                }
            ) {
                output.scrub_event = Some(ScrubEvent::End);
            } else if let GestureState::Candidate {
                corner: Some(corner),
                start_x,
                start_y,
                last_x,
                last_y,
                start_us,
                has_corner_binding: true,
                ref edges,
                ..
            } = self.state
            {
                let duration = frame.timestamp_us.saturating_sub(start_us);
                let drift = ((last_x - start_x).powi(2) + (last_y - start_y).powi(2)).sqrt();
                let act_delta = edges
                    .first()
                    .map(|e| self.edge_cal(*e).activation_delta)
                    .unwrap_or(self.calibration.right.activation_delta);
                let deadzone = self.calibration.direction_deadzone.max(act_delta);
                if duration <= TAP_MAX_DURATION_US && drift <= deadzone * 1.15 {
                    if let Some(binding) = find_corner_binding(corner, bindings) {
                        if !matches!(binding.action, ActionKind::None) {
                            let tap_count = match binding.trigger {
                                TriggerKind::CornerTap { tap_count, .. } => tap_count,
                                _ => 1,
                            };
                            if tap_count <= 1 {
                                output.actions.push(binding.action.clone());
                                self.pending_corner_tap = None;
                            } else if let Some((prev_corner, prev_us)) = self.pending_corner_tap {
                                if prev_corner == corner
                                    && frame.timestamp_us.saturating_sub(prev_us) <= DOUBLE_TAP_MAX_GAP_US
                                {
                                    output.actions.push(binding.action.clone());
                                    self.pending_corner_tap = None;
                                } else {
                                    self.pending_corner_tap = Some((corner, frame.timestamp_us));
                                }
                            } else {
                                self.pending_corner_tap = Some((corner, frame.timestamp_us));
                            }
                        }
                    }
                } else {
                    self.pending_corner_tap = None;
                }
            }
            self.state = GestureState::Idle;
            return output;
        }

        if active.len() >= 2 || frame.contact_count >= 2 {
            let scrub_event = if matches!(
                self.state,
                GestureState::ActiveEdge {
                    is_video_seek: true,
                    ..
                }
            ) {
                Some(ScrubEvent::End)
            } else {
                None
            };
            self.pending_corner_tap = None;
            self.state = GestureState::AbortedPassthrough;
            return GestureOutput {
                lock_cursor: false,
                actions: Vec::new(),
                scrub_event,
            };
        }

        let contact = active[0];
        let x = contact.x_norm;
        let y = contact.y_norm;

        match self.state.clone() {
            GestureState::AbortedPassthrough => GestureOutput::default(),
            GestureState::Idle => {
                let corner = self.detect_corner(x, y);
                let edges = self.detect_edges(x, y, bindings);
                let has_corner_binding = corner
                    .and_then(|c| find_corner_binding(c, bindings))
                    .is_some();

                if (edges.is_empty() && !has_corner_binding)
                    || !self.confidence_allowed(contact, &edges, corner)
                {
                    self.pending_corner_tap = None;
                    self.state = GestureState::AbortedPassthrough;
                    return GestureOutput::default();
                }

                self.state = GestureState::Candidate {
                    contact_id: contact.contact_id,
                    edges,
                    corner,
                    start_x: x,
                    start_y: y,
                    last_x: x,
                    last_y: y,
                    start_us: frame.timestamp_us,
                    has_corner_binding,
                };
                GestureOutput {
                    lock_cursor: true,
                    actions: Vec::new(),
                    scrub_event: None,
                }
            }
            GestureState::Candidate {
                contact_id,
                edges,
                corner,
                start_x,
                start_y,
                start_us,
                has_corner_binding,
                ..
            } => {
                if contact.contact_id != contact_id || !self.confidence_allowed(contact, &edges, corner) {
                    self.pending_corner_tap = None;
                    self.state = GestureState::AbortedPassthrough;
                    return GestureOutput::default();
                }

                let mut activated: Option<(EdgeId, f32)> = None;
                let mut best_along = 0.0f32;
                let mut all_aborted = !edges.is_empty();
                let dominance = if edges.len() >= 2 {
                    CORNER_AXIS_DOMINANCE
                } else {
                    1.0
                };

                for &e in &edges {
                    let cal = self.edge_cal(e);
                    let deadzone = self.calibration.direction_deadzone.max(cal.activation_delta);
                    let (along, inward) = Self::edge_axes(e, x, y, start_x, start_y);
                    let along_abs = along.abs();
                    if along_abs >= deadzone
                        && along_abs >= inward.max(0.0) * dominance
                        && along_abs > best_along
                    {
                        best_along = along_abs;
                        activated = Some((e, along));
                    }
                    let this_aborted = inward > deadzone * INWARD_ABORT_MULTIPLIER
                        && (edges.len() >= 2 || inward > along_abs * 1.25);
                    if !this_aborted {
                        all_aborted = false;
                    }
                }

                if edges.is_empty() && has_corner_binding {
                    let deadzone = self
                        .calibration
                        .direction_deadzone
                        .max(self.calibration.right.activation_delta);
                    let drift = ((x - start_x).powi(2) + (y - start_y).powi(2)).sqrt();
                    if drift > deadzone * INWARD_ABORT_MULTIPLIER {
                        all_aborted = true;
                    }
                }

                if let Some((e, along)) = activated {
                    let cal = self.edge_cal(e).clone();
                    let mut output = GestureOutput {
                        lock_cursor: true,
                        actions: Vec::new(),
                        scrub_event: None,
                    };
                    let mut accum = along;
                    let mut is_video_seek = false;
                    if let Some(binding) = find_edge_binding(e, bindings) {
                        let inverted = match binding.trigger {
                            TriggerKind::EdgeSlider { inverted, .. } => inverted,
                            _ => false,
                        };
                        if matches!(binding.action, ActionKind::VideoSeekDelta { .. }) {
                            is_video_seek = true;
                            let signed_along = if inverted { -along } else { along };
                            if signed_along.abs() > 0.0 {
                                output.scrub_event = Some(ScrubEvent::Delta(signed_along));
                            }
                        }
                        let step = cal.step_delta.max(0.005);
                        let raw_steps = (accum / step).trunc() as i32;
                        if raw_steps != 0 {
                            accum -= raw_steps as f32 * step;
                            let signed = if inverted { -raw_steps } else { raw_steps };
                            let clamped = signed.clamp(i8::MIN as i32, i8::MAX as i32) as i8;
                            let act = scale_action(&binding.action, clamped);
                            if !matches!(act, ActionKind::None) {
                                output.actions.push(act);
                            }
                        }
                    }
                    let last_delta_sign = if along > 0.0 {
                        1
                    } else if along < 0.0 {
                        -1
                    } else {
                        0
                    };
                    self.pending_corner_tap = None;
                    self.state = GestureState::ActiveEdge {
                        contact_id,
                        edge: e,
                        accum_delta: accum,
                        last_axis: Self::edge_axis_pos(e, x, y),
                        last_timestamp_us: frame.timestamp_us,
                        ema_velocity: 0.0,
                        last_delta_sign,
                        is_video_seek,
                    };
                    return output;
                }

                if all_aborted {
                    self.pending_corner_tap = None;
                    self.state = GestureState::AbortedPassthrough;
                    return GestureOutput::default();
                }

                self.state = GestureState::Candidate {
                    contact_id,
                    edges,
                    corner,
                    start_x,
                    start_y,
                    last_x: x,
                    last_y: y,
                    start_us,
                    has_corner_binding,
                };
                GestureOutput {
                    lock_cursor: true,
                    actions: Vec::new(),
                    scrub_event: None,
                }
            }
            GestureState::ActiveEdge {
                contact_id,
                edge,
                mut accum_delta,
                last_axis,
                last_timestamp_us,
                mut ema_velocity,
                last_delta_sign,
                mut is_video_seek,
            } => {
                if contact.contact_id != contact_id {
                    self.state = GestureState::AbortedPassthrough;
                    return GestureOutput {
                        lock_cursor: false,
                        actions: Vec::new(),
                        scrub_event: if is_video_seek {
                            Some(ScrubEvent::End)
                        } else {
                            None
                        },
                    };
                }

                let cal = self.edge_cal(edge).clone();
                let current_axis = Self::edge_axis_pos(edge, x, y);
                let delta = Self::axis_signed_step_delta(edge, current_axis, last_axis);

                let dt_us = frame.timestamp_us.saturating_sub(last_timestamp_us);
                let cur_sign = if delta > 0.0 {
                    1
                } else if delta < 0.0 {
                    -1
                } else {
                    0
                };
                if dt_us > VELOCITY_PAUSE_RESET_US
                    || (cur_sign != 0 && last_delta_sign != 0 && cur_sign != last_delta_sign)
                {
                    ema_velocity = 0.0;
                } else if dt_us > 0 {
                    let dt_s = (dt_us as f32 / 1_000_000.0).clamp(0.001, 0.25);
                    let inst_vel = delta.abs() / dt_s;
                    ema_velocity =
                        VELOCITY_EMA_ALPHA * inst_vel + (1.0 - VELOCITY_EMA_ALPHA) * ema_velocity;
                }

                let mut output = GestureOutput {
                    lock_cursor: true,
                    actions: Vec::new(),
                    scrub_event: None,
                };

                if let Some(binding) = find_edge_binding(edge, bindings) {
                    let max_mult =
                        max_acceleration_for_action(&binding.action, &self.calibration.acceleration);
                    let mult = acceleration_multiplier(ema_velocity, max_mult);
                    let scaled_delta = delta * mult;
                    accum_delta += scaled_delta;

                    let inverted = match binding.trigger {
                        TriggerKind::EdgeSlider { inverted, .. } => inverted,
                        _ => false,
                    };
                    if matches!(binding.action, ActionKind::VideoSeekDelta { .. }) {
                        is_video_seek = true;
                        let signed_delta = if inverted { -scaled_delta } else { scaled_delta };
                        if signed_delta.abs() > 0.0 {
                            output.scrub_event = Some(ScrubEvent::Delta(signed_delta));
                        }
                    } else {
                        is_video_seek = false;
                    }
                    let step = cal.step_delta.max(0.005);
                    let raw_steps = (accum_delta / step).trunc() as i32;
                    if raw_steps != 0 {
                        accum_delta -= raw_steps as f32 * step;
                        let signed = if inverted { -raw_steps } else { raw_steps };
                        let clamped = signed.clamp(i8::MIN as i32, i8::MAX as i32) as i8;
                        let act = scale_action(&binding.action, clamped);
                        if !matches!(act, ActionKind::None) {
                            output.actions.push(act);
                        }
                    }
                } else {
                    accum_delta += delta;
                }

                self.state = GestureState::ActiveEdge {
                    contact_id,
                    edge,
                    accum_delta,
                    last_axis: current_axis,
                    last_timestamp_us: frame.timestamp_us,
                    ema_velocity,
                    last_delta_sign: if cur_sign != 0 {
                        cur_sign
                    } else {
                        last_delta_sign
                    },
                    is_video_seek,
                };
                output
            }
        }
    }
}

fn find_edge_binding(edge: EdgeId, bindings: &[ZoneBinding]) -> Option<&ZoneBinding> {
    bindings.iter().find(|b| {
        b.enabled
            && !matches!(b.action, ActionKind::None)
            && matches!(b.trigger, TriggerKind::EdgeSlider { edge: e, .. } if e == edge)
    })
}

fn find_corner_binding(corner: CornerId, bindings: &[ZoneBinding]) -> Option<&ZoneBinding> {
    bindings.iter().find(|b| {
        b.enabled
            && !matches!(b.action, ActionKind::None)
            && matches!(b.trigger, TriggerKind::CornerTap { corner: c, tap_count } if c == corner && (tap_count == 1 || tap_count == 2))
    })
}

fn acceleration_multiplier(ema_velocity: f32, max_mult: f32) -> f32 {
    if max_mult <= 1.0 || ema_velocity <= ACCEL_VEL_LOW {
        return 1.0;
    }
    let t = ((ema_velocity - ACCEL_VEL_LOW) / (ACCEL_VEL_HIGH - ACCEL_VEL_LOW)).clamp(0.0, 1.0);
    1.0 + t * (max_mult - 1.0)
}

fn max_acceleration_for_action(action: &ActionKind, cfg: &AccelerationConfig) -> f32 {
    if !cfg.enabled {
        return 1.0;
    }
    match action {
        ActionKind::VolumeDelta(_) => cfg.volume_max_mult.max(1.0),
        ActionKind::BrightnessDelta(_) => cfg.brightness_max_mult.max(1.0),
        ActionKind::VideoSeekDelta { .. } => cfg.video_seek_max_mult.max(1.0),
        _ => 1.0,
    }
}

fn scale_action(base: &ActionKind, steps: i8) -> ActionKind {
    match base {
        ActionKind::VolumeDelta(unit) => ActionKind::VolumeDelta(unit.saturating_mul(steps)),
        ActionKind::BrightnessDelta(unit) => ActionKind::BrightnessDelta(unit.saturating_mul(steps)),
        ActionKind::BacklightDelta(unit) => ActionKind::BacklightDelta(unit.saturating_mul(steps)),
        ActionKind::VideoSeekDelta { delta, mode } => ActionKind::VideoSeekDelta {
            delta: delta.saturating_mul(steps),
            mode: *mode,
        },
        ActionKind::VirtualDesktopDelta(unit) => {
            ActionKind::VirtualDesktopDelta(unit.saturating_mul(steps))
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::VideoSeekMode;
    use crate::types::PtpDeviceCaps;

    fn test_calibration(left_low_conf: bool, right_low_conf: bool) -> CalibrationSpec {
        let edge = |band_min, band_max, allow_low_confidence| EdgeCalibration {
            band_min,
            band_max,
            bezel_min: band_min,
            bezel_max: band_max,
            allow_low_confidence,
            low_confidence_ratio: if allow_low_confidence { 0.35 } else { 0.0 },
            activation_delta: 0.02,
            step_delta: 0.05,
            sample_count: 100,
        };
        CalibrationSpec {
            device_id: "test".into(),
            caps: PtpDeviceCaps {
                x_min: 0,
                x_max: 1000,
                y_min: 0,
                y_max: 1000,
            },
            left: edge(0.0, 0.08, left_low_conf),
            top: edge(0.0, 0.10, false),
            right: edge(0.92, 1.0, right_low_conf),
            bottom: edge(0.90, 1.0, false),
            corner_inset: 0.03,
            direction_deadzone: 0.03,
            acceleration: AccelerationConfig::default(),
        }
    }

    fn frame(ts: u64, contact_count: u32, contacts: Vec<TouchContact>) -> TouchFrame {
        TouchFrame {
            timestamp_us: ts,
            contact_count,
            contacts,
        }
    }

    fn contact(id: u32, x: f32, y: f32, tip: bool, conf: bool) -> TouchContact {
        TouchContact {
            contact_id: id,
            x_raw: (x * 1000.0) as i32,
            y_raw: (y * 1000.0) as i32,
            x_norm: x,
            y_norm: y,
            tip_switch: tip,
            confidence: conf,
        }
    }

    fn default_bindings() -> Vec<ZoneBinding> {
        vec![
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Right,
                    inverted: false,
                },
                action: ActionKind::VolumeDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Left,
                    inverted: false,
                },
                action: ActionKind::BrightnessDelta(1),
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::EdgeSlider {
                    edge: EdgeId::Bottom,
                    inverted: false,
                },
                action: ActionKind::VideoSeekDelta {
                    delta: 1,
                    mode: VideoSeekMode::Arrows,
                },
                enabled: true,
            },
            ZoneBinding {
                trigger: TriggerKind::CornerTap {
                    corner: CornerId::TopRight,
                    tap_count: 1,
                },
                action: ActionKind::MuteToggle,
                enabled: true,
            },
        ]
    }

    #[test]
    fn test_right_edge_vertical_slide_locks_cursor_and_emits_volume_deltas() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = default_bindings();

        let o0 = engine.process_frame(&frame(0, 1, vec![contact(1, 0.96, 0.50, true, true)]), &bindings);
        assert!(o0.lock_cursor);
        assert!(o0.actions.is_empty());

        let o1 = engine.process_frame(&frame(10_000, 1, vec![contact(1, 0.96, 0.42, true, true)]), &bindings);
        assert!(o1.lock_cursor);
        assert!(o1.actions.contains(&ActionKind::VolumeDelta(1)));

        let o2 = engine.process_frame(&frame(20_000, 1, vec![contact(1, 0.96, 0.54, true, true)]), &bindings);
        assert!(o2.lock_cursor);
        assert!(o2.actions.iter().any(|a| matches!(a, ActionKind::VolumeDelta(d) if *d < 0)));

        let o3 = engine.process_frame(&frame(30_000, 0, vec![]), &bindings);
        assert!(!o3.lock_cursor);
    }

    #[test]
    fn test_edge_slider_respects_per_edge_confidence_policy() {
        let mut engine = GestureEngine::new(test_calibration(true, false));
        let bindings = default_bindings();

        let l0 = engine.process_frame(&frame(0, 1, vec![contact(1, 0.04, 0.50, true, false)]), &bindings);
        assert!(l0.lock_cursor);
        let l1 = engine.process_frame(&frame(10_000, 1, vec![contact(1, 0.04, 0.40, true, false)]), &bindings);
        assert!(l1.actions.contains(&ActionKind::BrightnessDelta(1)));
        engine.process_frame(&frame(20_000, 0, vec![]), &bindings);

        let r0 = engine.process_frame(&frame(30_000, 1, vec![contact(2, 0.96, 0.50, true, false)]), &bindings);
        assert!(!r0.lock_cursor);
        let r1 = engine.process_frame(&frame(40_000, 1, vec![contact(2, 0.96, 0.40, true, false)]), &bindings);
        assert!(r1.actions.is_empty());
    }

    #[test]
    fn test_inward_diagonal_motion_aborts_edge_capture() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = default_bindings();

        let o0 = engine.process_frame(&frame(0, 1, vec![contact(1, 0.03, 0.50, true, true)]), &bindings);
        assert!(o0.lock_cursor);

        let o1 = engine.process_frame(&frame(10_000, 1, vec![contact(1, 0.14, 0.505, true, true)]), &bindings);
        assert!(!o1.lock_cursor);
        assert!(o1.actions.is_empty());

        let o2 = engine.process_frame(&frame(20_000, 1, vec![contact(1, 0.14, 0.30, true, true)]), &bindings);
        assert!(!o2.lock_cursor);
        assert!(o2.actions.is_empty());
    }

    #[test]
    fn test_second_finger_cancels_pending_edge_slider() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = default_bindings();

        let o0 = engine.process_frame(&frame(0, 1, vec![contact(1, 0.96, 0.50, true, true)]), &bindings);
        assert!(o0.lock_cursor);

        let o1 = engine.process_frame(
            &frame(15_000, 2, vec![contact(1, 0.96, 0.49, true, true), contact(2, 0.60, 0.50, true, true)]),
            &bindings,
        );
        assert!(!o1.lock_cursor);
        assert!(o1.actions.is_empty());
    }

    #[test]
    fn test_top_right_single_corner_tap_emits_mute_toggle_without_firing_on_long_hold() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = default_bindings();

        let _ = engine.process_frame(&frame(0, 1, vec![contact(1, 0.96, 0.04, true, true)]), &bindings);
        let rel = engine.process_frame(&frame(100_000, 0, vec![]), &bindings);
        assert_eq!(rel.actions, vec![ActionKind::MuteToggle]);
        assert!(!rel.lock_cursor);

        let _ = engine.process_frame(&frame(200_000, 1, vec![contact(2, 0.96, 0.04, true, true)]), &bindings);
        let rel2 = engine.process_frame(&frame(550_000, 0, vec![]), &bindings);
        assert!(rel2.actions.is_empty());
    }

    #[test]
    fn test_inactive_uniwill_slots_do_not_abort_single_finger_edge_slide() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = default_bindings();

        let contacts_down = vec![
            contact(4, 0.96, 0.50, true, true),
            contact(0, 0.0, 0.0, false, false),
            contact(0, 0.0, 0.0, false, false),
            contact(0, 0.0, 0.0, false, false),
        ];
        let o0 = engine.process_frame(&frame(0, 1, contacts_down), &bindings);
        assert!(o0.lock_cursor);

        let contacts_move = vec![
            contact(4, 0.96, 0.41, true, true),
            contact(0, 0.0, 0.0, false, false),
            contact(0, 0.0, 0.0, false, false),
            contact(0, 0.0, 0.0, false, false),
        ];
        let o1 = engine.process_frame(&frame(10_000, 1, contacts_move), &bindings);
        assert!(o1.lock_cursor);
        assert!(o1.actions.contains(&ActionKind::VolumeDelta(1)));
    }

    #[test]
    fn test_corner_origin_directional_disambiguation_locks_dominant_edge_for_all_corners() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let mut bindings = default_bindings();
        bindings.push(ZoneBinding {
            trigger: TriggerKind::EdgeSlider {
                edge: EdgeId::Top,
                inverted: false,
            },
            action: ActionKind::BacklightDelta(1),
            enabled: true,
        });

        let cases = [
            // (start_x, start_y, end_x, end_y, label, predicate)
            (
                0.04,
                0.04,
                0.15,
                0.045,
                "TopLeft right -> Top",
                (|a: &ActionKind| matches!(a, ActionKind::BacklightDelta(d) if *d > 0)) as fn(&ActionKind) -> bool,
            ),
            (
                0.04,
                0.04,
                0.045,
                0.15,
                "TopLeft down -> Left",
                (|a: &ActionKind| matches!(a, ActionKind::BrightnessDelta(d) if *d < 0)) as fn(&ActionKind) -> bool,
            ),
            (
                0.96,
                0.04,
                0.85,
                0.045,
                "TopRight left -> Top",
                (|a: &ActionKind| matches!(a, ActionKind::BacklightDelta(d) if *d < 0)) as fn(&ActionKind) -> bool,
            ),
            (
                0.96,
                0.04,
                0.955,
                0.15,
                "TopRight down -> Right",
                (|a: &ActionKind| matches!(a, ActionKind::VolumeDelta(d) if *d < 0)) as fn(&ActionKind) -> bool,
            ),
            (
                0.04,
                0.96,
                0.15,
                0.955,
                "BottomLeft right -> Bottom",
                (|a: &ActionKind| matches!(a, ActionKind::VideoSeekDelta { delta, .. } if *delta > 0)) as fn(&ActionKind) -> bool,
            ),
            (
                0.04,
                0.96,
                0.045,
                0.85,
                "BottomLeft up -> Left",
                (|a: &ActionKind| matches!(a, ActionKind::BrightnessDelta(d) if *d > 0)) as fn(&ActionKind) -> bool,
            ),
            (
                0.96,
                0.96,
                0.85,
                0.955,
                "BottomRight left -> Bottom",
                (|a: &ActionKind| matches!(a, ActionKind::VideoSeekDelta { delta, .. } if *delta < 0)) as fn(&ActionKind) -> bool,
            ),
            (
                0.96,
                0.96,
                0.955,
                0.85,
                "BottomRight up -> Right",
                (|a: &ActionKind| matches!(a, ActionKind::VolumeDelta(d) if *d > 0)) as fn(&ActionKind) -> bool,
            ),
        ];

        let mut ts = 0u64;
        for (idx, (sx, sy, ex, ey, label, pred)) in cases.into_iter().enumerate() {
            let cid = (idx + 1) as u32;
            let o0 = engine.process_frame(&frame(ts, 1, vec![contact(cid, sx, sy, true, true)]), &bindings);
            assert!(o0.lock_cursor, "{label}: down should lock cursor");
            ts += 10_000;
            let o1 = engine.process_frame(&frame(ts, 1, vec![contact(cid, ex, ey, true, true)]), &bindings);
            assert!(o1.lock_cursor, "{label}: slide should keep cursor locked");
            assert!(
                o1.actions.iter().any(pred),
                "{label}: unexpected actions {:?}",
                o1.actions
            );
            ts += 10_000;
            engine.process_frame(&frame(ts, 0, vec![]), &bindings);
            ts += 10_000;
        }

        // 45-degree diagonal inward from TopLeft aborts cleanly
        let d0 = engine.process_frame(&frame(ts, 1, vec![contact(20, 0.04, 0.04, true, true)]), &bindings);
        assert!(d0.lock_cursor);
        ts += 10_000;
        let d1 = engine.process_frame(&frame(ts, 1, vec![contact(20, 0.13, 0.13, true, true)]), &bindings);
        assert!(!d1.lock_cursor, "45-degree inward diagonal should abort");
        assert!(d1.actions.is_empty());
        ts += 10_000;
        engine.process_frame(&frame(ts, 0, vec![]), &bindings);
        ts += 10_000;

        // Quick tap inside TopRight deadzone still fires CornerTap MuteToggle
        let _ = engine.process_frame(&frame(ts, 1, vec![contact(21, 0.96, 0.04, true, true)]), &bindings);
        ts += 90_000;
        let _ = engine.process_frame(&frame(ts, 1, vec![contact(21, 0.95, 0.055, true, true)]), &bindings);
        ts += 30_000;
        let rel = engine.process_frame(&frame(ts, 0, vec![]), &bindings);
        assert_eq!(rel.actions, vec![ActionKind::MuteToggle]);
        assert!(!rel.lock_cursor);
        ts += 10_000;

        // Dragging out of a tap-only corner releases cursor lock
        let tap_only = vec![ZoneBinding {
            trigger: TriggerKind::CornerTap {
                corner: CornerId::TopRight,
                tap_count: 1,
            },
            action: ActionKind::MuteToggle,
            enabled: true,
        }];
        let t0 = engine.process_frame(&frame(ts, 1, vec![contact(22, 0.96, 0.04, true, true)]), &tap_only);
        assert!(t0.lock_cursor);
        ts += 10_000;
        let t1 = engine.process_frame(&frame(ts, 1, vec![contact(22, 0.85, 0.15, true, true)]), &tap_only);
        assert!(!t1.lock_cursor, "dragging out of tap-only corner should release cursor lock");
        assert!(t1.actions.is_empty());
    }

    #[test]
    fn test_pre_lock_deadzone_blocks_micro_jitter_and_curved_start_tolerates_drift() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = default_bindings();

        // Micro-jitter under direction_deadzone (0.03) stays in Candidate without emitting actions
        let o0 = engine.process_frame(&frame(0, 1, vec![contact(1, 0.96, 0.50, true, true)]), &bindings);
        assert!(o0.lock_cursor);
        let j1 = engine.process_frame(&frame(10_000, 1, vec![contact(1, 0.96, 0.478, true, true)]), &bindings);
        assert!(j1.lock_cursor);
        assert!(j1.actions.is_empty(), "micro movement < deadzone must not trigger");
        let j2 = engine.process_frame(&frame(20_000, 1, vec![contact(1, 0.955, 0.520, true, true)]), &bindings);
        assert!(j2.lock_cursor);
        assert!(j2.actions.is_empty());
        engine.process_frame(&frame(30_000, 0, vec![]), &bindings);

        // Curved start with moderate inward drift (0.06 < 0.03 * 2.5 = 0.075) survives Candidate and locks
        let c0 = engine.process_frame(&frame(40_000, 1, vec![contact(2, 0.96, 0.50, true, true)]), &bindings);
        assert!(c0.lock_cursor);
        let c1 = engine.process_frame(&frame(50_000, 1, vec![contact(2, 0.90, 0.49, true, true)]), &bindings);
        assert!(c1.lock_cursor, "moderate inward drift should not abort Candidate");
        assert!(c1.actions.is_empty());
        let c2 = engine.process_frame(&frame(60_000, 1, vec![contact(2, 0.90, 0.42, true, true)]), &bindings);
        assert!(c2.lock_cursor);
        assert!(
            c2.actions.iter().any(|a| matches!(a, ActionKind::VolumeDelta(d) if *d > 0)),
            "curved start should lock Right edge once along-edge dominates, got {:?}",
            c2.actions
        );

        // Once ActiveEdge is locked, large perpendicular drift inward must NOT abort
        let c3 = engine.process_frame(&frame(70_000, 1, vec![contact(2, 0.55, 0.35, true, true)]), &bindings);
        assert!(c3.lock_cursor, "ActiveEdge must survive perpendicular drift");
        assert!(
            c3.actions.iter().any(|a| matches!(a, ActionKind::VolumeDelta(d) if *d > 0)),
            "ActiveEdge should keep emitting volume steps despite inward drift, got {:?}",
            c3.actions
        );
    }

    #[test]
    fn test_velocity_acceleration_scales_fast_slides_and_keeps_slow_slides_precise() {
        let bindings = default_bindings();

        // 1. Slow volume slide stays at 1x (0.005 per 10ms -> vel = 0.5 <= 0.6)
        let mut slow = GestureEngine::new(test_calibration(false, false));
        let mut total_slow = 0i32;
        let mut y = 0.80f32;
        let mut ts = 0u64;
        slow.process_frame(&frame(ts, 1, vec![contact(1, 0.96, y, true, true)]), &bindings);
        // Activate slowly past deadzone (0.03)
        for _ in 0..8 {
            ts += 10_000;
            y -= 0.005;
            let out = slow.process_frame(&frame(ts, 1, vec![contact(1, 0.96, y, true, true)]), &bindings);
            for a in out.actions {
                if let ActionKind::VolumeDelta(d) = a {
                    total_slow += d as i32;
                }
            }
        }
        // Move another 0.20 slowly (40 frames * 0.005)
        for _ in 0..40 {
            ts += 10_000;
            y -= 0.005;
            let out = slow.process_frame(&frame(ts, 1, vec![contact(1, 0.96, y, true, true)]), &bindings);
            for a in out.actions {
                if let ActionKind::VolumeDelta(d) = a {
                    total_slow += d as i32;
                }
            }
        }
        // Total travel = 0.24; step = 0.05 -> 4 steps at 1x
        assert_eq!(total_slow, 4, "slow slide must stay strictly 1x");

        // 2. Fast volume slide accelerates past 1x and is capped at volume_max_mult (3.0)
        let mut fast = GestureEngine::new(test_calibration(false, false));
        let mut total_fast = 0i32;
        let mut y = 0.90f32;
        let mut ts = 0u64;
        fast.process_frame(&frame(ts, 1, vec![contact(2, 0.96, y, true, true)]), &bindings);
        ts += 10_000;
        y -= 0.06; // activation
        let act_out = fast.process_frame(&frame(ts, 1, vec![contact(2, 0.96, y, true, true)]), &bindings);
        for a in act_out.actions {
            if let ActionKind::VolumeDelta(d) = a {
                total_fast += d as i32;
            }
        }
        // Fast travel = 0.40 in 10 frames of 0.04 per 10ms (vel = 4.0)
        for _ in 0..10 {
            ts += 10_000;
            y -= 0.04;
            let out = fast.process_frame(&frame(ts, 1, vec![contact(2, 0.96, y, true, true)]), &bindings);
            for a in out.actions {
                if let ActionKind::VolumeDelta(d) = a {
                    total_fast += d as i32;
                }
            }
        }
        // Unaccelerated max for 0.46 travel / 0.05 step is 9; capped 3x upper bound <= 25
        assert!(
            total_fast > 14,
            "fast volume slide should accelerate significantly, got {total_fast}"
        );
        assert!(
            total_fast <= 26,
            "fast volume slide should respect volume_max_mult cap, got {total_fast}"
        );

        // 3. Fast VideoSeek slide accelerates more than volume (max 4.0x)
        let mut seek_fast = GestureEngine::new(test_calibration(false, false));
        let mut total_seek = 0i32;
        let mut x = 0.10f32;
        let mut ts = 0u64;
        seek_fast.process_frame(&frame(ts, 1, vec![contact(3, x, 0.95, true, true)]), &bindings);
        ts += 10_000;
        x += 0.06;
        let s0 = seek_fast.process_frame(&frame(ts, 1, vec![contact(3, x, 0.95, true, true)]), &bindings);
        for a in s0.actions {
            if let ActionKind::VideoSeekDelta { delta, .. } = a {
                total_seek += delta as i32;
            }
        }
        for _ in 0..10 {
            ts += 10_000;
            x += 0.04;
            let out = seek_fast.process_frame(&frame(ts, 1, vec![contact(3, x, 0.95, true, true)]), &bindings);
            for a in out.actions {
                if let ActionKind::VideoSeekDelta { delta, .. } = a {
                    total_seek += delta as i32;
                }
            }
        }
        assert!(
            total_seek > total_fast,
            "video seek max_mult (4x) should exceed volume max_mult (3x): seek={total_seek} vol={total_fast}"
        );
        assert!(
            total_seek <= 34,
            "video seek slide should respect video_seek_max_mult cap, got {total_seek}"
        );

        // 4. Perpendicular jitter during a slow ActiveEdge slide must NOT inflate velocity
        let mut jitter = GestureEngine::new(test_calibration(false, false));
        let mut total_jitter = 0i32;
        let mut y = 0.80f32;
        let mut ts = 0u64;
        jitter.process_frame(&frame(ts, 1, vec![contact(4, 0.96, y, true, true)]), &bindings);
        // Lock ActiveEdge cleanly past deadzone (0.03)
        for _ in 0..8 {
            ts += 10_000;
            y -= 0.005;
            let out = jitter.process_frame(&frame(ts, 1, vec![contact(4, 0.96, y, true, true)]), &bindings);
            for a in out.actions {
                if let ActionKind::VolumeDelta(d) = a {
                    total_jitter += d as i32;
                }
            }
        }
        // Now inject large perpendicular jitter while sliding slowly along the edge axis
        for i in 0..40 {
            ts += 10_000;
            y -= 0.005;
            let x_jit = if i % 2 == 0 { 0.70 } else { 0.98 };
            let out = jitter.process_frame(&frame(ts, 1, vec![contact(4, x_jit, y, true, true)]), &bindings);
            for a in out.actions {
                if let ActionKind::VolumeDelta(d) = a {
                    total_jitter += d as i32;
                }
            }
        }
        assert_eq!(total_jitter, 4, "perpendicular jitter must not inflate velocity");

        // 5. BacklightDelta stays 1x even on a fast slide
        let mut bl_bindings = default_bindings();
        bl_bindings.push(ZoneBinding {
            trigger: TriggerKind::EdgeSlider {
                edge: EdgeId::Top,
                inverted: false,
            },
            action: ActionKind::BacklightDelta(1),
            enabled: true,
        });
        let mut bl_engine = GestureEngine::new(test_calibration(false, false));
        let mut total_bl = 0i32;
        let mut x = 0.10f32;
        let mut ts = 0u64;
        bl_engine.process_frame(&frame(ts, 1, vec![contact(5, x, 0.04, true, true)]), &bl_bindings);
        ts += 10_000;
        x += 0.06;
        let b0 = bl_engine.process_frame(&frame(ts, 1, vec![contact(5, x, 0.04, true, true)]), &bl_bindings);
        for a in b0.actions {
            if let ActionKind::BacklightDelta(d) = a {
                total_bl += d as i32;
            }
        }
        for _ in 0..10 {
            ts += 10_000;
            x += 0.04;
            let out = bl_engine.process_frame(&frame(ts, 1, vec![contact(5, x, 0.04, true, true)]), &bl_bindings);
            for a in out.actions {
                if let ActionKind::BacklightDelta(d) = a {
                    total_bl += d as i32;
                }
            }
        }
        assert_eq!(total_bl, 9, "BacklightDelta must stay 1x regardless of slide velocity");
    }

    #[test]
    fn test_video_seek_emits_continuous_scrub_deltas_and_end_on_lift() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = default_bindings();

        let o0 = engine.process_frame(&frame(0, 1, vec![contact(1, 0.20, 0.95, true, true)]), &bindings);
        assert_eq!(o0.scrub_event, None);

        let o1 = engine.process_frame(&frame(10_000, 1, vec![contact(1, 0.24, 0.95, true, true)]), &bindings);
        match o1.scrub_event {
            Some(ScrubEvent::Delta(d)) => assert!((d - 0.04).abs() < 1e-4, "expected +0.04, got {d}"),
            other => panic!("expected ScrubEvent::Delta on activation, got {other:?}"),
        }

        // Tiny sub-step movement (< step_delta 0.05) still emits continuous ScrubEvent::Delta
        let o2 = engine.process_frame(&frame(20_000, 1, vec![contact(1, 0.248, 0.95, true, true)]), &bindings);
        assert!(o2.actions.is_empty(), "tiny move should not emit discrete step");
        match o2.scrub_event {
            Some(ScrubEvent::Delta(d)) => assert!(d > 0.0 && d < 0.02, "expected small positive delta, got {d}"),
            other => panic!("expected ScrubEvent::Delta on tiny move, got {other:?}"),
        }

        // Finger lift emits ScrubEvent::End
        let o3 = engine.process_frame(&frame(30_000, 0, vec![]), &bindings);
        assert_eq!(o3.scrub_event, Some(ScrubEvent::End));

        // Inverted binding negates ScrubEvent::Delta
        let inv_bindings = vec![ZoneBinding {
            trigger: TriggerKind::EdgeSlider {
                edge: EdgeId::Bottom,
                inverted: true,
            },
            action: ActionKind::VideoSeekDelta {
                delta: 1,
                mode: VideoSeekMode::Arrows,
            },
            enabled: true,
        }];
        engine.process_frame(&frame(40_000, 1, vec![contact(2, 0.20, 0.95, true, true)]), &inv_bindings);
        let i1 = engine.process_frame(&frame(50_000, 1, vec![contact(2, 0.25, 0.95, true, true)]), &inv_bindings);
        match i1.scrub_event {
            Some(ScrubEvent::Delta(d)) => assert!(d < 0.0, "inverted scrub delta must be negative, got {d}"),
            other => panic!("expected negative ScrubEvent::Delta, got {other:?}"),
        }
    }

    #[test]
    fn test_corner_double_tap_requires_two_taps_within_window() {
        let mut engine = GestureEngine::new(test_calibration(false, false));
        let bindings = vec![ZoneBinding {
            trigger: TriggerKind::CornerTap {
                corner: CornerId::TopRight,
                tap_count: 2,
            },
            action: ActionKind::MuteToggle,
            enabled: true,
        }];

        // Single tap does not fire
        let _ = engine.process_frame(&frame(0, 1, vec![contact(1, 0.96, 0.04, true, true)]), &bindings);
        let lift1 = engine.process_frame(&frame(80_000, 0, vec![]), &bindings);
        assert!(lift1.actions.is_empty());

        // Second tap within 350ms fires
        let _ = engine.process_frame(&frame(250_000, 1, vec![contact(2, 0.96, 0.04, true, true)]), &bindings);
        let lift2 = engine.process_frame(&frame(330_000, 0, vec![]), &bindings);
        assert_eq!(lift2.actions, vec![ActionKind::MuteToggle]);

        // Tap followed by tap > 350ms later does not fire
        let _ = engine.process_frame(&frame(1_000_000, 1, vec![contact(3, 0.96, 0.04, true, true)]), &bindings);
        let lift3 = engine.process_frame(&frame(1_080_000, 0, vec![]), &bindings);
        assert!(lift3.actions.is_empty());

        let _ = engine.process_frame(&frame(1_500_000, 1, vec![contact(4, 0.96, 0.04, true, true)]), &bindings);
        let lift4 = engine.process_frame(&frame(1_580_000, 0, vec![]), &bindings);
        assert!(lift4.actions.is_empty());
    }
}
