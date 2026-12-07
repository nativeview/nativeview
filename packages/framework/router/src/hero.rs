//! Zero-allocation shared-element (Hero) transition store ([`HeroStore`]).
//!
//! Tracks laid-out [`HeroRect`] snapshots and interruptible [`HeroFlight`] spring solvers keyed by
//! [`HeroTag`] across route transitions, modal overlays, mid-flight reversals, live layout
//! retargets, interactive gesture scrubbing, and `prefers-reduced-motion`.
//!
//! Once a tag entry has been registered, every steady-state layout update, flight launch, spring
//! step, scrub, release, reversal, and transform lookup executes with zero heap allocations.

use std::borrow::Cow;

pub use nativeview_physics::{FlipTransform, HeroFlight, HeroRect, SpringSpec};

/// Shared-element identifier matching source and destination [`crate::Hero`] nodes across routes.
///
/// Static string literals (`"article-cover"`) borrow without allocating; dynamic identifiers
/// (e.g. `format!("photo-{id}")`) own their string.
pub type HeroTag = Cow<'static, str>;

const RECT_EPS: f32 = 0.25;

#[inline]
fn rect_is_valid(r: HeroRect) -> bool {
    r.x.is_finite()
        && r.y.is_finite()
        && r.width.is_finite()
        && r.height.is_finite()
        && r.border_radius.is_finite()
        && r.width > 0.0
        && r.height > 0.0
}

#[inline]
fn rects_effectively_equal(a: HeroRect, b: HeroRect) -> bool {
    (a.x - b.x).abs() <= RECT_EPS
        && (a.y - b.y).abs() <= RECT_EPS
        && (a.width - b.width).abs() <= RECT_EPS
        && (a.height - b.height).abs() <= RECT_EPS
        && (a.border_radius - b.border_radius).abs() <= RECT_EPS
}

#[derive(Debug, Clone)]
struct HeroEntry {
    tag: HeroTag,
    active_owner: Option<u64>,
    departed: bool,
    last_rect: Option<HeroRect>,
    source_rect: Option<HeroRect>,
    flight: Option<HeroFlight>,
    spec: SpringSpec,
}

/// Pure, `wasm32`-clean registry of shared-element snapshots and active [`HeroFlight`] solvers.
#[derive(Debug, Clone)]
pub struct HeroStore {
    entries: Vec<HeroEntry>,
    next_mount_id: u64,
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
    /// Creates an empty [`HeroStore`] using [`SpringSpec::snappy`] as its default flight spring.
    #[inline]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_mount_id: 1,
            default_spring: SpringSpec::snappy(),
            reduced_motion: false,
        }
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

    /// Updates `prefers-reduced-motion`; when enabled, any currently active flights snap to their
    /// targets on the next step (or immediately here).
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            for entry in &mut self.entries {
                if let Some(flight) = entry.flight.take() {
                    let final_rect = if flight.target_progress() >= 0.5 {
                        flight.to_rect()
                    } else {
                        flight.from_rect()
                    };
                    entry.last_rect = Some(final_rect);
                }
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
        self.entries.push(HeroEntry {
            tag,
            active_owner: None,
            departed: false,
            last_rect: None,
            source_rect: None,
            flight: None,
            spec: self.default_spring,
        });
        idx
    }

    /// Registers a newly mounted hero instance for `tag`, returning its unique ownership id.
    ///
    /// If another hero with the same `tag` is still mounted (for example, a modal opening over an
    /// active route), its latest laid-out or mid-air rectangle is snapshotted immediately so the
    /// incoming hero launches seamlessly on its first layout pass.
    pub fn register_mount(&mut self, tag: impl Into<HeroTag>) -> u64 {
        let mount_id = self.next_mount_id;
        self.next_mount_id = self.next_mount_id.wrapping_add(1).max(1);
        let idx = self.ensure_entry(tag.into());
        let entry = &mut self.entries[idx];
        if entry.active_owner.is_some() {
            if let Some(flight) = entry.flight.take() {
                entry.last_rect = Some(flight.sample().current_rect);
            }
            entry.departed = entry.last_rect.is_some();
        }
        entry.active_owner = Some(mount_id);
        mount_id
    }

    /// Records the unmount of `mount_id` for `tag`.
    ///
    /// Ignored when another mount already took ownership of `tag`. If a flight is mid-air when the
    /// owner unmounts, its exact live interpolated rectangle is snapshotted so an incoming hero
    /// interrupts smoothly with zero teleportation.
    pub fn on_unmount(&mut self, tag: &str, mount_id: u64) {
        let Some(idx) = self.find_index(tag) else {
            return;
        };
        let entry = &mut self.entries[idx];
        if entry.active_owner != Some(mount_id) {
            return;
        }
        if let Some(flight) = entry.flight.take() {
            entry.last_rect = Some(flight.sample().current_rect);
        }
        entry.active_owner = None;
        entry.departed = entry.last_rect.is_some();
    }

    /// Delivers a measured layout rectangle for mounted hero `(tag, mount_id)`.
    ///
    /// - If `tag` recently departed from another route/overlay, launches a new [`HeroFlight`] from
    ///   its snapshotted source rectangle to `rect` and returns the initial [`FlipTransform`].
    /// - If a flight is already active, smoothly retargets its destination without resetting spring
    ///   progress or velocity.
    /// - Otherwise records `rect` as the freshest snapshot for future transitions.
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
        if entry.active_owner != Some(mount_id) {
            return None;
        }

        if entry.departed {
            entry.departed = false;
            if let Some(from_rect) = entry.last_rect {
                let use_spec = spec.unwrap_or(default_spring);
                entry.spec = use_spec;
                entry.source_rect = Some(from_rect);
                entry.last_rect = Some(rect);
                if reduced || rects_effectively_equal(from_rect, rect) {
                    entry.flight = None;
                    return None;
                }
                let flight = HeroFlight::new(from_rect, rect, use_spec);
                let tf = flight.sample();
                entry.flight = Some(flight);
                return Some(tf);
            }
            entry.last_rect = Some(rect);
            return None;
        }

        if let Some(flight) = entry.flight.as_mut() {
            flight.retarget_to(rect);
            entry.last_rect = Some(rect);
            return Some(flight.sample());
        }

        entry.last_rect = Some(rect);
        None
    }

    /// Imperatively records a source rectangle snapshot for `tag` (useful for custom non-`Hero`
    /// transitions or programmatic pre-seeding).
    pub fn record_rect(&mut self, tag: impl Into<HeroTag>, rect: HeroRect) {
        if !rect_is_valid(rect) {
            return;
        }
        let idx = self.ensure_entry(tag.into());
        let entry = &mut self.entries[idx];
        entry.last_rect = Some(rect);
        if entry.active_owner.is_none() {
            entry.departed = true;
        }
    }

    /// Imperatively begins a [`HeroFlight`] from the previously recorded rectangle for `tag` to
    /// `target`, returning the initial [`FlipTransform`] when a flight starts.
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
        let use_spec = spec.unwrap_or(default_spring);
        entry.spec = use_spec;
        entry.source_rect = Some(from);
        entry.last_rect = Some(target);
        if reduced || rects_effectively_equal(from, target) {
            entry.flight = None;
            return None;
        }
        let flight = HeroFlight::new(from, target, use_spec);
        let tf = flight.sample();
        entry.flight = Some(flight);
        Some(tf)
    }

    /// Advances all active flights by `dt_s` seconds, returning `(any_changed, has_active_flights)`.
    pub(crate) fn step_with_changed(&mut self, dt_s: f32) -> (bool, bool) {
        let mut changed = false;
        let mut active = false;
        for entry in &mut self.entries {
            if let Some(flight) = entry.flight.as_mut() {
                changed = true;
                let _ = flight.step(dt_s);
                if flight.is_settled() {
                    let final_rect = if flight.target_progress() >= 0.5 {
                        flight.to_rect()
                    } else {
                        flight.from_rect()
                    };
                    entry.last_rect = Some(final_rect);
                    entry.flight = None;
                } else {
                    active = true;
                }
            }
        }
        (changed, active)
    }

    /// Advances all active flights by `dt_s` seconds and returns `true` while at least one flight
    /// remains in motion.
    #[inline]
    pub fn step(&mut self, dt_s: f32) -> bool {
        self.step_with_changed(dt_s).1
    }

    /// Reverses the active flight for `tag` (`1.0 <-> 0.0`) while preserving live spring velocity.
    pub fn reverse(&mut self, tag: &str) -> bool {
        let Some(idx) = self.find_index(tag) else {
            return false;
        };
        let Some(flight) = self.entries[idx].flight.as_mut() else {
            return false;
        };
        flight.reverse();
        if flight.is_settled() {
            let final_rect = if flight.target_progress() >= 0.5 {
                flight.to_rect()
            } else {
                flight.from_rect()
            };
            self.entries[idx].last_rect = Some(final_rect);
            self.entries[idx].flight = None;
        }
        true
    }

    /// Reverses every active flight, returning `true` if at least one flight was reversed.
    pub fn reverse_all(&mut self) -> bool {
        let mut any = false;
        for entry in &mut self.entries {
            if let Some(flight) = entry.flight.as_mut() {
                any = true;
                flight.reverse();
                if flight.is_settled() {
                    let final_rect = if flight.target_progress() >= 0.5 {
                        flight.to_rect()
                    } else {
                        flight.from_rect()
                    };
                    entry.last_rect = Some(final_rect);
                    entry.flight = None;
                }
            }
        }
        any
    }

    /// Scrubs the active flight for `tag` directly to `progress` (`0.0..=1.0`).
    pub fn scrub(&mut self, tag: &str, progress: f32) -> Option<FlipTransform> {
        let idx = self.find_index(tag)?;
        let flight = self.entries[idx].flight.as_mut()?;
        Some(flight.scrub(progress))
    }

    /// Scrubs every active flight directly to `progress` (`0.0..=1.0`).
    pub fn scrub_all(&mut self, progress: f32) -> bool {
        let mut any = false;
        for entry in &mut self.entries {
            if let Some(flight) = entry.flight.as_mut() {
                let _ = flight.scrub(progress);
                any = true;
            }
        }
        any
    }

    /// Scrubs `tag` interactively back toward its previous route's `source_rect` (`back_progress`
    /// in `0.0..=1.0`, where `0.0` is the current route and `1.0` is the previous route).
    ///
    /// Lazily starts a return [`HeroFlight`] when `tag` is mounted and settled with a known
    /// `source_rect`. Disabled under `prefers-reduced-motion`.
    pub fn scrub_return(&mut self, tag: &str, back_progress: f32) -> Option<FlipTransform> {
        if self.reduced_motion {
            return None;
        }
        let idx = self.find_index(tag)?;
        let entry = &mut self.entries[idx];
        let bp = if back_progress.is_finite() {
            back_progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let p = 1.0 - bp;
        if let Some(flight) = entry.flight.as_mut() {
            return Some(flight.scrub(p));
        }
        let (Some(from), Some(to)) = (entry.source_rect, entry.last_rect) else {
            return None;
        };
        if entry.active_owner.is_none() || rects_effectively_equal(from, to) {
            return None;
        }
        let mut flight = HeroFlight::new(from, to, entry.spec);
        let tf = flight.scrub(p);
        entry.flight = Some(flight);
        Some(tf)
    }

    /// Scrubs every mounted hero with a known previous-route `source_rect` toward its source by
    /// `back_progress` (`0.0..=1.0`).
    pub fn scrub_return_all(&mut self, back_progress: f32) -> bool {
        if self.reduced_motion {
            return false;
        }
        let bp = if back_progress.is_finite() {
            back_progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let p = 1.0 - bp;
        let mut any = false;
        for entry in &mut self.entries {
            if let Some(flight) = entry.flight.as_mut() {
                let _ = flight.scrub(p);
                any = true;
                continue;
            }
            if entry.active_owner.is_some()
                && let (Some(from), Some(to)) = (entry.source_rect, entry.last_rect)
                && !rects_effectively_equal(from, to)
            {
                let mut flight = HeroFlight::new(from, to, entry.spec);
                let _ = flight.scrub(p);
                entry.flight = Some(flight);
                any = true;
            }
        }
        any
    }

    /// Releases a scrubbed flight for `tag` back to spring integration.
    pub fn release(&mut self, tag: &str, velocity_per_s: f32, commit_to_target: bool) -> bool {
        let Some(idx) = self.find_index(tag) else {
            return false;
        };
        let Some(flight) = self.entries[idx].flight.as_mut() else {
            return false;
        };
        flight.release(velocity_per_s, commit_to_target);
        if flight.is_settled() {
            let final_rect = if commit_to_target {
                flight.to_rect()
            } else {
                flight.from_rect()
            };
            self.entries[idx].last_rect = Some(final_rect);
            self.entries[idx].flight = None;
        }
        true
    }

    /// Releases every active flight back to spring integration.
    pub fn release_all(&mut self, velocity_per_s: f32, commit_to_target: bool) -> bool {
        let mut any = false;
        for entry in &mut self.entries {
            if let Some(flight) = entry.flight.as_mut() {
                any = true;
                flight.release(velocity_per_s, commit_to_target);
                if flight.is_settled() {
                    let final_rect = if commit_to_target {
                        flight.to_rect()
                    } else {
                        flight.from_rect()
                    };
                    entry.last_rect = Some(final_rect);
                    entry.flight = None;
                }
            }
        }
        any
    }

    /// Returns the live [`FlipTransform`] for `tag` while its flight is active, or `None` at rest.
    #[inline]
    pub fn transform(&self, tag: &str) -> Option<FlipTransform> {
        let idx = self.find_index(tag)?;
        self.entries[idx].flight.as_ref().map(HeroFlight::sample)
    }

    /// Returns `true` when the active flight for `tag` animates a non-zero corner radius.
    #[inline]
    pub(crate) fn flight_animates_radius(&self, tag: &str) -> bool {
        let Some(idx) = self.find_index(tag) else {
            return false;
        };
        self.entries[idx].flight.as_ref().is_some_and(|f| {
            f.from_rect().border_radius > 0.0 || f.to_rect().border_radius > 0.0
        })
    }

    /// Returns the last recorded [`HeroRect`] for `tag`, if any.
    #[inline]
    pub fn last_rect(&self, tag: &str) -> Option<HeroRect> {
        let idx = self.find_index(tag)?;
        self.entries[idx].last_rect
    }

    /// Returns the source [`HeroRect`] from the previous route that initiated the last flight for
    /// `tag`, if any.
    #[inline]
    pub fn source_rect(&self, tag: &str) -> Option<HeroRect> {
        let idx = self.find_index(tag)?;
        self.entries[idx].source_rect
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
        self.entries.retain(|e| e.active_owner.is_some());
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
