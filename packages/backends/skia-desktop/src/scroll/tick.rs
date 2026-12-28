//! Per-frame animation, scroll-physics (`SmoothWheel`, `Momentum`, `RubberBand`),
//! [`FrameTickRegistry`], and app frame-clock ([`DesktopApp::tick`]) ticking for
//! [`DesktopSession`], returning unified [`TickDemand`] so desktop hosts pace `NextFrame`,
//! `AfterMs(ms)`, and `Idle` (0% CPU) cleanly.

use std::sync::Arc;

use nativeview_abi::TimestampUs;
use nativeview_engine::{
    FrameTickHook, FrameWaker, SlotWaker, TickDemand, TickHookId, TickPriority,
};

use crate::session::{now_us, DesktopSession};
use crate::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    #[inline]
    pub(crate) fn monotonic_now_ms(&self) -> u64 {
        #[cfg(target_os = "macos")]
        {
            crate::surface::vsync::mach_uptime_ns().saturating_sub(self.monotonic_origin_ns) / 1_000_000
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.monotonic_origin.elapsed().as_millis() as u64
        }
    }

    /// Returns a thread-safe [`FrameWaker`] bound to this session's tick-hook wake bridge.
    #[inline]
    pub fn frame_waker(&self) -> FrameWaker {
        self.tick_hooks.waker()
    }

    /// Pushes deduplicated soft/touch keyboard occlusion (`NV_EVENT_WINDOW_KEYBOARD_INSETS`,
    /// zero-alloc stack buffer) and scrolls any focused input above an overlaying keyboard.
    pub fn set_keyboard_insets(&mut self, insets: nativeview_abi::KeyboardInsets) -> bool {
        let insets = nativeview_abi::KeyboardInsets::new(insets.height, insets.animation_duration_ms.0, insets.flags);
        if let Some(prev) = self.last_keyboard_insets && prev.settles_into(insets) { return false; }
        self.last_keyboard_insets = Some(insets);
        const LEN: usize = match nativeview_abi::single_record_batch_len(nativeview_abi::NV_WINDOW_KEYBOARD_INSETS_BYTES as usize) {
            Some(n) => n, None => 0,
        };
        let mut buf = [0u8; LEN];
        let app_changed = nativeview_abi::encode_single_push_into(
            &mut buf, nativeview_abi::NV_SERVICE_WINDOW, nativeview_abi::NV_EVENT_WINDOW_KEYBOARD_INSETS, &insets.to_le_bytes(),
        ).is_ok_and(|batch| self.app.dispatch_host_batch(batch));
        // Lay out the app's reaction (e.g. keyboard-aware padding) before revealing against it.
        if app_changed { let _ = self.render_and_rasterize(); }
        self.maybe_reveal_focused_above_keyboard() | app_changed
    }

    /// Reveals the focused node above an active overlaying keyboard, syncing retained compositor
    /// scroll offsets and dispatching `ScrollEvent::Scroll` to the app.
    pub(crate) fn maybe_reveal_focused_above_keyboard(&mut self) -> bool {
        let Some(insets) = self.last_keyboard_insets else { return false; };
        if !insets.visible() || insets.os_adjusts_resize() || insets.height <= 0.5 { return false; }
        let Some(focused) = self.focused_node() else { return false; };
        let vh = self.viewport.height;
        let mut scrolled = std::mem::take(&mut self.scroll_changed_scratch);
        scrolled.clear();
        let moved = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.reveal_focused_above_keyboard(store, focused, vh, insets, Some(&mut scrolled))
        };
        if !moved { self.scroll_changed_scratch = scrolled; return false; }
        self.pixel_buffer_dirty = true;
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            if !scrolled.is_empty() {
                backend.layout_tree().scene().push_scroll_events(store, self.surface_id, ts, &scrolled, &mut batch);
            }
            backend.push_visibility_events(store, self.surface_id, ts, &mut batch);
        }
        if !batch.is_empty() { let _ = self.dispatch_app_events(batch.as_validated()); }
        self.event_batch_scratch = batch;
        self.scroll_changed_scratch = scrolled;
        true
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
        let opened = self.open_held_overlay(&mut events);
        let _ = self.finalize_input_turn(&mut events, r.changed || opened);
        self.event_batch_scratch = events;
    }

    /// Re-reads the app's frame-clock demand after a dispatch (at the latest tick time, the
    /// clock the app's deadlines run on) and wakes the host when a new frame is due.
    pub(crate) fn refresh_app_deadline(&mut self) {
        let app = &self.app;
        if self.app_deadline.ask(|now| app.tick_demand(now)) {
            self.tick_wake_bridge.trigger();
        }
    }

    /// Whether a core gesture deadline, a frame tick hook, or the app's own frame-clock work is
    /// due at `now_ms`.
    #[inline]
    fn clock_due(&mut self, now_ms: u64) -> bool {
        self.tick_hooks.has_due(now_ms)
            || self.gestures_due(now_ms)
            || self.app_deadline.is_due(now_ms)
            || self
                .transient_overlay
                .as_ref()
                .is_some_and(|ov| ov.is_open() && ov.next_tick_demand(now_ms) == TickDemand::NextFrame)
    }

    /// Returns the aggregate [`TickDemand`] combining `SkiaBackend`, debug overlay, the app,
    /// and `tick_hooks` at this session's monotonic clock.
    pub fn next_tick_demand(&mut self) -> TickDemand {
        self.next_tick_demand_at(self.monotonic_now_ms())
    }

    /// Deterministic variant of [`Self::next_tick_demand`] at explicit `now_ms`.
    pub fn next_tick_demand_at(&mut self, now_ms: u64) -> TickDemand {
        let mut demand = self
            .tick_hooks
            .next_demand(now_ms)
            .merge(self.app_tick_hooks.next_demand(now_ms))
            .merge(self.replica.backend().gesture_demand(now_ms))
            .merge(self.app_deadline.demand(now_ms));
        if let Some(ov) = self.transient_overlay.as_ref()
            && ov.is_open()
        {
            demand = demand.merge(ov.next_tick_demand(now_ms));
        }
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
        let hooks_due = self.clock_due(now_ms);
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
        let hooks_due = self.clock_due(now_ms);
        let Some(dt_s) = self.frame_clock.step(backend_due || hooks_due) else {
            return self.next_tick_demand_at(now_ms);
        };
        self.tick_animations_with_dt(dt_s, now_ms, track_a11y, backend_due)
    }

    /// Advances backend animations, scroll physics, debug overlay, and due `tick_hooks` by an
    /// explicit scrub delta `dt_s` even while DevTools playback is paused (opt-in `devtools` feature).
    #[cfg(feature = "devtools")]
    pub(crate) fn scrub_animations_dt(&mut self, dt_s: f32) -> bool {
        let now_ms = self.monotonic_now_ms();
        let backend_due = self.needs_next_frame();
        self.tick_animations_with_dt_inner(dt_s, now_ms, true, backend_due, true)
            == TickDemand::NextFrame
    }

    fn tick_animations_with_dt(
        &mut self,
        dt_s: f32,
        now_ms: u64,
        track_a11y: bool,
        backend_due: bool,
    ) -> TickDemand {
        self.tick_animations_with_dt_inner(dt_s, now_ms, track_a11y, backend_due, false)
    }

    fn tick_animations_with_dt_inner(
        &mut self,
        dt_s: f32,
        now_ms: u64,
        track_a11y: bool,
        backend_due: bool,
        is_scrub: bool,
    ) -> TickDemand {
        #[cfg(feature = "devtools")]
        let dt_s = {
            let tc = self.devtools.time_control();
            if tc.paused && !is_scrub {
                self.frame_clock.reset();
                return TickDemand::Idle;
            }
            if is_scrub {
                dt_s
            } else {
                dt_s * tc.time_scale
            }
        };
        #[cfg(not(feature = "devtools"))]
        let _ = is_scrub;
        if self.gestures_due(now_ms) {
            self.tick_gestures(now_ms);
        }
        let overlay_changed = self
            .transient_overlay
            .as_mut()
            .is_some_and(|ov| ov.is_open() && ov.tick(now_ms));
        if overlay_changed {
            self.pixel_buffer_dirty = true;
        }
        let app = &mut self.app;
        let app_dirty = self.app_deadline.run_due(now_ms, |now| (app.tick(now), app.tick_demand(now)));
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

        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        let (frame_animating, needs_full, scroll_animating, scroll_visual) = {
            let (store, backend) = self.replica.store_and_backend_mut();
            let (frame_animating, needs_full) = backend.advance_animations_tracking(
                store,
                dt_s,
                track_a11y.then_some(&mut self.a11y_dirty_nodes),
            );
            let (scroll_animating, scroll_visual) = backend.step_scroll_physics(store, dt_s);
            if track_a11y {
                for &id in backend.last_physics_clamped_changed() {
                    if !self.a11y_dirty_nodes.contains(&id) {
                        self.a11y_dirty_nodes.push(id);
                    }
                }
            }
            let scrolled = {
                let scene = backend.layout_tree_mut().scene_mut();
                let s = !scene.last_physics_clamped_changed().is_empty();
                scene.push_scroll_events(store, self.surface_id, ts, scene.last_physics_clamped_changed(), &mut batch);
                if !scene.last_physics_snapped_nodes().is_empty() {
                    scene.push_scroll_snap_events(store, self.surface_id, ts, scene.last_physics_snapped_nodes(), false, &mut batch);
                }
                s
            };
            if scrolled || scroll_visual || frame_animating || backend_due {
                backend.push_visibility_events(store, self.surface_id, ts, &mut batch);
            }
            if !backend.last_physics_snapped_nodes().is_empty() {
                backend.clear_physics_snapped_nodes();
            }
            (frame_animating, needs_full, scroll_animating, scroll_visual)
        };

        if track_a11y && needs_full {
            self.a11y_needs_full_sync = true;
        }

        let mut app_rendered = false;
        if (!batch.is_empty() && self.dispatch_app_events(batch.as_validated())) || app_dirty {
            let _ = self.render_and_rasterize();
            app_rendered = true;
        }
        self.event_batch_scratch = batch;

        let overlay_flashing = self.debug_overlay.advance_frame();
        if !app_rendered
            && (hooks_changed
                || overlay_changed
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
        fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> { Ok(1) }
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

    /// An app whose one job (armed by any dispatched batch) runs `DELAY_MS` after the frame
    /// that arms it, the way a surface-local gesture engine's double-tap window does.
    #[derive(Default)]
    struct ClockApp {
        job: Option<Option<u64>>,
        ticks: u32,
        fired: Vec<u64>,
    }

    const DELAY_MS: u64 = 300;

    impl DesktopApp for ClockApp {
        fn generation(&self) -> u64 { 1 }
        fn render(&mut self, _frame_id: FrameId) -> &[u8] { &[] }
        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            self.job = Some(None);
            false
        }
        fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
        fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> { Ok(1) }
        fn tick(&mut self, now_ms: u64) -> bool {
            self.ticks += 1;
            match self.job {
                Some(None) => {
                    self.job = Some(Some(now_ms + DELAY_MS));
                    false
                }
                Some(Some(at)) if now_ms >= at => {
                    self.job = None;
                    self.fired.push(now_ms);
                    true
                }
                _ => false,
            }
        }
        fn tick_demand(&self, now_ms: u64) -> TickDemand {
            match self.job {
                None => TickDemand::Idle,
                Some(None) => TickDemand::NextFrame,
                Some(Some(at)) => TickDemand::AfterMs(at.saturating_sub(now_ms) as u32).normalize(),
            }
        }
    }

    fn arm(session: &mut DesktopSession<ClockApp>) {
        let mut batch = nativeview_abi::EventBatchBuf::new();
        batch.push_custom(SurfaceId::ROOT, nativeview_abi::NodeId::NULL, nativeview_abi::TimestampUs(0), "arm", &[]);
        let _ = session.dispatch_app_events(batch.as_validated());
    }

    #[test]
    fn desktop_session_ticks_the_app_only_on_the_frames_it_asked_for() {
        let mut session = DesktopSession::new(
            ClockApp::default(),
            SurfaceId::ROOT,
            Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
            ColorRgba::rgb(0, 0, 0),
            false,
        );
        for now in [0, 16, 1_000] {
            assert_eq!(session.tick_demand_dt(0.016, now, false), TickDemand::Idle, "{now}");
        }
        assert_eq!(session.app().ticks, 0, "an idle app is never ticked");
        let _ = session.take_tick_wake_pending();

        // A dispatch that arms a deadline wakes the host, which then asks for a frame.
        arm(&mut session);
        assert!(session.take_tick_wake_pending());
        assert_eq!(session.next_tick_demand_at(1_000), TickDemand::NextFrame);
        // The next frame arms it; the frames before it is due leave the app alone.
        assert_eq!(session.tick_demand_dt(0.016, 1_016, false), TickDemand::AfterMs(300));
        assert_eq!(session.tick_demand_dt(0.016, 1_100, false), TickDemand::AfterMs(216));
        assert_eq!(session.tick_demand_dt(0.016, 1_315, false), TickDemand::AfterMs(1));
        assert_eq!(session.app().ticks, 1);
        let frames = session.frame_counter;
        assert_eq!(session.tick_demand_dt(0.016, 1_316, false), TickDemand::Idle);
        assert_eq!(session.app().fired, [1_316]);
        assert!(session.frame_counter > frames, "a dirty app tick renders");

        // Re-dispatching while the same deadline stands neither moves it nor wakes the host again.
        arm(&mut session);
        assert!(session.take_tick_wake_pending());
        assert_eq!(session.tick_demand_dt(0.016, 2_000, false), TickDemand::AfterMs(300));
        arm(&mut session);
        assert!(session.take_tick_wake_pending(), "re-armed: the app asks for the next frame again");
        assert_eq!(session.tick_demand_dt(0.016, 2_100, false), TickDemand::AfterMs(300));
        assert_eq!(session.tick_demand_dt(0.016, 2_400, false), TickDemand::Idle);
        assert_eq!(session.app().fired, [1_316, 2_400]);
        let ticks = session.app().ticks;
        for now in [2_500, 9_000] {
            assert_eq!(session.tick_demand_dt(0.016, now, false), TickDemand::Idle);
        }
        assert_eq!(session.app().ticks, ticks, "idle again: no more ticks");
    }

    #[test]
    fn desktop_session_dispatch_host_event_forwards_reduced_motion_to_live_and_late_tick_hooks() {
        use std::sync::Mutex;
        struct RmHook(Arc<Mutex<Vec<bool>>>);
        impl FrameTickHook for RmHook {
            fn demand(&self) -> TickDemand { TickDemand::Idle }
            fn tick(&mut self, _tx: &mut nativeview_store::Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
                TickDemand::Idle
            }
            fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
                self.0.lock().unwrap().push(reduced);
                TickDemand::NextFrame
            }
        }

        let mut session = DesktopSession::new(
            DummyApp,
            SurfaceId::ROOT,
            Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
            ColorRgba::rgb(0, 0, 0),
            false,
        );
        let live = Arc::new(Mutex::new(Vec::new()));
        let _ = session.add_tick_hook(Box::new(RmHook(Arc::clone(&live))));
        let _ = session.take_tick_wake_pending();

        let make_rm = |rm: bool| crate::DesktopHostEvent::DirectEvent {
            service_id: nativeview_abi::HostServiceId(nativeview_abi::NV_SERVICE_WINDOW),
            event_id: nativeview_abi::NV_EVENT_WINDOW_REDUCED_MOTION,
            flags: 0,
            payload: Vec::new(),
            reduce_animations: Some(rm),
            font_scale_x1000: None,
        };
        let _ = session.dispatch_host_event(&make_rm(true));
        assert_eq!(*live.lock().unwrap(), [true]);
        assert!(session.take_tick_wake_pending());

        let late = Arc::new(Mutex::new(Vec::new()));
        let _ = session.add_tick_hook(Box::new(RmHook(Arc::clone(&late))));
        assert_eq!(*late.lock().unwrap(), [true]);
        assert!(session.take_tick_wake_pending());

        let _ = session.dispatch_host_event(&make_rm(false));
        assert_eq!(*live.lock().unwrap(), [true, false]);
        assert_eq!(*late.lock().unwrap(), [true, false]);
    }
}
