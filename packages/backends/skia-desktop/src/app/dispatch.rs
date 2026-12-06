//! The one app-dispatch funnel of [`DesktopSession`]: every input batch reaches the app through
//! [`DesktopSession::dispatch_app_events`], which also routes the app's close request
//! ([INV:close-request-single-path]) to `LaidOutScene::close_request_target`.

use nativeview_abi::{DispatchResult, EventBatchBuf, TimestampUs, ValidatedEvents, ROOT_NODE_ID};

use crate::session::{now_us, DesktopSession};
use crate::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    /// Dispatches `events` into the app, then sends one target-only `close` to the topmost open
    /// overlay owning an unconsumed `Escape` / `GoBack` key down. Returns `true` when either
    /// dispatch dirtied app state. Zero steady-state allocations.
    pub(crate) fn dispatch_app_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let app = &mut self.app;
        let handled = self
            .replica
            .backend()
            .layout_tree()
            .scene()
            .dispatch_routing_close_request(events, &mut self.close_request_batch, |ev| {
                DispatchResult::new(app.dispatch_events(ev), app.take_close_request())
            });
        self.apply_pointer_capture_requests();
        handled
    }

    /// The app's W3C `setPointerCapture` / `releasePointerCapture` calls become pending captures
    /// (applied before each pointer's next sample; invalid ones are dropped).
    fn apply_pointer_capture_requests(&mut self) {
        use nativeview_engine::tracker::{PointerCaptureRequest, MAX_ACTIVE_POINTERS};
        let mut reqs = [PointerCaptureRequest::default(); MAX_ACTIVE_POINTERS];
        let mut n = 0;
        self.app.drain_pointer_capture_requests(&mut |r| {
            if n < reqs.len() {
                reqs[n] = r;
                n += 1;
            }
        });
        let (store, backend) = self.replica.store_and_backend_mut();
        for r in &reqs[..n] {
            let _ = backend.request_pointer_capture(store, *r);
        }
    }

    /// Dispatches the current logical viewport dimensions to the mounted app as a `Layout` event
    /// so responsive layouts (e.g. mobile portrait vs. desktop) react immediately.
    pub fn notify_viewport_resize(&mut self) -> bool {
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        batch.push_layout(
            self.surface_id,
            ROOT_NODE_ID,
            TimestampUs(now_us()),
            0.0,
            0.0,
            self.viewport.width,
            self.viewport.height,
        );
        let handled = self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        handled
    }

    /// The reusable one-close-event batch (`EventBatchBuf::with_capacity(1, 8)`).
    pub(crate) fn new_close_request_batch() -> EventBatchBuf {
        EventBatchBuf::with_capacity(1, 8)
    }
}
