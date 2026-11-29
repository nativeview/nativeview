//! Sparse, zero-allocation active scroll physics pool (`ScrollPhysicsPool`) owning only
//! currently animating/stretched `Scroll` containers (`0 B` on idle containers).

use nve_store::NodeId;

use super::scroll_physics::{ActiveScrollAxis, AxisPhase, ScrollPhysicsProfile};

/// Monotonic millisecond timestamp for scroll gesture velocity tracking and latch expiry.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScrollTimestampMs(pub u64);

impl ScrollTimestampMs {
    #[inline]
    pub const fn new(ms: u64) -> Self {
        Self(ms)
    }

    #[inline]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    #[inline]
    pub const fn saturating_sub(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }
}

/// Upper bound on concurrently active/stretched scroll containers tracked in [`ScrollPhysicsPool`].
pub const MAX_ACTIVE_SCROLL_ENTRIES: usize = 16;

/// Active scroll physics record for one animated/stretched `Scroll` container (`Copy`, 0 heap).
#[derive(Debug, Clone, Copy)]
pub struct ActiveScrollEntry {
    pub node: NodeId,
    pub x: ActiveScrollAxis,
    pub y: ActiveScrollAxis,
}

impl ActiveScrollEntry {
    #[inline]
    pub(crate) fn new(node: NodeId, x_pos: f32, y_pos: f32, now_ms: ScrollTimestampMs) -> Self {
        let x = ActiveScrollAxis {
            pos: x_pos,
            target: x_pos,
            last_input_ms: now_ms,
            ..Default::default()
        };
        let y = ActiveScrollAxis {
            pos: y_pos,
            target: y_pos,
            last_input_ms: now_ms,
            ..Default::default()
        };
        Self { node, x, y }
    }

    #[inline]
    pub(crate) fn last_activity_ms(&self) -> ScrollTimestampMs {
        self.x.last_input_ms.max(self.y.last_input_ms)
    }

    #[inline]
    pub(crate) fn axis_mut(&mut self, is_y: bool) -> &mut ActiveScrollAxis {
        if is_y { &mut self.y } else { &mut self.x }
    }

    #[inline]
    pub(crate) fn is_idle(&self) -> bool {
        self.x.is_idle() && self.y.is_idle()
    }

    #[inline]
    pub(crate) fn is_animating(&self) -> bool {
        self.x.phase.is_animating() || self.y.phase.is_animating()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct GestureLatch {
    pub target: NodeId,
    pub active_phase: bool,
    pub last_event_ms: ScrollTimestampMs,
}

/// Sparse, zero-allocation active scroll physics pool (0 bytes on idle containers; linear scan
/// over active entries, pruned immediately on settle).
#[derive(Debug, Clone)]
pub struct ScrollPhysicsPool {
    pub(crate) entries: Vec<ActiveScrollEntry>,
    pub(crate) latch: GestureLatch,
    pub(crate) profile: ScrollPhysicsProfile,
    pub(crate) reduced_motion: bool,
    pub(crate) synthetic_momentum: bool,
    pub(crate) step_visual_scratch: Vec<NodeId>,
    pub(crate) step_clamped_scratch: Vec<NodeId>,
}

impl Default for ScrollPhysicsPool {
    fn default() -> Self {
        Self::new(ScrollPhysicsProfile::platform_default())
    }
}

impl ScrollPhysicsPool {
    pub fn new(profile: ScrollPhysicsProfile) -> Self {
        Self {
            entries: Vec::new(),
            latch: GestureLatch::default(),
            profile,
            reduced_motion: false,
            // CRITICAL macOS rule: AppKit already delivers native OS momentum via winit PixelDelta
            // + TouchPhase (and collapses Cancelled into Ended). Never spawn synthetic Momentum
            // from PixelDelta on macOS by default.
            synthetic_momentum: cfg!(not(target_os = "macos")),
            step_visual_scratch: Vec::new(),
            step_clamped_scratch: Vec::new(),
        }
    }

    #[inline]
    pub fn profile(&self) -> ScrollPhysicsProfile {
        self.profile
    }

    #[inline]
    pub fn set_profile(&mut self, profile: ScrollPhysicsProfile) {
        self.profile = profile;
    }

    #[inline]
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            for e in &mut self.entries {
                if e.x.phase == AxisPhase::SmoothWheel {
                    e.x.pos = e.x.target.clamp(0.0, e.x.max);
                    e.x.phase = AxisPhase::Idle;
                }
                if e.y.phase == AxisPhase::SmoothWheel {
                    e.y.pos = e.y.target.clamp(0.0, e.y.max);
                    e.y.phase = AxisPhase::Idle;
                }
            }
            self.prune_idle();
        }
    }

    #[inline]
    pub fn synthetic_momentum(&self) -> bool {
        self.synthetic_momentum
    }

    #[inline]
    pub fn set_synthetic_momentum(&mut self, enabled: bool) {
        self.synthetic_momentum = enabled;
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.entries.iter().any(ActiveScrollEntry::is_animating)
    }

    #[inline]
    pub fn active_count(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn entry(&self, id: NodeId) -> Option<&ActiveScrollEntry> {
        self.entries.iter().find(|e| e.node == id)
    }

    #[inline]
    pub fn overscroll(&self, id: NodeId) -> (f32, f32) {
        if self.entries.is_empty() {
            return (0.0, 0.0);
        }
        self.entries
            .iter()
            .find(|e| e.node == id)
            .map_or((0.0, 0.0), |e| (e.x.overscroll, e.y.overscroll))
    }

    #[inline]
    pub(crate) fn entry_idx(&self, id: NodeId) -> Option<usize> {
        self.entries.iter().position(|e| e.node == id)
    }

    pub(crate) fn get_or_insert_idx(
        &mut self,
        id: NodeId,
        x_pos: f32,
        y_pos: f32,
        now_ms: ScrollTimestampMs,
    ) -> usize {
        if let Some(idx) = self.entry_idx(id) {
            return idx;
        }
        if self.entries.len() >= MAX_ACTIVE_SCROLL_ENTRIES {
            let mut evict_idx = 0usize;
            for (i, e) in self.entries.iter().enumerate().skip(1) {
                let best = &self.entries[evict_idx];
                let prefer = (!e.is_animating() && best.is_animating())
                    || (e.is_animating() == best.is_animating()
                        && e.last_activity_ms() < best.last_activity_ms());
                if prefer {
                    evict_idx = i;
                }
            }
            self.entries.swap_remove(evict_idx);
        }
        let idx = self.entries.len();
        self.entries
            .push(ActiveScrollEntry::new(id, x_pos, y_pos, now_ms));
        idx
    }

    #[inline]
    pub fn cancel_node(&mut self, id: NodeId) {
        if let Some(idx) = self.entry_idx(id) {
            self.entries.swap_remove(idx);
        }
        if self.latch.target == id {
            self.latch = GestureLatch::default();
        }
    }

    #[inline]
    pub(crate) fn prune_idle(&mut self) {
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].is_idle() {
                self.entries.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        self.entries.clear();
        self.latch = GestureLatch::default();
        self.step_visual_scratch.clear();
        self.step_clamped_scratch.clear();
    }

    /// Reconciles active physics bounds/offsets across layout commits without killing active
    /// momentum unless an explicit programmatic seek occurred.
    pub(crate) fn reconcile_node(
        &mut self,
        id: NodeId,
        new_pos: (f32, f32),
        max: (f32, f32),
        anchor_delta: (f32, f32),
        explicit_seek: bool,
    ) {
        let Some(idx) = self.entry_idx(id) else {
            return;
        };
        if explicit_seek {
            self.entries.swap_remove(idx);
            return;
        }
        let e = &mut self.entries[idx];
        reconcile_axis(&mut e.x, new_pos.0, max.0, anchor_delta.0);
        reconcile_axis(&mut e.y, new_pos.1, max.1, anchor_delta.1);
    }
}

#[inline]
fn reconcile_axis(axis: &mut ActiveScrollAxis, new_pos: f32, max: f32, anchor_delta: f32) {
    axis.max = max.max(0.0);
    if anchor_delta.abs() > 1e-4 {
        axis.pos = (axis.pos + anchor_delta).clamp(0.0, axis.max);
        axis.start_pos = (axis.start_pos + anchor_delta).clamp(0.0, axis.max);
        axis.target = (axis.target + anchor_delta).clamp(0.0, axis.max);
    } else {
        axis.pos = new_pos.clamp(0.0, axis.max);
        axis.target = axis.target.clamp(0.0, axis.max);
    }
}
