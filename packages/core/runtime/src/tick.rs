//! Per-frame tick execution ([`SurfaceRuntime::tick_ex`], [`TickOutcome`]), bound
//! [`FrameWaker`] / [`SlotWaker`] registration, and scroll-physics stepping.

use nativeview_engine::ext::frame::{
    clamp_dt_s, FrameTickHook, FrameWaker, SlotWaker, TickDemand, TickHookId, TickPriority,
};
use nativeview_layout::{GestureEngine, LaidOutScene, ScrollPhysicsEngine};

use nativeview_abi::{EventFlags, SurfaceId, TimestampUs};

use crate::builder::RuntimeError;
use crate::host_router::RuntimeHostRouter;
use crate::state::{changes_affect_layout, RuntimeInner};
use crate::surface::SurfaceRuntime;

/// Result of one [`SurfaceRuntime::tick_ex`] pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TickOutcome {
    /// `true` when a new scene frame was published on this tick.
    pub changed: bool,
    /// Aggregate pacing hint across all tick hooks, scroll physics, and pending async/pair work.
    pub demand: TickDemand,
}

impl RuntimeInner {
    /// Removes and drops hook `id`, scheduling a publish that restores the values its overrides
    /// covered; returns `(removed, wake_host)`.
    pub(crate) fn remove_tick_hook_locked(&mut self, id: TickHookId) -> (bool, bool) {
        let had_overrides = self.state.override_buffers.has_prev_overrides()
            || self.state.top_layer_shadow.is_active()
            || self.state.tick_hooks.has_publish_overrides();
        let removed = self.state.tick_hooks.remove(id);
        if removed && self.state.tick_hooks.is_empty() {
            self.state.scroll_containers.invalidate();
        }
        let wake = removed && had_overrides;
        if wake {
            self.state.needs_publish = true;
        }
        (removed, wake)
    }

    /// Removes and destroys every tick hook the attached app registered, while its image is
    /// still loaded (before the app is dropped, detached, or hot-swapped).
    pub(crate) fn remove_app_tick_hooks(&mut self) {
        for id in std::mem::take(&mut self.app_tick_hooks) {
            let _ = self.remove_tick_hook_locked(id);
        }
    }

    /// Takes the attached app out after removing its tick hooks.
    pub(crate) fn take_app(&mut self) -> Option<Box<dyn crate::app::RuntimeApp>> {
        self.remove_app_tick_hooks();
        self.app.take()
    }
}

impl SurfaceRuntime {
    /// Returns a cross-thread-safe [`FrameWaker`] bound directly to this surface's [`crate::WakeBridge`].
    ///
    /// Waking a slot via this waker (or a derived [`SlotWaker`]) performs zero heap allocations
    /// and remains safe to call even after the runtime is dropped.
    #[inline]
    pub fn frame_waker(&self) -> FrameWaker {
        self.core.frame_waker.clone()
    }

    /// Registers a [`FrameTickHook`] at [`TickPriority::NORMAL`], returning its [`TickHookId`] and
    /// a bound zero-alloc [`SlotWaker`]. Triggers the wake bridge immediately if initial demand is
    /// non-idle ([`TickDemand::NextFrame`] or [`TickDemand::AfterMs`]) so an idle host learns of
    /// the new schedule.
    pub fn add_tick_hook(
        &mut self,
        hook: Box<dyn FrameTickHook>,
    ) -> Result<(TickHookId, SlotWaker), RuntimeError> {
        self.add_tick_hook_with_priority(TickPriority::NORMAL, hook)
    }

    /// Registers a [`FrameTickHook`] at explicit `priority`, returning its [`TickHookId`] and a
    /// bound zero-alloc [`SlotWaker`]. Triggers the wake bridge immediately if initial demand is
    /// non-idle ([`TickDemand::NextFrame`] or [`TickDemand::AfterMs`]) so an idle host learns of
    /// the new schedule.
    pub fn add_tick_hook_with_priority(
        &mut self,
        priority: TickPriority,
        hook: Box<dyn FrameTickHook>,
    ) -> Result<(TickHookId, SlotWaker), RuntimeError> {
        self.add_tick_hook_with_priority_shared(priority, hook)
    }

    fn seed_hook_locked(
        inner: &mut crate::state::RuntimeInner,
        hook: &mut dyn FrameTickHook,
    ) -> (TickDemand, bool) {
        inner.state.scroll_containers.invalidate();
        let mut extra_demand = if inner.state.reduced_motion {
            hook.set_reduced_motion(true).normalize()
        } else {
            TickDemand::Idle
        };
        if inner.state.compositor_anim_caps != 0 {
            extra_demand = extra_demand
                .merge(hook.set_compositor_anim_caps(inner.state.compositor_anim_caps).normalize());
        }
        let mut seed_dirty = false;
        if inner.state.committed_store != 0 {
            let (store, _, state) = inner.split_store_and_state();
            let mut seed = nativeview_store::ChangeSet::default();
            for (idx, row) in store.node_rows().iter().enumerate() {
                if row.is_live()
                    && let Some(id) = nativeview_abi::NodeId::try_new(idx as u32, row.generation)
                {
                    seed.created.push(id);
                }
            }
            if !seed.created.is_empty() {
                extra_demand = extra_demand.merge(hook.on_commit(store, &seed).normalize());
                if !state.delta.rects.is_empty() && state.scene.is_some() {
                    state.refresh_scroll_containers(store, None);
                    let scene = state.scene.as_ref().expect("checked scene.is_some()");
                    let (rects, box_kinds) = state.delta.prepare_layout_box_kinds(store, scene);
                    extra_demand = extra_demand.merge(
                        hook.on_layout(store, rects, box_kinds, 0)
                            .normalize(),
                    );
                    let mut seed_scroll: Vec<nativeview_abi::NvScrollOffset> = scene
                        .scroll_offsets()
                        .iter()
                        .map(|(node_id, (x, y))| nativeview_abi::NvScrollOffset {
                            node_id: node_id.raw(),
                            x,
                            y,
                        })
                        .collect();
                    seed_scroll.sort_unstable_by_key(|s| s.node_id);
                    extra_demand = extra_demand.merge(
                        hook.on_scroll(store, &seed_scroll, state.scroll_containers.as_slice())
                            .normalize(),
                    );
                }
                if hook.take_publish_dirty() {
                    state.needs_publish = true;
                    seed_dirty = true;
                }
            }
        }
        (extra_demand, seed_dirty)
    }

    fn push_hook_locked(
        inner: &mut crate::state::RuntimeInner,
        priority: TickPriority,
        mut hook: Box<dyn FrameTickHook>,
    ) -> (TickHookId, usize, bool) {
        let seeded = Self::seed_hook_locked(inner, hook.as_mut());
        Self::push_seeded_locked(inner, priority, hook, seeded)
    }

    /// Seeds and registers a hook built under the held write lock. `arm_ownership` runs right
    /// before registration (nothing after it can fail), so C-ABI callers keep ownership of `ctx`
    /// on every error or panic path. Returns the hook id, its stable slot, and whether the host
    /// must be woken.
    pub(crate) fn push_scoped_locked<H: FrameTickHook + 'static>(
        inner: &mut crate::state::RuntimeInner,
        priority: TickPriority,
        build: impl FnOnce() -> Box<H>,
        arm_ownership: impl FnOnce(&mut H),
    ) -> (TickHookId, usize, bool) {
        let mut hook = build();
        let seeded = Self::seed_hook_locked(inner, hook.as_mut());
        arm_ownership(&mut hook);
        Self::push_seeded_locked(inner, priority, hook, seeded)
    }

    /// Registers a seeded hook (the registry hands it its slot's [`SlotWaker`]).
    fn push_seeded_locked(
        inner: &mut crate::state::RuntimeInner,
        priority: TickPriority,
        hook: Box<dyn FrameTickHook>,
        (extra_demand, seed_dirty): (TickDemand, bool),
    ) -> (TickHookId, usize, bool) {
        let (id, slot, demand) = inner.state.tick_hooks.push_with_priority(priority, hook);
        if !extra_demand.is_idle() {
            inner.state.tick_hooks.merge_slot_demand(slot, extra_demand);
        }
        (id, slot, !demand.merge(extra_demand).is_idle() || seed_dirty)
    }

    pub(crate) fn add_tick_hook_with_priority_shared(
        &self,
        priority: TickPriority,
        hook: Box<dyn FrameTickHook>,
    ) -> Result<(TickHookId, SlotWaker), RuntimeError> {
        let waker = &self.core.frame_waker;
        let (id, slot, should_wake) =
            self.with_write(|inner| Ok(Self::push_hook_locked(inner, priority, hook)))?;
        if should_wake {
            self.core.wake.trigger();
        }
        Ok((id, waker.slot(slot)))
    }

    /// Removes a previously registered [`FrameTickHook`] by `id` without shifting any other
    /// hook's stable slot index.
    pub fn remove_tick_hook(&mut self, id: TickHookId) -> Result<bool, RuntimeError> {
        self.remove_tick_hook_shared(id)
    }

    pub(crate) fn remove_tick_hook_shared(&self, id: TickHookId) -> Result<bool, RuntimeError> {
        let (removed, should_wake) = self.with_write(|inner| Ok(inner.remove_tick_hook_locked(id)))?;
        if should_wake {
            self.core.wake.trigger();
        }
        Ok(removed)
    }

    /// Forwards the host OS's live `prefers-reduced-motion` setting (`true` = reduce) into scroll
    /// physics, `@media (prefers-reduced-motion)` `MediaEnv`, and every registered [`FrameTickHook`].
    pub fn set_reduced_motion(&mut self, reduced: bool) -> Result<(), RuntimeError> {
        self.set_reduced_motion_shared(reduced)
    }

    /// Advertises the host's [`nativeview_abi::NvCompositorAnimCaps`] bitmask (default `0`, so
    /// hosts that do not opt in stay 100% on CPU publish overrides) to every registered and
    /// subsequently registered [`FrameTickHook`].
    pub fn set_compositor_anim_caps(&mut self, caps: u32) -> Result<(), RuntimeError> {
        self.set_compositor_anim_caps_shared(caps)
    }

    /// Returns the currently advertised [`nativeview_abi::NvCompositorAnimCaps`] bitmask.
    pub fn compositor_anim_caps(&self) -> Result<u32, RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let _guard = self.core.lock.hit_read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: Owner-thread affinity and `_guard` serialize reads against mutations.
        let inner = unsafe { &*self.core.inner.get() };
        Ok(inner.state.compositor_anim_caps)
    }

    pub(crate) fn set_compositor_anim_caps_shared(&self, caps: u32) -> Result<(), RuntimeError> {
        let should_wake = self.with_write(|inner| {
            let masked = caps & nativeview_abi::NV_COMP_ANIM_CAP_ALL;
            let changed_caps = inner.state.compositor_anim_caps != masked;
            inner.state.compositor_anim_caps = masked;
            let now_ms = inner.state.tick_hooks.last_now_ms().unwrap_or(0);
            inner.state.tick_hooks.set_compositor_anim_caps(masked, now_ms);
            let mut changed = changed_caps;
            if inner.state.tick_hooks.take_publish_dirty() {
                changed = true;
            }
            if changed {
                inner.state.needs_publish = true;
            }
            let demand = inner.state.tick_hooks.next_demand(now_ms);
            Ok(changed || !demand.is_idle())
        })?;
        if should_wake {
            self.core.wake.trigger();
        }
        Ok(())
    }

    /// Updates the surface's `@media` environment (color scheme, reduced motion, pointer; viewport
    /// dimensions stay synchronized with [`Self::set_viewport`]), marking the scene dirty for
    /// publish and waking the host whenever it changes.
    pub fn set_media_env(
        &mut self,
        env: nativeview_tables::media::MediaEnv,
    ) -> Result<bool, RuntimeError> {
        self.set_media_env_shared(env)
    }

    pub(crate) fn set_media_env_shared(
        &self,
        env: nativeview_tables::media::MediaEnv,
    ) -> Result<bool, RuntimeError> {
        let (changed, should_wake) = self.with_write(|inner| {
            let reduced_changed = inner.state.reduced_motion != env.reduced_motion;
            inner.state.reduced_motion = env.reduced_motion;
            let now_ms = inner.state.tick_hooks.last_now_ms().unwrap_or(0);
            let mut changed = reduced_changed;
            if let Some(scene) = inner.state.scene.as_mut() {
                let vp = scene.viewport();
                let mut next = env;
                next.width_pt = vp.width;
                next.height_pt = vp.height;
                if scene.set_media_env(next) {
                    changed = true;
                }
                if reduced_changed && scene.set_scroll_reduced_motion(env.reduced_motion) {
                    changed = true;
                }
            }
            if reduced_changed && inner.dispatch_pending_scroll_snaps(self.core.surface_id, now_ms) {
                changed = true;
            }
            if reduced_changed {
                inner.state.tick_hooks.set_reduced_motion(env.reduced_motion, now_ms);
                if inner.state.tick_hooks.take_publish_dirty() {
                    changed = true;
                }
            }
            if changed {
                inner.state.needs_publish = true;
            }
            let demand = inner.state.tick_hooks.next_demand(now_ms);
            Ok((changed, changed || !demand.is_idle()))
        })?;
        if should_wake {
            self.core.wake.trigger();
        }
        Ok(changed)
    }

    /// Returns the surface's active `@media` environment (`MediaEnv::default()` when headless).
    pub fn media_env(&self) -> Result<nativeview_tables::media::MediaEnv, RuntimeError> {
        self.with_write(|inner| {
            Ok(inner
                .state
                .scene
                .as_ref()
                .map_or_else(nativeview_tables::media::MediaEnv::default, LaidOutScene::media_env))
        })
    }

    pub(crate) fn set_reduced_motion_shared(&self, reduced: bool) -> Result<(), RuntimeError> {
        let should_wake = self.with_write(|inner| {
            inner.state.reduced_motion = reduced;
            let now_ms = inner.state.tick_hooks.last_now_ms().unwrap_or(0);
            let mut changed = false;
            if let Some(scene) = inner.state.scene.as_mut() {
                let mut env = scene.media_env();
                if env.reduced_motion != reduced {
                    env.reduced_motion = reduced;
                    if scene.set_media_env(env) {
                        changed = true;
                    }
                }
                if scene.set_scroll_reduced_motion(reduced) {
                    changed = true;
                }
            }
            if inner.dispatch_pending_scroll_snaps(self.core.surface_id, now_ms) {
                changed = true;
            }
            inner.state.tick_hooks.set_reduced_motion(reduced, now_ms);
            if inner.state.tick_hooks.take_publish_dirty() {
                changed = true;
            }
            if changed {
                inner.state.needs_publish = true;
            }
            let demand = inner.state.tick_hooks.next_demand(now_ms);
            Ok(changed || !demand.is_idle())
        })?;
        if should_wake {
            self.core.wake.trigger();
        }
        Ok(())
    }

    /// Installs a custom [`ScrollPhysicsEngine`] on this surface's scene (no-op on headless
    /// surfaces).
    pub fn set_scroll_physics(
        &mut self,
        engine: Box<dyn ScrollPhysicsEngine>,
    ) -> Result<(), RuntimeError> {
        self.with_write(|inner| {
            let reduced = inner.state.reduced_motion;
            if let Some(scene) = inner.state.scene.as_mut() {
                scene.set_scroll_physics(engine);
                let _ = scene.set_scroll_reduced_motion(reduced);
            }
            Ok(())
        })
    }

    /// Installs a gesture engine ([`GestureEngine`]) on this surface's scene, fed every raw
    /// pointer and trackpad sample next to the core arenas (no-op on headless surfaces).
    pub fn set_gesture_engine(&mut self, engine: Box<dyn GestureEngine>) -> Result<(), RuntimeError> {
        self.with_write(|inner| {
            if let Some(scene) = inner.state.scene.as_mut() {
                scene.set_gesture_engine(engine);
            }
            Ok(())
        })
    }

    /// Runs one tick at monotonic timestamp `now_ms`, returning [`TickOutcome`].
    ///
    /// Does **not** synchronously call the wake callback for `NextFrame` or `AfterMs` demand:
    /// callers of `tick_ex` own frame pacing via `outcome.demand`.
    pub fn tick_ex(&mut self, dt_s: f32, now_ms: u64) -> Result<TickOutcome, RuntimeError> {
        self.tick_ex_shared(dt_s, now_ms)
    }

    pub(crate) fn tick_ex_shared(
        &self,
        dt_s: f32,
        now_ms: u64,
    ) -> Result<TickOutcome, RuntimeError> {
        let dt = clamp_dt_s(dt_s);
        let (outcome, layout_invalidated) = self.with_write(|inner| {
            // Clear pending wake ONLY after acquiring the write lock so `SceneBusy` never drops wakes.
            let _ = self.core.wake.take_pending();
            inner.tick_ex(dt, now_ms, self.core.surface_id, &self.core.host_router)
        })?;
        if layout_invalidated {
            self.core.intrinsic_size.notify();
        }
        Ok(outcome)
    }

    /// Legacy tick entry point using the runtime's internal monotonic clock. Triggers the wake
    /// callback only when aggregate demand is [`TickDemand::NextFrame`].
    pub fn tick(&mut self, dt_s: f32) -> Result<bool, RuntimeError> {
        self.tick_shared(dt_s)
    }

    pub(crate) fn tick_shared(&self, dt_s: f32) -> Result<bool, RuntimeError> {
        let dt = clamp_dt_s(dt_s);
        let now_ms = self.core.legacy_now_ms(dt);
        let outcome = self.tick_ex_shared(dt, now_ms)?;
        if outcome.demand == TickDemand::NextFrame {
            self.core.wake.trigger();
        }
        Ok(outcome.changed)
    }
}

impl RuntimeInner {
    /// Runs one host tick at monotonic clock `now_ms`. Returns `(outcome, intrinsic_size_invalidated)`.
    pub(crate) fn tick_ex(
        &mut self,
        dt_s: f32,
        now_ms: u64,
        surface_id: SurfaceId,
        host_router: &RuntimeHostRouter,
    ) -> Result<(TickOutcome, bool), RuntimeError> {
        let mut has_changes = false;

        if self
            .host_binding
            .as_ref()
            .is_some_and(crate::host_router::OwnerBindingHandle::take_frame_requested)
        {
            self.state.needs_render = true;
        }

        let host_follow_up = if let Some(ref mut app) = self.app {
            let (dirtied, more) = host_router.drain_into_app(
                self.state.active_host_owner_tag,
                &mut self.state.host_batch_builder,
                app.as_mut(),
            );
            if dirtied {
                self.state.needs_render = true;
            }
            let (direct_dirtied, direct_more) = if let Some(ref direct) = self.direct_binding {
                direct
                    .queue()
                    .drain_into_app(&mut self.state.direct_drain_scratch, app.as_mut())
            } else {
                (false, false)
            };
            if direct_dirtied {
                self.state.needs_render = true;
            }
            more || direct_more
        } else {
            false
        };

        let app_async_active = if let Some(ref mut app) = self.app
            && app.poll_async_work()
        {
            self.state.needs_render = true;
            true
        } else {
            false
        };

        self.tick_app_clock(surface_id, now_ms);

        let next_frame = self.state.frame_id.next();
        let _ = self.pump_app_renders(next_frame, &mut has_changes)?;

        if app_async_active || has_changes {
            self.apply_pointer_capture_requests();
            let async_close_request = self
                .app
                .as_mut()
                .is_some_and(|app| app.take_close_request());
            if async_close_request
                && let Some(target) = self
                    .state
                    .scene
                    .as_ref()
                    .and_then(LaidOutScene::close_request_target)
            {
                let mut close_batch = std::mem::take(&mut self.state.close_request_batch);
                close_batch.clear();
                close_batch.push_custom_with_flags(
                    surface_id,
                    target,
                    TimestampUs(now_ms.saturating_mul(1_000)),
                    "close",
                    &[],
                    EventFlags::NO_BUBBLE,
                );
                if let Some(app) = self.app.as_mut() {
                    if app.dispatch_events(close_batch.as_validated()) {
                        self.state.needs_render = true;
                    }
                    let _ = app.take_close_request();
                    let _ = app.take_key_outcome();
                }
                self.state.close_request_batch = close_batch;
            }
        }

        let (pair_follow_up, armed_pair_ack) = if self.pair.is_some() {
            self.drain_pair_frames(&mut has_changes)
        } else {
            (false, false)
        };

        let mut remaining_work =
            (self.state.needs_render && self.app.is_some()) || pair_follow_up || host_follow_up;

        if has_changes {
            let (store, _, state) = self.split_store_and_state();
            state
                .tick_hooks
                .refresh_active_with_store(store, &state.merged_changes, now_ms);
            if state.tick_hooks.take_publish_dirty() {
                state.needs_publish = true;
            }
        }

        if self.state.tick_hooks.has_due(now_ms) {
            let (store, state) = self.split_store_mut_and_state();
            let publish_dirty = {
                let mut tx = store.tx();
                let _ = state.tick_hooks.tick_active(&mut tx, dt_s, now_ms);
                tx.commit_into(&mut state.hook_changes);
                state.tick_hooks.take_publish_dirty()
            };
            if publish_dirty {
                state.needs_publish = true;
            }
            if !state.hook_changes.is_empty() {
                Self::record_changes(
                    &mut state.merged_changes,
                    &mut has_changes,
                    &state.hook_changes,
                );
                state
                    .tick_hooks
                    .refresh_active_with_store(store, &state.hook_changes, now_ms);
                state.needs_publish = true;
            }
        }

        // Step active scroll physics with zero steady-state allocations (`LaidOutScene` reuses its
        // internal `step_visual_scratch` / `step_clamped_scratch` buffers). Visual offset changes
        // mark `needs_publish` so `NvSceneView::scroll_offsets` updates; clamped changes are
        // retained inside `LaidOutScene` for scroll-event dispatch without forcing layout.
        let mut scroll_physics_active = false;
        let mut stepped_scroll_physics = false;
        if self
            .state
            .scene
            .as_ref()
            .is_some_and(LaidOutScene::has_active_scroll_physics)
        {
            let (store, _, state) = self.split_store_and_state();
            let scene = state.scene.as_mut().expect("checked scene.is_some()");
            let (still_active, visual_changed) = scene.step_scroll_physics(store, dt_s);
            scroll_physics_active = still_active;
            stepped_scroll_physics = true;
            if visual_changed {
                state.needs_publish = true;
            }
        }
        let gesture_dirtied =
            self.tick_gesture_events(surface_id, now_ms, stepped_scroll_physics);
        if gesture_dirtied && self.state.needs_render && self.app.is_some() {
            let mut post_changes = std::mem::take(&mut self.state.pass1_changes);
            post_changes.copy_from(&self.state.empty_changes);
            let prev_merged = std::mem::replace(&mut self.state.merged_changes, post_changes);
            let mut post_has_changes = false;
            let render_res = self.pump_app_renders(next_frame, &mut post_has_changes);
            let post_changes = std::mem::replace(&mut self.state.merged_changes, prev_merged);
            let post_physics_changes = match render_res {
                Ok(produced) => produced,
                Err(err) => {
                    self.state.pass1_changes = post_changes;
                    return Err(err);
                }
            };
            if post_physics_changes && post_has_changes {
                {
                    let (store, _, state) = self.split_store_and_state();
                    state
                        .tick_hooks
                        .refresh_active_with_store(store, &post_changes, now_ms);
                    if state.tick_hooks.take_publish_dirty() {
                        state.needs_publish = true;
                    }
                }
                Self::record_changes(
                    &mut self.state.merged_changes,
                    &mut has_changes,
                    &post_changes,
                );
            }
            self.state.pass1_changes = post_changes;
            remaining_work = (self.state.needs_render && self.app.is_some())
                || pair_follow_up
                || host_follow_up;
        }

        let mut layout_invalidated = self.state.intrinsic_size_dirty
            || (has_changes && changes_affect_layout(&self.state.merged_changes));
        self.state.intrinsic_size_dirty = false;

        let changed = if self.state.headless {
            self.state.needs_publish = false;
            if has_changes {
                self.state.frame_id = self.state.frame_id.next();
                self.state.metrics.frame_id = self.state.frame_id.raw();
                true
            } else {
                false
            }
        } else if has_changes || self.state.needs_publish {
            layout_invalidated |=
                self.commit_and_publish_for_tick(has_changes, surface_id, now_ms)?;
            true
        } else {
            false
        };
        if (self.state.headless || (armed_pair_ack && !changed))
            && let Some(ref pair) = self.pair
        {
            pair.flush_pending_ack();
        }
        if let Some(ref mut pair) = self.pair {
            pair.route_pending_dispatch_outcomes(
                self.state.scene.as_ref(),
                &mut self.state.input_filter_scratch,
                &mut self.state.close_request_batch,
            );
        }

        let mut demand = self
            .state
            .tick_hooks
            .next_demand(now_ms)
            .merge(self.state.app_clock.deadline.demand(now_ms));
        if let Some(scene) = self.state.scene.as_ref() {
            demand = demand.merge(scene.gesture_demand(now_ms));
        }
        let app_dirty = (self.state.needs_render && self.app.is_some()) || self.state.needs_publish;
        if scroll_physics_active || remaining_work || app_dirty || self.state.tick_hooks.has_pending_wakes() {
            demand = demand.merge(TickDemand::NextFrame);
        }

        Ok((TickOutcome { changed, demand }, layout_invalidated))
    }
}
