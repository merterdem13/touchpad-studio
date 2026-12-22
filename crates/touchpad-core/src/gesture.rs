use crate::calibration::{CalibrationSpec, EdgeCalibration};
use crate::config::{ActionKind, TriggerKind, ZoneBinding};
use crate::types::{CornerId, EdgeId, TouchContact, TouchFrame};

const TAP_MAX_DURATION_US: u64 = 220_000;
const DOUBLE_TAP_MAX_GAP_US: u64 = 350_000;
const INWARD_ABORT_MULTIPLIER: f32 = 1.5;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GestureOutput {
    pub lock_cursor: bool,
    pub actions: Vec<ActionKind>,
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
        let inset = self.calibration.corner_inset.max(0.0);
        let in_vertical_span =
            y >= self.calibration.top.band_max + inset && y <= self.calibration.bottom.band_min - inset;
        let in_horizontal_span =
            x >= self.calibration.left.band_max + inset && x <= self.calibration.right.band_min - inset;

        let candidates = [
            (EdgeId::Left, x <= self.calibration.left.band_max && in_vertical_span),
            (EdgeId::Right, x >= self.calibration.right.band_min && in_vertical_span),
            (EdgeId::Top, y <= self.calibration.top.band_max && in_horizontal_span),
            (EdgeId::Bottom, y >= self.calibration.bottom.band_min && in_horizontal_span),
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
            if let GestureState::Candidate {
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
                if duration <= TAP_MAX_DURATION_US && drift <= act_delta * 1.5 {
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
            self.pending_corner_tap = None;
            self.state = GestureState::AbortedPassthrough;
            return GestureOutput::default();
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

                for &e in &edges {
                    let cal = self.edge_cal(e);
                    let (along, inward) = Self::edge_axes(e, x, y, start_x, start_y);
                    let along_abs = along.abs();
                    if along_abs >= cal.activation_delta && along_abs >= inward && along_abs > best_along {
                        best_along = along_abs;
                        activated = Some((e, along));
                    }
                    let this_aborted = inward > cal.activation_delta * INWARD_ABORT_MULTIPLIER
                        && inward > along_abs;
                    if !this_aborted {
                        all_aborted = false;
                    }
                }

                if let Some((e, along)) = activated {
                    let cal = self.edge_cal(e).clone();
                    let mut output = GestureOutput {
                        lock_cursor: true,
                        actions: Vec::new(),
                    };
                    let mut accum = along;
                    if let Some(binding) = find_edge_binding(e, bindings) {
                        let inverted = match binding.trigger {
                            TriggerKind::EdgeSlider { inverted, .. } => inverted,
                            _ => false,
                        };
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
                    self.pending_corner_tap = None;
                    self.state = GestureState::ActiveEdge {
                        contact_id,
                        edge: e,
                        accum_delta: accum,
                        last_axis: Self::edge_axis_pos(e, x, y),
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
                }
            }
            GestureState::ActiveEdge {
                contact_id,
                edge,
                mut accum_delta,
                last_axis,
            } => {
                if contact.contact_id != contact_id {
                    self.state = GestureState::AbortedPassthrough;
                    return GestureOutput::default();
                }

                let cal = self.edge_cal(edge).clone();
                let current_axis = Self::edge_axis_pos(edge, x, y);
                let delta = Self::axis_signed_step_delta(edge, current_axis, last_axis);
                accum_delta += delta;

                let mut output = GestureOutput {
                    lock_cursor: true,
                    actions: Vec::new(),
                };

                if let Some(binding) = find_edge_binding(edge, bindings) {
                    let inverted = match binding.trigger {
                        TriggerKind::EdgeSlider { inverted, .. } => inverted,
                        _ => false,
                    };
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
                }

                self.state = GestureState::ActiveEdge {
                    contact_id,
                    edge,
                    accum_delta,
                    last_axis: current_axis,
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
    fn test_corner_isolation_prevents_edge_activation_and_inset_slides_work() {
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

        // Touch inside top-right corner box (x >= 0.92, y <= 0.10) must NOT activate Top or Right slider
        let c0 = engine.process_frame(&frame(0, 1, vec![contact(1, 0.96, 0.05, true, true)]), &bindings);
        assert!(c0.lock_cursor);
        let c1 = engine.process_frame(&frame(10_000, 1, vec![contact(1, 0.75, 0.05, true, true)]), &bindings);
        assert!(c1.actions.is_empty(), "corner box touch must not trigger Top edge slider, got {:?}", c1.actions);
        engine.process_frame(&frame(20_000, 0, vec![]), &bindings);

        // Touch inside inset margin just below top-right corner (y = 0.115, within top.band_max 0.10 + inset 0.03 = 0.13)
        let i0 = engine.process_frame(&frame(30_000, 1, vec![contact(2, 0.96, 0.115, true, true)]), &bindings);
        assert!(!i0.lock_cursor, "touch in corner inset gap must not lock for Right edge slider");
        engine.process_frame(&frame(40_000, 0, vec![]), &bindings);

        // Top edge slide strictly inside inset-protected horizontal span [0.11, 0.89] activates cleanly
        let t0 = engine.process_frame(&frame(50_000, 1, vec![contact(3, 0.70, 0.05, true, true)]), &bindings);
        assert!(t0.lock_cursor);
        let t1 = engine.process_frame(&frame(60_000, 1, vec![contact(3, 0.50, 0.05, true, true)]), &bindings);
        assert!(t1.lock_cursor);
        assert!(
            t1.actions.iter().any(|a| matches!(a, ActionKind::BacklightDelta(d) if *d < 0)),
            "expected negative BacklightDelta, got {:?}",
            t1.actions
        );
        engine.process_frame(&frame(70_000, 0, vec![]), &bindings);

        // Bottom edge slide strictly inside inset-protected horizontal span activates cleanly
        let b0 = engine.process_frame(&frame(80_000, 1, vec![contact(4, 0.25, 0.95, true, true)]), &bindings);
        assert!(b0.lock_cursor);
        let b1 = engine.process_frame(&frame(90_000, 1, vec![contact(4, 0.45, 0.95, true, true)]), &bindings);
        assert!(b1.lock_cursor);
        assert!(
            b1.actions.iter().any(|a| matches!(a, ActionKind::VideoSeekDelta { delta, .. } if *delta > 0)),
            "expected positive VideoSeekDelta, got {:?}",
            b1.actions
        );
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
