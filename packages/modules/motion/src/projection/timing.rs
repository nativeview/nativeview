//! Flight timing is decided at launch, retarget or release, never per frame.

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_physics::{FlipFlight4D, HeroRect, SpringSpec};

use super::table::REDUCED_MOTION_FADE_MS;
use crate::{AdaptiveDurationSpec, MotionPreference, adaptive::retime_spring, rect_transition_duration_ms};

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
    /// A fresh flight fits the authored spring envelope to its new duration.
    /// Retargets keep the live solver, including each axis' velocity.
    pub(super) fn start(
        from: HeroRect,
        to: HeroRect,
        spring: SpringSpec,
        adaptive: Option<AdaptiveDurationSpec>,
        carried: Option<FlipFlight4D>,
    ) -> Option<Self> {
        let remaining = adaptive.map(|spec| duration(from, to, spec));
        if remaining == Some(0.0) {
            return None;
        }
        let f = if let Some(mut f) = carried {
            f.retarget_to(to);
            f
        } else {
            let natural = FlipFlight4D::new(from, to, spring);
            if let Some(seconds) = remaining {
                let rate = natural.settle_duration_s() / seconds;
                if rate > 0.0 {
                    FlipFlight4D::new(from, to, retime_spring(spring, rate))
                } else {
                    natural
                }
            } else {
                natural
            }
        };
        Some(Self {
            f,
            remaining,
            shared: false,
            promote: false,
            partner: NodeId::NULL,
            fade: None,
            hold: false,
        })
    }

    pub(super) fn remaining_s(&self) -> f32 {
        if self.f.is_scrubbing() {
            0.0
        } else {
            self.remaining.unwrap_or_else(|| self.f.settle_duration_s())
        }
    }

    pub(super) fn retarget(&mut self, to: HeroRect, adaptive: Option<AdaptiveDurationSpec>) {
        self.f.retarget_to(to);
        self.restart_clock(adaptive);
    }

    pub(super) fn restart_clock(&mut self, adaptive: Option<AdaptiveDurationSpec>) {
        self.remaining = adaptive.map(|spec| {
            let target = if self.f.is_forward() {
                self.f.to_rect()
            } else {
                self.f.from_rect()
            };
            duration(self.f.sample().current_rect, target, spec)
        });
    }

    /// Advance the spring without letting a slow tail exceed the cap.
    pub(super) fn step(&mut self, dt: f32) -> bool {
        if let Some(remaining) = &mut self.remaining
            && !self.f.is_scrubbing()
        {
            *remaining -= dt;
            if *remaining <= 0.0 {
                // A cancelled gesture holds its source pose after settling.
                if !self.f.is_forward() {
                    self.f.scrub(0.0, (0.0, 0.0));
                    self.f.release(0.0, 0.0, false);
                }
                return true;
            }
        }
        self.f.step(dt);
        self.f.is_settled()
    }
}
