//! Per-frame animation, scroll-physics (`SmoothWheel`, `Momentum`, `RubberBand`), and
//! [`FrameTickRegistry`] ticking for [`DesktopSession`], returning unified [`TickDemand`] so
//! desktop hosts pace `NextFrame`, `AfterMs(ms)`, and `Idle` (0% CPU) cleanly.

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, ScrollEvent, TimestampUs};
use nativeview_engine::{
    FrameTickHook, FrameWaker, SlotWaker, TickDemand, TickHookId, TickPriority,
};
use nativeview_tables::tables::Scroll;

use crate::session::{now_us, DesktopSession};
use crate::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    #[inline]
    pub(crate) fn monotonic_now_ms(&self) -> u64 {
        self.monotonic_origin.elapsed().as_millis() as u64
    }

    /// Returns a thread-safe [`FrameWaker`] bound to this session's tick-hook wake bridge.
    #[inline]
    pub fn frame_waker(&self) -> FrameWaker {
        self.tick_hooks.waker()
    }

    /// Registers a [`FrameTickHook`] at [`TickPriority::NORMAL`], returning `(id, slot_waker)`.
    pub fn add_tick_hook(&mut self, hook: Box<dyn FrameTickHook>) -> (TickHookId, SlotWaker) {
        self.add_tick_hook_with_priority(TickPriority::NORMAL, hook)
    }

    /// Registers a [`FrameTickHook`] at explicit `priority`, returning `(id, slot_waker)`.
    pub fn add_tick_hook_with_priority(
        &mut self,
        priority: TickPriority,
        hook: Box<dyn FrameTickHook>,
    ) -> (TickHookId, SlotWaker) {
        let now_ms = self.monotonic_now_ms();
        let (id, slot, demand) = self.tick_hooks.push_with_priority_at(priority, hook, now_ms);
        if demand != TickDemand::Idle {
            self.tick_wake_bridge.trigger();
        }
        (id, self.tick_hooks.slot_waker(slot))
    }

    /// Removes a previously registered [`FrameTickHook`] by `id`.
    pub fn remove_tick_hook(&mut self, id: TickHookId) -> bool {
        self.tick_hooks.remove(id)
    }

    pub(crate) fn set_tick_wake_callback(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.tick_wake_bridge.set_sink_opt(cb);
    }

    #[inline]
    pub(crate) fn take_tick_wake_pending(&self) -> bool {
        self.tick_wake_bridge.take_pending()
    }

    /// Advances frame-hook, scroll-physics, and `FrameTickRegistry` animations by wall-clock delta
    /// (clamped to 100 ms). Returns `true` while continuous `NextFrame` animation remains active.
    pub fn tick_animations(&mut self) -> bool {
        self.tick_animations_for_a11y(true)
    }

    /// Whether any backend animation, scroll physics, or debug overlay flash needs another frame.
    #[inline]
    pub fn needs_next_frame(&self) -> bool {
        self.replica.backend().needs_next_frame() || self.debug_overlay.needs_next_frame()
    }

    /// Whether a core gesture deadline (long press) is due at `now_ms`, or a new one waits to be
    /// armed on this clock.
    #[inline]
    fn gestures_due(&self, now_ms: u64) -> bool {
        self.replica.backend().gesture_demand(now_ms).normalize() == TickDemand::NextFrame
    }

    /// Fires due core gesture deadlines (long press → `pointercancel` + `ContextMenu`) and
    /// dispatches their events to the app, reusing `event_batch_scratch` (0 heap allocations).
    fn tick_gestures(&mut self, now_ms: u64) {
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let r = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.tick_gestures(store, self.surface_id, now_ms, &mut events)
        };
        let _ = self.finalize_input_turn(&mut events, r.changed);
        self.event_batch_scratch = events;
    }

    /// Returns the aggregate [`TickDemand`] combining `SkiaBackend`, debug overlay, and
    /// `tick_hooks` at this session's monotonic clock.
    pub fn next_tick_demand(&mut self) -> TickDemand {
        self.next_tick_demand_at(self.monotonic_now_ms())
    }

    /// Deterministic variant of [`Self::next_tick_demand`] at explicit `now_ms`.
    pub fn next_tick_demand_at(&mut self, now_ms: u64) -> TickDemand {
        let mut demand = self.tick_hooks.next_demand(now_ms).merge(self.replica.backend().gesture_demand(now_ms));
        if self.needs_next_frame() {
            demand = demand.merge(TickDemand::NextFrame);
        }
        demand
    }

    /// Deterministic fixed-timestep animation & scroll-physics tick for unit/E2E tests.
    pub fn tick_animations_dt(&mut self, dt_s: f32) -> bool {
        let now_ms = self.monotonic_now_ms();
        self.tick_demand_dt(dt_s, now_ms, true) == TickDemand::NextFrame
    }

    /// Deterministic fixed-timestep tick returning full [`TickDemand`] (`Idle`, `NextFrame`, or
    /// `AfterMs(ms)`) at explicit `now_ms`.
    pub fn tick_demand_dt(&mut self, dt_s: f32, now_ms: u64, track_a11y: bool) -> TickDemand {
        let backend_due = self.needs_next_frame();
        let hooks_due = self.tick_hooks.has_due(now_ms) || self.gestures_due(now_ms);
        if !backend_due && !hooks_due {
            self.frame_clock.reset();
            return self.next_tick_demand_at(now_ms);
        }
        self.tick_animations_with_dt(dt_s, now_ms, track_a11y, backend_due)
    }

    /// Advances animations using the session's monotonic clock, optionally tracking a11y dirtiness.
    /// Returns `true` when continuous `NextFrame` animation remains active.
    pub fn tick_animations_for_a11y(&mut self, track_a11y: bool) -> bool {
        self.tick_animations_demand_for_a11y(track_a11y) == TickDemand::NextFrame
    }

    /// Advances backend animations, scroll physics, debug overlay, and due `tick_hooks` using the
    /// session's monotonic `FrameClock`, returning the aggregate next [`TickDemand`].
    pub fn tick_animations_demand_for_a11y(&mut self, track_a11y: bool) -> TickDemand {
        let now_ms = self.monotonic_now_ms();
        let backend_due = self.needs_next_frame();
        let hooks_due = self.tick_hooks.has_due(now_ms) || self.gestures_due(now_ms);
        let Some(dt_s) = self.frame_clock.step(backend_due || hooks_due) else {
            return self.next_tick_demand_at(now_ms);
        };
        self.tick_animations_with_dt(dt_s, now_ms, track_a11y, backend_due)
    }

    fn tick_animations_with_dt(
        &mut self,
        dt_s: f32,
        now_ms: u64,
        track_a11y: bool,
        backend_due: bool,
    ) -> TickDemand {
        if self.gestures_due(now_ms) {
            self.tick_gestures(now_ms);
        }
        let mut hooks_changed = false;
        if self.tick_hooks.has_due(now_ms) {
            let tick_hooks = &mut self.tick_hooks;
            match self
                .replica
                .edit_and_commit(|tx| tick_hooks.tick_active(tx, dt_s, now_ms))
            {
                Ok((_, changed)) if changed => {
                    hooks_changed = true;
                    self.pixel_buffer_dirty = true;
                    self.tick_hooks.refresh_active_with_store(
                        self.replica.store(),
                        self.replica.last_changes(),
                        now_ms,
                    );
                }
                Ok(_) | Err(_) => {}
            }
        }

        let (frame_animating, needs_full, scroll_animating, scroll_visual, scroll_events) = {
            let (store, backend) = self.replica.store_and_backend_mut();
            let (frame_animating, needs_full) = backend.advance_animations_tracking(
                store,
                dt_s,
                track_a11y.then_some(&mut self.a11y_dirty_nodes),
            );
            let (scroll_animating, scroll_visual) = backend.step_scroll_physics(store, dt_s);
            let mut events = Vec::new();
            for &id in backend.last_physics_clamped_changed() {
                if track_a11y && !self.a11y_dirty_nodes.contains(&id) {
                    self.a11y_dirty_nodes.push(id);
                }
                if store
                    .try_row::<Scroll>(id)
                    .is_some_and(|s| s.listeners().contains(ScrollEvent::Scroll))
                {
                    let (nx, ny) = backend.scroll_offset(id);
                    let (cw, ch) = backend
                        .scroll_content_size(store, id)
                        .unwrap_or((self.viewport.width, self.viewport.height));
                    events.push((ScrollEvent::Scroll, id, nx, ny, cw, ch));
                }
            }
            for &id in backend.last_physics_snapped_nodes() {
                if store
                    .try_row::<Scroll>(id)
                    .is_some_and(|s| s.listeners().contains(ScrollEvent::Snap))
                {
                    let (nx, ny) = backend.scroll_offset(id);
                    let (cw, ch) = backend
                        .scroll_content_size(store, id)
                        .unwrap_or((self.viewport.width, self.viewport.height));
                    events.push((ScrollEvent::Snap, id, nx, ny, cw, ch));
                }
            }
            backend.clear_physics_snapped_nodes();
            (
                frame_animating,
                needs_full,
                scroll_animating,
                scroll_visual,
                events,
            )
        };

        if track_a11y && needs_full {
            self.a11y_needs_full_sync = true;
        }

        let mut app_rendered = false;
        if !scroll_events.is_empty() {
            let mut batch = EventBatchBuf::with_capacity(scroll_events.len(), 0);
            let ts = TimestampUs(now_us());
            for &(kind, id, nx, ny, cw, ch) in &scroll_events {
                match kind {
                    ScrollEvent::Scroll => batch.push_scroll(self.surface_id, id, ts, nx, ny, cw, ch),
                    ScrollEvent::Snap => batch.push_scroll_snap(self.surface_id, id, ts, nx, ny, cw, ch),
                }
            }
            if self.dispatch_app_events(batch.as_validated()) {
                let _ = self.render_and_rasterize();
                app_rendered = true;
            }
        }

        let overlay_flashing = self.debug_overlay.advance_frame();
        if !app_rendered
            && (hooks_changed
                || frame_animating
                || scroll_visual
                || needs_full
                || overlay_flashing
                || (backend_due && dt_s == 0.0))
        {
            self.rasterize_current();
        }

        let mut demand = self.next_tick_demand_at(now_ms);
        if frame_animating || scroll_animating || overlay_flashing {
            demand = demand.merge(TickDemand::NextFrame);
        }
        if demand != TickDemand::NextFrame {
            self.frame_clock.reset();
        }
        demand
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{ColorRgba, FrameId, SurfaceId, ValidatedEvents};
    use nativeview_engine::Viewport;
    use nativeview_store::Transaction;

    use super::*;
    use crate::DesktopHostError;

    struct DummyApp;
    impl DesktopApp for DummyApp {
        fn generation(&self) -> u64 { 1 }
        fn render(&mut self, _frame_id: FrameId) -> &[u8] { &[] }
        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool { false }
        fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
        fn reload(&mut self, _p: &Path, _s: SurfaceId) -> Result<u64, DesktopHostError> { Ok(1) }
    }

    struct ScriptedHook {
        demand: Arc<AtomicU32>,
        ticks: Arc<AtomicU32>,
    }

    impl ScriptedHook {
        fn current(&self) -> TickDemand {
            match self.demand.load(Ordering::Acquire) {
                0 => TickDemand::Idle,
                1 => TickDemand::NextFrame,
                ms => TickDemand::AfterMs(ms),
            }
        }
    }

    impl FrameTickHook for ScriptedHook {
        fn demand(&self) -> TickDemand {
            self.current()
        }

        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            self.ticks.fetch_add(1, Ordering::AcqRel);
            self.current()
        }
    }

    #[test]
    fn desktop_session_tick_hooks_drive_idle_next_frame_after_ms_and_waker() {
        let mut session = DesktopSession::new(
            DummyApp,
            SurfaceId::ROOT,
            Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
            ColorRgba::rgb(0, 0, 0),
            false,
        );
        let demand_code = Arc::new(AtomicU32::new(0));
        let ticks = Arc::new(AtomicU32::new(0));
        let (id, waker) = session.add_tick_hook_with_priority(
            TickPriority::TIMER,
            Box::new(ScriptedHook {
                demand: Arc::clone(&demand_code),
                ticks: Arc::clone(&ticks),
            }),
        );

        assert_eq!(session.tick_demand_dt(0.016, 100, false), TickDemand::Idle);
        assert_eq!(ticks.load(Ordering::Acquire), 0);

        // Wake via SlotWaker and transition to AfterMs(250).
        demand_code.store(250, Ordering::Release);
        waker.wake();
        assert!(session.take_tick_wake_pending());
        assert_eq!(session.tick_demand_dt(0.016, 100, false), TickDemand::AfterMs(250));
        assert_eq!(ticks.load(Ordering::Acquire), 1);

        // Before deadline: does not re-tick, returns remaining AfterMs.
        assert_eq!(session.tick_demand_dt(0.016, 200, false), TickDemand::AfterMs(150));
        assert_eq!(ticks.load(Ordering::Acquire), 1);

        // At deadline (350ms): ticks and switches to NextFrame.
        demand_code.store(1, Ordering::Release);
        assert_eq!(session.tick_demand_dt(0.016, 350, false), TickDemand::NextFrame);
        assert_eq!(ticks.load(Ordering::Acquire), 2);

        // Remove hook -> back to Idle.
        assert!(session.remove_tick_hook(id));
        assert_eq!(session.tick_demand_dt(0.016, 366, false), TickDemand::Idle);
    }

    #[test]
    fn desktop_session_initial_after_ms_wakes_and_non_mutating_after_ms_skips_rasterize() {
        let mut session = DesktopSession::new(
            DummyApp,
            SurfaceId::ROOT,
            Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
            ColorRgba::rgb(0, 0, 0),
            false,
        );
        let demand_code = Arc::new(AtomicU32::new(100));
        let ticks = Arc::new(AtomicU32::new(0));
        let (_id, _waker) = session.add_tick_hook_with_priority(
            TickPriority::TIMER,
            Box::new(ScriptedHook {
                demand: Arc::clone(&demand_code),
                ticks: Arc::clone(&ticks),
            }),
        );
        // Initial AfterMs hook triggers wake bridge so the event loop arms its WaitUntil deadline.
        assert!(session.take_tick_wake_pending());
        // Deadline is anchored to monotonic now_ms (not 0), so immediate check reports AfterMs.
        assert!(matches!(session.next_tick_demand(), TickDemand::AfterMs(_)));

        // Non-mutating AfterMs hook tick with dt_s == 0.0 must not force a redundant rasterize.
        let now_ms = session.monotonic_now_ms() + 150;
        let frames_before = session.frame_counter;
        let dirty_before = session.pixel_buffer_dirty;
        assert_eq!(session.tick_demand_dt(0.0, now_ms, false), TickDemand::AfterMs(100));
        assert_eq!(ticks.load(Ordering::Acquire), 1);
        assert_eq!(session.frame_counter, frames_before);
        assert_eq!(session.pixel_buffer_dirty, dirty_before);
    }
}
