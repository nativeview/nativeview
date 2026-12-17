//! The attached app's share of the frame clock: the root `LayoutEvent::Layout` carrying the
//! viewport (the app's root trait store reads its `ContainerSize` from it) and the app's own
//! scheduled work ([`RuntimeApp::tick`] / [`RuntimeApp::tick_demand`]: a surface-local gesture
//! engine's long-press and double-tap deadlines).
//!
//! The app's scheduled work runs on a [`FrameDeadline`] against the `tick_ex` clock.
//!
//! [`RuntimeApp::tick`]: nativeview_engine::RuntimeApp::tick
//! [`RuntimeApp::tick_demand`]: nativeview_engine::RuntimeApp::tick_demand

use nativeview_abi::{SurfaceId, TimestampUs};
use nativeview_engine::ext::frame::FrameDeadline;

use crate::state::RuntimeInner;

/// The host's `tick_ex` clock between ticks: the latest `now_ms` and when it arrived, so a
/// commit, a reduced-motion or caps change that lands between ticks tells the tick hooks the
/// host's current time rather than the time of the last tick (which can be seconds old after the
/// host stopped ticking an idle surface).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HostClock {
    #[cfg(not(target_arch = "wasm32"))]
    anchor: Option<(u64, std::time::Instant)>,
    #[cfg(target_arch = "wasm32")]
    anchor: Option<u64>,
}

impl HostClock {
    /// Records the host time of a tick.
    pub(crate) fn tick(&mut self, now_ms: u64) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.anchor = Some((now_ms, std::time::Instant::now()));
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.anchor = Some(now_ms);
        }
    }

    /// The host time now, extrapolated from the latest tick (`None` before the first tick).
    pub(crate) fn now_ms(&self) -> Option<u64> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.anchor.map(|(ms, at)| ms.saturating_add(u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)))
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.anchor
        }
    }
}

/// See the module docs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AppClock {
    /// The app has not seen the current viewport as a root `Layout` event.
    viewport_pending: bool,
    /// When the app's next `tick` is due, against the latest `tick_ex` time.
    pub(crate) deadline: FrameDeadline,
}

impl Default for AppClock {
    fn default() -> Self {
        Self { viewport_pending: true, deadline: FrameDeadline::default() }
    }
}

impl AppClock {
    /// A new app (or a reset scene): the viewport goes out again and nothing is scheduled.
    pub(crate) fn reset(&mut self) {
        self.viewport_pending = true;
        self.deadline.clear();
    }

    /// The viewport changed: the app hears of it on the next tick.
    pub(crate) fn viewport_changed(&mut self) {
        self.viewport_pending = true;
    }
}

impl RuntimeInner {
    /// Re-reads the attached app's demand after a dispatch or render; `true` when it needs a frame.
    pub(crate) fn refresh_app_demand(&mut self) -> bool {
        let deadline = &mut self.state.app_clock.deadline;
        match self.app.as_ref() {
            Some(app) => {
                let _ = deadline.ask(|now| app.tick_demand(now));
            }
            None => deadline.clear(),
        }
        deadline.is_scheduled()
    }

    /// The start of a `tick_ex` at `now_ms`: delivers a pending viewport and runs the app's
    /// scheduled work when due, so the frame renders their effects.
    pub(crate) fn tick_app_clock(&mut self, surface_id: SurfaceId, now_ms: u64) {
        self.state.app_clock.deadline.set_now(now_ms);
        if self.app.is_none() {
            return;
        }
        self.deliver_viewport_layout(surface_id, now_ms);
        let Some(app) = self.app.as_mut() else { return };
        if self.state.app_clock.deadline.run_due(now_ms, |now| (app.tick(now), app.tick_demand(now))) {
            self.state.needs_render = true;
        }
    }

    /// Dispatches the viewport as a root `LayoutEvent::Layout` once per change (a scene with
    /// no valid viewport yet waits).
    fn deliver_viewport_layout(&mut self, surface: SurfaceId, now_ms: u64) {
        if !self.state.app_clock.viewport_pending {
            return;
        }
        let Some(vp) = self.state.scene.as_ref().map(|s| s.viewport()) else {
            self.state.app_clock.viewport_pending = false;
            return;
        };
        if !(vp.width.is_finite() && vp.height.is_finite() && vp.width > 0.0 && vp.height > 0.0) {
            return;
        }
        self.state.app_clock.viewport_pending = false;
        let mut batch = std::mem::take(&mut self.state.layout_event_scratch);
        batch.clear();
        batch.push_viewport(surface, TimestampUs(now_ms.saturating_mul(1_000)), vp.width, vp.height);
        let outcome = self.dispatch_app_events_with_outcome(surface, batch.as_validated());
        self.state.needs_render |= outcome.dirty;
        self.state.needs_publish |= outcome.scene_dirty;
        self.state.layout_event_scratch = batch;
    }
}
