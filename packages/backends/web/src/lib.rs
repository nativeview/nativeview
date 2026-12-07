//! Unified Web DOM / WASM / SSR / Hydration [`StoreBackend`] over `NodeStore` word tables and
//! [`WebTableRegistry`].
//!
//! `nativeview-backend-web` has **zero dependencies** on optional capability modules (`svg`, `canvas`,
//! `blur`, `webview`, `video`, `camera`, `web-element`, `web-html`). Every capability registers a
//! [`WebTableSystem`] onto [`WebBackend::register_table_system`], covering live `wasm32` DOM,
//! SSR, streaming SSR, and hydration uniformly.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod aria;
pub mod css;
pub mod document_host;
pub mod events;
pub mod html;
#[cfg(feature = "hydrate")]
pub mod hydrate;
pub mod overlay_anchor;
pub mod sanitize;
#[cfg(feature = "ssr")]
pub mod snapshot;
#[cfg(feature = "ssr")]
pub mod ssr;
pub mod table;
pub mod visual_viewport;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use css::{layout_ext as layout_ext_css, media as media_css, patch as patch_css, state as state_css, stylesheet};
pub use events::{keys as key_events, replay as event_replay};
#[cfg(target_arch = "wasm32")]
pub use events::native as native_events;
#[cfg(target_arch = "wasm32")]
pub(crate) use events::{dom as events_dom, drag as drag_dom, drag_targets as drag_dom_targets, pointer as pointer_dom};
#[cfg(all(not(target_arch = "wasm32"), feature = "hydrate"))]
pub(crate) use hydrate::{native as hydrate_native, native_parse as hydrate_native_parse};
#[cfg(feature = "ssr")]
pub use ssr::{ssg, stream as ssr_stream, streaming, variants as ssr_variants};
pub use table as table_system;
#[cfg(target_arch = "wasm32")]
pub use wasm::microtask;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::{dom_move, focus_recovery, scroll_dom};

#[cfg(test)]
mod retag_tests;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Optional host callback invoked when a live browser event is pushed.
pub type RenderCallback = Rc<dyn Fn()>;

#[cfg(target_arch = "wasm32")]
use nativeview_abi::hash::HashMap;
#[cfg(target_arch = "wasm32")]
use nativeview_abi::NodeId;
use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_tables::keyboard::KeyboardInsets;
use nativeview_engine::{BackendApplyStats, BackendError, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeStore};

pub use aria::{visit_accessibility_attrs, visit_aria_attrs_scoped, ALL_ACCESSIBILITY_ATTRS};
pub use css::{
    canonical_f32_bits, write_compositor_css, write_store_node_css, write_store_node_css_scoped,
    CssClassNaming, NV_BASE_RESET_CSS,
};
pub use document_host::scope as id_scope;
pub use event_replay::{
    drain_valid_pre_hydration_events, pre_hydration_replay_script_tag, push_pre_hydration_event,
    CapturedPreHydrationEvent, ReplayScope, REPLAY_SCRIPT_MAX_BYTES,
};

/// DOM id of a page's root NV mount (`<div id="app">`): SSR documents, streaming shells and
/// snapshot pages render into it. Islands mount into their own ids.
pub const PAGE_MOUNT_ID: &str = "app";
pub use nativeview_engine::drag::{
    data_transfer_matches_accept, diff_drag_enter_leave, parse_uri_list, DragNodeMeta,
    DroppedFileLru, MAX_DROPPED_FILES, NV_INTERNAL_DRAG_MIME,
};
pub use events::{
    find_capture_target_in_chain, is_ancestor_disabled, is_hard_nav_anchor,
    is_same_origin_http_href, is_same_page_hash_href, resolve_pointerdown_dispatch,
    should_intercept_anchor_click, WebEventState, IME_PROCESS_KEY_CODE, NODE_KIND_CAPTURE_PRIMARY,
    NODE_KIND_DISABLED, NODE_KIND_GLOBAL_KEY_TARGET, NODE_KIND_VALUE_CONTROL,
};
#[cfg(target_arch = "wasm32")]
pub use events::{
    collect_ancestors, find_owned_by_id, now_us, owned_target, target_to_element, DomListenerGuard,
};
#[cfg(target_arch = "wasm32")]
pub use wasm::{read_dom_control_value, write_dom_control_value};
#[cfg(target_arch = "wasm32")]
pub use events_dom::{WebKeyBeforeAppCtx, WebRootEventSinks, WebRootEventsCtx};
pub use html::push_attr_escaped;
#[cfg(feature = "ssr")]
pub use html::{
    push_async_boot_script, push_modulepreload_link, push_query_payload_tag,
    push_script_data_escaped, push_stylesheet_links,
};
#[cfg(feature = "hydrate")]
pub use hydrate::{HydrationMismatch, HydrationReport};
pub use table_system::{DomOverlayCommitCtx, DomOverlayLayer};
pub use key_events::{
    is_text_like_input_type, parse_dom_node_id, should_prevent_default_close_key, ArrowAxes,
    ArrowOwner, ArrowOwnerFacts, ArrowOwnership, ControlArrowOwner, SpatialNavBoundary,
    WebKeyContext, WebKeyDispatcher, WebKeyDown, ARROW_OWNER_SELECTOR,
};
#[cfg(target_arch = "wasm32")]
pub use native_events::{BridgedEvent, NativeEventBridge, NativeEventMap, NativeEventSweep};
#[cfg(all(feature = "ssr", target_arch = "wasm32"))]
pub use snapshot::BrowserLocalStorage;
#[cfg(feature = "ssr")]
pub use snapshot::{
    decode_state_envelope, encode_state_envelope, query_has_reset_param,
    snapshot_and_replay_script_tags, snapshot_bootstrap_script_tag, snapshot_storage_key, SnapshotApp,
    state_storage_key, MemorySnapshotStorage, SnapshotError, SnapshotStorage, WebSnapshotPayload,
    WebSnapshotStore, DEFAULT_MAX_SNAPSHOT_BYTES, DEFAULT_MAX_STATE_BYTES,
    SNAPSHOT_BOOTSTRAP_MAX_BYTES, SNAPSHOT_ENVELOPE_MAGIC, SNAPSHOT_KEY_PREFIX,
    STATE_ENVELOPE_MAGIC, STATE_KEY_PREFIX,
};
#[cfg(feature = "ssr")]
pub use ssg::{
    inject_ssg_into_shell_html, inject_ssg_with_scripts_into_shell_html,
    prerender_nv_app_frame0, WebSsgDocumentOptions,
};
#[cfg(feature = "ssr")]
pub use ssr::{SsrDocumentOptions, SsrOutput};
#[cfg(feature = "ssr")]
pub use ssr_stream::{
    PendingStreamSlot, SsrDeltaChunk, SsrStyleTracker, StreamSlotState, StreamingShellOutput,
};
#[cfg(feature = "ssr")]
pub use streaming::{
    format_light_dom_slot_chunk, sanitize_stream_slot_id, scoped_slot_hiding_css,
    slot_placeholder_html, stream_slot_name, streaming_http_headers, write_document_head,
    write_shared_styles, FormActionResponse, StreamingDocumentOptions, StreamingError,
    StreamingMode, StreamingSsrSession, DEFAULT_MAX_LIVE_UPDATES, NV_LIVE_SINK_IFRAME_HTML,
    NV_LIVE_SINK_IFRAME_NAME, NV_STREAM_END_TRAILER, NV_STREAM_KEEPALIVE_COMMENT,
    NV_STREAM_SLOT_PREFIX,
};
pub use stylesheet::{ResolvedNodeStyle, StyleSheetCache, MAX_DYNAMIC_RULES};
pub use table_system::{
    is_safe_custom_tag, is_safe_web_attr, is_safe_web_url, RealizedWebNode, WebStoreRenderer,
    WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem, DECORATION_ATTR,
};
pub use visual_viewport::{
    effective_bottom_inset, keyboard_insets_from_visual_viewport, KEYBOARD_INSETS_EVENT_NAME,
    VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};

/// Unified Web DOM / WASM / SSR / Hydration [`StoreBackend`].
pub struct WebBackend {
    pub(crate) surface_id: Rc<Cell<SurfaceId>>,
    pub(crate) viewport: Viewport,
    pub(crate) id_scope: Option<String>,
    pub(crate) renderer: WebStoreRenderer,
    pub(crate) stylesheet: StyleSheetCache,
    pub(crate) pending_events: Rc<RefCell<EventBatchBuf>>,
    pub(crate) event_state: Rc<RefCell<WebEventState>>,
    pub(crate) drag_contributors: nativeview_engine::drag::DragPayloadRegistry,
    pub(crate) keyboard_insets: Rc<Cell<KeyboardInsets>>,
    pub(crate) on_keyboard_insets: Rc<RefCell<Option<visual_viewport::KeyboardInsetsCallback>>>,
    pub(crate) on_event: Rc<RefCell<Option<RenderCallback>>>,
    pub(crate) key_hooks: Rc<key_events::WebKeyHooks>,
    #[cfg(feature = "hydrate")]
    pub(crate) hydration_report: HydrationReport,
    #[cfg(feature = "hydrate")]
    pub(crate) pre_hydration_events: Vec<CapturedPreHydrationEvent>,
    #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate"))]
    pub(crate) native_dom: Option<hydrate_native::NativeDom>,
    #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
    pub(crate) hydrate_root: Option<web_sys::Element>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) mount_root: Option<web_sys::Element>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) live_elements: HashMap<NodeId, web_sys::Element>,
    /// The own text node of each element the sync wrote text into (`wasm/inline.rs`).
    #[cfg(target_arch = "wasm32")]
    pub(crate) own_text: wasm::inline::OwnTextNodes,
    #[cfg(target_arch = "wasm32")]
    pub(crate) text_lane: wasm::element::TextOnlyLane,
    /// The mount root's document (resolved on the first commit).
    #[cfg(target_arch = "wasm32")]
    pub(crate) doc: Option<web_sys::Document>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) delegated_events: Option<events::RootEventDelegator>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) dropped_files: Rc<RefCell<nativeview_engine::drag::DroppedFileLru<web_sys::File>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) native_event_bridges: native_events::NativeEventBridges,
    #[cfg(target_arch = "wasm32")]
    pub(crate) visual_viewport_tracker: Option<visual_viewport::VisualViewportTracker>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) created_scratch: nativeview_abi::hash::HashSet<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) retagged_scratch: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_requested_scroll_seq: Vec<(NodeId, u32)>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_scroll_sync: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_autofocus: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_roving_focus: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) focus_anchor: nativeview_engine::FocusAnchor,
    #[cfg(target_arch = "wasm32")]
    pub(crate) focus_dfs_scratch: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_input_modality: nativeview_tables::FocusModality,
    #[cfg(target_arch = "wasm32")]
    pub(crate) programmatic_scroll_guard: Rc<RefCell<HashMap<NodeId, (i32, i32)>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) overlay_anchors: overlay_anchor::OverlayAnchorFallbackManager,
    #[cfg(target_arch = "wasm32")]
    pub(crate) overlay_anchor_targets: HashMap<NodeId, NodeId>,
    pub(crate) overlay_layer: Option<Box<table_system::OverlaySlot>>,
}

impl Default for WebBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebBackend {
    /// Attaches or clears the optional [`DomOverlayLayer`] (`8 B` / 1 branch when `None`).
    #[inline]
    pub fn set_overlay_layer(&mut self, layer: Option<Box<dyn DomOverlayLayer>>) {
        self.overlay_layer = layer.map(|l| Box::new(table_system::OverlaySlot(l)));
    }

    /// Borrows the attached [`DomOverlayLayer`], if any.
    #[inline]
    pub fn overlay_layer(&self) -> Option<&dyn DomOverlayLayer> {
        self.overlay_layer.as_deref().map(|s| s.0.as_ref())
    }

    /// Mutably borrows the attached [`DomOverlayLayer`], if any.
    #[inline]
    pub fn overlay_layer_mut(&mut self) -> Option<&mut (dyn DomOverlayLayer + 'static)> {
        self.overlay_layer.as_deref_mut().map(|s| s.0.as_mut())
    }

    /// Returns the live DOM element map (`wasm32`, for overlay layers).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn live_elements(&self) -> &HashMap<NodeId, web_sys::Element> {
        &self.live_elements
    }

    /// Borrows both the mutable overlay layer and the live DOM element map (`wasm32`).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn overlay_layer_and_live_elements_mut(
        &mut self,
    ) -> (
        Option<&mut (dyn DomOverlayLayer + 'static)>,
        &HashMap<NodeId, web_sys::Element>,
    ) {
        (
            self.overlay_layer.as_deref_mut().map(|s| s.0.as_mut()),
            &self.live_elements,
        )
    }

    pub fn new() -> Self {
        Self {
            surface_id: Rc::new(Cell::new(SurfaceId::ROOT)),
            viewport: Viewport::default(),
            id_scope: None,
            renderer: WebStoreRenderer::new(),
            stylesheet: StyleSheetCache::new(),
            pending_events: Rc::new(RefCell::new(EventBatchBuf::new())),
            event_state: Rc::new(RefCell::new(WebEventState::new())),
            drag_contributors: nativeview_engine::drag::DragPayloadRegistry::new(),
            keyboard_insets: Rc::new(Cell::new(KeyboardInsets::default())),
            on_keyboard_insets: Rc::new(RefCell::new(None)),
            on_event: Rc::new(RefCell::new(None)),
            key_hooks: Rc::default(),
            #[cfg(feature = "hydrate")]
            hydration_report: HydrationReport::default(),
            #[cfg(feature = "hydrate")]
            pre_hydration_events: Vec::new(),
            #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate"))]
            native_dom: None,
            #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
            hydrate_root: None,
            #[cfg(target_arch = "wasm32")]
            mount_root: None,
            #[cfg(target_arch = "wasm32")]
            live_elements: HashMap::default(),
            #[cfg(target_arch = "wasm32")]
            own_text: Default::default(),
            #[cfg(target_arch = "wasm32")]
            text_lane: Default::default(),
            #[cfg(target_arch = "wasm32")]
            doc: None,
            #[cfg(target_arch = "wasm32")]
            delegated_events: None,
            #[cfg(target_arch = "wasm32")]
            dropped_files: Rc::new(RefCell::new(nativeview_engine::drag::DroppedFileLru::new())),
            #[cfg(target_arch = "wasm32")]
            native_event_bridges: native_events::NativeEventBridges::default(),
            #[cfg(target_arch = "wasm32")]
            visual_viewport_tracker: None,
            #[cfg(target_arch = "wasm32")]
            created_scratch: nativeview_abi::hash::HashSet::default(),
            #[cfg(target_arch = "wasm32")]
            retagged_scratch: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            last_requested_scroll_seq: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            pending_scroll_sync: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            pending_autofocus: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            pending_roving_focus: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            focus_anchor: nativeview_engine::FocusAnchor::default(),
            #[cfg(target_arch = "wasm32")]
            focus_dfs_scratch: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            last_input_modality: nativeview_tables::FocusModality::Pointer,
            #[cfg(target_arch = "wasm32")]
            programmatic_scroll_guard: Rc::new(RefCell::new(HashMap::default())),
            #[cfg(target_arch = "wasm32")]
            overlay_anchors: overlay_anchor::OverlayAnchorFallbackManager::default(),
            #[cfg(target_arch = "wasm32")]
            overlay_anchor_targets: HashMap::default(),
            overlay_layer: None,
        }
    }

    /// Sets the surface's optional DOM `id` / ARIA IDREF / CSS anchor scope prefix (`None` on
    /// root page surfaces; `Some(instance)` on islands so SSR and hydrated DOM match bit-for-bit).
    pub fn with_id_scope(mut self, scope: impl Into<String>) -> Self {
        let s = scope.into();
        self.set_id_scope((!s.trim().is_empty()).then_some(s));
        self
    }

    pub fn set_id_scope(&mut self, scope: Option<String>) {
        let norm = scope.filter(|s| !s.trim().is_empty());
        self.stylesheet.set_id_scope(norm.clone());
        self.id_scope = norm;
    }

    #[inline]
    pub fn id_scope(&self) -> Option<&str> {
        self.id_scope.as_deref()
    }

    /// Overrides generated CSS class naming (`Readable` in debug / `Compact` in release by default).
    pub fn with_css_class_naming(mut self, naming: CssClassNaming) -> Self {
        self.set_css_class_naming(naming);
        self
    }

    /// Overrides generated CSS class naming (`Readable` vs `Compact`).
    pub fn set_css_class_naming(&mut self, naming: CssClassNaming) {
        self.stylesheet.set_class_naming(naming);
    }

    /// Active generated CSS class naming style.
    #[inline]
    pub fn css_class_naming(&self) -> CssClassNaming {
        self.stylesheet.class_naming()
    }

    #[inline]
    pub fn register_table_system<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        self.renderer.registry_mut().register(system);
        self
    }

    #[inline] pub fn register_drag_contributor(&mut self, slot: nativeview_store::TableSlot, contributor: std::sync::Arc<dyn nativeview_engine::drag::DragPayloadContributor>) -> bool { self.drag_contributors.register(slot, contributor) }
    #[inline] pub fn unregister_drag_contributor(&mut self, slot: nativeview_store::TableSlot) -> bool { self.drag_contributors.unregister(slot) }
    #[inline] pub fn drag_contributors(&self) -> &nativeview_engine::drag::DragPayloadRegistry { &self.drag_contributors }
    #[inline] pub fn resolve_internal_drag_payload(&self, id: nativeview_abi::NodeId) -> nativeview_abi::DragPayload { self.event_state.borrow().resolve_drag_payload(id) }

    /// Flushes queued native DOM state changes (such as a `<dialog>` closed before its next-rAF
    /// `close` event fires) into the pending event queue.
    #[cfg(target_arch = "wasm32")]
    pub fn flush_native_changes(&self) { self.event_sinks().flush_native_changes(); }

    /// Shared event-queue handles for listeners pushing into this backend.
    pub(crate) fn event_sinks(&self) -> events::EventSinks {
        events::EventSinks {
            surface_id: Rc::clone(&self.surface_id),
            events: Rc::clone(&self.pending_events),
            state: Rc::clone(&self.event_state),
            on_event: Rc::clone(&self.on_event),
            #[cfg(target_arch = "wasm32")]
            native_sweeps: Rc::clone(&self.native_event_bridges.sweeps),
        }
    }

    #[inline]
    pub fn table_registry(&self) -> &WebTableRegistry {
        self.renderer.registry()
    }

    #[inline]
    pub fn table_registry_mut(&mut self) -> &mut WebTableRegistry {
        self.renderer.registry_mut()
    }

    /// Trims registered [`WebTableSystem`] plugin caches under OS/browser memory pressure.
    pub fn trim_memory(&self, level: nativeview_abi::MemoryPressureLevel) {
        self.renderer.trim_memory(level);
    }

    #[inline]
    pub fn table_events(&self) -> &EventBatchBuf {
        &self.renderer.events
    }

    #[inline]
    pub fn table_events_mut(&mut self) -> &mut EventBatchBuf {
        &mut self.renderer.events
    }

    /// Registers a callback invoked when asynchronous browser events are queued.
    pub fn set_on_event<F: Fn() + 'static>(&mut self, callback: F) {
        *self.on_event.borrow_mut() = Some(Rc::new(callback));
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn mount_root(&self) -> Option<&web_sys::Element> { self.mount_root.as_ref() }
    #[cfg(target_arch = "wasm32")]
    pub fn dropped_file(&self, handle_id: u64) -> Option<web_sys::File> {
        self.dropped_files.borrow_mut().get(handle_id).cloned()
    }
    #[cfg(target_arch = "wasm32")]
    pub fn read_dropped_file(&self, handle_id: u64) -> Option<js_sys::Promise> {
        let file = self.dropped_file(handle_id)?;
        Some(AsRef::<web_sys::Blob>::as_ref(&file).array_buffer())
    }
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn dropped_file_count(&self) -> usize { self.dropped_files.borrow().len() }
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn has_drag_source_listeners(&self) -> bool {
        self.delegated_events.as_ref().is_some_and(events_dom::RootEventDelegator::has_drag_source_listeners)
    }
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn has_drop_target_listeners(&self) -> bool {
        self.delegated_events.as_ref().is_some_and(events_dom::RootEventDelegator::has_drop_target_listeners)
    }
    #[inline]
    pub fn renderer(&self) -> &WebStoreRenderer { &self.renderer }
    #[inline]
    pub fn renderer_mut(&mut self) -> &mut WebStoreRenderer { &mut self.renderer }
    #[inline]
    pub fn stylesheet(&self) -> &StyleSheetCache { &self.stylesheet }
    #[inline]
    pub fn viewport(&self) -> Viewport { self.viewport }
    #[inline]
    pub fn surface_id(&self) -> SurfaceId { self.surface_id.get() }
    #[inline]
    pub fn with_pending_events<R>(&mut self, f: impl FnOnce(&mut EventBatchBuf) -> R) -> R {
        f(&mut self.pending_events.borrow_mut())
    }
    #[inline]
    pub fn composite_fast_lane_hits(&self) -> u64 { self.renderer.composite_fast_lane_hits }
    #[inline]
    pub fn full_style_rebuilds(&self) -> u64 { self.renderer.full_style_rebuilds }

    fn warm_stylesheet(&mut self, store: &NodeStore, changes: &ChangeSet) {
        for &id in &changes.created {
            if store.is_live(id) {
                let _ = self.stylesheet.resolve_node(store, id, self.renderer.registry());
            }
        }
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if store.is_live(id) && (fx & !(nativeview_abi::table::effect::COMPOSITE | nativeview_abi::table::effect::SEMANTICS)) != 0 {
                let _ = self.stylesheet.resolve_node(store, id, self.renderer.registry());
            }
        }
    }

    fn sync_event_state(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let reg = self.renderer.registry();
        let control_mask = reg.value_control_mask();
        let tracked_mask = reg.tracked_events_mask();
        let mut st = self.event_state.borrow_mut();
        if tracked_mask != 0 {
            reg.for_each_in_mask(tracked_mask, |sys| {
                if let Some(word) = sys.tracked_events_word() {
                    st.tracker.track_slot(sys.slot(), word);
                }
            });
        }
        st.sync_with_controls_and_drag(store, changes, control_mask, Some(&self.drag_contributors), |_, _, _| {});
    }

    /// Re-attaches / detaches lazily delegated DOM listeners against the current subscriptions
    /// and registered key interceptors (no-op off `wasm32` or before mount).
    pub(crate) fn sync_dom_listeners(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(ref mut delegator) = self.delegated_events {
            delegator.sync_listeners(&self.event_state.borrow(), self.renderer.registry());
        }
    }

    /// Applies an app `EventCx::set/release_pointer_capture` request (drained with
    /// `RuntimeApp::drain_pointer_capture_requests` right after each dispatch) as a DOM pointer
    /// capture: `gotpointercapture` / `lostpointercapture` then deliver `GotPointerCapture` /
    /// `LostPointerCapture`. No-op off `wasm32` or before mount.
    pub fn request_pointer_capture(&mut self, req: nativeview_engine::tracker::PointerCaptureRequest) {
        #[cfg(target_arch = "wasm32")]
        if let Some(delegator) = self.delegated_events.as_ref() {
            delegator.request_pointer_capture(&self.event_state.borrow(), self.live_elements.get(&req.node), req);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = req;
    }
}

impl StoreBackend for WebBackend {
    fn name(&self) -> &'static str {
        "web"
    }

    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        self.surface_id.set(surface_id);
        self.viewport = viewport;
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        #[cfg(feature = "hydrate")]
        let hydration = self.pair_pending_hydration(store);

        #[cfg(not(target_arch = "wasm32"))]
        let stats = {
            let mut m = self.renderer.commit_core(store, changes);
            m += self.renderer.commit_plugins(store, changes, self.id_scope.as_deref());
            BackendApplyStats {
                op_count: m,
                mutation_count: m,
                ..Default::default()
            }
        };
        #[cfg(target_arch = "wasm32")]
        let mut stats = if self.mount_root.is_some() {
            // Live wasm32 mounts reconcile real DOM elements directly in `commit_live_dom`;
            // skip `renderer.commit_core` to avoid allocating dead `RealizedWebNode` String mirrors.
            BackendApplyStats::default()
        } else {
            let m = self.renderer.commit_core(store, changes);
            BackendApplyStats {
                op_count: m,
                mutation_count: m,
                ..Default::default()
            }
        };

        self.sync_event_state(store, changes);

        #[cfg(target_arch = "wasm32")]
        {
            if self.mount_root.is_some() {
                let dom_muts = self.commit_live_dom(store, changes);
                stats.op_count += dom_muts;
                stats.mutation_count += dom_muts;
            } else {
                let plugin_muts = self
                    .renderer
                    .commit_plugins(store, changes, self.id_scope.as_deref(), None, &[]);
                stats.op_count += plugin_muts;
                stats.mutation_count += plugin_muts;
                self.warm_stylesheet(store, changes);
            }
            self.sync_dom_listeners();
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            // Keep stylesheet rules warm for newly created / non-composite-touched nodes.
            self.warm_stylesheet(store, changes);
            #[cfg(feature = "hydrate")]
            self.sync_native_dom(store, changes, hydration.as_ref());
        }

        #[cfg(feature = "hydrate")]
        self.finish_hydration(store, hydration);

        if let Some(slot) = self.overlay_layer.as_deref_mut() {
            let commit_us = stats.mount_us.0.max(stats.layout_us.0);
            let keep = slot.0.on_commit(DomOverlayCommitCtx {
                store,
                changes,
                mutation_count: stats.mutation_count,
                commit_us,
                #[cfg(target_arch = "wasm32")]
                mount_root: self.mount_root.as_ref(),
                #[cfg(target_arch = "wasm32")]
                live_elements: &self.live_elements,
            });
            if !keep {
                self.overlay_layer = None;
            }
        }

        Ok(stats)
    }

    fn drain_events(&mut self, out: &mut EventBatchBuf) {
        {
            let mut pending = self.pending_events.borrow_mut();
            if !pending.is_empty() {
                out.extend_from_validated(pending.as_validated());
                pending.clear();
            }
        }
        if !self.renderer.events.is_empty() {
            out.extend_from_validated(self.renderer.events.as_validated());
            self.renderer.events.clear();
        }
    }

    fn reset(&mut self) {
        self.renderer.reset();
        self.stylesheet.clear();
        self.pending_events.borrow_mut().clear();
        self.event_state.borrow_mut().reset();
        self.sync_dom_listeners();
        #[cfg(target_arch = "wasm32")]
        self.clear_live_dom();
        if let Some(slot) = self.overlay_layer.as_deref_mut() {
            slot.0.on_reset();
        }
    }
}
