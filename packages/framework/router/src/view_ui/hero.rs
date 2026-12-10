//! Reactive [`HeroRegistry`] context and declarative [`Hero`] shared-element `View` wrapper.
//!
//! Provided automatically by [`super::RouterProvider`] and [`super::Tabs`], and usable standalone
//! via [`HeroRegistry::provide`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{
    batch, current_scope_id, on_cleanup, provide_context_in_scope, try_use_context, LocalSignal,
    Memo, ScopeId, Signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::transform::Transform2D;
use nativeview_view::{AnyView, ChildTarget, MountCx, Node, View};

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

    fn register_mount(&self, tag: HeroTag, mount_rev: Signal<u64>) -> u64 {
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

    fn on_unmount(&self, tag: &str, mount_id: u64) {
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

    fn on_layout(&self, tag: &str, mount_id: u64, rect: HeroRect, spec: Option<SpringSpec>) {
        let (launched_or_retargeted, active) = self.with_store_mut(|s| {
            let tf = s.on_layout(tag, mount_id, rect, spec);
            (tf.is_some(), s.has_active_flights())
        });
        if launched_or_retargeted {
            self.bump(active);
        }
    }

    fn sample_style_overlay_for_mount(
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

/// Declarative shared-element wrapper that morphs its child between matching `tag` positions across
/// routes using compositor-only [`Transform2D`] (and optional corner-radius interpolation) without
/// layout thrash.
pub struct Hero {
    tag: HeroTag,
    spring: Option<SpringSpec>,
    border_radius: Option<f32>,
    style: Option<TypedStyle>,
    test_id: Option<String>,
    child: AnyView,
}

impl Hero {
    /// Wraps `child` as a shared element identified by `tag`.
    pub fn new<V: View + 'static>(tag: impl Into<HeroTag>, child: V) -> Self {
        Self {
            tag: tag.into(),
            spring: None,
            border_radius: None,
            style: None,
            test_id: None,
            child: AnyView::new(child),
        }
    }

    /// Overrides the [`SpringSpec`] used when flying into this hero.
    #[inline]
    pub fn spring(mut self, spec: SpringSpec) -> Self {
        self.spring = Some(spec);
        self
    }

    /// Declares this hero's resting uniform corner radius (dp) for smooth cross-route corner
    /// radius interpolation. Non-finite values (`NaN`, `±inf`) are ignored.
    #[inline]
    pub fn border_radius(mut self, radius: f32) -> Self {
        if radius.is_finite() {
            self.border_radius = Some(radius.max(0.0));
        }
        self
    }

    /// Applies a base [`TypedStyle`] to the hero wrapper node.
    #[inline]
    pub fn style(mut self, style: TypedStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Attaches a `test_id` for headless/E2E queries.
    #[inline]
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }
}

impl View for Hero {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let mut base_style = self.style.unwrap_or_default();
        if let Some(radius) = self.border_radius {
            base_style = base_style.border_radius(radius);
        }

        let Some(registry) = try_use_hero_registry() else {
            let mut node = Node::new().style(base_style).child(self.child);
            if let Some(tid) = self.test_id {
                node = node.test_id(tid);
            }
            node.mount(cx, target);
            return;
        };

        let tag = self.tag;
        let spring = self.spring;
        let radius_dp = self.border_radius.unwrap_or(0.0);
        let scope = current_scope_id();
        let mount_rev = Signal::new_in_scope(scope, 0u64);
        let mount_id = registry.register_mount(tag.clone(), mount_rev);

        let cleanup_tag = tag.clone();
        on_cleanup(move || {
            registry.on_unmount(cleanup_tag.as_ref(), mount_id);
        });

        let style_tag = tag.clone();
        let animated_style = Memo::new_in_scope(scope, move || {
            let _ = mount_rev.get();
            if let Some((flip, animates_radius)) =
                registry.sample_style_overlay_for_mount(style_tag.as_ref(), mount_id)
                && (!flip.is_identity() || animates_radius)
            {
                let mut s = base_style.clone();
                if !flip.is_identity() {
                    s = s.transform(
                        Transform2D::translate(flip.translate_x, flip.translate_y)
                            .with_scale_xy(flip.scale_x, flip.scale_y),
                    );
                }
                if animates_radius {
                    s = s.border_radius(flip.border_radius);
                }
                return s;
            }
            base_style.clone()
        });

        let layout_tag = tag;
        let mut node = Node::new()
            .style(animated_style)
            .on_layout(move |ev_cx| {
                let ev = ev_cx.event();
                registry.on_layout(
                    layout_tag.as_ref(),
                    mount_id,
                    HeroRect::new(ev.x(), ev.y(), ev.width(), ev.height(), radius_dp),
                    spring,
                );
            })
            .child(self.child);

        if let Some(tid) = self.test_id {
            node = node.test_id(tid);
        }
        node.mount(cx, target);
    }
}
