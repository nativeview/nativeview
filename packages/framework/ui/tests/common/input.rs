//! Host input dispatch for [`UiHarness`]: every helper builds one host `EventBatchBuf`, routes it
//! through the production dispatch step, then renders once.

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};

use super::UiHarness;

#[allow(dead_code)]
impl UiHarness {
    pub fn next_ts(&mut self) -> u64 {
        self.timestamp_us += 16_000;
        self.timestamp_us
    }

    pub fn press(&mut self, tid: &str) {
        let mut batch = EventBatchBuf::new();
        self.push_press(&mut batch, tid);
        self.dispatch(&batch);
    }

    pub fn push_press(&mut self, batch: &mut EventBatchBuf, tid: &str) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        batch.push_press(SurfaceId::ROOT, id, ts, 4.0, 4.0);
    }

    pub fn keydown(&mut self, tid: &str, key: &str, shift: bool) {
        let mut batch = EventBatchBuf::new();
        self.push_keydown(&mut batch, tid, key, shift);
        self.dispatch(&batch);
    }

    pub fn push_keydown(&mut self, batch: &mut EventBatchBuf, tid: &str, key: &str, shift: bool) {
        self.push_keydown_with(batch, tid, key, EventFlags::from_modifiers(false, false, shift, false, false));
    }

    /// Dispatches a `KeyDown` carrying explicit `flags` (modifier chords, IME composition), renders
    /// once, and returns whether any listener handled it (ignored chords may legitimately not be).
    pub fn keydown_with(&mut self, tid: &str, key: &str, flags: EventFlags) -> bool {
        let mut batch = EventBatchBuf::new();
        self.push_keydown_with(&mut batch, tid, key, flags);
        let handled = self.dispatch_events(batch.as_validated());
        self.render();
        handled
    }

    pub fn push_keydown_with(&mut self, batch: &mut EventBatchBuf, tid: &str, key: &str, flags: EventFlags) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: id, timestamp: ts, key, code: "", flags, key_code: 0 });
    }

    /// Dispatches a host `Custom { name }` event; bridged native `<dialog>` `close` /
    /// `[popover]` `toggle` arrive with `bubbles: false` (target-only, like the DOM events).
    pub fn custom(&mut self, tid: &str, name: &str, bubbles: bool) {
        let mut batch = EventBatchBuf::new();
        self.push_custom(&mut batch, tid, name, bubbles);
        self.dispatch(&batch);
    }

    /// Dispatches a custom event and returns whether any listener handled it, then renders once.
    pub fn try_custom(&mut self, tid: &str, name: &str, bubbles: bool) -> bool {
        let mut batch = EventBatchBuf::new();
        self.push_custom(&mut batch, tid, name, bubbles);
        let handled = self.dispatch_events(batch.as_validated());
        self.render();
        handled
    }

    pub fn push_custom(&mut self, batch: &mut EventBatchBuf, tid: &str, name: &str, bubbles: bool) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        batch.push_custom_with_flags(
            SurfaceId::ROOT,
            id,
            ts,
            name,
            &[],
            EventFlags::EMPTY.with_bubbles(bubbles),
        );
    }

    /// The production dispatch step every host runs: `ReactiveSurface::dispatch_events`, then the
    /// surface's close request routed through `LaidOutScene::dispatch_routing_close_request`
    /// ([INV:close-request-single-path]). Returns whether either dispatch was handled.
    pub fn dispatch_events(&mut self, events: nativeview_abi::ValidatedEvents<'_>) -> bool {
        let (surface, last_close_request) = (&mut self.surface, &mut self.last_close_request);
        let mut first = true;
        self.backend
            .scene()
            .dispatch_routing_close_request(events, &mut self.close_request_batch, |ev| {
                let result =
                    nativeview_abi::DispatchResult::new(surface.dispatch_events(ev), surface.take_close_request());
                if std::mem::take(&mut first) {
                    *last_close_request = result.is_close_request();
                }
                result
            })
    }

    /// Dispatches `batch` as ONE host batch, then renders once.
    pub fn dispatch(&mut self, batch: &EventBatchBuf) {
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    pub fn focus(&mut self, tid: &str) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_focus(SurfaceId::ROOT, id, ts);
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    pub fn blur(&mut self, tid: &str) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_blur(SurfaceId::ROOT, id, ts);
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    #[cfg(feature = "text-input")]
    pub fn text_change(&mut self, tid: &str, value: &str) {
        self.change_text(tid, value);
    }

    #[cfg(feature = "text-input")]
    pub fn change_text(&mut self, tid: &str, value: &str) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        use nativeview_text_input::TextInputEventBufExt;
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, id, ts, value);
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    #[cfg(feature = "text-input")]
    pub fn submit(&mut self, tid: &str, value: &str) {
        use nativeview_text_input::TextInputEventBufExt;
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_submit(SurfaceId::ROOT, id, ts, value);
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    pub fn scroll(&mut self, tid: &str, y: f32) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: id, timestamp: ts, x: 0.0, y, content_width: 800.0, content_height: y + 600.0 });
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    pub fn pointer_event(
        &mut self,
        tid: &str,
        kind: InteractionEvent,
        x: f32,
        y: f32,
        buttons: u16,
        captured: bool,
    ) {
        self.pointer_event_button(tid, kind, x, y, 0, buttons, captured);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pointer_event_button(
        &mut self,
        tid: &str,
        kind: InteractionEvent,
        x: f32,
        y: f32,
        button: u8,
        buttons: u16,
        captured: bool,
    ) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut flags = EventFlags::EMPTY.with_pointer_button(button);
        if captured {
            flags = flags.union(EventFlags::CAPTURE).union(EventFlags::NO_BUBBLE);
        } else if matches!(kind, InteractionEvent::PointerEnter | InteractionEvent::PointerLeave) {
            flags = flags.union(EventFlags::NO_BUBBLE);
        }
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, flags, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, id, ts, kind, x, y) });
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    /// Dispatches a pointer event carrying capture-owner normalized coordinates (`TARGET_LOCAL_NORM`).
    #[allow(clippy::too_many_arguments)]
    pub fn pointer_event_norm(
        &mut self,
        tid: &str,
        kind: InteractionEvent,
        x: f32,
        y: f32,
        norm_x: f32,
        norm_y: f32,
        buttons: u16,
        captured: bool,
    ) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut flags = EventFlags::EMPTY.with_pointer_button(0);
        if captured {
            flags = flags.union(EventFlags::CAPTURE);
            if !matches!(kind, InteractionEvent::PointerDown) {
                flags = flags.union(EventFlags::NO_BUBBLE);
            }
        }
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: id, timestamp: ts, event: kind, x, y, pointer_id: 1, buttons, pointer_type: NV_POINTER_TYPE_MOUSE, primary: true, flags, norm: Some((norm_x, norm_y)) });
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }

    /// Dispatches an AccessKit `SetNumericValue(f64)` custom event (`setnumericvalue`) to `tid`.
    pub fn set_numeric_value(&mut self, tid: &str, value: f64) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let bytes = value.to_le_bytes();
        let mut batch = EventBatchBuf::with_capacity(1, "setnumericvalue".len() + bytes.len());
        batch.push_custom_with_flags(
            SurfaceId::ROOT,
            id,
            ts,
            "setnumericvalue",
            &bytes,
            EventFlags::NO_BUBBLE,
        );
        assert!(self.dispatch_events(batch.as_validated()));
        self.render();
    }
}
