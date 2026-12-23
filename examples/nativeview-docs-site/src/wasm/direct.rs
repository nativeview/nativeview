//! The docs page's Direct-FFI host (`NV_IFACE_DIRECT_HOST = 6`): starts empty on Frame 0 so
//! Primary links zero capability `*-web` crates. Split chunks (e.g. `pg_camera_stage`) lazily
//! register their Direct-FFI ops and event subscription guards via [`WebDirectState::from_env`],
//! [`WebDirectState::register_op`], and [`WebDirectState::retain_guard`].

use std::sync::Arc;

use nativeview_abi::{NvDirectHostEnv, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    WebDirectCompletion, WebDirectEvent, WebDirectState, next_web_surface_gen,
};
use nativeview_engine::RuntimeApp;

use super::DOCS_SURFACE_ID;

pub(super) struct DocsDirectHost {
    state: Arc<WebDirectState>,
    completions: Vec<WebDirectCompletion>,
    events: Vec<WebDirectEvent>,
}

impl DocsDirectHost {
    /// An initially empty Direct-FFI host for one surface mount; `on_ready` runs whenever a
    /// completion or event is queued.
    pub(super) fn new(on_ready: Arc<dyn Fn() + Send + Sync>) -> Self {
        let state = WebDirectState::new(
            SurfaceToken::new(DOCS_SURFACE_ID, next_web_surface_gen()),
            Vec::new(),
        );
        state.set_on_ready(Some(on_ready));
        Self {
            state,
            completions: Vec::new(),
            events: Vec::new(),
        }
    }

    pub(super) fn env(&self) -> NvDirectHostEnv {
        self.state.direct_env()
    }

    /// Delivers queued completions and push events into `app`; `true` when any dirtied it.
    pub(super) fn drain(&mut self, app: &mut ReactiveRuntimeApp) -> bool {
        if self.state.drain_into(&mut self.completions, &mut self.events) == 0 {
            return false;
        }
        let mut dirty = false;
        for done in self.completions.drain(..) {
            dirty |= app.dispatch_direct_completion(done.local_req_id, done.status, &done.payload);
        }
        for ev in self.events.drain(..) {
            dirty |= app.dispatch_direct_event(ev.service_id, ev.event_id, ev.flags, &ev.payload);
        }
        dirty
    }
}

impl Drop for DocsDirectHost {
    fn drop(&mut self) {
        self.state.teardown();
    }
}
