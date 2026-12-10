//! Per-tag hero ownership stack and flight settlement helpers for [`super::HeroStore`].

use nativeview_physics::{FlipTransform, FlipFlight4D, HeroRect, SpringSpec};

use super::HeroTag;

const RECT_EPS: f32 = 0.25;

#[inline]
pub(super) fn rect_is_valid(r: HeroRect) -> bool {
    r.x.is_finite()
        && r.y.is_finite()
        && r.width.is_finite()
        && r.height.is_finite()
        && r.border_radius.is_finite()
        && r.width > 0.0
        && r.height > 0.0
}

#[inline]
pub(super) fn rects_effectively_equal(a: HeroRect, b: HeroRect) -> bool {
    (a.x - b.x).abs() <= RECT_EPS
        && (a.y - b.y).abs() <= RECT_EPS
        && (a.width - b.width).abs() <= RECT_EPS
        && (a.height - b.height).abs() <= RECT_EPS
        && (a.border_radius - b.border_radius).abs() <= RECT_EPS
}

#[inline]
pub(super) fn clamp_back_progress(bp: f32) -> f32 {
    if bp.is_finite() {
        bp.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Releases `flight` with a normalized progress velocity (progress/s, e.g. from a swipe-back
/// gesture), converted into the equivalent center velocity along the from→to path so
/// [`FlipFlight4D::release`] derives the matching size and radius rates.
fn release_with_progress_velocity(flight: &mut FlipFlight4D, progress_per_s: f32, commit: bool) {
    let rate = if progress_per_s.is_finite() { progress_per_s } else { 0.0 };
    let (from, to) = (flight.from_rect(), flight.to_rect());
    let vx = rate * ((to.x + 0.5 * to.width) - (from.x + 0.5 * from.width));
    let vy = rate * ((to.y + 0.5 * to.height) - (from.y + 0.5 * from.height));
    flight.release(vx, vy, commit);
}

#[derive(Debug, Clone, Copy)]
pub(super) struct HeroOwner {
    pub(super) mount_id: u64,
    pub(super) layout_rect: Option<HeroRect>,
}

#[derive(Debug, Clone)]
pub(super) struct HeroEntry {
    pub(super) tag: HeroTag,
    pub(super) owners: Vec<HeroOwner>,
    pub(super) departed: bool,
    pub(super) departed_seq: u64,
    pub(super) last_rect: Option<HeroRect>,
    pub(super) source_rect: Option<HeroRect>,
    pub(super) flight: Option<FlipFlight4D>,
    pub(super) settled_reversed: Option<FlipFlight4D>,
    pub(super) spec: SpringSpec,
    pub(super) visual_gen: u64,
}

impl HeroEntry {
    #[inline]
    pub(super) fn new(tag: HeroTag, spec: SpringSpec) -> Self {
        Self {
            tag,
            owners: Vec::new(),
            departed: false,
            departed_seq: 0,
            last_rect: None,
            source_rect: None,
            flight: None,
            settled_reversed: None,
            spec,
            visual_gen: 0,
        }
    }

    #[inline]
    pub(super) fn active_owner(&self) -> Option<u64> {
        self.owners.last().map(|o| o.mount_id)
    }

    #[inline]
    pub(super) fn active_layout_rect(&self) -> Option<HeroRect> {
        self.owners.last().and_then(|o| o.layout_rect)
    }

    #[inline]
    pub(super) fn set_active_layout_rect(&mut self, rect: HeroRect) {
        if let Some(top) = self.owners.last_mut() {
            top.layout_rect = Some(rect);
        }
    }

    #[inline]
    pub(super) fn visual_flight(&self) -> Option<&FlipFlight4D> {
        self.flight.as_ref().or(self.settled_reversed.as_ref())
    }

    #[inline]
    pub(super) fn is_evictable_departed(&self) -> bool {
        self.owners.is_empty() && self.flight.is_none() && self.settled_reversed.is_none()
    }

    #[inline]
    pub(super) fn mark_visual_changed(&mut self, clock: &mut u64) {
        *clock = clock.wrapping_add(1).max(1);
        self.visual_gen = *clock;
    }

    /// Snapshots and clears any active flight or retained reversed transform, returning
    /// `(visual_rect, cleared_visual)`.
    pub(super) fn take_visual_snapshot(
        &mut self,
        fallback: Option<HeroRect>,
    ) -> (Option<HeroRect>, bool) {
        if let Some(flight) = self.flight.take() {
            self.settled_reversed = None;
            (Some(flight.sample().current_rect), true)
        } else if let Some(rev) = self.settled_reversed.take() {
            (Some(rev.from_rect()), true)
        } else {
            (fallback.or(self.last_rect), false)
        }
    }

    /// Launches a flight from `from` to `to` unless `reduced` or effectively equal.
    pub(super) fn launch_flight(
        &mut self,
        from: HeroRect,
        to: HeroRect,
        spec: SpringSpec,
        reduced: bool,
        clock: &mut u64,
    ) -> Option<FlipTransform> {
        self.spec = spec;
        self.source_rect = Some(from);
        self.last_rect = Some(to);
        self.departed = false;
        self.settled_reversed = None;
        if reduced || rects_effectively_equal(from, to) {
            self.flight = None;
            return None;
        }
        let flight = FlipFlight4D::new(from, to, spec);
        let tf = flight.sample();
        self.flight = Some(flight);
        self.mark_visual_changed(clock);
        Some(tf)
    }

    /// Settles `self.flight`: forward clears the overlay and records `to_rect`; reversed retains
    /// the `progress == 0.0` FLIP transform in `settled_reversed` until unmount/reset so
    /// still-mounted nodes never teleport back to their laid-out box.
    pub(super) fn settle_flight(&mut self, clock: &mut u64) -> bool {
        let Some(mut flight) = self.flight.take() else {
            return false;
        };
        if flight.is_forward() {
            self.last_rect = Some(flight.to_rect());
            self.settled_reversed = None;
        } else {
            let _ = flight.scrub(0.0, (0.0, 0.0));
            self.last_rect = Some(flight.from_rect());
            self.settled_reversed = Some(flight);
        }
        self.mark_visual_changed(clock);
        true
    }

    fn finish_or_mark(&mut self, clock: &mut u64) {
        if self.flight.as_ref().is_some_and(FlipFlight4D::is_settled) {
            let _ = self.settle_flight(clock);
        } else {
            self.mark_visual_changed(clock);
        }
    }

    pub(super) fn reverse_active(&mut self, clock: &mut u64) -> bool {
        let Some(flight) = self.flight.as_mut() else {
            return false;
        };
        flight.reverse();
        self.finish_or_mark(clock);
        true
    }

    pub(super) fn release_active(
        &mut self,
        velocity_per_s: f32,
        commit: bool,
        clock: &mut u64,
    ) -> bool {
        let Some(flight) = self.flight.as_mut() else {
            return false;
        };
        release_with_progress_velocity(flight, velocity_per_s, commit);
        self.finish_or_mark(clock);
        true
    }

    pub(super) fn scrub_return_entry(&mut self, bp: f32, clock: &mut u64) -> Option<FlipTransform> {
        let p = 1.0 - bp;
        if let Some(flight) = self.flight.as_mut() {
            let tf = flight.scrub(p, (0.0, 0.0));
            self.mark_visual_changed(clock);
            return Some(tf);
        }
        if bp <= 0.0 || self.active_owner().is_none() {
            return None;
        }
        let from = self.source_rect?;
        let to = self.active_layout_rect().or(self.last_rect)?;
        if rects_effectively_equal(from, to) {
            return None;
        }
        self.settled_reversed = None;
        let mut flight = FlipFlight4D::new(from, to, self.spec);
        let tf = flight.scrub(p, (0.0, 0.0));
        self.flight = Some(flight);
        self.mark_visual_changed(clock);
        Some(tf)
    }
}
