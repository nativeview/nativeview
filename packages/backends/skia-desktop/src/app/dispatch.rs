//! The one app-dispatch funnel of [`DesktopSession`]: every input batch reaches the app through
//! [`DesktopSession::dispatch_app_events`], which also routes the app's close request
//! ([INV:close-request-single-path]) to `LaidOutScene::close_request_target`.

use nativeview_abi::{
    DispatchResult, EventBatchBuf, EventFlags, TimestampUs, ValidatedEvents, ROOT_NODE_ID,
};

use crate::session::{now_us, DesktopSession};
use crate::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    /// Dispatches `events` into the app, then sends one target-only `close` to the topmost open
    /// overlay owning an unconsumed `Escape` / `GoBack` key down. Returns `true` when either
    /// dispatch dirtied app state. Zero steady-state allocations.
    pub(crate) fn dispatch_app_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let app = &mut self.app;
        let mut handled = self
            .replica
            .backend()
            .layout_tree()
            .scene()
            .dispatch_routing_close_request(events, &mut self.close_request_batch, |ev| {
                DispatchResult::new(app.dispatch_events(ev), app.take_close_request())
            });
        if !handled
            && let Some(key) = events.iter().filter(|ev| ev.is_context_menu_key_down()).last()
            && self
                .replica
                .backend()
                .layout_tree()
                .scene()
                .synthesize_context_menu_key(
                    self.replica.store(),
                    &key,
                    &mut self.close_request_batch,
                )
        {
            handled |= self
                .app
                .dispatch_events(self.close_request_batch.as_validated());
            let _ = self.app.take_close_request();
        }
        self.apply_pointer_capture_requests();
        handled
    }

    /// The app's W3C `setPointerCapture` / `releasePointerCapture` calls become pending captures
    /// (applied before each pointer's next sample; invalid ones are dropped).
    fn apply_pointer_capture_requests(&mut self) {
        let app = &mut self.app;
        let reqs = nativeview_engine::tracker::PointerCaptureRequests::collect(|sink| app.drain_pointer_capture_requests(sink));
        let (store, backend) = self.replica.store_and_backend_mut();
        for r in reqs.as_slice() {
            let _ = backend.request_pointer_capture(store, *r);
        }
    }

    /// Dispatches the current logical viewport dimensions to the mounted app as a `Layout` event
    /// plus any subscribed non-root node layout changes so responsive layouts and layout observers
    /// (e.g. scroll-spy / `use_node_rect`) react immediately.
    pub fn notify_viewport_resize(&mut self) -> bool {
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        batch.push_layout(
            self.surface_id,
            ROOT_NODE_ID,
            ts,
            0.0,
            0.0,
            self.viewport.width,
            self.viewport.height,
        );
        self.replica
            .backend()
            .layout_tree()
            .scene()
            .push_changed_layout_events(
                self.replica.store(),
                self.replica.last_changes(),
                self.surface_id,
                ts,
                &mut batch,
            );
        let handled = self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        handled
    }

    /// Dispatches post-commit unmount focus recovery and changed `LayoutEvent::Layout` observer
    /// rects after a committed frame. Returns `true` when the app dirtied state and needs pass 2.
    pub(crate) fn dispatch_post_commit_events(&mut self, pass: u8, frame_committed: bool) -> bool {
        let focus_transition = self.replica.backend_mut().take_focus_transition();
        if let Some((prev, next, _)) = focus_transition {
            if let Some(old_id) = prev {
                self.mark_a11y_dirty(old_id);
            }
            if let Some(new_id) = next {
                self.mark_a11y_dirty(new_id);
            }
        }
        if pass > 0 {
            return false;
        }
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        if let Some((prev, next, focus_visible)) = focus_transition {
            if let Some(old_id) = prev {
                batch.push_blur(self.surface_id, old_id, ts);
            }
            if let Some(new_id) = next {
                let flags = if focus_visible {
                    EventFlags::FOCUS_VISIBLE
                } else {
                    EventFlags::EMPTY
                };
                batch.push_focus_with_flags(self.surface_id, new_id, ts, flags);
            }
        }
        if frame_committed {
            self.replica
                .backend()
                .layout_tree()
                .scene()
                .push_changed_layout_events(
                    self.replica.store(),
                    self.replica.last_changes(),
                    self.surface_id,
                    ts,
                    &mut batch,
                );
        }
        let handled = !batch.is_empty() && self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        handled
    }

    /// The reusable one-close-event batch (`EventBatchBuf::with_capacity(1, 8)`).
    pub(crate) fn new_close_request_batch() -> EventBatchBuf {
        EventBatchBuf::with_capacity(1, 8)
    }
}
