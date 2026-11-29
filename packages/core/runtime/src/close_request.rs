//! The runtime's single app dispatch funnel: pointer events get their capture-owner
//! `TARGET_LOCAL_NORM` against the laid-out scene, then, after an app dispatch reports an
//! unconsumed `Escape` / `GoBack` key down ([INV:close-request-single-path]), [`RuntimeInner`]
//! sends one target-only `Custom { name: "close" }` to `LaidOutScene::close_request_target`.
//! Both use reused scratch batches (zero steady-state allocations).

use nve_abi::ValidatedEvents;

use crate::state::RuntimeInner;

impl RuntimeInner {
    /// Dispatches `events` into the attached app (pointer norms annotated once for every
    /// NVE-layout host; a batch without un-normed pointer events is not copied), then routes its
    /// close request, if any. Returns `true` when either dispatch dirtied app state.
    pub(crate) fn dispatch_app_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        if self.app.is_none() || !nve_engine::needs_pointer_norms(events) {
            return self.dispatch_normed_events(events);
        }
        let mut scratch = std::mem::take(&mut self.state.pointer_norm_scratch);
        scratch.clear();
        scratch.extend_from_validated(events);
        {
            let (store, _, state) = self.split_store_and_state();
            let scene = &state.scene;
            nve_engine::annotate_pointer_norms(store, &mut scratch, |id| {
                scene.visual_rect_of(store, id).map(|r| (r.x, r.y, r.width, r.height))
            });
        }
        let changed = self.dispatch_normed_events(scratch.as_validated());
        self.state.pointer_norm_scratch = scratch;
        changed
    }

    fn dispatch_normed_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let Some(app) = self.app.as_mut() else {
            return false;
        };
        let mut changed = app.dispatch_events(events);
        if app.take_close_request() {
            let state = &mut self.state;
            if let Some(close) = state
                .scene
                .close_request_events(events, &mut state.close_request_batch)
            {
                changed |= app.dispatch_events(close);
                // A target-only `close` never carries a close request of its own.
                let _ = app.take_close_request();
            }
        }
        changed
    }
}
