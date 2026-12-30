//! Shared headless integration test harness driving real `ReactiveSurface` + `HeadlessBackend`
//! directly over `NodeStore` word tables.

use nativeview_tables::TestIdExt;
use std::collections::HashMap;

use nativeview_abi::{ColorRgba, EdgeInsets, EventBatchBuf, FrameId, NodeId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{TextScale, TraitStore};
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{
    Accessibility, AriaAutoComplete, AriaLive, AriaOrientation, AriaRelations, AriaTriState,
    BoxShadows, DebugId, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    PointerCaptureMode, Responsive, Scroll, Visual,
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
    /// Optional second backend committed with every frame's `ChangeSet` (cross-backend parity).
    web: Option<WebBackend>,
    num_attrs: HashMap<(NodeId, &'static str), String>,
    frame_id: FrameId,
    timestamp_us: u64,
    close_request_batch: EventBatchBuf,
    /// Whether the last [`Self::dispatch_events`] raised a close request (an unconsumed close key).
    pub last_close_request: bool,
}

mod input;

#[allow(unused_imports)]
pub use nativeview_test_support::text::{live_texts, subtree_text, TextScope};

#[allow(dead_code)]
impl UiHarness {
    pub fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        let viewport = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
        Self::with_backends(viewport, None, root)
    }

    /// Harness at `viewport` that commits every frame into both the `HeadlessBackend` and the
    /// caller-configured `web` backend (for example with extra table systems registered).
    pub fn mirrored_to_web<V: View + 'static>(
        viewport: Viewport,
        web: WebBackend,
        root: impl FnOnce() -> V + 'static,
    ) -> Self {
        Self::with_backends(viewport, Some(web), root)
    }

    fn with_backends<V: View + 'static>(
        viewport: Viewport,
        mut web: Option<WebBackend>,
        root: impl FnOnce() -> V + 'static,
    ) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(SurfaceId::ROOT, viewport);
        if let Some(web) = &mut web {
            web.set_viewport(SurfaceId::ROOT, viewport);
        }
        let traits = ReactiveTraitStore::new_root(TraitStore::new());
        let traits_for_root = traits.clone();
        let mut h = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, move || {
                TraitProvider::new(traits_for_root, root())
            }),
            backend,
            traits,
            web,
            num_attrs: HashMap::new(),
            frame_id: FrameId::ZERO,
            timestamp_us: 0,
            close_request_batch: EventBatchBuf::new(),
            last_close_request: false,
        };
        h.render();
        h
    }

    /// The mirrored web backend of a [`Self::mirrored_to_web`] harness.
    pub fn web(&self) -> &WebBackend {
        self.web.as_ref().expect("harness built with UiHarness::mirrored_to_web")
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

    /// Hosts include the post-edit UTF-8 selection in the same event as the full buffer.
    #[cfg(feature = "text-input")]
    pub fn change_text_with_selection(
        &mut self,
        tid: &str,
        value: &str,
        selection: nativeview_text_input::TextSelection,
    ) {
        use nativeview_text_input::TextInputEventBufExt;
        let mut batch = EventBatchBuf::new();
        batch.push_text_change_with_selection(
            SurfaceId::ROOT, self.find(tid), nativeview_abi::TimestampUs(self.next_ts()), value, selection,
        );
        self.dispatch(&batch);
    }

    pub fn render(&mut self) {
        self.frame_id = self.frame_id.next();
        self.surface
            .commit_to(self.frame_id, &mut self.backend)
            .expect("headless commit_to succeeded");
        if let Some(web) = &mut self.web {
            web.commit(self.surface.store(), self.surface.last_changes())
                .expect("web commit succeeded");
        }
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
        // The slot is a column of its own, not one of the custom data attributes below.
        if key == "data-slot" {
            return store
                .try_row::<DebugId>(nid)
                .map(|d| d.slot())
                .filter(|s| !s.is_empty());
        }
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
        subtree_text(self.surface.store(), self.find(tid), TextScope::All)
    }

    /// Text assistive technology reads under `tid`: like [`Self::text_of`] but skipping
    /// `aria-hidden` subtrees (decorative glyphs such as disclosure chevrons).
    pub fn accessible_text_of(&self, tid: &str) -> String {
        subtree_text(self.surface.store(), self.find(tid), TextScope::Accessible)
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
        let Some(resp) = store.try_row::<Responsive>(id) else {
            return false;
        };
        let res = resp.style_rules();
        if res.is_none() {
            return false;
        }
        store
            .resource::<StyleRules>(res)
            .is_some_and(|rules| rules.iter().any(|rv| rv.predicate.self_mask == state))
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
