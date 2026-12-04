//! The runtime's single app dispatch funnel: pointer events get their capture-owner
//! `TARGET_LOCAL_NORM` against the laid-out scene, then, after an app dispatch reports an
//! unconsumed `Escape` / `GoBack` key down ([INV:close-request-single-path]), [`RuntimeInner`]
//! sends one target-only `Custom { name: "close" }` to `LaidOutScene::close_request_target`.
//! Both use reused scratch batches (zero steady-state allocations).

use nativeview_abi::{DispatchResult, ValidatedEvents};
use nativeview_engine::ext::input::{annotate_pointer_norms, needs_pointer_norms};

use crate::state::RuntimeInner;

impl RuntimeInner {
    /// Dispatches `events` into the attached app (pointer norms annotated once for every
    /// NV-layout host; a batch without un-normed pointer events is not copied), then routes its
    /// close request, if any. Returns `true` when either dispatch dirtied app state.
    pub(crate) fn dispatch_app_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        if self.app.is_none() || self.state.scene.is_none() || !needs_pointer_norms(events) {
            return self.dispatch_normed_events(events);
        }
        let mut scratch = std::mem::take(&mut self.state.pointer_norm_scratch);
        scratch.clear();
        scratch.extend_from_validated(events);
        {
            let (store, _, state) = self.split_store_and_state();
            if let Some(scene) = state.scene.as_ref() {
                annotate_pointer_norms(store, &mut scratch, &scene.pointer_geometry(store));
            }
        }
        let changed = self.dispatch_normed_events(scratch.as_validated());
        self.state.pointer_norm_scratch = scratch;
        changed
    }

    fn dispatch_normed_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let Some(app) = self.app.as_mut() else {
            return false;
        };
        let state = &mut self.state;
        let Some(scene) = state.scene.as_ref() else {
            let dirty = app.dispatch_events(events);
            let _ = app.take_close_request();
            return dirty;
        };
        scene.dispatch_routing_close_request(events, &mut state.close_request_batch, |ev| {
            DispatchResult::new(app.dispatch_events(ev), app.take_close_request())
        })
    }
}
