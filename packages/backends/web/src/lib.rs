//! Unified Web DOM / WASM / SSR / Hydration [`StoreBackend`] over `NodeStore` word tables and
//! [`WebTableRegistry`].
//!
//! `nve-backend-web` has **zero dependencies** on optional capability modules (`svg`, `canvas`,
//! `blur`, `webview`, `video`, `camera`, `web-element`, `web-html`). Every capability registers a
//! [`WebTableSystem`] onto [`WebBackend::register_table_system`], covering live `wasm32` DOM,
//! SSR, streaming SSR, and hydration uniformly.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod aria;
pub mod css;
#[cfg(target_arch = "wasm32")]
mod dom_move;
#[cfg(target_arch = "wasm32")]
pub(crate) mod drag_dom;
#[cfg(target_arch = "wasm32")]
mod drag_dom_targets;
pub mod drag_state;
pub mod event_replay;
pub mod events;
#[cfg(target_arch = "wasm32")]
mod events_dom;
#[cfg(target_arch = "wasm32")]
mod focus_recovery;
pub mod html;
#[cfg(feature = "hydrate")]
pub mod hydrate;
#[cfg(all(not(target_arch = "wasm32"), feature = "hydrate"))]
mod hydrate_native;
#[cfg(all(not(target_arch = "wasm32"), feature = "hydrate"))]
mod hydrate_native_parse;
#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
mod hydrate_wasm;
pub mod input_attrs;
pub mod inspector;
#[cfg(target_arch = "wasm32")]
pub(crate) mod inspector_dom;
pub mod key_events;
pub mod layout_ext_css;
pub mod media_css;
pub mod overlay_anchor;
#[cfg(target_arch = "wasm32")]
pub mod microtask;
#[cfg(target_arch = "wasm32")]
pub mod native_events;
#[cfg(all(not(target_arch = "wasm32"), test))]
mod native_events;
pub mod patch_css;
#[cfg(target_arch = "wasm32")]
mod pointer_dom;
#[cfg(target_arch = "wasm32")]
mod scroll_dom;
pub mod sanitize;
#[cfg(feature = "ssr")]
pub mod snapshot;
#[cfg(feature = "ssr")]
pub mod ssg;
#[cfg(feature = "ssr")]
pub mod ssr;
#[cfg(feature = "ssr")]
pub mod ssr_stream;
#[cfg(feature = "ssr")]
pub mod ssr_variants;
pub mod state_css;
#[cfg(feature = "ssr")]
pub mod streaming;
pub mod stylesheet;
#[cfg(target_arch = "wasm32")]
mod stylesheet_wasm;
pub mod table_system;
pub mod visual_viewport;
#[cfg(target_arch = "wasm32")]
mod wasm_dom;
#[cfg(target_arch = "wasm32")]
mod wasm_dom_anchors;
#[cfg(target_arch = "wasm32")]
mod wasm_dom_inline;

#[cfg(test)]
mod key_events_tests;
#[cfg(test)]
mod retag_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "hydrate"))]
mod hydrate_tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Optional host callback invoked when a live browser event is pushed.
pub type RenderCallback = Rc<dyn Fn()>;

#[cfg(target_arch = "wasm32")]
use nve_abi::hash::HashMap;
#[cfg(target_arch = "wasm32")]
use nve_abi::NodeId;
use nve_abi::{EventBatchBuf, SurfaceId};
use nve_engine::ext::input::{
    DefaultAction, DefaultActionChain, Disposition, InputHookId, InputInterceptor,
    InterceptorChain, KEY_DOWN,
};
use nve_tables::keyboard::KeyboardInsets;
use nve_engine::{BackendApplyStats, BackendError, StoreBackend, Viewport};
use nve_store::{ChangeSet, NodeStore};

pub use aria::{visit_accessibility_attrs, ALL_ACCESSIBILITY_ATTRS};
pub use css::{canonical_f32_bits, write_compositor_css, write_store_node_css, NVE_BASE_RESET_CSS};
pub use event_replay::{
    drain_valid_pre_hydration_events, pre_hydration_replay_script_tag, push_pre_hydration_event,
    CapturedPreHydrationEvent, PRE_HYDRATION_REPLAY_SCRIPT_TAG,
};
pub use drag_state::{
    data_transfer_matches_accept, diff_drag_enter_leave, parse_uri_list, want_drag_move_listener,
    want_drag_source_listeners, want_drop_target_listeners, DragNodeMeta, DroppedFileLru,
    MAX_DROPPED_FILES, NVE_INTERNAL_DRAG_MIME,
};
pub use events::{
    find_capture_target_in_chain, is_ancestor_disabled, is_hard_nav_anchor,
    is_same_origin_http_href, is_same_page_hash_href, resolve_pointerdown_dispatch,
    should_intercept_anchor_click, ImeCompositionGuard, InputSyncTracker, WebEventState,
    NODE_KIND_CAPTURE_PRIMARY, NODE_KIND_DISABLED, NODE_KIND_INPUT, NODE_KIND_LINK,
};
pub use html::push_attr_escaped;
#[cfg(feature = "ssr")]
pub use html::{
    push_async_boot_script, push_modulepreload_link, push_query_payload_tag,
    push_script_data_escaped, push_stylesheet_links,
};
#[cfg(feature = "hydrate")]
pub use hydrate::{HydrationMismatch, HydrationReport};
pub use inspector::{
    InspectorFlags, InspectorHeatTracker, NodeHeat, SceneDirtyKind, WebInspectorState,
    DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};
pub use key_events::{
    is_text_like_input_type, parse_dom_node_id, should_prevent_default_escape, ArrowAxes,
    KeyDownReplay, WebKeyContext, ARROW_OWNER_SELECTOR,
};
#[cfg(target_arch = "wasm32")]
pub use native_events::{NativeEventBridge, NativeEventMap, NativeEventSweep};
#[cfg(all(feature = "ssr", target_arch = "wasm32"))]
pub use snapshot::BrowserLocalStorage;
#[cfg(feature = "ssr")]
pub use snapshot::{
    decode_state_envelope, encode_state_envelope, query_has_reset_param,
    snapshot_and_replay_script_tags, snapshot_bootstrap_script_tag, snapshot_storage_key,
    state_storage_key, MemorySnapshotStorage, SnapshotError, SnapshotStorage, WebSnapshotPayload,
    WebSnapshotStore, DEFAULT_MAX_SNAPSHOT_BYTES, DEFAULT_MAX_STATE_BYTES,
    SNAPSHOT_BOOTSTRAP_MAX_BYTES, SNAPSHOT_ENVELOPE_MAGIC, SNAPSHOT_KEY_PREFIX,
    STATE_ENVELOPE_MAGIC, STATE_KEY_PREFIX, WEB_SHELL_SNAPSHOT_BOOT_SCRIPT_TAG,
};
#[cfg(feature = "ssr")]
pub use ssg::{
    inject_ssg_into_shell_html, inject_ssg_with_scripts_into_shell_html,
    prerender_nve_app_frame0, WebSsgDocumentOptions,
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
    StreamingMode, StreamingSsrSession, DEFAULT_MAX_LIVE_UPDATES, NVE_LIVE_SINK_IFRAME_HTML,
    NVE_LIVE_SINK_IFRAME_NAME, NVE_STREAM_END_TRAILER, NVE_STREAM_KEEPALIVE_COMMENT,
    NVE_STREAM_SLOT_PREFIX,
};
pub use stylesheet::{ResolvedNodeStyle, StyleSheetCache, MAX_DYNAMIC_RULES};
pub use table_system::{
    is_safe_custom_tag, is_safe_web_attr, is_safe_web_url, RealizedWebNode, WebStoreRenderer,
    WebSystemCommitCtx, WebTableRegistry, WebTableSystem,
};
pub use visual_viewport::{
    effective_bottom_inset, keyboard_insets_from_visual_viewport, KEYBOARD_INSETS_EVENT_NAME,
    VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};

/// Unified Web DOM / WASM / SSR / Hydration [`StoreBackend`].
pub struct WebBackend {
    pub(crate) surface_id: Rc<Cell<SurfaceId>>,
    pub(crate) viewport: Viewport,
    pub(crate) renderer: WebStoreRenderer,
    pub(crate) stylesheet: StyleSheetCache,
    pub(crate) pending_events: Rc<RefCell<EventBatchBuf>>,
    pub(crate) event_state: Rc<RefCell<WebEventState>>,
    pub(crate) input_sync: Rc<RefCell<InputSyncTracker>>,
    pub(crate) ime_guard: Rc<ImeCompositionGuard>,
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
    #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
    pub(crate) deferred_controls: nve_abi::hash::HashSet<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) mount_root: Option<web_sys::Element>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) live_elements: HashMap<NodeId, web_sys::Element>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) delegated_events: Option<events::RootEventDelegator>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) dropped_files: Rc<RefCell<drag_state::DroppedFileLru<web_sys::File>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) native_event_bridges: native_events::NativeEventBridges,
    #[cfg(target_arch = "wasm32")]
    pub(crate) visual_viewport_tracker: Option<visual_viewport::VisualViewportTracker>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) created_scratch: nve_abi::hash::HashSet<NodeId>,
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
    pub(crate) focus_anchor: nve_engine::FocusAnchor,
    #[cfg(target_arch = "wasm32")]
    pub(crate) focus_dfs_scratch: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) last_input_modality: nve_tables::FocusModality,
    #[cfg(target_arch = "wasm32")]
    pub(crate) programmatic_scroll_guard: Rc<RefCell<HashMap<NodeId, (i32, i32)>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) overlay_anchors: overlay_anchor::OverlayAnchorFallbackManager,
    #[cfg(target_arch = "wasm32")]
    pub(crate) overlay_anchor_targets: HashMap<NodeId, NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) inspector_on_close: Option<Rc<dyn Fn()>>,
    pub(crate) inspector: Option<Box<WebInspectorState>>,
}

impl Default for WebBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebBackend {
    pub fn new() -> Self {
        Self {
            surface_id: Rc::new(Cell::new(SurfaceId::ROOT)),
            viewport: Viewport::default(),
            renderer: WebStoreRenderer::new(),
            stylesheet: StyleSheetCache::new(),
            pending_events: Rc::new(RefCell::new(EventBatchBuf::new())),
            event_state: Rc::new(RefCell::new(WebEventState::new())),
            input_sync: Rc::new(RefCell::new(InputSyncTracker::new())),
            ime_guard: Rc::new(ImeCompositionGuard::new()),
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
            #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
            deferred_controls: nve_abi::hash::HashSet::default(),
            #[cfg(target_arch = "wasm32")]
            mount_root: None,
            #[cfg(target_arch = "wasm32")]
            live_elements: HashMap::default(),
            #[cfg(target_arch = "wasm32")]
            delegated_events: None,
            #[cfg(target_arch = "wasm32")]
            dropped_files: Rc::new(RefCell::new(drag_state::DroppedFileLru::new())),
            #[cfg(target_arch = "wasm32")]
            native_event_bridges: native_events::NativeEventBridges::default(),
            #[cfg(target_arch = "wasm32")]
            visual_viewport_tracker: None,
            #[cfg(target_arch = "wasm32")]
            created_scratch: nve_abi::hash::HashSet::default(),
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
            focus_anchor: nve_engine::FocusAnchor::default(),
            #[cfg(target_arch = "wasm32")]
            focus_dfs_scratch: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            last_input_modality: nve_tables::FocusModality::Pointer,
            #[cfg(target_arch = "wasm32")]
            programmatic_scroll_guard: Rc::new(RefCell::new(HashMap::default())),
            #[cfg(target_arch = "wasm32")]
            overlay_anchors: overlay_anchor::OverlayAnchorFallbackManager::default(),
            #[cfg(target_arch = "wasm32")]
            overlay_anchor_targets: HashMap::default(),
            #[cfg(target_arch = "wasm32")]
            inspector_on_close: None,
            inspector: None,
        }
    }

    #[inline]
    pub fn register_table_system<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        self.renderer.registry_mut().register(system);
        self
    }

    /// Shared event-queue handles for listeners pushing into this backend.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn event_sinks(&self) -> events_dom::EventSinks {
        events_dom::EventSinks {
            surface_id: Rc::clone(&self.surface_id),
            events: Rc::clone(&self.pending_events),
            state: Rc::clone(&self.event_state),
            on_event: Rc::clone(&self.on_event),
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

    #[inline]
    pub fn table_events(&self) -> &EventBatchBuf {
        &self.renderer.events
    }

    #[inline]
    pub fn table_events_mut(&mut self) -> &mut EventBatchBuf {
        &mut self.renderer.events
    }

    /// Reports whether the app left the key down of the batch just dispatched unconsumed
    /// (`DioxusSurface::take_unconsumed_key`). Hosts call it right after dispatching the events
    /// drained in the [`Self::set_on_event`] callback, so the still running DOM `keydown`
    /// listener decides `Escape`'s `preventDefault()` and runs the key default actions from it;
    /// the browser itself raises the native close request.
    pub fn report_key_unconsumed(&self, unconsumed: bool) {
        self.event_state.borrow_mut().app_key_unconsumed = Some(unconsumed);
    }

    /// Registers a callback invoked when asynchronous browser events are queued.
    pub fn set_on_event<F: Fn() + 'static>(&mut self, callback: F) {
        *self.on_event.borrow_mut() = Some(Rc::new(callback));
    }

    /// Registers a `keydown` interceptor. Interceptors run in registration order after IME
    /// suppression and surface scoping, before Enter-submit and the app's `KeyDown`; the first
    /// consuming one stops dispatch.
    pub fn add_key_interceptor(
        &mut self,
        interceptor: impl InputInterceptor<WebKeyContext> + 'static,
    ) -> InputHookId {
        let id = self.key_hooks.interceptors.borrow_mut().push(KEY_DOWN, Box::new(interceptor));
        self.sync_dom_listeners();
        id
    }

    /// Registers a `keydown` default action: they run in registration order on a key down the
    /// app did not consume (HTML CloseWatcher order); the first consuming one stops.
    pub fn add_key_default_action(
        &mut self,
        action: impl DefaultAction<WebKeyContext> + 'static,
    ) -> InputHookId {
        let id = self.key_hooks.default_actions.borrow_mut().push(KEY_DOWN, Box::new(action));
        self.sync_dom_listeners();
        id
    }

    /// Unregisters an interceptor (also from inside a running one); `false` when unknown.
    pub fn remove_key_interceptor(&mut self, id: InputHookId) -> bool {
        let removed = key_events::remove_hook(&self.key_hooks.interceptors, id);
        self.sync_dom_listeners();
        removed
    }

    /// Unregisters a default action (also from inside a running one); `false` when unknown.
    pub fn remove_key_default_action(&mut self, id: InputHookId) -> bool {
        let removed = key_events::remove_hook(&self.key_hooks.default_actions, id);
        self.sync_dom_listeners();
        removed
    }

    /// Replays one key down through the key hooks in the live listener's order: interceptors,
    /// then (when none consumed it and the app did not, `!app_consumed`) default actions. No
    /// borrow is held while a hook runs. Zero allocations once warm.
    pub fn replay_key_down(&self, key: &KeyDownReplay<'_>, app_consumed: bool) -> Disposition {
        let mut batch = std::mem::take(&mut *self.key_hooks.replay.borrow_mut());
        key.write(&mut batch);
        let mut cx = key.cx.clone();
        let disposition = batch.as_validated().get(0).map_or(Disposition::PassThrough, |ev| {
            let intercepted = InterceptorChain::intercept_shared(&self.key_hooks.interceptors, &ev, &mut cx);
            if intercepted.is_consumed() || app_consumed {
                return intercepted;
            }
            DefaultActionChain::run_default_shared(&self.key_hooks.default_actions, &ev, &mut cx)
        });
        *self.key_hooks.replay.borrow_mut() = batch;
        disposition
    }

    /// Element this backend is mounted into (`None` before mount).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn mount_root(&self) -> Option<&web_sys::Element> {
        self.mount_root.as_ref()
    }

    /// Returns the sandboxed browser `File` registered under `handle_id`, promoting it in the LRU.
    #[cfg(target_arch = "wasm32")]
    pub fn dropped_file(&self, handle_id: u64) -> Option<web_sys::File> {
        self.dropped_files.borrow_mut().get(handle_id).cloned()
    }

    /// Starts an async `File.arrayBuffer()` read for a dropped file handle (`Promise<ArrayBuffer>`).
    #[cfg(target_arch = "wasm32")]
    pub fn read_dropped_file(&self, handle_id: u64) -> Option<js_sys::Promise> {
        let file = self.dropped_file(handle_id)?;
        let blob: &web_sys::Blob = file.as_ref();
        Some(blob.array_buffer())
    }

    /// Number of currently cached dropped browser `File` handles (bounded to `MAX_DROPPED_FILES`).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn dropped_file_count(&self) -> usize {
        self.dropped_files.borrow().len()
    }

    /// Returns `true` when lazy drag-source DOM listeners (`dragstart`/`dragend`/`drag`) are attached.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn has_drag_source_listeners(&self) -> bool {
        self.delegated_events
            .as_ref()
            .is_some_and(events_dom::RootEventDelegator::has_drag_source_listeners)
    }

    /// Returns `true` when lazy drop-target DOM listeners (`dragenter`/`dragover`/`dragleave`/`drop`) are attached.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn has_drop_target_listeners(&self) -> bool {
        self.delegated_events
            .as_ref()
            .is_some_and(events_dom::RootEventDelegator::has_drop_target_listeners)
    }

    #[inline]
    pub fn renderer(&self) -> &WebStoreRenderer {
        &self.renderer
    }

    #[inline]
    pub fn renderer_mut(&mut self) -> &mut WebStoreRenderer {
        &mut self.renderer
    }

    #[inline]
    pub fn stylesheet(&self) -> &StyleSheetCache {
        &self.stylesheet
    }

    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id.get()
    }

    #[inline]
    pub fn ime_guard(&self) -> &ImeCompositionGuard {
        &self.ime_guard
    }

    /// Mutably accesses the pending [`EventBatchBuf`] queue (for hosts/tests injecting events).
    #[inline]
    pub fn with_pending_events<R>(&mut self, f: impl FnOnce(&mut EventBatchBuf) -> R) -> R {
        f(&mut self.pending_events.borrow_mut())
    }

    #[inline]
    pub fn composite_fast_lane_hits(&self) -> u64 {
        self.renderer.composite_fast_lane_hits
    }

    #[inline]
    pub fn full_style_rebuilds(&self) -> u64 {
        self.renderer.full_style_rebuilds
    }

    fn warm_stylesheet(&mut self, store: &NodeStore, changes: &ChangeSet) {
        for &id in &changes.created {
            if store.is_live(id) {
                let _ = self.stylesheet.resolve_node(store, id, self.renderer.registry());
            }
        }
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if store.is_live(id) && fx != nve_abi::table::effect::COMPOSITE {
                let _ = self.stylesheet.resolve_node(store, id, self.renderer.registry());
            }
        }
    }

    fn sync_event_state(&mut self, store: &NodeStore, changes: &ChangeSet) {
        for &removed in &changes.removed {
            self.input_sync.borrow_mut().remove(removed);
        }
        self.event_state.borrow_mut().sync(store, changes, |_, _, _| {});
        self.sync_dom_listeners();
    }

    /// Re-attaches / detaches lazily delegated DOM listeners against the current subscriptions
    /// and registered key interceptors (no-op off `wasm32` or before mount).
    fn sync_dom_listeners(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(ref mut delegator) = self.delegated_events {
            delegator.sync_listeners(&self.event_state.borrow(), &self.live_elements);
        }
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
        let stats = self.renderer.commit(store, changes)?;
        #[cfg(target_arch = "wasm32")]
        let mut stats = {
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
                let plugin_muts = self.commit_live_dom(store, changes);
                stats.op_count += plugin_muts;
                stats.mutation_count += plugin_muts;
            } else {
                let plugin_muts = self.renderer.commit_plugins(store, changes, None, &[]);
                stats.op_count += plugin_muts;
                stats.mutation_count += plugin_muts;
                self.warm_stylesheet(store, changes);
            }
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

        if self.inspector.is_some() {
            let commit_us = stats.mount_us.max(stats.layout_us);
            self.record_inspector_commit(store, changes, stats.mutation_count, commit_us);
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
        if let Some(insp) = self.inspector.as_deref_mut() {
            insp.heat.clear();
            insp.sc_candidates.clear();
            #[cfg(target_arch = "wasm32")]
            if let Some(dom) = insp.dom.as_mut() {
                dom.reset_view();
            }
        }
    }
}
