//! Shared headless integration test harness driving real `ReactiveSurface` + `HeadlessBackend`
//! directly over `NodeStore` word tables.

use nativeview_tables::TestIdExt;
use std::collections::HashMap;

use nativeview_abi::{
    ColorRgba, EdgeInsets, EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{TextScale, TraitStore};
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::tables::{
    Accessibility, AriaAutoComplete, AriaLive, AriaOrientation, AriaRelations, AriaTriState,
    BoxShadows, DebugId, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    PointerCaptureMode, Scroll, StateRules, TextContent, Visual,
};
#[cfg(feature = "text-input")]
use nativeview_text_input::TextInput;
use nativeview_view::{ReactiveSurface, TraitProvider, View};
#[cfg(feature = "web-html")]
use nativeview_web_html::{DataAttrList, HtmlDataAttrs, HtmlSemantics};

pub struct UiHarness {
    pub surface: ReactiveSurface,
    pub backend: HeadlessBackend,
    pub traits: ReactiveTraitStore,
    num_attrs: HashMap<(NodeId, &'static str), String>,
    frame_id: FrameId,
    timestamp_us: u64,
    close_request_batch: EventBatchBuf,
    /// Whether the last [`Self::dispatch_events`] raised a close request (an unconsumed close key).
    pub last_close_request: bool,
}

#[allow(dead_code)]
impl UiHarness {
    pub fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );
        let traits = ReactiveTraitStore::new_root(TraitStore::new());
        let traits_for_root = traits.clone();
        let mut h = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, move || {
                TraitProvider::new(traits_for_root, root())
            }),
            backend,
            traits,
            num_attrs: HashMap::new(),
            frame_id: FrameId::ZERO,
            timestamp_us: 0,
            close_request_batch: EventBatchBuf::new(),
            last_close_request: false,
        };
        h.render();
        h
    }

    pub fn set_text_scale(&mut self, scale: f32) -> bool {
        let traits = self.traits.clone();
        self.surface.in_root_scope(|| traits.set::<TextScale>(scale))
    }

    /// Runs spawned tasks (e.g. `nativeview_timer` delays) against the real clock for `ms`, committing
    /// after every batch of ready work.
    pub fn advance_real_time(&mut self, ms: u64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let waker = std::task::Waker::noop();
        loop {
            while self.surface.poll_work(waker) {
                self.render();
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    pub fn render(&mut self) {
        self.frame_id = self.frame_id.next();
        self.surface
            .commit_to(self.frame_id, &mut self.backend)
            .expect("headless commit_to succeeded");
        self.refresh_num_attrs();
    }

    fn refresh_num_attrs(&mut self) {
        self.num_attrs.clear();
        let store = self.surface.store();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if id != NodeId::ROOT {
                if let Some(a) = store.try_row::<Accessibility>(id) {
                    if let Some(v) = a.value_now() {
                        self.num_attrs.insert((id, "ariaValueNow"), format_num(v));
                    }
                    if let Some(v) = a.value_min() {
                        self.num_attrs.insert((id, "ariaValueMin"), format_num(v));
                    }
                    if let Some(v) = a.value_max() {
                        self.num_attrs.insert((id, "ariaValueMax"), format_num(v));
                    }
                }
                if let Some(i) = store.try_row::<Interaction>(id)
                    && let Some(tab) = i.tab_index()
                {
                    self.num_attrs.insert((id, "tabIndex"), tab.to_string());
                }
            }
            stack.extend_from_slice(store.children(id));
        }
    }

    pub fn find(&self, tid: &str) -> NodeId {
        let found = self.maybe_find(tid);
        assert!(found.is_some(), "expected node with testID='{tid}'");
        found.expect("checked above")
    }

    pub fn maybe_find(&self, tid: &str) -> Option<NodeId> {
        self.surface.store().find_by_test_id(tid)
    }

    pub fn live_node_count(&self) -> usize {
        self.surface.store().stats().live_nodes
    }

    pub fn children_of(&self, id: NodeId) -> Vec<NodeId> {
        self.surface.store().children(id).to_vec()
    }

    pub fn bg(&self, id: NodeId) -> ColorRgba {
        self.surface
            .store()
            .try_row::<Visual>(id)
            .map_or(ColorRgba::TRANSPARENT, |v| ColorRgba::from(v.background()))
    }

    pub fn border_width(&self, id: NodeId) -> f32 {
        self.surface
            .store()
            .try_row::<Visual>(id)
            .map_or(0.0, |v| v.border_width())
    }

    pub fn border_color(&self, id: NodeId) -> ColorRgba {
        self.surface
            .store()
            .try_row::<Visual>(id)
            .map_or(ColorRgba::TRANSPARENT, |v| {
                ColorRgba::from(v.border_color())
            })
    }

    pub fn border_radius(&self, id: NodeId) -> f32 {
        self.surface
            .store()
            .try_row::<Visual>(id)
            .map_or(0.0, |v| v.border_radius())
    }

    pub fn opacity(&self, id: NodeId) -> f32 {
        self.surface
            .store()
            .try_row::<Visual>(id)
            .map_or(1.0, |v| v.opacity())
    }

    pub fn has_box_shadow(&self, id: NodeId) -> bool {
        let store = self.surface.store();
        store
            .try_row::<Visual>(id)
            .and_then(|v| {
                let r = v.box_shadows();
                (!r.is_none())
                    .then(|| store.resource::<BoxShadows>(r).map(|b| !b.is_empty()))
                    .flatten()
            })
            .unwrap_or(false)
    }

    pub fn padding(&self, id: NodeId) -> EdgeInsets {
        self.surface
            .store()
            .try_row::<Layout>(id)
            .map_or(EdgeInsets::default(), |l| EdgeInsets {
                top: l.padding_top().value(),
                right: l.padding_right().value(),
                bottom: l.padding_bottom().value(),
                left: l.padding_left().value(),
            })
    }

    /// Reads typed semantic/ARIA/data attributes directly from `NodeStore` word tables.
    pub fn raw_str(&self, id: NodeId, key: &str) -> Option<&str> {
        let store = self.surface.store();
        let nid = id;
        #[cfg(feature = "web-html")]
        if let Some(data_key) = key.strip_prefix("data-") {
            let res = store.try_row::<HtmlDataAttrs>(nid)?.entries();
            if res.is_none() {
                return None;
            }
            let list = store.resource::<DataAttrList>(res)?;
            return list
                .iter()
                .find(|(k, _)| *k == data_key || *k == key)
                .map(|(_, v)| v);
        }
        match key {
            "testID" => store
                .try_row::<DebugId>(nid)
                .map(|d| d.test_id())
                .filter(|s| !s.is_empty()),
            "id" => store
                .try_row::<DebugId>(nid)
                .map(|d| d.id())
                .filter(|s| !s.is_empty()),
            "accessibilityRole" => store
                .try_row::<Accessibility>(nid)?
                .role()
                .map(|r| r.as_aria_str()),
            "accessibilityLabel" => store
                .try_row::<Accessibility>(nid)
                .map(|a| a.label())
                .filter(|s| !s.is_empty()),
            "ariaChecked" => tri_str(store.try_row::<Accessibility>(nid)?.checked()),
            "ariaSelected" => tri_str(store.try_row::<Accessibility>(nid)?.selected()),
            "ariaExpanded" => tri_str(store.try_row::<Accessibility>(nid)?.expanded()),
            "ariaModal" => {
                let a = store.try_row::<Accessibility>(nid)?;
                a.modal().then_some("true")
            }
            "ariaInvalid" => {
                let a = store.try_row::<Accessibility>(nid)?;
                Some(if a.invalid() { "true" } else { "false" })
            }
            "ariaMultiSelectable" => {
                let a = store.try_row::<Accessibility>(nid)?;
                a.multiselectable().then_some("true")
            }
            "ariaMultiLine" => {
                let a = store.try_row::<Accessibility>(nid)?;
                a.multiline().then_some("true")
            }
            "ariaReadOnly" => {
                let a = store.try_row::<Accessibility>(nid)?;
                a.read_only().then_some("true")
            }
            "ariaDisabled" => {
                let i = store.try_row::<Interaction>(nid)?;
                Some(if i.disabled() { "true" } else { "false" })
            }
            "ariaLive" => match store.try_row::<Accessibility>(nid)?.live() {
                Some(AriaLive::Polite) => Some("polite"),
                Some(AriaLive::Assertive) => Some("assertive"),
                Some(AriaLive::Off) | None => None,
            },
            "ariaOrientation" => match store.try_row::<Accessibility>(nid)?.orientation() {
                Some(AriaOrientation::Horizontal) => Some("horizontal"),
                Some(AriaOrientation::Vertical) => Some("vertical"),
                None => None,
            },
            "ariaAutoComplete" => match store.try_row::<Accessibility>(nid)?.autocomplete() {
                Some(AriaAutoComplete::Inline) => Some("inline"),
                Some(AriaAutoComplete::List) => Some("list"),
                Some(AriaAutoComplete::None) => Some("none"),
                None => None,
            },
            "ariaHasPopup" => store
                .try_row::<Accessibility>(nid)?
                .has_popup()
                .map(nativeview_backend_web::aria::aria_haspopup_str),
            "ariaControls" | "ariaLabelledBy" | "ariaDescribedBy" | "ariaActiveDescendant" => {
                let res = store.try_row::<Accessibility>(nid)?.relations();
                if res.is_none() {
                    return None;
                }
                let rel = store.resource::<AriaRelations>(res)?;
                let val = match key {
                    "ariaControls" => rel.controls(),
                    "ariaLabelledBy" => rel.labelled_by(),
                    "ariaDescribedBy" => rel.described_by(),
                    _ => rel.active_descendant(),
                };
                (!val.is_empty()).then_some(val)
            }
            "ariaValueNow" => self.num_attrs.get(&(id, "ariaValueNow")).map(String::as_str),
            "ariaValueMin" => self.num_attrs.get(&(id, "ariaValueMin")).map(String::as_str),
            "ariaValueMax" => self.num_attrs.get(&(id, "ariaValueMax")).map(String::as_str),
            "tabIndex" => self.num_attrs.get(&(id, "tabIndex")).map(String::as_str),
            "box-shadow" => {
                if self.has_box_shadow(id) {
                    Some("shadow")
                } else {
                    Some("none")
                }
            }
            #[cfg(feature = "text-input")]
            "value" => store
                .try_row::<TextInput>(nid)
                .map(|ti| ti.value()),
            #[cfg(feature = "text-input")]
            "placeholder" => store
                .try_row::<TextInput>(nid)
                .map(|ti| ti.placeholder()),
            _ => None,
        }
    }

    pub fn raw_bool(&self, id: NodeId, key: &str) -> Option<bool> {
        let store = self.surface.store();
        let nid = id;
        match key {
            "disabled" => store.try_row::<Interaction>(nid).map(|i| i.disabled()),
            #[cfg(feature = "text-input")]
            "secureTextEntry" => store.try_row::<TextInput>(nid).map(|ti| ti.secure()),
            #[cfg(feature = "text-input")]
            "readOnly" => store.try_row::<TextInput>(nid).map(|ti| ti.read_only()),
            #[cfg(feature = "text-input")]
            "multiline" => store.try_row::<TextInput>(nid).map(|ti| ti.multiline()),
            #[cfg(feature = "text-input")]
            "required" => store.try_row::<TextInput>(nid).map(|ti| ti.required()),
            #[cfg(feature = "web-html")]
            "open" => store.try_row::<HtmlSemantics>(nid).map(|s| s.open()),
            _ => None,
        }
    }

    pub fn text_of(&self, tid: &str) -> String {
        let id = self.find(tid);
        self.collect_text(id, false)
    }

    /// Text assistive technology reads under `tid`: like [`Self::text_of`] but skipping
    /// `aria-hidden` subtrees (decorative glyphs such as disclosure chevrons).
    pub fn accessible_text_of(&self, tid: &str) -> String {
        let id = self.find(tid);
        self.collect_text(id, true)
    }

    fn collect_text(&self, id: NodeId, skip_aria_hidden: bool) -> String {
        let store = self.surface.store();
        let mut out = String::new();
        if skip_aria_hidden && store.try_row::<Accessibility>(id).is_some_and(|a| a.hidden()) {
            return out;
        }
        if let Some(tc) = store.try_row::<TextContent>(id) {
            out.push_str(tc.text());
        }
        for &cid in store.children(id) {
            out.push_str(&self.collect_text(cid, skip_aria_hidden));
        }
        out
    }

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
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: id, timestamp: ts, key, code: "", flags: EventFlags::from_modifiers(false, false, shift, false, false), key_code: 0 });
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

    pub fn cursor(&self, id: NodeId) -> Option<CursorKind> {
        self.surface
            .store()
            .try_row::<Interaction>(id)
            .map(|i| i.cursor())
    }

    pub fn pointer_events(&self, id: NodeId) -> Option<nativeview_tables::tables::PointerEvents> {
        self.surface
            .store()
            .try_row::<Interaction>(id)
            .and_then(|i| i.pointer_events())
    }

    pub fn capture_mode(&self, id: NodeId) -> Option<PointerCaptureMode> {
        self.surface
            .store()
            .try_row::<Interaction>(id)
            .map(|i| i.capture_mode())
    }

    pub fn has_state_rule(&self, id: NodeId, state: InteractionState) -> bool {
        let store = self.surface.store();
        let Some(inter) = store.try_row::<Interaction>(id) else {
            return false;
        };
        let res = inter.state_rules();
        if res.is_none() {
            return false;
        }
        store
            .resource::<StateRules>(res)
            .is_some_and(|rules| rules.iter().any(|(s, _)| s == state))
    }

    pub fn overlay_row(&self, id: NodeId) -> Option<(OverlayLayer, String, OverlayFlags)> {
        self.surface
            .store()
            .try_row::<Overlay>(id)
            .map(|ov| (ov.layer(), ov.anchor_id().to_owned(), ov.options()))
    }

    pub fn scroll_requested(&self, id: NodeId) -> Option<(Option<f32>, u32)> {
        self.surface
            .store()
            .try_row::<Scroll>(id)
            .map(|s| (s.requested_scroll_y(), s.requested_scroll_seq()))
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

fn tri_str(v: Option<AriaTriState>) -> Option<&'static str> {
    match v {
        Some(AriaTriState::True) => Some("true"),
        Some(AriaTriState::False) => Some("false"),
        Some(AriaTriState::Mixed) => Some("mixed"),
        None => None,
    }
}

fn format_num(v: f32) -> String {
    if (v - v.round()).abs() < 1e-4 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}
