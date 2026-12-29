//! Flight timing is decided at launch, retarget or release, never per frame.

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_physics::{FlipFlight4D, HeroRect};

use super::engine::ProjectionEngine;
use super::table::REDUCED_MOTION_FADE_MS;
use crate::{AdaptiveDurationSpec, MotionPreference, rect_transition_duration_ms};

/// One running projection animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Flight {
    pub f: FlipFlight4D,
    /// Painted in the top layer (shared elements escape ancestor clips and z-order).
    pub promote: bool,
    /// Shared-element flight (content mode and cross-fade apply).
    pub shared: bool,
    /// Still-mounted source flying along (`CrossFade`).
    pub partner: NodeId,
    /// Reduced-motion cross-fade: elapsed seconds (no movement).
    pub fade: Option<f32>,
    /// Settled away from the laid-out box (a cancelled scrub): held, not stepped.
    pub hold: bool,
    /// Real seconds left in an adaptive flight. Scrubbing pauses this clock.
    remaining: Option<f32>,
}

impl Flight {
    #[inline]
    pub(crate) fn progress(&self) -> f32 {
        match self.fade {
            Some(t) => (t * 1000.0 / REDUCED_MOTION_FADE_MS as f32).clamp(0.0, 1.0),
            None => self.f.sample().progress.clamp(0.0, 1.0),
        }
    }
}

pub(super) fn layout_box(r: HeroRect) -> LayoutRect {
    LayoutRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

fn duration(from: HeroRect, to: HeroRect, spec: AdaptiveDurationSpec) -> f32 {
    rect_transition_duration_ms(layout_box(from), layout_box(to), spec, MotionPreference::Full) as f32 / 1000.0
}

impl Flight {
    /// Time the initialized solver, including any inherited or launch velocity.
    pub(super) fn start(f: FlipFlight4D, adaptive: Option<AdaptiveDurationSpec>) -> Option<Self> {
        let mut flight = Self {
            f,
            remaining: None,
            shared: false,
            promote: false,
            partner: NodeId::NULL,
            fade: None,
            hold: false,
        };
        if flight.restart_clock(adaptive) && !flight.hold_at_source() {
            return None;
        }
        Some(flight)
    }

    pub(super) fn remaining_s(&self) -> f32 {
        if self.f.is_scrubbing() {
            0.0
        } else {
            self.remaining.unwrap_or_else(|| self.f.settle_duration_s())
        }
    }

    /// Returns true if the new timing resolves to an immediate finish.
    pub(super) fn retarget(&mut self, to: HeroRect, adaptive: Option<AdaptiveDurationSpec>) -> bool {
        self.f.retarget_to(to);
        self.restart_clock(adaptive)
    }

    /// Use the same live geometry and velocity for the spring and its deadline.
    pub(super) fn restart_clock(&mut self, adaptive: Option<AdaptiveDurationSpec>) -> bool {
        self.remaining = adaptive.map(|spec| {
            let target = if self.f.is_forward() { self.f.to_rect() } else { self.f.from_rect() };
            duration(self.f.sample().current_rect, target, spec)
        });
        if let Some(seconds) = self.remaining {
            if seconds == 0.0 {
                return true;
            }
            self.f.retime_to_duration(seconds);
        }
        false
    }

    /// Cancelled gestures retain the exact source even if the last sampled
    /// timestamp fell just short of the deadline.
    fn hold_at_source(&mut self) -> bool {
        if self.fade.is_some() || self.f.is_forward() {
            return false;
        }
        self.f.snap_to_target();
        self.hold = true;
        true
    }

    pub(super) fn step(&mut self, dt: f32) -> bool {
        if let Some(remaining) = &mut self.remaining
            && !self.f.is_scrubbing()
        {
            *remaining -= dt;
            if *remaining <= 0.0 {
                return true;
            }
        }
        self.f.step(dt);
        self.f.is_settled()
    }
}

impl ProjectionEngine {
    /// Resolve natural, forced and zero-duration finishes identically.
    pub(super) fn finish_flight(&mut self, slot: u32) {
        if let Some(f) = self.node_mut(slot).and_then(|n| n.flight.as_mut())
            && !f.hold_at_source()
        {
            self.end_flight(slot);
        }
    }
}
