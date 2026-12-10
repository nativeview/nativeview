//! [`EdgeSwipeRecognizer`]: a drag that starts within a margin of a surface edge and moves
//! inwards (back navigation, opening a drawer).

use nativeview_abi::define_bitflags;
use nativeview_engine::ext::gesture::{GestureState, PointerSample};
use nativeview_engine::tracker::PointerKey;
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};

use super::{CustomGesturePayload, GestureAction, GestureRecognizer, RecognizerCx};
use crate::config::{CustomConfig, PointerFilter};
use crate::handle::RecognizerKindId;

define_bitflags! {
    /// Surface edges an [`EdgeSwipeRecognizer`] watches.
    pub struct ScreenEdge(u8) {
        /// Starts at `x <= margin`, moves right.
        const LEFT = 1 << 0;
        /// Starts at `x >= width - margin`, moves left.
        const RIGHT = 1 << 1;
        /// Starts at `y <= margin`, moves down.
        const TOP = 1 << 2;
        /// Starts at `y >= height - margin`, moves up.
        const BOTTOM = 1 << 3;
    }
}

/// Recognizes a single contact that goes down within `margin` dp of a watched surface edge and
/// travels inwards.
///
/// Parameters ([`EdgeSwipeRecognizer::config`]): `[edges, margin_dp, activation_dp, 0]`
/// (`0` margin = 20 dp, `0` activation = the OS slop). Events carry
/// `[edge bit, inward translation (dp), inward velocity (dp/s)]` as floats after the edge word.
/// Moving outwards, or sideways more than inwards before activating, fails it; a second contact
/// fails it before activation and is ignored after.
#[derive(Debug, Clone, Copy)]
pub struct EdgeSwipeRecognizer {
    key: Option<PointerKey>,
    edge: ScreenEdge,
    start: [f32; 2],
    inward: f32,
    velocity: VelocityTracker,
    last_inward: f32,
}

impl Default for EdgeSwipeRecognizer {
    fn default() -> Self {
        Self {
            key: None,
            edge: ScreenEdge::empty(),
            start: [0.0; 2],
            inward: 0.0,
            velocity: VelocityTracker::new(VelocityTrackerConfig::DRAG),
            last_inward: 0.0,
        }
    }
}

impl EdgeSwipeRecognizer {
    /// The kind id (`nv.gestures.edge_swipe`).
    pub const KIND: RecognizerKindId = RecognizerKindId::of("nv.gestures.edge_swipe");
    /// Default edge margin (dp).
    pub const DEFAULT_MARGIN_DP: f32 = 20.0;

    /// A leaf watching `edges` with a `margin_dp` start zone (`0` = 20 dp) that activates after
    /// `activation_dp` of inward travel (`0` = the OS slop).
    pub fn config(edges: ScreenEdge, margin_dp: f32, activation_dp: f32) -> CustomConfig {
        CustomConfig {
            kind_id: Self::KIND,
            params: [
                edges.bits() as u32,
                margin_dp.to_bits(),
                activation_dp.to_bits(),
                0,
            ],
            pointers: PointerFilter::DEFAULT,
        }
    }

    fn edge_at(cx: &RecognizerCx, x: f32, y: f32) -> Option<ScreenEdge> {
        let edges = ScreenEdge::from_bits_truncate(cx.params[0] as u8);
        let m = cx.param_f32(1);
        let m = if m.is_finite() && m > 0.0 {
            m
        } else {
            Self::DEFAULT_MARGIN_DP
        };
        let [w, h] = cx.viewport;
        // Without a surface size (or outside it) there is no edge to start from.
        if !(w > 0.0 && h > 0.0 && (0.0..=w).contains(&x) && (0.0..=h).contains(&y)) {
            return None;
        }
        [
            (ScreenEdge::LEFT, x <= m),
            (ScreenEdge::RIGHT, x >= w - m),
            (ScreenEdge::TOP, y <= m),
            (ScreenEdge::BOTTOM, y >= h - m),
        ]
        .into_iter()
        .find(|&(e, hit)| hit && edges.contains(e))
        .map(|(e, _)| e)
    }

    /// `(inward, sideways)` travel from the start.
    fn travel(&self, x: f32, y: f32) -> (f32, f32) {
        let (dx, dy) = (x - self.start[0], y - self.start[1]);
        match self.edge {
            e if e == ScreenEdge::LEFT => (dx, dy.abs()),
            e if e == ScreenEdge::RIGHT => (-dx, dy.abs()),
            e if e == ScreenEdge::TOP => (dy, dx.abs()),
            _ => (-dy, dx.abs()),
        }
    }

    fn payload(&self, ts_ms: u64) -> CustomGesturePayload {
        let mut p =
            CustomGesturePayload::from_f32([0.0, self.inward, self.velocity.velocity_at(ts_ms)]);
        p.0[0] = self.edge.bits() as u32;
        p
    }
}

impl GestureRecognizer for EdgeSwipeRecognizer {
    fn kind_id(&self) -> RecognizerKindId {
        Self::KIND
    }

    fn reset(&mut self) {
        *self = Self::default();
    }

    fn on_pointer_down(&mut self, cx: &mut RecognizerCx, s: &PointerSample) -> GestureAction {
        if self.key.is_some() {
            return if cx.state == GestureState::Active {
                GestureAction::None
            } else {
                GestureAction::Fail
            };
        }
        let Some(edge) = Self::edge_at(cx, s.x, s.y) else {
            return GestureAction::Fail;
        };
        *self = Self {
            key: Some(s.key),
            edge,
            start: [s.x, s.y],
            ..Self::default()
        };
        self.velocity.start(s.timestamp.0 / 1_000);
        GestureAction::Begin
    }

    fn on_pointer_move(&mut self, cx: &mut RecognizerCx, s: &PointerSample) -> GestureAction {
        if self.key != Some(s.key) {
            return GestureAction::None;
        }
        let ts = s.timestamp.0 / 1_000;
        let (inward, sideways) = self.travel(s.x, s.y);
        self.velocity.record_at(inward - self.last_inward, ts);
        self.last_inward = inward;
        self.inward = inward;
        if cx.state == GestureState::Active {
            return GestureAction::Update(self.payload(ts));
        }
        let slop = cx.slop(s.key.kind);
        let a = cx.param_f32(2);
        let activation = if a.is_finite() && a > 0.0 { a } else { slop };
        if inward < -slop || (sideways > slop && sideways > inward) {
            GestureAction::Fail
        } else if inward >= activation {
            GestureAction::Activate(self.payload(ts))
        } else {
            GestureAction::None
        }
    }

    fn on_pointer_up(&mut self, cx: &mut RecognizerCx, s: &PointerSample) -> GestureAction {
        if self.key != Some(s.key) {
            return GestureAction::None;
        }
        if cx.state == GestureState::Active {
            GestureAction::End(self.payload(s.timestamp.0 / 1_000))
        } else {
            GestureAction::Fail
        }
    }

    fn on_pointer_cancel(&mut self, _cx: &mut RecognizerCx, key: PointerKey) -> GestureAction {
        if self.key == Some(key) {
            GestureAction::Cancel
        } else {
            GestureAction::None
        }
    }
}
