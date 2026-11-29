//! Runtime routing of app close requests ([INV:close-request-single-path]): after an app
//! dispatch reports an unconsumed `Escape` / `GoBack` key down, [`RuntimeInner`] sends one
//! target-only `Custom { name: "close" }` to `LaidOutScene::close_request_target` through a reused
//! scratch batch (zero steady-state allocations).

use nve_abi::ValidatedEvents;

use crate::state::RuntimeInner;

impl RuntimeInner {
    /// Dispatches `events` into the attached app, then routes its close request, if any. Returns
    /// `true` when either dispatch dirtied app state.
    pub(crate) fn dispatch_app_events(&mut self, events: ValidatedEvents<'_>) -> bool {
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
