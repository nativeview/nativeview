//! The attached app's share of the frame clock: the root `LayoutEvent::Layout` carrying the
//! viewport (the app's root trait store reads its `ContainerSize` from it) and the app's own
//! scheduled work ([`RuntimeApp::tick`] / [`RuntimeApp::tick_demand`]: a surface-local gesture
//! engine's long-press and double-tap deadlines).
//!
//! The app is asked for its demand after every dispatched batch and after every tick, and ticked
//! only on the frame it asked for: an idle app costs one demand query per batch and nothing per
//! frame. Its relative demand becomes an absolute frame-clock deadline against the latest
//! `tick_ex` time, which is also the time it was asked at, so the deadline is exact even between
//! frames.
//!
//! [`RuntimeApp::tick`]: nativeview_engine::RuntimeApp::tick
//! [`RuntimeApp::tick_demand`]: nativeview_engine::RuntimeApp::tick_demand

use nativeview_abi::{SurfaceId, TimestampUs};
use nativeview_engine::ext::frame::TickDemand;

use crate::state::RuntimeInner;

/// See the module docs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AppClock {
    /// The app has not seen the current viewport as a root `Layout` event.
    viewport_pending: bool,
    /// Frame-clock time the app's next `tick` is due (`None`: idle).
    due_ms: Option<u64>,
    /// The latest `tick_ex` time.
    now_ms: u64,
}

impl Default for AppClock {
    fn default() -> Self {
        Self { viewport_pending: true, due_ms: None, now_ms: 0 }
    }
}

impl AppClock {
    /// A new app (or a reset scene): the viewport goes out again and nothing is scheduled.
    pub(crate) fn reset(&mut self) {
        *self = Self { now_ms: self.now_ms, ..Self::default() };
    }

    /// The viewport changed: the app hears of it on the next tick.
    pub(crate) fn viewport_changed(&mut self) {
        self.viewport_pending = true;
    }

    fn schedule(&mut self, demand: TickDemand) {
        self.due_ms = match demand.normalize() {
            TickDemand::Idle => None,
            TickDemand::NextFrame => Some(self.now_ms),
            TickDemand::AfterMs(ms) => Some(self.now_ms.saturating_add(u64::from(ms))),
        };
    }

    /// The app's share of the demand at frame-clock `now_ms`.
    pub(crate) fn demand(&self, now_ms: u64) -> TickDemand {
        match self.due_ms {
            None => TickDemand::Idle,
            Some(due) => TickDemand::AfterMs(due.saturating_sub(now_ms).min(u64::from(u32::MAX)) as u32)
                .normalize(),
        }
    }
}

impl RuntimeInner {
    /// Re-reads the attached app's demand after a dispatch; `true` when it needs a frame.
    pub(crate) fn refresh_app_demand(&mut self) -> bool {
        let clock = &mut self.state.app_clock;
        match self.app.as_ref() {
            Some(app) => clock.schedule(app.tick_demand(clock.now_ms)),
            None => clock.due_ms = None,
        }
        clock.due_ms.is_some()
    }

    /// The start of a `tick_ex` at `now_ms`: delivers a pending viewport and runs the app's
    /// scheduled work when due, so the frame renders their effects.
    pub(crate) fn tick_app_clock(&mut self, surface_id: SurfaceId, now_ms: u64) {
        self.state.app_clock.now_ms = now_ms;
        if self.app.is_none() {
            return;
        }
        self.deliver_viewport_layout(surface_id, now_ms);
        if self.state.app_clock.due_ms.is_some_and(|due| now_ms >= due) {
            let Some(app) = self.app.as_mut() else { return };
            if app.tick(now_ms) {
                self.state.needs_render = true;
            }
            self.state.app_clock.schedule(app.tick_demand(now_ms));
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
