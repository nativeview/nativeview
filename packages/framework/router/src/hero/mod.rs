//! Zero-allocation shared-element (Hero) transition store ([`HeroStore`]).
//!
//! Tracks laid-out [`HeroRect`] snapshots, overlapping mount ownership stacks, and interruptible
//! [`FlipFlight4D`] spring solvers keyed by [`HeroTag`] across route transitions, modal overlays,
//! mid-flight reversals, live layout retargets, interactive gesture scrubbing, and
//! `prefers-reduced-motion`.

mod entry;

use std::borrow::Cow;

pub use nativeview_physics::{FlipTransform, FlipFlight4D, HeroRect, SpringSpec};
pub use nativeview_tables::tables::{
    derive_view_transition_name, SharedTransitionMode, SharedTransitionRole,
};

use entry::{
    clamp_back_progress, rect_is_valid, rects_effectively_equal, HeroEntry, HeroOwner,
};

/// Shared-element identifier matching source and destination [`crate::Hero`] nodes across routes.
pub type HeroTag = Cow<'static, str>;

/// Default maximum number of ownerless departed tag snapshots retained before LRU eviction.
pub const DEFAULT_MAX_DEPARTED_ENTRIES: usize = 64;

/// Default hero flight spring: [`SpringSpec::snappy`] with dp-scale rest thresholds (`0.05` dp,
/// `0.5` dp/s), so a flight settles once its remaining motion is invisible instead of
/// integrating a sub-pixel tail at the generic `1e-3` thresholds.
pub const DEFAULT_HERO_SPRING: SpringSpec = SpringSpec {
    rest_displacement: 0.05,
    rest_velocity: 0.5,
    ..SpringSpec::snappy()
};

/// Pure, `wasm32`-clean registry of shared-element snapshots and active [`FlipFlight4D`] solvers.
#[derive(Debug, Clone)]
pub struct HeroStore {
    entries: Vec<HeroEntry>,
    next_mount_id: u64,
    departed_clock: u64,
    visual_clock: u64,
    max_departed: usize,
    default_spring: SpringSpec,
    reduced_motion: bool,
}

impl Default for HeroStore {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl HeroStore {
    /// Creates an empty [`HeroStore`] using [`DEFAULT_HERO_SPRING`] as its default flight spring.
    #[inline]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_mount_id: 1,
            departed_clock: 0,
            visual_clock: 0,
            max_departed: DEFAULT_MAX_DEPARTED_ENTRIES,
            default_spring: DEFAULT_HERO_SPRING,
            reduced_motion: false,
        }
    }

    /// Overrides the maximum number of ownerless departed snapshots retained before LRU eviction.
    #[inline]
    pub fn set_max_departed_entries(&mut self, max_entries: usize) {
        self.max_departed = max_entries;
        self.evict_departed_if_needed();
    }

    /// Returns the number of tracked tag entries (mounted and departed).
    #[inline]
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Returns the default [`SpringSpec`] applied when a [`crate::Hero`] does not override it.
    #[inline]
    pub const fn default_spring(&self) -> SpringSpec {
        self.default_spring
    }

    /// Overrides the default [`SpringSpec`] for future hero flights.
    #[inline]
    pub fn set_default_spring(&mut self, spec: SpringSpec) {
        self.default_spring = spec;
    }

    /// Returns `true` when `prefers-reduced-motion` instant snap is enabled.
    #[inline]
    pub const fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Updates `prefers-reduced-motion`; when enabled, snaps any active flights immediately.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            for entry in &mut self.entries {
                let _ = entry.settle_flight(&mut self.visual_clock);
            }
        }
    }

    #[inline]
    fn find_index(&self, tag: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.tag.as_ref() == tag)
    }

    fn ensure_entry(&mut self, tag: HeroTag) -> usize {
        if let Some(idx) = self.find_index(tag.as_ref()) {
            return idx;
        }
        let idx = self.entries.len();
        self.entries.push(HeroEntry::new(tag, self.default_spring));
        idx
    }

    fn evict_departed_if_needed(&mut self) {
        let mut count = self.entries.iter().filter(|e| e.is_evictable_departed()).count();
        while count > self.max_departed {
            let Some(victim) = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.is_evictable_departed())
                .min_by_key(|(_, e)| e.departed_seq)
                .map(|(i, _)| i)
            else {
                break;
            };
            self.entries.swap_remove(victim);
            count -= 1;
        }
    }

    pub(crate) fn register_mount_with_changed(&mut self, tag: impl Into<HeroTag>) -> (u64, bool) {
        let mount_id = self.next_mount_id;
        self.next_mount_id = self.next_mount_id.wrapping_add(1).max(1);
        let idx = self.ensure_entry(tag.into());
        let entry = &mut self.entries[idx];
        let mut visual_changed = false;
        if !entry.owners.is_empty() {
            let fallback = entry.active_layout_rect();
            let (snap, cleared) = entry.take_visual_snapshot(fallback);
            entry.last_rect = snap;
            entry.departed = snap.is_some();
            if cleared {
                visual_changed = true;
                entry.mark_visual_changed(&mut self.visual_clock);
            }
        }
        entry.owners.push(HeroOwner {
            mount_id,
            layout_rect: None,
        });
        (mount_id, visual_changed)
    }

    /// Registers a newly mounted hero instance for `tag`, returning its unique ownership id.
    #[inline]
    pub fn register_mount(&mut self, tag: impl Into<HeroTag>) -> u64 {
        self.register_mount_with_changed(tag).0
    }

    /// Records the unmount of `mount_id` for `tag`, returning `true` when active visual/flight
    /// state changed (flight cleared or return flight launched for restored underlying owner).
    pub fn on_unmount(&mut self, tag: &str, mount_id: u64) -> bool {
        let Some(idx) = self.find_index(tag) else {
            return false;
        };
        let reduced = self.reduced_motion;
        let entry = &mut self.entries[idx];
        if entry.active_owner() != Some(mount_id) {
            if let Some(pos) = entry.owners.iter().position(|o| o.mount_id == mount_id) {
                entry.owners.remove(pos);
            }
            return false;
        }
        let unmounted = entry.owners.pop().expect("active_owner matched");
        let (from_rect, had_visual) = entry.take_visual_snapshot(unmounted.layout_rect);

        if let Some(restored) = entry.owners.last().copied() {
            if let (Some(from), Some(to)) = (from_rect, restored.layout_rect) {
                let spec = entry.spec;
                if entry
                    .launch_flight(from, to, spec, reduced, &mut self.visual_clock)
                    .is_some()
                {
                    return true;
                }
            } else if from_rect.is_some() {
                entry.last_rect = from_rect;
                entry.departed = true;
            } else {
                entry.last_rect = restored.layout_rect;
                entry.departed = false;
            }
            if had_visual {
                entry.mark_visual_changed(&mut self.visual_clock);
            }
            return had_visual;
        }

        entry.last_rect = from_rect;
        entry.departed = from_rect.is_some();
        self.departed_clock = self.departed_clock.wrapping_add(1).max(1);
        entry.departed_seq = self.departed_clock;
        if had_visual {
            entry.mark_visual_changed(&mut self.visual_clock);
        }
        self.evict_departed_if_needed();
        had_visual
    }

    /// Delivers a measured layout rectangle for mounted hero `(tag, mount_id)`.
    pub fn on_layout(
        &mut self,
        tag: &str,
        mount_id: u64,
        rect: HeroRect,
        spec: Option<SpringSpec>,
    ) -> Option<FlipTransform> {
        if !rect_is_valid(rect) {
            return None;
        }
        let idx = self.find_index(tag)?;
        let default_spring = self.default_spring;
        let reduced = self.reduced_motion;
        let entry = &mut self.entries[idx];
        if entry.active_owner() != Some(mount_id) {
            if let Some(owner) = entry.owners.iter_mut().find(|o| o.mount_id == mount_id) {
                owner.layout_rect = Some(rect);
            }
            return None;
        }
        entry.set_active_layout_rect(rect);

        if entry.departed {
            entry.departed = false;
            if let Some(from) = entry.last_rect {
                return entry.launch_flight(
                    from,
                    rect,
                    spec.unwrap_or(default_spring),
                    reduced,
                    &mut self.visual_clock,
                );
            }
            entry.last_rect = Some(rect);
            return None;
        }
        if let Some(flight) = entry.flight.as_mut() {
            if rects_effectively_equal(flight.to_rect(), rect) {
                return None;
            }
            flight.retarget_to(rect);
            let tf = flight.sample();
            entry.last_rect = Some(rect);
            entry.mark_visual_changed(&mut self.visual_clock);
            return Some(tf);
        }
        if let Some(rev) = entry.settled_reversed.as_mut() {
            if rects_effectively_equal(rev.to_rect(), rect) {
                return None;
            }
            rev.retarget_to(rect);
            let tf = rev.sample();
            entry.mark_visual_changed(&mut self.visual_clock);
            return Some(tf);
        }
        entry.last_rect = Some(rect);
        None
    }

    /// Imperatively records a source rectangle snapshot for `tag`.
    pub fn record_rect(&mut self, tag: impl Into<HeroTag>, rect: HeroRect) {
        if !rect_is_valid(rect) {
            return;
        }
        let idx = self.ensure_entry(tag.into());
        let entry = &mut self.entries[idx];
        entry.last_rect = Some(rect);
        if entry.owners.is_empty() {
            entry.departed = true;
            self.departed_clock = self.departed_clock.wrapping_add(1).max(1);
            entry.departed_seq = self.departed_clock;
            self.evict_departed_if_needed();
        }
    }

    /// Imperatively begins a [`FlipFlight4D`] from the previously recorded rectangle for `tag`.
    pub fn begin_flight(
        &mut self,
        tag: impl Into<HeroTag>,
        target: HeroRect,
        spec: Option<SpringSpec>,
    ) -> Option<FlipTransform> {
        if !rect_is_valid(target) {
            return None;
        }
        let idx = self.ensure_entry(tag.into());
        let default_spring = self.default_spring;
        let reduced = self.reduced_motion;
        let entry = &mut self.entries[idx];
        entry.departed = false;
        let from = entry.last_rect?;
        let tf = entry.launch_flight(
            from,
            target,
            spec.unwrap_or(default_spring),
            reduced,
            &mut self.visual_clock,
        );
        if tf.is_none() {
            entry.mark_visual_changed(&mut self.visual_clock);
        }
        tf
    }

    /// Releases a retained settled reversed transform for `tag` back to its laid-out box.
    pub fn reset_settled_transform(&mut self, tag: &str) -> bool {
        let Some(idx) = self.find_index(tag) else {
            return false;
        };
        let entry = &mut self.entries[idx];
        if entry.settled_reversed.take().is_none() {
            return false;
        }
        if let Some(layout_rect) = entry.active_layout_rect() {
            entry.last_rect = Some(layout_rect);
        }
        entry.mark_visual_changed(&mut self.visual_clock);
        true
    }

    pub(crate) fn step_with_changed(&mut self, dt_s: f32) -> (bool, bool) {
        let mut changed = false;
        let mut active = false;
        for entry in &mut self.entries {
            if let Some(flight) = entry.flight.as_mut() {
                changed = true;
                let _ = flight.step(dt_s);
                if flight.is_settled() {
                    let _ = entry.settle_flight(&mut self.visual_clock);
                } else {
                    entry.mark_visual_changed(&mut self.visual_clock);
                    active = true;
                }
            }
        }
        (changed, active)
    }

    /// Advances all active flights by `dt_s` seconds, returning `true` while any remain active.
    #[inline]
    pub fn step(&mut self, dt_s: f32) -> bool {
        self.step_with_changed(dt_s).1
    }

    /// Reverses the active flight for `tag` (`1.0 <-> 0.0`) while preserving live velocity.
    pub fn reverse(&mut self, tag: &str) -> bool {
        self.find_index(tag)
            .is_some_and(|i| self.entries[i].reverse_active(&mut self.visual_clock))
    }

    /// Reverses every active flight, returning `true` if at least one flight was reversed.
    pub fn reverse_all(&mut self) -> bool {
        let mut any = false;
        for entry in &mut self.entries {
            any |= entry.reverse_active(&mut self.visual_clock);
        }
        any
    }

    /// Scrubs the active flight for `tag` directly to `progress` (`0.0..=1.0`).
    pub fn scrub(&mut self, tag: &str, progress: f32) -> Option<FlipTransform> {
        let idx = self.find_index(tag)?;
        let entry = &mut self.entries[idx];
        let tf = entry.flight.as_mut()?.scrub(progress, (0.0, 0.0));
        entry.mark_visual_changed(&mut self.visual_clock);
        Some(tf)
    }

    /// Scrubs every active flight directly to `progress` (`0.0..=1.0`).
    pub fn scrub_all(&mut self, progress: f32) -> bool {
        let mut any = false;
        for entry in &mut self.entries {
            if let Some(flight) = entry.flight.as_mut() {
                let _ = flight.scrub(progress, (0.0, 0.0));
                entry.mark_visual_changed(&mut self.visual_clock);
                any = true;
            }
        }
        any
    }

    /// Scrubs `tag` back toward its previous route's `source_rect` (`back_progress` in `0.0..=1.0`).
    pub fn scrub_return(&mut self, tag: &str, back_progress: f32) -> Option<FlipTransform> {
        if self.reduced_motion {
            return None;
        }
        let idx = self.find_index(tag)?;
        self.entries[idx]
            .scrub_return_entry(clamp_back_progress(back_progress), &mut self.visual_clock)
    }

    /// Scrubs every mounted hero with a known previous-route `source_rect` toward its source.
    pub fn scrub_return_all(&mut self, back_progress: f32) -> bool {
        if self.reduced_motion {
            return false;
        }
        let bp = clamp_back_progress(back_progress);
        let mut any = false;
        for entry in &mut self.entries {
            any |= entry.scrub_return_entry(bp, &mut self.visual_clock).is_some();
        }
        any
    }

    /// Releases a scrubbed flight for `tag` back to spring integration.
    pub fn release(&mut self, tag: &str, velocity_per_s: f32, commit_to_target: bool) -> bool {
        self.find_index(tag).is_some_and(|i| {
            self.entries[i].release_active(velocity_per_s, commit_to_target, &mut self.visual_clock)
        })
    }

    /// Releases every active flight back to spring integration.
    pub fn release_all(&mut self, velocity_per_s: f32, commit_to_target: bool) -> bool {
        let mut any = false;
        for entry in &mut self.entries {
            any |= entry.release_active(velocity_per_s, commit_to_target, &mut self.visual_clock);
        }
        any
    }

    /// Returns the live [`FlipTransform`] for `tag` while active or settled-reversed.
    #[inline]
    pub fn transform(&self, tag: &str) -> Option<FlipTransform> {
        self.entries[self.find_index(tag)?]
            .visual_flight()
            .map(FlipFlight4D::sample)
    }

    /// Returns the live [`FlipTransform`] for `(tag, mount_id)` ONLY when `mount_id` owns `tag`.
    #[inline]
    pub fn transform_for_mount(&self, tag: &str, mount_id: u64) -> Option<FlipTransform> {
        let entry = &self.entries[self.find_index(tag)?];
        (entry.active_owner() == Some(mount_id))
            .then(|| entry.visual_flight().map(FlipFlight4D::sample))
            .flatten()
    }

    #[inline]
    pub(crate) fn flight_animates_radius_for_mount(&self, tag: &str, mount_id: u64) -> bool {
        self.find_index(tag).is_some_and(|i| {
            let e = &self.entries[i];
            e.active_owner() == Some(mount_id)
                && e.visual_flight().is_some_and(|f| {
                    f.from_rect().border_radius > 0.0 || f.to_rect().border_radius > 0.0
                })
        })
    }

    #[inline]
    pub(crate) fn listener_state(&self, tag: &str, mount_id: u64) -> (bool, u64, bool) {
        let Some(idx) = self.find_index(tag) else {
            return (false, 0, false);
        };
        let entry = &self.entries[idx];
        let is_owner = entry.active_owner() == Some(mount_id);
        (is_owner, entry.visual_gen, is_owner && entry.visual_flight().is_some())
    }

    /// Returns `true` when `tag` currently has a mounted owner or a departed source snapshot.
    #[inline]
    pub fn has_source_for(&self, tag: &str) -> bool {
        self.find_index(tag).is_some_and(|i| {
            let e = &self.entries[i];
            !e.owners.is_empty() || e.departed || e.last_rect.is_some()
        })
    }

    /// Returns the last recorded [`HeroRect`] for `tag`, if any.
    #[inline]
    pub fn last_rect(&self, tag: &str) -> Option<HeroRect> {
        self.entries[self.find_index(tag)?].last_rect
    }

    /// Returns the source [`HeroRect`] from the previous route for `tag`, if any.
    #[inline]
    pub fn source_rect(&self, tag: &str) -> Option<HeroRect> {
        self.entries[self.find_index(tag)?].source_rect
    }

    /// Returns `true` when at least one hero flight is currently active.
    #[inline]
    pub fn has_active_flights(&self) -> bool {
        self.entries.iter().any(|e| e.flight.is_some())
    }

    /// Returns the count of currently active hero flights.
    #[inline]
    pub fn active_flight_count(&self) -> usize {
        self.entries.iter().filter(|e| e.flight.is_some()).count()
    }

    /// Discards unmounted departed snapshots without touching currently mounted heroes.
    pub fn clear_departed(&mut self) {
        self.entries.retain(|e| !e.owners.is_empty());
    }

    /// Removes all state for `tag`, returning `true` if an entry existed.
    pub fn remove(&mut self, tag: &str) -> bool {
        let Some(idx) = self.find_index(tag) else {
            return false;
        };
        self.entries.swap_remove(idx);
        true
    }

    /// Clears all snapshots and active flights.
    #[inline]
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
