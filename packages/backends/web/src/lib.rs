//! Unified Web DOM, WASM, SSR, Streaming Declarative Shadow DOM, and Hydration
//! [`nativeview_engine::StoreBackend`] for Native View Engine.
//!
//! `nativeview-backend-web` renders [`NodeStore`] word tables directly into Semantic HTML5 +
//! deduplicated XXH64 CSS on the server (SSR / SSG / out-of-order Declarative Shadow DOM
//! streaming) and reconciles live browser DOM trees on `wasm32` with zero-flicker positional
//! hydration and pre-hydration event replay.
//!
//! The backend has **zero dependencies** on optional capability modules: any capability
//! registers a [`WebTableSystem`] onto [`WebBackend::register_table_system`] to participate
//! uniformly in live DOM commits, SSR, streaming SSR, and hydration.
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate with `features = ["web"]` or `features = ["ssr"]` (re-exported as `nativeview::web`).
//!
//! ![Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Commit a [`NodeStore`] into [`WebBackend`]; enable `features = ["ssr"]` for deterministic HTML5
//! fragments and standalone documents with generated CSS.
//!
//! ```rust
//! use nativeview_abi::SurfaceId;
//! use nativeview_backend_web::WebBackend;
//! use nativeview_engine::{StoreBackend, Viewport};
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
//! use nativeview_tables::tables::{Layout, TextContent};
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! {
//!     let mut tx = store.tx();
//!     let heading = tx.create();
//!     tx.set_children(NodeId::ROOT, &[heading]);
//!     tx.edit::<Layout>(heading).padding_left(Length::points(16.0));
//!     tx.edit::<TextContent>(heading).text("Hello from WebBackend");
//!     tx.commit_into(&mut changes);
//! }
//!
//! let mut backend = WebBackend::new();
//! backend.set_viewport(
//!     SurfaceId::ROOT,
//!     Viewport { width: 1280.0, height: 720.0, scale_factor: 1.0 },
//! );
//! backend.commit(&store, &changes).expect("commit");
//!
//! // Requires `features = ["ssr"]`:
//! # #[cfg(feature = "ssr")] {
//! let fragment = backend.renderer().render_ssr(&store, NodeId::ROOT);
//! assert!(fragment.contains("Hello from WebBackend"));
//! let doc = backend.render_ssr_document(&store, &nativeview_backend_web::SsrDocumentOptions {
//!     title: "NativeView Web".into(),
//!     ..Default::default()
//! });
//! assert!(doc.starts_with("<!doctype html>"));
//! # }
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables | Key Items |
//! | :--- | :--- | :--- |
//! | `ssr` *(opt-in)* | Semantic HTML5 SSR, SSG shell injection, out-of-order DSD streaming, and snapshot bootstrap tags | `WebBackend::render_ssr`, `SsrOutput`, `StreamingSsrSession`, `snapshot_bootstrap_script_tag` |
//! | `hydrate` *(opt-in)* | Zero-flicker positional SSR hydration, 3-way dirty form-control reconciliation, event replay, and 0ms browser `WebSnapshotStore` persistence | `HydrationReport`, `HydrationMismatch`, `WebSnapshotStore` |
//!
//! ## Key Modules
//!
//! - [`table`]: [`WebTableSystem`] plugin trait, [`WebTableRegistry`], [`WebStoreRenderer`], and
//!   [`DomOverlayLayer`].
//! - [`css`]: Content-addressed structural CSS, `@media` / `@container` compilation, and native
//!   CSS pseudo-state rules ([`StyleSheetCache`]).
//! - [`events`]: Per-surface [`WebEventState`], WAI-ARIA arrow-key ownership ([`ArrowOwner`]),
//!   key dispatch ([`WebKeyDispatcher`]), and pre-hydration event replay.
//! - [`caps`]: [`WebCaps`], the browser feature bitset probed once per document.
//! - [`aria`], [`html`], [`sanitize`], [`document_host`], and [`overlay_anchor`]: Shared WAI-ARIA,
//!   HTML escaping, scoping, and anchoring utilities.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod aria;
pub mod caps;
pub mod css;
pub mod document_host;
pub mod events;
pub mod html;
#[cfg(feature = "hydrate")]
pub mod hydrate;
pub mod overlay_anchor;
pub mod sanitize;
#[cfg(any(feature = "ssr", feature = "hydrate"))]
pub mod snapshot;
#[cfg(feature = "ssr")]
pub mod ssr;
pub mod table;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use css::{layout_ext as layout_ext_css, media as media_css, patch as patch_css, state as state_css, stylesheet};
pub use events::{keys as key_events, replay as event_replay, MenuInput};
#[cfg(target_arch = "wasm32")]
pub use events::native as native_events;
#[cfg(target_arch = "wasm32")]
pub(crate) use events::{dom as events_dom, drag as drag_dom, drag::targets as drag_dom_targets, pointer as pointer_dom};
#[cfg(target_arch = "wasm32")]
pub use events::pointer::{hold as menu_request, pointer_ext as pointer_event_ext, scrub as menu_scrub};
#[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
pub(crate) use hydrate::{native as hydrate_native, native_parse as hydrate_native_parse};
#[cfg(feature = "ssr")]
pub use ssr::{
    decode_root_props, encode_root_props, reader_enhance_script_tag, soft_nav_script_tag,
    view_transition_script_tag, DiscoveredRoot, SsrPartitionMode, SsrRenderOptions,
    SsrSoftNavigation, NV_READER_ENHANCE_CSS, NV_VIEW_TRANSITION_CSS, READER_ENHANCE_SCRIPT_FN,
    SOFT_NAV_SCRIPT_FN, VIEW_TRANSITION_SCRIPT_FN, partition as ssr_partition, soft_nav, ssg,
    stream as ssr_stream, streaming, variants as ssr_variants,
};
pub use table as table_system;
#[cfg(target_arch = "wasm32")]
pub use wasm::microtask;
#[cfg(target_arch = "wasm32")]
pub use events::wasm_helpers::performance_now_ms;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::{dom_move, focus_recovery, scroll_dom};

#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_WEB_BACKEND_ID: AtomicU64 = AtomicU64::new(1);

/// Optional host callback invoked when a live browser event is pushed.
pub type RenderCallback = Rc<dyn Fn()>;

#[cfg(target_arch = "wasm32")]
use nativeview_abi::hash::HashMap;
#[cfg(target_arch = "wasm32")]
use nativeview_abi::NodeId;
use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, NodeStore};

pub use aria::{visit_accessibility_attrs, visit_aria_attrs_scoped, ALL_ACCESSIBILITY_ATTRS};
pub use css::{
    canonical_f32_bits, write_compositor_css, write_css_border_shape, write_css_clip_shape,
    write_path_data, write_path_data_view, write_store_node_css, write_store_node_css_scoped,
    CssClassNaming, NV_BASE_RESET_CSS, SHAPE_CHROME_ATTR,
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
    find_capture_target_in_chain, is_ancestor_disabled, is_derived_click, is_hard_nav_anchor,
    is_same_origin_http_href, is_same_page_hash_href, resolve_anchor_click,
    resolve_pointerdown_dispatch, should_intercept_anchor_click, AnchorClickDisposition,
    WebEventState, IME_PROCESS_KEY_CODE, NODE_KIND_CAPTURE_PRIMARY, NODE_KIND_DISABLED,
    NODE_KIND_GLOBAL_KEY_TARGET, NODE_KIND_VALUE_CONTROL,
};
#[cfg(target_arch = "wasm32")]
pub use events::{
    collect_ancestors, derived_click, drag_owner, find_owned_by_id, node_element_target, now_us, owned_child_index,
    owned_target, project_active, root_active_element, target_to_element, DomListenerGuard,
};
#[cfg(target_arch = "wasm32")]
pub use wasm::{read_dom_control_value, sync_dom_control, write_dom_control_disabled, write_dom_control_value};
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
#[cfg(all(any(feature = "ssr", feature = "hydrate"), target_arch = "wasm32"))]
pub use snapshot::BrowserLocalStorage;
#[cfg(any(feature = "ssr", feature = "hydrate"))]
pub use snapshot::{
    decode_state_envelope, encode_state_envelope, query_has_reset_param, snapshot_storage_key,
    state_storage_key, MemorySnapshotStorage, SnapshotError, SnapshotStorage, WebSnapshotPayload,
    WebSnapshotStore, DEFAULT_MAX_SNAPSHOT_BYTES, DEFAULT_MAX_STATE_BYTES,
    SNAPSHOT_BOOTSTRAP_MAX_BYTES, SNAPSHOT_ENVELOPE_MAGIC, SNAPSHOT_KEY_PREFIX,
    STATE_ENVELOPE_MAGIC, STATE_KEY_PREFIX,
};
#[cfg(feature = "ssr")]
pub use snapshot::{snapshot_and_replay_script_tags, snapshot_bootstrap_script_tag, SnapshotApp};
#[cfg(feature = "ssr")]
pub use ssg::{
    inject_ssg_into_shell_html, inject_ssg_with_scripts_into_shell_html,
    prerender_nv_app_frame0, WebSsgDocumentOptions,
};
#[cfg(feature = "ssr")]
pub use ssr::{ExternalSsrStylesheet, minify_css, SsrDocumentOptions, SsrHydrationMode, SsrOutput};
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
pub use nativeview_abi::MemoryPressureLevel;
#[cfg(target_arch = "wasm32")]
pub use table_system::ensure_surface_element;
pub use table_system::{
    is_safe_custom_tag, is_safe_web_attr, is_safe_web_url, register_lazy_web_systems,
    reset_committed_states, RealizedWebNode, WebStoreRenderer, WebSystemCommitCtx, WebTableCaps,
    WebTableRegistry, WebTableSystem, DECORATION_ATTR,
};
pub use caps::{ProbeTarget, WebCap, WebCapProbe, WebCaps};
#[cfg(target_arch = "wasm32")]
pub use caps::{reset_web_caps_cache, web_caps};

/// Unified Web DOM / WASM / SSR / Hydration [`nativeview_engine::StoreBackend`].
pub struct WebBackend {
    pub(crate) instance_id: u64,
    /// Must precede `overlay_layer` so `WebInspectorState::drop` sees `strong_count() == 0`.
    pub(crate) liveness: Rc<()>,
    pub(crate) surface_id: Rc<Cell<SurfaceId>>,
    pub(crate) viewport: Viewport, pub(crate) media_env: nativeview_tables::media::MediaEnv, pub(crate) interaction_tracker: Rc<RefCell<nativeview_engine::InteractionTracker>>,
    pub(crate) display_corners: nativeview_abi::DisplayCornerRadii,
    pub(crate) id_scope: Option<String>,
    pub(crate) renderer: WebStoreRenderer,
    #[cfg(not(target_arch = "wasm32"))] pub(crate) stylesheet: StyleSheetCache,
    #[cfg(target_arch = "wasm32")] pub(crate) stylesheet: Option<Box<dyn wasm::hooks::StyleSheetHook>>,
    #[cfg(target_arch = "wasm32")] pub(crate) class_naming: CssClassNaming,
    #[cfg(target_arch = "wasm32")] pub(crate) naming_explicit: bool,
    pub(crate) pending_events: Rc<RefCell<EventBatchBuf>>,
    pub(crate) event_state: Rc<RefCell<WebEventState>>,
    pub(crate) drag_contributors: nativeview_engine::drag::DragPayloadRegistry,
    pub(crate) on_event: Rc<RefCell<Option<RenderCallback>>>,
    pub(crate) key_hooks: Rc<key_events::WebKeyHooks>,
    #[cfg(feature = "hydrate")] pub(crate) hydration_report: HydrationReport,
    #[cfg(feature = "hydrate")] pub(crate) pre_hydration_events: Vec<CapturedPreHydrationEvent>,
    #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))] pub(crate) native_dom: Option<hydrate_native::NativeDom>,
    #[cfg(all(target_arch = "wasm32", feature = "hydrate"))] pub(crate) hydrate_root: Option<web_sys::Element>,
    #[cfg(target_arch = "wasm32")] pub(crate) mount_root: Option<web_sys::Element>,
    #[cfg(target_arch = "wasm32")] pub(crate) live_elements: HashMap<NodeId, web_sys::Element>,
    /// The own text node of each element the sync wrote text into (`wasm/inline.rs`).
    #[cfg(target_arch = "wasm32")]
    pub(crate) own_text: wasm::inline::OwnTextNodes,
    #[cfg(target_arch = "wasm32")]
    pub(crate) text_lane: wasm::element::TextOnlyLane,
    /// The mount root's document (resolved on the first commit).
    #[cfg(target_arch = "wasm32")]
    pub(crate) doc: Option<web_sys::Document>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) document_color_scheme: Option<Box<dyn wasm::hooks::ThemeColorHook>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) delegated_events: Option<events::RootEventDelegator>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) layout_observer: Option<Box<dyn wasm::hooks::LayoutObserverHook>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) dropped_files: Rc<RefCell<nativeview_engine::drag::DroppedFileLru<web_sys::File>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) native_event_bridges: native_events::NativeEventBridges,
    #[cfg(target_arch = "wasm32")]
    pub(crate) created_scratch: nativeview_abi::hash::HashSet<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) retagged_scratch: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_requested_scroll_seq: Vec<(NodeId, u32)>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_scroll_sync: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")] pub(crate) scrollbar_vars_init: Option<wasm::scroll_dom::ScrollbarProbeCache>,
    #[cfg(target_arch = "wasm32")] pub(crate) fading_edges: wasm::scroll_dom::FadingEdgeManager,
    #[cfg(target_arch = "wasm32")] pub(crate) held_scrolls: wasm::held_scroll::HeldScrolls,
    #[cfg(target_arch = "wasm32")]
    pub(crate) maintain_scroll: Option<Box<dyn wasm::hooks::MaintainScrollHook>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_autofocus: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_focus_request: Vec<(NodeId, u8)>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_focus_request: Vec<NodeId>, #[cfg(target_arch = "wasm32")] pub(crate) pending_blur_request: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_roving_focus: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) focus_anchor: nativeview_engine::FocusAnchor,
    #[cfg(target_arch = "wasm32")]
    pub(crate) focus_dfs_scratch: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_input_modality: nativeview_tables::FocusModality,
    #[cfg(target_arch = "wasm32")] pub(crate) programmatic_scroll_guard: Rc<RefCell<events::ProgrammaticScrollGuard>>,
    #[cfg(target_arch = "wasm32")] pub(crate) programmatic_snap_guard: Rc<RefCell<events::ProgrammaticScrollGuard>>,
    #[cfg(target_arch = "wasm32")] pub(crate) anchor_fallback: Option<Box<dyn wasm::hooks::AnchorFallbackHook>>,
    #[cfg(target_arch = "wasm32")] pub(crate) box_shapes: Option<Box<dyn wasm::hooks::BoxShapeHook>>,
    #[cfg(target_arch = "wasm32")] pub(crate) concentric: Option<Box<dyn wasm::hooks::ConcentricHook>>,
    #[cfg(target_arch = "wasm32")] pub(crate) view_transitions: Option<Box<dyn wasm::hooks::ViewTransitionHook>>,
    #[cfg(target_arch = "wasm32")] pub(crate) transition_suppress_epoch: Rc<Cell<u64>>,
    pub(crate) overlay_layer: Option<Box<table_system::OverlaySlot>>,
}

impl Default for WebBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebBackend {
    /// Attaches or clears the optional [`DomOverlayLayer`] (`8 B` / 1 branch when `None`).
    #[inline] pub fn set_overlay_layer(&mut self, layer: Option<Box<dyn DomOverlayLayer>>) { self.overlay_layer = layer.map(|l| Box::new(table_system::OverlaySlot(l))); }
    /// Borrows the attached [`DomOverlayLayer`], if any.
    #[inline] pub fn overlay_layer(&self) -> Option<&dyn DomOverlayLayer> { self.overlay_layer.as_deref().map(|s| s.0.as_ref()) }
    /// Mutably borrows the attached [`DomOverlayLayer`], if any.
    #[inline] pub fn overlay_layer_mut(&mut self) -> Option<&mut (dyn DomOverlayLayer + 'static)> { self.overlay_layer.as_deref_mut().map(|s| s.0.as_mut()) }
    /// Returns the live DOM element map (`wasm32`, for overlay layers).
    #[cfg(target_arch = "wasm32")]
    #[inline] pub fn live_elements(&self) -> &HashMap<NodeId, web_sys::Element> { &self.live_elements }

    /// Borrows both the mutable overlay layer and the live DOM element map (`wasm32`).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn overlay_layer_and_live_elements_mut(&mut self) -> (Option<&mut (dyn DomOverlayLayer + 'static)>, &HashMap<NodeId, web_sys::Element>) {
        (self.overlay_layer.as_deref_mut().map(|s| s.0.as_mut()), &self.live_elements)
    }

    /// Creates a new [`WebBackend`] with an empty [`WebTableRegistry`] and stylesheet cache.
    pub fn new() -> Self {
        Self {
            instance_id: NEXT_WEB_BACKEND_ID.fetch_add(1, Ordering::Relaxed),
            liveness: Rc::new(()),
            surface_id: Rc::new(Cell::new(SurfaceId::ROOT)),
            viewport: Viewport::default(), media_env: nativeview_tables::media::MediaEnv::default(), interaction_tracker: Rc::new(RefCell::new(nativeview_engine::InteractionTracker::default())),
            display_corners: nativeview_abi::DisplayCornerRadii::ZERO,
            id_scope: None,
            renderer: WebStoreRenderer::new(),
            #[cfg(not(target_arch = "wasm32"))] stylesheet: StyleSheetCache::new(),
            #[cfg(target_arch = "wasm32")] stylesheet: None,
            #[cfg(target_arch = "wasm32")] class_naming: CssClassNaming::default(),
            #[cfg(target_arch = "wasm32")] naming_explicit: false,
            pending_events: Rc::new(RefCell::new(EventBatchBuf::new())),
            event_state: Rc::new(RefCell::new(WebEventState::new())),
            drag_contributors: nativeview_engine::drag::DragPayloadRegistry::new(),
            on_event: Rc::new(RefCell::new(None)),
            key_hooks: Rc::default(),
            #[cfg(feature = "hydrate")] hydration_report: HydrationReport::default(),
            #[cfg(feature = "hydrate")] pre_hydration_events: Vec::new(),
            #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))] native_dom: None,
            #[cfg(all(target_arch = "wasm32", feature = "hydrate"))] hydrate_root: None,
            #[cfg(target_arch = "wasm32")] mount_root: None,
            #[cfg(target_arch = "wasm32")] live_elements: HashMap::default(),
            #[cfg(target_arch = "wasm32")] own_text: Default::default(),
            #[cfg(target_arch = "wasm32")] text_lane: Default::default(),
            #[cfg(target_arch = "wasm32")] doc: None,
            #[cfg(target_arch = "wasm32")] document_color_scheme: None,
            #[cfg(target_arch = "wasm32")] delegated_events: None,
            #[cfg(target_arch = "wasm32")] layout_observer: None,
            #[cfg(target_arch = "wasm32")] dropped_files: Rc::new(RefCell::new(nativeview_engine::drag::DroppedFileLru::new())),
            #[cfg(target_arch = "wasm32")] native_event_bridges: native_events::NativeEventBridges::default(),
            #[cfg(target_arch = "wasm32")] created_scratch: nativeview_abi::hash::HashSet::default(),
            #[cfg(target_arch = "wasm32")] retagged_scratch: Vec::new(),
            #[cfg(target_arch = "wasm32")] last_requested_scroll_seq: Vec::new(),
            #[cfg(target_arch = "wasm32")] pending_scroll_sync: Vec::new(),
            #[cfg(target_arch = "wasm32")] scrollbar_vars_init: None,
            #[cfg(target_arch = "wasm32")] fading_edges: wasm::scroll_dom::FadingEdgeManager::default(),
            #[cfg(target_arch = "wasm32")] held_scrolls: wasm::held_scroll::HeldScrolls::default(),
            #[cfg(target_arch = "wasm32")] maintain_scroll: None,
            #[cfg(target_arch = "wasm32")] pending_autofocus: Vec::new(),
            #[cfg(target_arch = "wasm32")] last_focus_request: Vec::new(),
            #[cfg(target_arch = "wasm32")] pending_focus_request: Vec::new(), #[cfg(target_arch = "wasm32")] pending_blur_request: Vec::new(),
            #[cfg(target_arch = "wasm32")] pending_roving_focus: Vec::new(),
            #[cfg(target_arch = "wasm32")] focus_anchor: nativeview_engine::FocusAnchor::default(),
            #[cfg(target_arch = "wasm32")] focus_dfs_scratch: Vec::new(),
            #[cfg(target_arch = "wasm32")] last_input_modality: nativeview_tables::FocusModality::Pointer,
            #[cfg(target_arch = "wasm32")] programmatic_scroll_guard: Rc::new(RefCell::new(events::ProgrammaticScrollGuard::default())),
            #[cfg(target_arch = "wasm32")] programmatic_snap_guard: Rc::new(RefCell::new(events::ProgrammaticScrollGuard::default())),
            #[cfg(target_arch = "wasm32")] anchor_fallback: None,
            #[cfg(target_arch = "wasm32")] box_shapes: None,
            #[cfg(target_arch = "wasm32")] concentric: None,
            #[cfg(target_arch = "wasm32")] view_transitions: None,
            #[cfg(target_arch = "wasm32")] transition_suppress_epoch: Rc::new(Cell::new(0)),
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

    /// Sets or clears the optional DOM `id` / ARIA IDREF / CSS anchor scope prefix.
    pub fn set_id_scope(&mut self, scope: Option<String>) {
        let norm = scope.filter(|s| !s.trim().is_empty());
        #[cfg(not(target_arch = "wasm32"))]
        self.stylesheet.set_id_scope(norm.clone());
        #[cfg(target_arch = "wasm32")]
        if let Some(sheet) = self.stylesheet.as_deref_mut() { sheet.set_id_scope(norm.clone()); }
        self.id_scope = norm;
    }

    /// Returns the active DOM `id` scope prefix, if configured.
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
        #[cfg(not(target_arch = "wasm32"))] self.stylesheet.set_class_naming(naming);
        #[cfg(target_arch = "wasm32")] {
            self.class_naming = naming;
            self.naming_explicit = true;
            if let Some(sheet) = self.stylesheet.as_deref_mut() { sheet.set_class_naming(naming); }
        }
    }

    /// Active generated CSS class naming style.
    #[inline]
    pub fn css_class_naming(&self) -> CssClassNaming {
        #[cfg(not(target_arch = "wasm32"))] { self.stylesheet.class_naming() }
        #[cfg(target_arch = "wasm32")] { self.stylesheet.as_deref().map_or(self.class_naming, |s| s.class_naming()) }
    }

    /// Registers a [`WebTableSystem`] plugin onto this backend's [`WebTableRegistry`].
    #[inline]
    pub fn register_table_system<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        self.renderer.registry_mut().register(system);
        self
    }

    /// Registers a drag-payload contributor for table `slot`.
    #[inline] pub fn register_drag_contributor(&mut self, slot: nativeview_store::TableSlot, contributor: std::sync::Arc<dyn nativeview_engine::drag::DragPayloadContributor>) -> bool { nativeview_tables::usage::DRAG_CONTRIBUTOR.mark(); self.drag_contributors.register(slot, contributor) }
    /// Unregisters any drag-payload contributor registered for `slot`.
    #[inline] pub fn unregister_drag_contributor(&mut self, slot: nativeview_store::TableSlot) -> bool { self.drag_contributors.unregister(slot) }
    /// Returns the registered drag-payload contributor registry.
    #[inline] pub fn drag_contributors(&self) -> &nativeview_engine::drag::DragPayloadRegistry { &self.drag_contributors }
    /// Resolves the internal drag payload for node `id`.
    #[inline] pub fn resolve_internal_drag_payload(&self, id: nativeview_abi::NodeId) -> nativeview_abi::DragPayload { self.event_state.borrow().resolve_drag_payload(id) }

    /// Shared event-queue handles for listeners pushing into this backend.
    pub(crate) fn event_sinks(&self) -> events::EventSinks {
        events::EventSinks {
            surface_id: Rc::clone(&self.surface_id),
            events: Rc::clone(&self.pending_events),
            state: Rc::clone(&self.event_state),
            #[cfg(target_arch = "wasm32")]
            interaction: Rc::clone(&self.interaction_tracker),
            on_event: Rc::clone(&self.on_event),
            #[cfg(target_arch = "wasm32")]
            native_sweeps: Rc::clone(&self.native_event_bridges.sweeps),
            #[cfg(target_arch = "wasm32")]
            held_scrolls: Rc::clone(&self.held_scrolls.shared),
        }
    }

    /// Returns a shared reference to the installed [`WebTableRegistry`].
    #[inline]
    pub fn table_registry(&self) -> &WebTableRegistry {
        self.renderer.registry()
    }

    /// This host's `NV_EVENT_WINDOW_HOST_ENVIRONMENT` batch: the browser DOM toolkit and the
    /// tables of every registered [`WebTableSystem`] (send it again after registering more).
    pub fn host_environment_batch(&self) -> Vec<u8> {
        nativeview_engine::ext::slot_registry::host_environment_batch(nativeview_abi::NV_HOST_TOOLKIT_WEB_DOM, self.table_registry().order_slots())
    }

    /// Returns a mutable reference to the installed [`WebTableRegistry`].
    #[inline]
    pub fn table_registry_mut(&mut self) -> &mut WebTableRegistry {
        self.renderer.registry_mut()
    }

    /// Trims registered [`WebTableSystem`] plugin caches under OS/browser memory pressure.
    pub fn trim_memory(&self, level: nativeview_abi::MemoryPressureLevel) {
        self.renderer.trim_memory(level);
    }

    /// Returns events queued by registered [`WebTableSystem`] plugins.
    #[inline]
    pub fn table_events(&self) -> &EventBatchBuf {
        &self.renderer.events
    }

    /// Mutably borrows events queued by registered [`WebTableSystem`] plugins.
    #[inline]
    pub fn table_events_mut(&mut self) -> &mut EventBatchBuf {
        &mut self.renderer.events
    }

    /// Registers a callback invoked when asynchronous browser events are queued.
    pub fn set_on_event<F: Fn() + 'static>(&mut self, callback: F) {
        *self.on_event.borrow_mut() = Some(Rc::new(callback));
    }

    /// Returns the live DOM mount root element when mounted (`wasm32` only).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn mount_root(&self) -> Option<&web_sys::Element> { self.mount_root.as_ref() }
    /// Captures only this surface's file registry, so drop handlers can
    /// retain a `File` while the event pump borrows the session mutably.
    #[cfg(target_arch = "wasm32")]
    pub fn dropped_file_resolver(&self) -> impl Fn(nativeview_abi::DragFileHandle) -> Option<web_sys::File> + Clone + use<> {
        let files = Rc::clone(&self.dropped_files);
        move |handle| files.borrow_mut().get(handle.raw()).cloned()
    }
    /// Returns the number of dropped browser `File` handles currently cached (`wasm32` only).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn dropped_file_count(&self) -> usize { self.dropped_files.borrow().len() }
    /// Returns `true` when root drag-source listeners are attached (`wasm32` only).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn has_drag_source_listeners(&self) -> bool {
        self.delegated_events.as_ref().is_some_and(events_dom::RootEventDelegator::has_drag_source_listeners)
    }
    /// Returns `true` when root drop-target listeners are attached (`wasm32` only).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn has_drop_target_listeners(&self) -> bool {
        self.delegated_events.as_ref().is_some_and(events_dom::RootEventDelegator::has_drop_target_listeners)
    }
    /// Returns a shared reference to the underlying [`WebStoreRenderer`].
    #[inline]
    pub fn renderer(&self) -> &WebStoreRenderer { &self.renderer }
    /// Returns a mutable reference to the underlying [`WebStoreRenderer`].
    #[inline]
    pub fn renderer_mut(&mut self) -> &mut WebStoreRenderer { &mut self.renderer }
    /// Returns a shared reference to the deduplicated [`StyleSheetCache`].
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub fn stylesheet(&self) -> &StyleSheetCache { &self.stylesheet }
    /// Returns the number of cached CSS rules currently held by this backend's stylesheet.
    #[inline]
    pub fn stylesheet_rule_count(&self) -> usize {
        #[cfg(not(target_arch = "wasm32"))] { self.stylesheet.rule_count() }
        #[cfg(target_arch = "wasm32")] { self.stylesheet.as_deref().map_or(0, |s| s.rule_count()) }
    }
    /// Updates hardware [`nativeview_abi::DisplayCornerRadii`] for viewport-level concentric corners.
    pub fn set_display_corners(&mut self, corners: nativeview_abi::DisplayCornerRadii) {
        self.display_corners = corners.sanitized();
        #[cfg(target_arch = "wasm32")]
        if let Some(c) = self.concentric.as_deref_mut() { c.set_display_corners(self.display_corners); }
    }
    /// Returns the active surface [`Viewport`].
    #[inline] pub fn viewport(&self) -> Viewport { self.viewport }
    /// Returns this backend instance's unique monotonic identifier.
    #[inline] pub fn instance_id(&self) -> u64 { self.instance_id }
    /// Returns a weak liveness token invalidated when this [`WebBackend`] is dropped.
    #[inline] pub fn liveness_token(&self) -> Weak<()> { Rc::downgrade(&self.liveness) }
    /// Returns the active [`SurfaceId`].
    #[inline] pub fn surface_id(&self) -> SurfaceId { self.surface_id.get() }
    /// Mutably accesses the backend's pending [`EventBatchBuf`] inside `f`.
    #[inline]
    pub fn with_pending_events<R>(&mut self, f: impl FnOnce(&mut EventBatchBuf) -> R) -> R {
        f(&mut self.pending_events.borrow_mut())
    }
    /// Returns the cumulative count of `COMPOSITE`-only fast-lane updates.
    #[inline]
    pub fn composite_fast_lane_hits(&self) -> u64 { self.renderer.composite_fast_lane_hits }
    /// Returns the cumulative count of full structural style rebuilds.
    #[inline]
    pub fn full_style_rebuilds(&self) -> u64 { self.renderer.full_style_rebuilds }

    pub(crate) fn warm_stylesheet(&mut self, store: &NodeStore, changes: &ChangeSet) {
        #[cfg(not(target_arch = "wasm32"))]
        let sheet = Some(&mut self.stylesheet);
        #[cfg(target_arch = "wasm32")]
        let sheet = crate::wasm::hooks::ensure_stylesheet(&mut self.stylesheet, self.id_scope.as_deref(), self.class_naming, self.naming_explicit);
        let Some(sheet) = sheet else { return };
        for &id in &changes.created {
            if store.is_live(id) { let _ = sheet.resolve_node(store, id, self.renderer.registry()); }
        }
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if store.is_live(id) && (fx & !(nativeview_abi::table::effect::COMPOSITE | nativeview_abi::table::effect::SEMANTICS)) != 0 {
                let _ = sheet.resolve_node(store, id, self.renderer.registry());
            }
        }
    }

    pub(crate) fn sync_event_state(&mut self, store: &NodeStore, changes: &ChangeSet) {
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
            delegator.sync_listeners(&self.event_state.borrow(), self.renderer.registry(), &self.live_elements);
        }
    }

    /// Applies an app `EventCx::set/release_pointer_capture` request (drained with
    /// `RuntimeApp::drain_pointer_capture_requests` right after each dispatch) as a DOM pointer
    /// capture: `gotpointercapture` / `lostpointercapture` then deliver `GotPointerCapture` /
    /// `LostPointerCapture`. No-op off `wasm32` or before mount.
    pub fn request_pointer_capture(&mut self, req: nativeview_engine::tracker::PointerCaptureRequest) {
        nativeview_tables::usage::POINTER_EVENTS.mark();
        #[cfg(target_arch = "wasm32")]
        if let Some(delegator) = self.delegated_events.as_ref() {
            delegator.request_pointer_capture(&self.event_state.borrow(), self.live_elements.get(&req.node), req);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = req;
    }
}
