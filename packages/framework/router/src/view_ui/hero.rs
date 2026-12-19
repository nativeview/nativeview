//! Reactive [`HeroRegistry`] context and declarative [`Hero`] shared-element `View` wrapper.
//!
//! Provided automatically by [`super::RouterProvider`] and [`super::Tabs`], and usable standalone
//! via [`HeroRegistry::provide`].

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_abi::{GuestTickDemand, Key64, SurfaceId};
use nativeview_reactive::{
    batch, current_scope_id, provide_context_in_scope, try_use_context, LocalSignal, ScopeId,
    Signal,
};
use nativeview_store::NodeStore;
use nativeview_view::{MountCx, ViewFrameTick};

use crate::hero::{FlipTransform, HeroRect, HeroStore, HeroTag, SpringSpec};

use super::BackGestureState;

struct HeroListener {
    tag: HeroTag,
    mount_id: u64,
    rev: Signal<u64>,
    last_seen_gen: u64,
    was_overlay_active: bool,
}

/// Copyable reactive handle coordinating declarative [`Hero`] shared-element transitions across
/// route changes, modals, and standalone `Show` / `Match` swaps.
#[derive(Clone, Copy)]
pub struct HeroRegistry {
    store: LocalSignal<Rc<RefCell<HeroStore>>>,
    listeners: LocalSignal<Rc<RefCell<Vec<HeroListener>>>>,
    rev: Signal<u64>,
    active: Signal<bool>,
}

impl HeroRegistry {
    /// Creates a new [`HeroRegistry`] owned by `scope`.
    pub(crate) fn new_in_scope(scope: ScopeId) -> Self {
        Self {
            store: LocalSignal::new_in_scope(scope, Rc::new(RefCell::new(HeroStore::new()))),
            listeners: LocalSignal::new_in_scope(scope, Rc::new(RefCell::new(Vec::new()))),
            rev: Signal::new_in_scope(scope, 0),
            active: Signal::new_in_scope(scope, false),
        }
    }

    /// Creates and provides a [`HeroRegistry`] in the current reactive scope for standalone
    /// non-router shared-element transitions.
    pub fn provide() -> Self {
        let scope = current_scope_id();
        let registry = Self::new_in_scope(scope);
        provide_context_in_scope(scope, registry);
        registry
    }

    #[inline]
    fn with_store<Out>(&self, f: impl FnOnce(&HeroStore) -> Out) -> Out {
        let rc = self.store.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        f(&borrowed)
    }

    #[inline]
    fn with_store_mut<Out>(&self, f: impl FnOnce(&mut HeroStore) -> Out) -> Out {
        let rc = self.store.with_untracked(Rc::clone);
        let mut borrowed = rc.borrow_mut();
        f(&mut borrowed)
    }

    /// Bumps the global revision + active signals and wakes ONLY mounted [`Hero`] listeners whose
    /// tag overlay changed (leaving idle heroes untouched).
    fn bump(&self, has_active: bool) {
        let mut stack_buf: [Option<Signal<u64>>; 16] = [None; 16];
        let mut stack_len = 0usize;
        let mut overflow: Vec<Signal<u64>> = Vec::new();
        {
            let Ok(store_rc) = self.store.try_with_untracked(Rc::clone) else {
                return;
            };
            let Ok(listeners_rc) = self.listeners.try_with_untracked(Rc::clone) else {
                return;
            };
            let store = store_rc.borrow();
            let mut listeners = listeners_rc.borrow_mut();
            for listener in listeners.iter_mut() {
                let (is_owner, visual_gen, has_overlay) =
                    store.listener_state(listener.tag.as_ref(), listener.mount_id);
                let should_wake = if is_owner {
                    visual_gen != listener.last_seen_gen
                        || has_overlay != listener.was_overlay_active
                } else {
                    listener.was_overlay_active
                };
                if should_wake {
                    listener.last_seen_gen = visual_gen;
                    listener.was_overlay_active = is_owner && has_overlay;
                    if stack_len < stack_buf.len() {
                        stack_buf[stack_len] = Some(listener.rev);
                        stack_len += 1;
                    } else {
                        overflow.push(listener.rev);
                    }
                }
            }
        }
        batch(|| {
            if self.active.try_peek().ok() != Some(has_active) {
                let _ = self.active.try_set(has_active);
            }
            if let Ok(cur) = self.rev.try_peek() {
                let _ = self.rev.try_set(cur.wrapping_add(1));
            }
            for sig in stack_buf[..stack_len].iter().flatten() {
                if let Ok(cur) = sig.try_peek() {
                    let _ = sig.try_set(cur.wrapping_add(1));
                }
            }
            for sig in &overflow {
                if let Ok(cur) = sig.try_peek() {
                    let _ = sig.try_set(cur.wrapping_add(1));
                }
            }
        });
    }

    /// Flat revision signal bumped whenever an active hero transform changes or settles.
    #[inline]
    pub fn rev_signal(&self) -> Signal<u64> {
        self.rev
    }

    /// Flat reactive signal that is `true` while at least one hero flight is active.
    #[inline]
    pub fn active_signal(&self) -> Signal<bool> {
        self.active
    }

    /// Returns `true` reactively while at least one hero flight is active.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    /// Returns the number of currently active hero flights.
    #[inline]
    pub fn active_flight_count(&self) -> usize {
        self.with_store(HeroStore::active_flight_count)
    }

    /// Returns the default [`SpringSpec`] for hero flights ([`crate::hero::DEFAULT_HERO_SPRING`] unless
    /// overridden).
    #[inline]
    pub fn default_spring(&self) -> SpringSpec {
        self.with_store(HeroStore::default_spring)
    }

    /// Overrides the default [`SpringSpec`] for future hero flights.
    #[inline]
    pub fn set_default_spring(&self, spec: SpringSpec) {
        self.with_store_mut(|s| s.set_default_spring(spec));
    }

    /// Returns `true` when `prefers-reduced-motion` instant snap is enabled.
    #[inline]
    pub fn reduced_motion(&self) -> bool {
        self.with_store(HeroStore::reduced_motion)
    }

    /// Updates `prefers-reduced-motion`; when enabled, snaps any active flights immediately.
    pub fn set_reduced_motion(&self, reduced: bool) {
        let had_active = self.with_store_mut(|s| {
            let before = s.has_active_flights();
            s.set_reduced_motion(reduced);
            before
        });
        if reduced && had_active {
            self.bump(false);
        }
    }

    /// Imperatively snapshots `rect` as the source rectangle for `tag`.
    pub fn record_rect(&self, tag: impl Into<HeroTag>, rect: HeroRect) {
        self.with_store_mut(|s| s.record_rect(tag, rect));
    }

    /// Imperatively starts a hero flight for `tag` to `target`.
    pub fn begin_flight(
        &self,
        tag: impl Into<HeroTag>,
        target: HeroRect,
        spec: Option<SpringSpec>,
    ) -> Option<FlipTransform> {
        let (tf, has_active) = self.with_store_mut(|s| {
            let tf = s.begin_flight(tag, target, spec);
            (tf, s.has_active_flights())
        });
        if tf.is_some() {
            self.bump(has_active);
        }
        tf
    }

    /// Releases a retained settled reversed transform for `tag` back to its laid-out box.
    pub fn reset_settled_transform(&self, tag: &str) -> bool {
        let (changed, active) = self.with_store_mut(|s| {
            let c = s.reset_settled_transform(tag);
            (c, s.has_active_flights())
        });
        if changed {
            self.bump(active);
        }
        changed
    }

    /// Advances all active hero flights by `dt_s` seconds and updates reactive transforms.
    ///
    /// Returns `true` while at least one flight remains in motion (so frame loops can request
    /// another frame and stay idle at 0% CPU once settled).
    pub fn step(&self, dt_s: f32) -> bool {
        let (changed, active) = self.with_store_mut(|s| s.step_with_changed(dt_s));
        if changed {
            self.bump(active);
        }
        active
    }

    /// Frame-loop hook that fast-paths idle registries without borrowing the backing store, and
    /// advances active flights by `dt_s` seconds otherwise.
    #[inline]
    pub fn step_frame(&self, dt_s: f32) -> bool {
        if !self.active.peek() {
            return false;
        }
        self.step(dt_s)
    }

    /// Synchronizes mounted heroes with an interactive [`BackGestureState`]: scrubs return flights
    /// while the gesture is active, or releases any active flights back to rest when idle.
    pub fn sync_back_gesture(&self, gesture: BackGestureState) -> bool {
        if gesture.is_active() {
            self.scrub_return_all(gesture.progress())
        } else if self.active.peek() {
            self.release_all(0.0, true)
        } else {
            false
        }
    }

    /// Reverses the active flight for `tag` while preserving live velocity.
    pub fn reverse(&self, tag: &str) -> bool {
        let (changed, active) = self.with_store_mut(|s| {
            let c = s.reverse(tag);
            (c, s.has_active_flights())
        });
        if changed {
            self.bump(active);
        }
        changed
    }

    /// Reverses all active flights while preserving live velocity.
    pub fn reverse_all(&self) -> bool {
        let (changed, active) = self.with_store_mut(|s| {
            let c = s.reverse_all();
            (c, s.has_active_flights())
        });
        if changed {
            self.bump(active);
        }
        changed
    }

    /// Scrubs the active flight for `tag` directly to `progress` (`0.0..=1.0`).
    pub fn scrub(&self, tag: &str, progress: f32) -> Option<FlipTransform> {
        let (tf, active) = self.with_store_mut(|s| {
            let tf = s.scrub(tag, progress);
            (tf, s.has_active_flights())
        });
        if tf.is_some() {
            self.bump(active);
        }
        tf
    }

    /// Scrubs all active flights directly to `progress` (`0.0..=1.0`).
    pub fn scrub_all(&self, progress: f32) -> bool {
        let (changed, active) = self.with_store_mut(|s| {
            let c = s.scrub_all(progress);
            (c, s.has_active_flights())
        });
        if changed {
            self.bump(active);
        }
        changed
    }

    /// Scrubs `tag` back toward its previous route's source rectangle by `back_progress`
    /// (`0.0..=1.0`).
    pub fn scrub_return(&self, tag: &str, back_progress: f32) -> Option<FlipTransform> {
        let (tf, active) = self.with_store_mut(|s| {
            let tf = s.scrub_return(tag, back_progress);
            (tf, s.has_active_flights())
        });
        if tf.is_some() {
            self.bump(active);
        }
        tf
    }

    /// Scrubs all mounted heroes with a known source rectangle back toward their source by
    /// `back_progress` (`0.0..=1.0`).
    pub fn scrub_return_all(&self, back_progress: f32) -> bool {
        let (changed, active) = self.with_store_mut(|s| {
            let c = s.scrub_return_all(back_progress);
            (c, s.has_active_flights())
        });
        if changed {
            self.bump(active);
        }
        changed
    }

    /// Releases a scrubbed flight for `tag` back to spring physics.
    pub fn release(&self, tag: &str, velocity_per_s: f32, commit_to_target: bool) -> bool {
        let (changed, active) = self.with_store_mut(|s| {
            let c = s.release(tag, velocity_per_s, commit_to_target);
            (c, s.has_active_flights())
        });
        if changed {
            self.bump(active);
        }
        changed
    }

    /// Releases all active scrubbed flights back to spring physics.
    pub fn release_all(&self, velocity_per_s: f32, commit_to_target: bool) -> bool {
        let (changed, active) = self.with_store_mut(|s| {
            let c = s.release_all(velocity_per_s, commit_to_target);
            (c, s.has_active_flights())
        });
        if changed {
            self.bump(active);
        }
        changed
    }

    /// Returns the live [`FlipTransform`] for `tag` while in flight, or `None` at rest.
    #[inline]
    pub fn transform(&self, tag: &str) -> Option<FlipTransform> {
        self.with_store(|s| s.transform(tag))
    }

    /// Returns the last recorded [`HeroRect`] for `tag`, if any.
    #[inline]
    pub fn last_rect(&self, tag: &str) -> Option<HeroRect> {
        self.with_store(|s| s.last_rect(tag))
    }

    /// Returns the previous-route source [`HeroRect`] for `tag`, if any.
    #[inline]
    pub fn source_rect(&self, tag: &str) -> Option<HeroRect> {
        self.with_store(|s| s.source_rect(tag))
    }

    /// Discards unmounted departed snapshots.
    pub fn clear_departed(&self) {
        self.with_store_mut(HeroStore::clear_departed);
    }

    /// Removes all state for `tag`, returning `true` if present.
    pub fn remove(&self, tag: &str) -> bool {
        let (removed, active) = self.with_store_mut(|s| {
            let r = s.remove(tag);
            (r, s.has_active_flights())
        });
        if removed {
            self.bump(active);
        }
        removed
    }

    /// Clears all snapshots and active flights.
    pub fn clear(&self) {
        let had = self.with_store_mut(|s| {
            let h = s.has_active_flights() || s.entry_count() > 0;
            s.clear();
            h
        });
        if had {
            self.bump(false);
        }
    }

    pub(super) fn has_source_for(&self, tag: &str) -> bool {
        self.with_store(|s| s.has_source_for(tag))
    }

    pub(super) fn register_mount(&self, tag: HeroTag, mount_rev: Signal<u64>) -> u64 {
        let (mount_id, changed, active, last_seen_gen, has_overlay) = self.with_store_mut(|s| {
            let (id, changed) = s.register_mount_with_changed(tag.clone());
            let (_, visual_gen, has_overlay) = s.listener_state(tag.as_ref(), id);
            (id, changed, s.has_active_flights(), visual_gen, has_overlay)
        });
        if let Ok(listeners_rc) = self.listeners.try_with_untracked(Rc::clone) {
            listeners_rc.borrow_mut().push(HeroListener {
                tag,
                mount_id,
                rev: mount_rev,
                last_seen_gen,
                was_overlay_active: has_overlay,
            });
        }
        if changed {
            self.bump(active);
        }
        mount_id
    }

    pub(super) fn on_unmount(&self, tag: &str, mount_id: u64) {
        if let Ok(listeners_rc) = self.listeners.try_with_untracked(Rc::clone) {
            let mut listeners = listeners_rc.borrow_mut();
            if let Some(pos) = listeners.iter().position(|l| l.mount_id == mount_id) {
                listeners.swap_remove(pos);
            }
        }
        let Ok(rc) = self.store.try_with_untracked(Rc::clone) else {
            return;
        };
        let (changed, active) = {
            let mut s = rc.borrow_mut();
            let changed = s.on_unmount(tag, mount_id);
            (changed, s.has_active_flights())
        };
        if changed {
            self.bump(active);
        }
    }

    pub(super) fn on_layout(&self, tag: &str, mount_id: u64, rect: HeroRect, spec: Option<SpringSpec>) {
        let (launched_or_retargeted, active) = self.with_store_mut(|s| {
            let tf = s.on_layout(tag, mount_id, rect, spec);
            (tf.is_some(), s.has_active_flights())
        });
        if launched_or_retargeted {
            self.bump(active);
        }
    }

    pub(super) fn sample_style_overlay_for_mount(
        &self,
        tag: &str,
        mount_id: u64,
    ) -> Option<(FlipTransform, bool)> {
        self.with_store(|s| {
            let tf = s.transform_for_mount(tag, mount_id)?;
            let animates_radius = s.flight_animates_radius_for_mount(tag, mount_id);
            Some((tf, animates_radius))
        })
    }
}

/// Returns the [`HeroRegistry`] from the enclosing [`super::RouterProvider`], [`super::Tabs`], or
/// [`HeroRegistry::provide`] scope.
pub fn use_hero_registry() -> HeroRegistry {
    try_use_hero_registry()
        .expect("use_hero_registry called outside a RouterProvider, Tabs, or HeroRegistry scope")
}

/// Fallible variant of [`use_hero_registry`].
pub fn try_use_hero_registry() -> Option<HeroRegistry> {
    try_use_context::<HeroRegistry>()
}

const HERO_TICK_STATE_KEY: u64 = Key64::of("nv.router.hero.tick_state").0;
const HERO_TICK_KEY: u64 = Key64::of("nv.router.hero.frame_tick").0;

#[derive(Default)]
struct SurfaceHeroTickState {
    registries: RefCell<Vec<(HeroRegistry, Weak<RefCell<HeroStore>>)>>,
    last_ms: Cell<Option<u64>>,
}

impl SurfaceHeroTickState {
    fn register(&self, reg: HeroRegistry) {
        let Ok(store_rc) = reg.store.try_with_untracked(Rc::clone) else {
            return;
        };
        let mut regs = self.registries.borrow_mut();
        regs.retain(|(_, w)| w.strong_count() > 0);
        if !regs.iter().any(|(r, _)| r.rev == reg.rev) {
            regs.push((reg, Rc::downgrade(&store_rc)));
        }
    }
}

struct HeroFrameTick(Rc<SurfaceHeroTickState>);

impl ViewFrameTick for HeroFrameTick {
    fn tick(&mut self, _store: &NodeStore, _surface: SurfaceId, now_ms: u64) -> bool {
        let dt_s = match self.0.last_ms.replace(Some(now_ms)) {
            Some(prev) if now_ms > prev => ((now_ms - prev) as f32 / 1000.0).clamp(0.001, 0.05),
            _ => 1.0 / 60.0,
        };
        let snapshot: Vec<HeroRegistry> = {
            let mut regs = self.0.registries.borrow_mut();
            regs.retain(|(_, w)| w.strong_count() > 0);
            regs.iter()
                .filter_map(|(r, w)| {
                    let s = w.upgrade()?;
                    s.borrow().has_active_flights().then_some(*r)
                })
                .collect()
        };
        let mut stepped = false;
        let mut any_still_active = false;
        for reg in snapshot {
            stepped = true;
            if reg.step_frame(dt_s) {
                any_still_active = true;
            }
        }
        if !any_still_active {
            self.0.last_ms.set(None);
        }
        stepped
    }

    fn demand(&self, _now_ms: u64) -> GuestTickDemand {
        let regs = self.0.registries.borrow();
        let any_active = regs.iter().any(|(_, w)| {
            w.upgrade()
                .is_some_and(|s| s.borrow().has_active_flights())
        });
        if any_active {
            GuestTickDemand::NextFrame
        } else {
            self.0.last_ms.set(None);
            GuestTickDemand::Idle
        }
    }
}

impl HeroRegistry {
    /// Registers this registry with the surface's [`ViewFrameTick`] loop so active client-side
    /// [`Hero`] spring FLIP flights advance automatically on VSync across Web, Skia, and native
    /// hosts while idling at 0 Hz when settled.
    pub(crate) fn attach_to_surface(self, cx: &mut MountCx<'_>) {
        if let Some(state) = cx.surface_state(HERO_TICK_STATE_KEY, SurfaceHeroTickState::default) {
            state.register(self);
            let tick_state = Rc::clone(&state);
            cx.ensure_frame_tick(HERO_TICK_KEY, move || Box::new(HeroFrameTick(tick_state)));
        }
    }
}
