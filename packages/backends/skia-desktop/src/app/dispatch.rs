//! The one app-dispatch funnel of [`DesktopSession`]: every input batch reaches the app through
//! [`DesktopSession::dispatch_app_events`], which also routes the app's close request
//! ([INV:close-request-single-path]) to `LaidOutScene::close_request_target`.

use nativeview_abi::{EventBatchBuf, EventFlags, KeyOutcome, TimestampUs, ValidatedEvents};

use crate::session::{now_us, DesktopSession};
use crate::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    /// [`Self::dispatch_app_events_keyed`] without the key outcome.
    pub(crate) fn dispatch_app_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.dispatch_app_events_keyed(events).0
    }

    /// Dispatches `events` into the app, then sends one target-only `close` to the topmost open
    /// overlay owning an unconsumed `Escape` / `GoBack` key down, or one `ContextMenu` for a
    /// `ContextMenu` / `Shift+F10` key down no listener claimed ([`KeyOutcome::unclaimed`]).
    /// Returns whether either dispatch dirtied app state and the app's outcome for the last
    /// `KeyDown` ([`KeyOutcome::Consumed`] without one). Zero steady-state allocations.
    pub(crate) fn dispatch_app_events_keyed(&mut self, events: ValidatedEvents<'_>) -> (bool, KeyOutcome) {
        let app = &mut self.app;
        let (mut handled, key_outcome) = nv_runtime::dispatch_with_close_request(
            self.replica.backend().layout_tree().scene(),
            events,
            &mut self.close_request_batch,
            |ev| {
                let dirty = app.dispatch_events(ev);
                let close_request = app.take_close_request();
                let key = app.take_key_outcome();
                (dirty, close_request, key)
            },
        );
        if key_outcome.unclaimed(handled)
            && let Some(key) = events.iter().filter(|ev| ev.is_context_menu_key_down()).last()
        {
            let synthesized = self
                .replica
                .backend()
                .layout_tree()
                .scene()
                .synthesize_context_menu_key(
                    self.replica.store(),
                    &key,
                    &mut self.close_request_batch,
                );
            if synthesized {
                handled |= self
                    .app
                    .dispatch_events(self.close_request_batch.as_validated());
                let _ = self.app.take_close_request();
                let _ = self.app.take_key_outcome();
            } else if let Some(ov) = self.transient_overlay.as_mut() {
                let store = self.replica.store();
                let backend = self.replica.backend();
                let target = backend
                    .focused_node()
                    .filter(|&n| store.is_connected(n))
                    .unwrap_or_else(|| key.node());
                let (ax, ay) = backend
                    .visual_rect_of(store, target)
                    .or_else(|| backend.layout_tree().layout_of(target))
                    .map_or((self.viewport.width * 0.5, self.viewport.height * 0.5), |r| {
                        (r.x + r.width * 0.5, r.y + r.height * 0.5)
                    });
                self.close_request_batch.clear();
                if ov.try_open_in_backend(
                    backend,
                    store,
                    target,
                    ax,
                    ay,
                    self.viewport.width,
                    self.viewport.height,
                    self.surface_id,
                    key.timestamp(),
                    &mut self.close_request_batch,
                    false,
                ) {
                    let _ = self
                        .app
                        .dispatch_events(self.close_request_batch.as_validated());
                    let _ = self.app.take_close_request();
                    let _ = self.app.take_key_outcome();
                    self.pixel_buffer_dirty = true;
                    handled = true;
                }
            }
        }
        self.apply_pointer_capture_requests();
        self.refresh_app_deadline();
        (handled, key_outcome)
    }

    /// The app's W3C `setPointerCapture` / `releasePointerCapture` calls become pending captures
    /// (applied before each pointer's next sample; invalid ones are dropped).
    pub(crate) fn apply_pointer_capture_requests(&mut self) {
        let app = &mut self.app;
        let reqs = nativeview_engine::tracker::PointerCaptureRequests::collect(|sink| app.drain_pointer_capture_requests(sink));
        let (store, backend) = self.replica.store_and_backend_mut();
        for r in reqs.as_slice() {
            let _ = backend.request_pointer_capture(store, *r);
        }
    }

    /// Dispatches the current logical viewport dimensions to the mounted app as a root `Layout`
    /// event so responsive layouts react immediately. Subscribed non-root node rects are emitted
    /// only *after* relayout completes (`dispatch_post_commit_events` / `dispatch_changed_layout_events`).
    pub fn notify_viewport_resize(&mut self) -> bool {
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        batch.push_viewport(self.surface_id, ts, self.viewport.width, self.viewport.height);
        let handled = self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        handled
    }

    /// Dispatches post-relayout `LayoutEvent::Layout` observer rects after an empty-delta
    /// viewport or scale-factor relayout pass. Returns `true` when the app dirtied state.
    pub(crate) fn dispatch_changed_layout_events(&mut self) -> bool {
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        let empty = nativeview_store::ChangeSet::default();
        let (store, _, backend) = self.replica.parts_mut();
        backend.push_changed_layout_events(store, &empty, self.surface_id, ts, &mut batch);
        let handled = !batch.is_empty() && self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        handled
    }

    /// Dispatches post-commit unmount focus recovery and changed `LayoutEvent::Layout` observer
    /// rects after a committed frame. Returns `true` when the app dirtied state and another
    /// bounded settle pass remains (`pass + 1 < MAX_INGEST_FEEDBACK_PASSES`).
    pub(crate) fn dispatch_post_commit_events(&mut self, pass: u8, frame_committed: bool) -> bool {
        // Rendering can leave work for the next frame (`nativeview_view::FrameJob`).
        self.refresh_app_deadline();
        let focus_transition = self.replica.backend_mut().take_focus_transition();
        if let Some((prev, next, _)) = focus_transition {
            if let Some(old_id) = prev {
                self.mark_a11y_dirty(old_id);
            }
            if let Some(new_id) = next {
                self.mark_a11y_dirty(new_id);
            }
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
            let (store, changes, backend) = self.replica.parts_mut();
            backend.push_changed_layout_events(store, changes, self.surface_id, ts, &mut batch);
            if let Some(ov) = self.transient_overlay.as_mut()
                && ov.sync_after_commit_in_backend(backend, store, self.surface_id, ts, &mut batch)
            {
                self.pixel_buffer_dirty = true;
            }
        }
        {
            let store = self.replica.store();
            let backend = self.replica.backend();
            nativeview_backend_skia::RetainedEditHost::sync_edit_geometry_events(
                backend,
                store,
                self.surface_id,
                ts,
                &mut batch,
            );
        }
        self.pixel_buffer_dirty |= self.end_closed_overlay_scrub(&mut batch);
        let handled = !batch.is_empty() && self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        pass + 1 < crate::session::MAX_INGEST_FEEDBACK_PASSES && handled
    }

    /// The reusable one-close-event batch (`EventBatchBuf::with_capacity(1, 8)`).
    pub(crate) fn new_close_request_batch() -> EventBatchBuf {
        EventBatchBuf::with_capacity(1, 8)
    }
}
