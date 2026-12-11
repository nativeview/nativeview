//! The docs page's Direct-FFI host (`NV_IFACE_DIRECT_HOST = 6`): the browser camera leaf
//! (`getUserMedia`, `ImageCapture`, `nv.camera.preview` binding) behind a [`WebDirectState`], so
//! module playgrounds reach real browser capabilities through the same `use_direct_host()` clients
//! the native docs app binds. One host per mounted surface: dropping it closes every camera session
//! that surface opened.

use std::sync::Arc;

use nativeview_abi::{NvDirectHostEnv, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    DirectOpsEntry, WebDirectCompletion, WebDirectEvent, WebDirectState, next_web_surface_gen,
};
use nativeview_camera_web::{WebCameraEvents, subscribe_web_camera, web_camera, web_camera_host_ops};
use nativeview_engine::RuntimeApp;

use super::DOCS_SURFACE_ID;

pub(super) struct DocsDirectHost {
    state: Arc<WebDirectState>,
    _camera_events: Option<WebCameraEvents>,
    completions: Vec<WebDirectCompletion>,
    events: Vec<WebDirectEvent>,
}

impl DocsDirectHost {
    /// A host for one surface mount; `on_ready` runs whenever a completion or event is queued.
    pub(super) fn new(on_ready: Arc<dyn Fn() + Send + Sync>) -> Self {
        let camera = web_camera();
        let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(web_camera_host_ops(Arc::clone(&camera)))];
        let state = WebDirectState::new(SurfaceToken::new(DOCS_SURFACE_ID, next_web_surface_gen()), ops);
        let camera_events = subscribe_web_camera(&camera, state.event_sink(), state.direct_env().surface).ok();
        state.set_on_ready(Some(on_ready));
        Self { state, _camera_events: camera_events, completions: Vec::new(), events: Vec::new() }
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
    /// Unsubscribes first: teardown closes the surface's sessions, and their `Closed` events
    /// have no app left to reach.
    fn drop(&mut self) {
        self._camera_events = None;
        self.state.teardown();
    }
}
