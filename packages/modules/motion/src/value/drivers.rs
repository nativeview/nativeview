//! Geometry-driven motion over caller-owned values (including scope-owned hooks).

use nativeview_engine::{LayoutRect, tracker::PointerType};

use super::{MotionValue, with_spring, with_timing};
use crate::{EasingCurve, SpringSpec};

/// A normalized spring response to the distance between a hovering pointer and an item.
/// Bind the output directly or map it to an item's scale or displacement.
#[derive(Debug)]
pub struct ProximityField {
    value: MotionValue,
    radius: f32,
    spring: SpringSpec,
    target: Option<f32>,
}

impl ProximityField {
    /// Drives a scalar source with a smooth falloff from one at the center to zero at `radius`.
    pub fn new(value: MotionValue, radius: f32, spring: SpringSpec) -> Self {
        Self { value, radius, spring, target: None }
    }

    /// The output source.
    pub fn value(&self) -> MotionValue {
        self.value
    }

    /// Updates a hover sample. Touch, invalid geometry and reduced motion clear hover immediately.
    pub fn update(&mut self, device: PointerType, pointer: [f32; 2], center: [f32; 2]) {
        let d = (pointer[0] - center[0]).hypot(pointer[1] - center[1]);
        if device == PointerType::Touch || !d.is_finite() || !self.radius.is_finite() || self.radius <= 0.0
            || self.value.values().with_arena_ref(|a| a.preference().is_reduced())
        {
            self.target = Some(0.0);
            self.value.animate(with_timing(0.0, 0, EasingCurve::Linear));
            return;
        }
        let p = (1.0 - d / self.radius).max(0.0);
        self.retarget(p * p * (3.0 - 2.0 * p));
    }

    /// Springs to rest on pointer leave or focus loss.
    pub fn leave(&mut self) {
        self.retarget(0.0);
    }

    fn retarget(&mut self, target: f32) {
        if self.target != Some(target) {
            self.target = Some(target);
            self.value.animate(with_spring(target, self.spring));
        }
    }
}

/// Interruptible reveal of an already laid-out box. Apply the returned box as a local
/// clip on the outer surface and leave the inner content at its full measured size.
#[derive(Debug, Clone, Copy)]
pub struct ClipUncover {
    progress: MotionValue,
    spring: SpringSpec,
}

impl ClipUncover {
    /// Uses an existing scalar source, normally initialized at zero or one.
    pub const fn new(progress: MotionValue, spring: SpringSpec) -> Self {
        Self { progress, spring }
    }

    /// Normalized presentation and velocity.
    pub const fn progress(self) -> MotionValue {
        self.progress
    }

    /// Reversals inherit both the current position and the spring's velocity.
    pub fn set_open(self, open: bool) {
        self.progress.animate(with_spring(if open { 1.0 } else { 0.0 }, self.spring));
    }

    /// Visible portion of a measured dimension, clamped during spring overshoot.
    pub fn extent(full: f32, progress: f32) -> f32 {
        if !full.is_finite() || !progress.is_finite() { return 0.0; }
        full.max(0.0) * progress.clamp(0.0, 1.0)
    }

    /// Local clip growing from the leading edge, mirrored in right-to-left layouts.
    pub fn rect(self, width: f32, height: f32, rtl: bool) -> LayoutRect {
        let width = Self::extent(width, 1.0);
        let shown = Self::extent(width, self.progress.get());
        LayoutRect {
            x: if rtl { width - shown } else { 0.0 },
            y: 0.0,
            width: shown,
            height: Self::extent(height, 1.0),
        }
    }
}
