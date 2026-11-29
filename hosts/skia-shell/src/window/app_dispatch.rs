//! The one app-dispatch funnel of [`DesktopSession`]: every input batch reaches the app through
//! [`DesktopSession::dispatch_app_events`], which also routes the app's close request
//! ([INV:close-request-single-path]) to `LaidOutScene::close_request_target`.

use nve_abi::{EventBatchBuf, TimestampUs, ValidatedEvents, ROOT_NODE_ID};

use super::session::{now_us, DesktopSession};
use super::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    /// Dispatches `events` into the app, then sends one target-only `close` to the topmost open
    /// overlay owning an unconsumed `Escape` / `GoBack` key down. Returns `true` when either
    /// dispatch dirtied app state. Zero steady-state allocations.
    pub(super) fn dispatch_app_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = self.app.dispatch_events(events);
        if self.app.take_close_request()
            && let Some(close) = self
                .replica
                .backend()
                .layout_tree()
                .scene()
                .close_request_events(events, &mut self.close_request_batch)
        {
            handled |= self.app.dispatch_events(close);
            // A target-only `close` never carries a close request of its own.
            let _ = self.app.take_close_request();
        }
        handled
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
    pub(super) fn new_close_request_batch() -> EventBatchBuf {
        EventBatchBuf::with_capacity(1, 8)
    }
}
