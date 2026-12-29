//! Uniform plugin system (`WebTableSystem` + `WebTableRegistry`) and word-table `WebStoreRenderer`.
//!
//! `nativeview-backend-web` has **zero dependencies** on any capability module (`svg`, `canvas`, `blur`,
//! `webview`, `video`, `camera`, `web-element`, `web-html`, or 3P crates). Every capability
//! registers a [`WebTableSystem`] covering BOTH live DOM updates and SSR HTML emission uniformly.
//!
//! Key hot-path properties of [`WebStoreRenderer`]:
//! - **Deferred DOM creation**: elements are realized once at `commit`, after all tables for a
//!   newly created node are attached, so tags (`<svg>`, `<canvas>`, `<a>`, `<input>`, `<textarea>`,
//!   `<video>`, `<iframe>`, custom web elements) are chosen right on first insert with zero
//!   create-then-replace churn.
//! - **`COMPOSITE`-only fast lane**: when a node's changed effects are strictly `effect::COMPOSITE`
//!   (`opacity`, `z_index`, `Transform`), only the compositor style properties update — skipping
//!   layout CSS, structural class rehashing, attributes, and children reconciliation completely.

use std::sync::Arc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::table::effect;
use nativeview_tables::tables::{Transform, Typography, Visual};
use nativeview_engine::{BackendApplyStats, BackendError, StoreBackend};
use nativeview_store::{ChangeSet, EventBatchBuf, NodeId, NodeStore, TableSlot};

mod trait_impl;
pub use trait_impl::{register_lazy_web_systems, reset_committed_states};
#[cfg(target_arch = "wasm32")]
pub use trait_impl::ensure_surface_element;
mod caps;
pub mod css_lock;
#[cfg(target_arch = "wasm32")]
pub mod reduce_animations;
mod ctx;
mod decoration;
mod entry;
#[cfg(target_arch = "wasm32")]
mod fragments;
mod overlay;
mod registry;
mod role_tag;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod shadow;
mod slot_store;
mod ssr;
use crate::css::write_transform_css;
pub(crate) use entry::WebTableEntry;

#[cfg(any(feature = "ssr", all(target_arch = "wasm32", feature = "hydrate"), test))]
pub(crate) use ctx::INNER_HTML_HASH_ATTR;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) use ctx::needs_connected_sync_on_place;
#[cfg(test)]
pub(crate) use ctx::RetagElementSink;
#[cfg(all(test, feature = "hydrate", feature = "ssr", not(target_arch = "wasm32")))]
pub(crate) use ctx::should_write_inner_html;
#[cfg(all(feature = "hydrate", any(target_arch = "wasm32", test)))]
pub(crate) use ctx::parse_ssr_inner_hash;
pub use ctx::WebSystemCommitCtx;
#[cfg(target_arch = "wasm32")]
pub(crate) use ssr::direction_attr;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) use ssr::effective_tab_index;
#[cfg(feature = "ssr")]
pub(crate) use ssr::write_plugin_and_core_ssr_attrs;
pub use overlay::{DomOverlayCommitCtx, DomOverlayLayer};
pub(crate) use overlay::OverlaySlot;
pub use caps::{has_registered_backdrop_probes, node_has_backdrop_filter, WebTableCaps};
pub use registry::{WebTableRegistry, WebTableSystem, DECORATION_ATTR};
pub use crate::sanitize::{is_safe_custom_tag, is_safe_web_attr, is_safe_web_url};

/// Per-node retained DOM/mirror state maintained by [`WebStoreRenderer`].
#[derive(Debug, Clone)]
pub struct RealizedWebNode {
    /// Resolved HTML or SVG element tag name.
    pub tag: String,
    /// Optional XML namespace URI (e.g. SVG namespace).
    pub namespace: Option<&'static str>,
    /// Last committed opacity value (`0.0..=1.0`).
    pub opacity: f32,
    /// Last committed explicit `z-index`, if any.
    pub z_index: Option<i32>,
    /// Last committed CSS `transform:...;` declaration.
    pub transform_css: String,
    /// Number of full structural style flushes on this node.
    pub full_style_flushes: u64,
    /// Number of `COMPOSITE`-only fast-lane flushes on this node.
    pub composite_fast_flushes: u64,
    pub(crate) last_flushed_frame: u64,
}

/// Word-table `NodeStore` web renderer with deferred DOM creation, `COMPOSITE`-only fast lane,
/// uniform [`WebTableRegistry`] plugin dispatch, and deterministic SSR.
#[derive(Default)]
pub struct WebStoreRenderer {
    registry: WebTableRegistry,
    realized: HashMap<NodeId, RealizedWebNode>,
    slot_data: slot_store::DenseNodeSlotStore,
    write_seq: u64,
    /// Reusable O(1) per-node `u128` slot mask of slots committed during Step 2 (populated only
    /// when `retagged` is non-empty) so Step 2b skips already-committed slots in O(1).
    #[cfg(any(target_arch = "wasm32", test))]
    retag_committed_scratch: HashMap<NodeId, u128>,
    /// `(slot, node)` pairs queued by [`WebSystemCommitCtx::request_connected_sync`] or subtree sync.
    connected_sync: Vec<(TableSlot, NodeId)>,
    /// Native-only opt-in switch enabling `connected_sync` queueing in headless/cross-crate tests
    /// (off by default so SSR commits never accumulate undrained entries).
    #[cfg(not(target_arch = "wasm32"))]
    track_connected_sync: bool,
    /// Reusable drain-time per-node `u128` dedupe mask for `connected_sync`.
    #[cfg(any(target_arch = "wasm32", test))]
    connected_seen: HashMap<NodeId, u128>,
    /// Reusable DFS scratch stack for `queue_connected_sync_subtree`.
    #[cfg(any(target_arch = "wasm32", test))]
    connected_stack: Vec<NodeId>,
    /// Reusable per-commit visited guard for `queue_connected_sync_subtree` (keeps top-down mounts
    /// $O(N)$ instead of $O(N \cdot D)$; cleared once per commit in `drain_connected_sync`).
    #[cfg(any(target_arch = "wasm32", test))]
    connected_visited: nativeview_abi::hash::HashSet<NodeId>,
    #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
    pub(crate) deferred_controls: nativeview_abi::hash::HashSet<NodeId>,
    #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
    pub(crate) hydrating_nodes: nativeview_abi::hash::HashSet<NodeId>,
    /// What the live DOM sync last wrote onto each owned element ([INV:web-no-dom-readback]).
    #[cfg(target_arch = "wasm32")]
    pub(crate) dom_shadow: shadow::DomShadow,
    /// Pending events pushed by registered [`WebTableSystem`] plugins.
    pub events: EventBatchBuf,
    /// Cumulative count of `COMPOSITE`-only fast-lane node updates.
    pub composite_fast_lane_hits: u64,
    /// Cumulative count of full structural style rebuilds.
    pub full_style_rebuilds: u64,
}

impl WebStoreRenderer {
    /// Creates an empty renderer with ZERO built-in module special-casing.
    /// Register capability plugins uniformly via [`Self::with_table_system`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder method registering a [`WebTableSystem`] plugin.
    pub fn with_table_system<S: WebTableSystem>(mut self, system: S) -> Self {
        self.registry.register(system);
        self
    }

    /// Registers a [`WebTableSystem`] plugin onto the renderer's [`WebTableRegistry`].
    pub fn register_table_system<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        self.registry.register(system);
        self
    }

    /// Returns a shared reference to the installed [`WebTableRegistry`].
    pub fn registry(&self) -> &WebTableRegistry {
        &self.registry
    }

    /// Returns a mutable reference to the installed [`WebTableRegistry`].
    pub fn registry_mut(&mut self) -> &mut WebTableRegistry {
        &mut self.registry
    }

    /// Trims registered [`WebTableSystem`] plugin caches under OS/browser memory pressure.
    pub fn trim_memory(&self, level: nativeview_abi::MemoryPressureLevel) {
        #[cfg(target_arch = "wasm32")]
        self.dom_shadow.fragments.trim(level);
        self.registry.trim_memory(level);
    }

    /// Returns the headless/SSR retained DOM mirror for `id`.
    ///
    /// On mounted `wasm32` surfaces, [`crate::WebBackend::commit`] reconciles live DOM elements
    /// directly in `commit_live_dom` and skips `commit_core` (avoiding dead `RealizedWebNode`
    /// `String` mirror allocations), so this method returns `None` while mounted in a browser.
    pub fn realized(&self, id: NodeId) -> Option<&RealizedWebNode> {
        self.realized.get(&id)
    }

    /// The live sync's [`shadow::DomShadow`] together with `id`'s plugin-written attributes.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn shadow_and_plugin_attrs(&mut self, id: NodeId) -> (&mut shadow::DomShadow, &[(String, String)]) {
        (&mut self.dom_shadow, self.slot_data.effective_attrs(id))
    }

    /// Returns the effective plugin-written HTML attributes currently mirrored for `id`.
    pub fn plugin_attrs(&self, id: NodeId) -> &[(String, String)] {
        self.slot_data.effective_attrs(id)
    }

    /// Returns the plugin-written `innerHTML` string mirrored for `id`, if any.
    pub fn plugin_inner_html(&self, id: NodeId) -> Option<&str> {
        self.slot_data.inner_html(id)
    }

    /// Returns `true` when any plugin slot owns a trailing decoration child on `id`.
    #[inline]
    pub fn has_plugin_decorations(&self, id: NodeId) -> bool {
        self.slot_data.has_decorations(id)
    }

    /// Returns the tags of all plugin-owned decorations currently attached to `id`.
    pub fn plugin_decoration_tags(&self, id: NodeId) -> Vec<&str> {
        self.slot_data
            .get(id)
            .map_or_else(Vec::new, |d| d.decorations.iter().map(|e| e.tag.as_str()).collect())
    }

    /// Returns `true` when `el` is a Rust-owned decoration child of `id` (zero DOM attribute read-back).
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn is_decoration_element(&self, id: NodeId, el: &web_sys::Element) -> bool {
        self.slot_data.is_decoration_element(id, el)
    }

    /// Enables or disables recording [`WebSystemCommitCtx::request_connected_sync`] calls on
    /// non-wasm32 targets (for native plugin tests simulating a mounted DOM).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_track_connected_sync(&mut self, enabled: bool) {
        self.track_connected_sync = enabled;
    }

    /// Drains any pending `(slot, node)` connected-sync requests queued during commits.
    pub fn drain_connected_sync_requests(&mut self) -> Vec<(TableSlot, NodeId)> {
        std::mem::take(&mut self.connected_sync)
    }
}

impl RealizedWebNode {
    fn sync_visual_and_transform(&mut self, store: &NodeStore, id: NodeId, frame: u64) {
        if let Some(vis) = store.try_row::<Visual>(id) {
            self.opacity = vis.opacity();
            self.z_index = vis.z_index();
        }
        self.transform_css.clear();
        if let Some(tf) = store.try_row::<Transform>(id) {
            write_transform_css(tf, &mut self.transform_css);
        }
        self.last_flushed_frame = frame;
    }
}

impl WebStoreRenderer {
    pub(crate) fn commit_core(&mut self, store: &NodeStore, changes: &ChangeSet) -> u32 {
        let mut mutations = 0u32;
        for &id in &changes.removed {
            self.realized.remove(&id);
            mutations += 1;
        }
        for &id in &changes.created {
            let (tag, ns) = self.registry.resolve_tag(store, id);
            let mut node = RealizedWebNode {
                tag: tag.to_owned(), namespace: ns, opacity: 1.0, z_index: None,
                transform_css: String::new(), full_style_flushes: 1,
                composite_fast_flushes: 0, last_flushed_frame: changes.frame,
            };
            node.sync_visual_and_transform(store, id, changes.frame);
            self.realized.insert(id, node);
            self.full_style_rebuilds += 1;
            mutations += 1;
        }
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if !store.is_live(id) {
                continue;
            }
            if self.realized.get(&id).is_some_and(|n| n.last_flushed_frame == changes.frame) {
                continue;
            }
            let tag_ns = (fx != effect::COMPOSITE).then(|| self.registry.resolve_tag(store, id));
            let Some(node) = self.realized.get_mut(&id) else {
                continue;
            };
            node.sync_visual_and_transform(store, id, changes.frame);
            if let Some((tag, ns)) = tag_ns {
                if node.tag != tag || node.namespace != ns {
                    node.tag.clear();
                    node.tag.push_str(tag);
                    node.namespace = ns;
                }
                node.full_style_flushes += 1;
                self.full_style_rebuilds += 1;
            } else {
                node.composite_fast_flushes += 1;
                self.composite_fast_lane_hits += 1;
            }
            mutations += 1;
        }
        mutations
    }

    /// Invokes `f` for each plugin slot in `mask` in priority order while permitting `&mut self`
    /// mutations (cloning the `Arc` only for matched slots; 0/1-bit fast path).
    fn for_each_slot_in_mask(
        &mut self,
        mask: u128,
        mut f: impl FnMut(&mut Self, TableSlot, &Arc<dyn WebTableEntry>),
    ) {
        if mask == 0 {
            return;
        }
        if mask.is_power_of_two() {
            let slot = TableSlot(mask.trailing_zeros() as u8);
            if let Some(sys) = self.registry.get(slot).cloned() {
                f(self, slot, &sys);
            }
            return;
        }
        let mut rem = mask;
        let len = self.registry.len();
        for i in 0..len {
            let slot = self.registry.order_slots()[i];
            let bit = slot.bit();
            if (rem & bit) != 0 {
                rem &= !bit;
                if let Some(sys) = self.registry.get(slot).cloned() {
                    f(self, slot, &sys);
                }
                if rem == 0 {
                    break;
                }
            }
        }
    }

    /// Notifies stateful plugins (`WebTableCaps::REMOVE_NODE`) of removed nodes while their live
    /// DOM elements are still mounted, then drops all retained plugin state for those nodes.
    pub(crate) fn remove_plugins(
        &mut self,
        changes: &ChangeSet,
        id_scope: Option<&str>,
        #[cfg(target_arch = "wasm32")] live_elements: Option<&HashMap<NodeId, web_sys::Element>>,
    ) {
        if changes.removed.is_empty() || self.registry.is_empty() {
            return;
        }
        let remove_mask = self.registry.remove_node_mask();
        for &id in &changes.removed {
            if remove_mask != 0 {
                self.for_each_slot_in_mask(remove_mask, |this, slot, sys| {
                    let mut ctx = this.commit_ctx(
                        slot,
                        id_scope,
                        false,
                        false,
                        #[cfg(target_arch = "wasm32")]
                        live_elements.and_then(|m| m.get(&id)),
                    );
                    sys.remove_node(&mut ctx, id);
                });
            }
            self.slot_data.clear_node(id);
        }
    }

    #[inline]
    pub(super) fn commit_ctx<'a>(
        &'a mut self,
        current_slot: TableSlot,
        id_scope: Option<&'a str>,
        is_retagged: bool,
        hydration_deferred: bool,
        #[cfg(target_arch = "wasm32")] live_element: Option<&'a web_sys::Element>,
    ) -> WebSystemCommitCtx<'a> {
        WebSystemCommitCtx {
            events: &mut self.events,
            current_slot,
            registry: &self.registry,
            id_scope,
            slot_data: &mut self.slot_data,
            write_seq: &mut self.write_seq,
            #[cfg(target_arch = "wasm32")]
            live_element,
            #[cfg(target_arch = "wasm32")]
            dom_shadow: &mut self.dom_shadow,
            #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
            hydrating_nodes: &self.hydrating_nodes,
            is_retagged,
            hydration_deferred,
            #[cfg(not(target_arch = "wasm32"))]
            track_connected_sync: self.track_connected_sync,
            connected_sync: &mut self.connected_sync,
        }
    }

    /// Step 1: detach tables before retag mirror replay so detaching plugins are purged first.
    fn detach_plugins_step1(
        &mut self,
        changes: &ChangeSet,
        id_scope: Option<&str>,
        #[cfg(target_arch = "wasm32")] live_elements: Option<&HashMap<NodeId, web_sys::Element>>,
    ) -> u32 {
        if self.registry.is_empty() {
            return 0;
        }
        let remove_mask = self.registry.remove_node_mask();
        let mut mutations = 0u32;
        for tc in changes.tables() {
            if tc.detached.is_empty() {
                continue;
            }
            if let Some(sys) = self.registry.get(tc.slot).cloned() {
                let handles_remove = (remove_mask & tc.slot.bit()) != 0;
                for &nid in &tc.detached {
                    let mut ctx = self.commit_ctx(
                        tc.slot,
                        id_scope,
                        false,
                        false,
                        #[cfg(target_arch = "wasm32")]
                        live_elements.and_then(|m| m.get(&nid)),
                    );
                    if handles_remove {
                        sys.remove_node(&mut ctx, nid);
                    }
                    ctx.cleanup_current_slot(nid);
                    mutations += 1;
                }
            }
        }
        mutations
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn commit_one_plugin_node(
        &mut self,
        store: &NodeStore,
        sys: &dyn WebTableEntry,
        slot: TableSlot,
        nid: NodeId,
        dirty_words: u32,
        id_scope: Option<&str>,
        #[cfg(any(target_arch = "wasm32", test))] retagged: &[NodeId],
        #[cfg(target_arch = "wasm32")] live_elements: Option<&HashMap<NodeId, web_sys::Element>>,
    ) {
        #[cfg(any(target_arch = "wasm32", test))]
        let is_retagged = if !retagged.is_empty() {
            *self.retag_committed_scratch.entry(nid).or_default() |= slot.bit();
            retagged.contains(&nid)
        } else {
            false
        };
        #[cfg(not(any(target_arch = "wasm32", test)))]
        let is_retagged = false;
        #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
        let hydration_deferred = self.deferred_controls.contains(&nid);
        #[cfg(not(all(target_arch = "wasm32", feature = "hydrate")))]
        let hydration_deferred = false;
        let mut ctx = self.commit_ctx(slot, id_scope, is_retagged, hydration_deferred, #[cfg(target_arch = "wasm32")] live_elements.and_then(|m| m.get(&nid)));
        sys.commit_node(&mut ctx, store, nid, dirty_words);
    }

    /// Step 2: commit changed tables using real dirty masks, optionally recording committed pairs.
    #[allow(clippy::too_many_arguments)]
    fn commit_plugins_step2(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        id_scope: Option<&str>,
        #[cfg(any(target_arch = "wasm32", test))] retagged: &[NodeId],
        #[cfg(target_arch = "wasm32")] live_elements: Option<&HashMap<NodeId, web_sys::Element>>,
    ) -> u32 {
        if self.registry.is_empty() {
            return 0;
        }
        #[cfg(any(target_arch = "wasm32", test))]
        if !retagged.is_empty() {
            self.retag_committed_scratch.clear();
        }
        let mut mutations = 0u32;
        for tc in changes.tables() {
            let owner = self.registry.get(tc.slot).cloned();
            let watchers = self.registry.watchers_of(tc.slot);
            if owner.is_none() && watchers == 0 {
                continue;
            }
            let mut dispatch_sys = |this: &mut Self, sys: &Arc<dyn WebTableEntry>, own: bool| {
                let slot = sys.slot();
                let detached: &[NodeId] = if own { &[] } else { &tc.detached };
                for (nid, mask) in tc.iter().chain(detached.iter().map(|&nid| (nid, 0))) {
                    if !own && !(store.is_live(nid) && store.has_slot(nid, slot)) {
                        continue;
                    }
                    this.commit_one_plugin_node(store, sys.as_ref(), slot, nid, if own { mask } else { 0 }, id_scope, #[cfg(any(target_arch = "wasm32", test))] retagged, #[cfg(target_arch = "wasm32")] live_elements);
                    mutations += 1;
                }
            };
            if let Some(ref sys) = owner { dispatch_sys(self, sys, true); }
            if watchers != 0 {
                self.for_each_slot_in_mask(watchers, |this, _, sys| dispatch_sys(this, sys, false));
            }
        }
        mutations += self.commit_resource_changed_plugins(store, changes, id_scope, #[cfg(any(target_arch = "wasm32", test))] retagged, #[cfg(target_arch = "wasm32")] live_elements);
        // Re-commit `SSR_INNER` and `TAG` plugins when a node's child list changes so plugins
        // gated on `has_visual_children` (`ButtonWebSystem`, `ToggleWebSystem`, `ProgressWebSystem`)
        // clear/restore `plugin_inner_html` and tag-specific attrs before child reconciliation.
        let child_mask = self.registry.ssr_inner_mask() | self.registry.tag_providers_mask();
        if child_mask != 0 && !changes.children.is_empty() {
            for &nid in &changes.children {
                let active_child = if store.is_live(nid) { store.node_tables(nid).raw() & child_mask } else { 0 };
                self.for_each_slot_in_mask(active_child, |this, slot, sys| {
                    this.commit_one_plugin_node(store, sys.as_ref(), slot, nid, u32::MAX, id_scope, #[cfg(any(target_arch = "wasm32", test))] retagged, #[cfg(target_arch = "wasm32")] live_elements);
                    mutations += 1;
                });
            }
        }
        mutations
    }

    /// Unified Step 1 -> 2 -> 2a -> 2b plugin commit orchestrator shared by `wasm32` live DOM
    /// retag and native/wasm32 unit tests via [`ctx::RetagElementSink`].
    #[cfg(any(target_arch = "wasm32", test))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_plugins_active_with<E: ctx::RetagElementSink>(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        id_scope: Option<&str>,
        #[cfg(target_arch = "wasm32")] live_dom: Option<&HashMap<NodeId, web_sys::Element>>,
        retag_live: Option<&HashMap<NodeId, E>>,
        retagged: &[NodeId],
        on_sync: impl FnMut(&dyn WebTableEntry, NodeId, &str, &E),
    ) -> u32 {
        let written_after = self.write_seq;
        let mut mutations = self.detach_plugins_step1(changes, id_scope, #[cfg(target_arch = "wasm32")] live_dom);
        let active_retagged: &[NodeId] = if retag_live.is_some() { retagged } else { &[] };
        mutations += self.commit_plugins_step2(store, changes, id_scope, active_retagged, #[cfg(target_arch = "wasm32")] live_dom);
        if let Some(live) = retag_live && !retagged.is_empty() {
            let tag_mask = self.registry.tag_providers_mask();
            for &nid in retagged {
                let committed = self.retag_committed_scratch.get(&nid).copied().unwrap_or(0);
                let pending = if store.is_live(nid) { store.node_tables(nid).raw() & tag_mask & !committed } else { 0 };
                self.for_each_slot_in_mask(pending, |this, slot, sys| {
                    if sys.tag_name(store, nid).is_some() {
                        this.commit_one_plugin_node(store, sys.as_ref(), slot, nid, u32::MAX, id_scope, active_retagged, #[cfg(target_arch = "wasm32")] live_dom);
                        mutations += 1;
                    }
                });
            }
            self.replay_retagged_mirrors(retagged, live, written_after);
            ctx::dispatch_retagged_sync(&self.registry, store, retagged, live, &self.retag_committed_scratch, on_sync);
        }
        mutations
    }

    /// Replays resolved plugin mirrors and `sync_retagged_element` onto elements retagged AFTER
    /// Step 4 (such as Step-5 `resync_inline_subtree` `div <-> span`/`br` flips).
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn replay_retagged_nodes_with<E: ctx::RetagElementSink>(
        &self,
        store: &NodeStore,
        live: &HashMap<NodeId, E>,
        retagged: &[NodeId],
        on_sync: impl FnMut(&dyn WebTableEntry, NodeId, &str, &E),
    ) {
        if retagged.is_empty() {
            return;
        }
        self.replay_retagged_mirrors(retagged, live, u64::MAX);
        let empty: HashMap<NodeId, u128> = HashMap::default();
        ctx::dispatch_retagged_sync(&self.registry, store, retagged, live, &empty, on_sync);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn replay_retagged_nodes(
        &self,
        store: &NodeStore,
        live: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
    ) {
        self.replay_retagged_nodes_with(store, live, retagged, |sys, nid, tag, el| {
            sys.sync_retagged_element(store, nid, tag, el);
        });
    }

    pub(crate) fn commit_plugins_active(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        id_scope: Option<&str>,
        #[cfg(target_arch = "wasm32")] live_elements: Option<&HashMap<NodeId, web_sys::Element>>,
        #[cfg(target_arch = "wasm32")] retagged: &[NodeId],
    ) -> u32 {
        #[cfg(target_arch = "wasm32")]
        {
            self.commit_plugins_active_with(store, changes, id_scope, live_elements, live_elements, retagged, |sys, nid, tag, el| {
                sys.sync_retagged_element(store, nid, tag, el);
            })
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut mutations = self.detach_plugins_step1(changes, id_scope);
            mutations += self.commit_plugins_step2(store, changes, id_scope, #[cfg(test)] &[]);
            mutations
        }
    }

    pub(crate) fn commit_plugins(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        id_scope: Option<&str>,
        #[cfg(target_arch = "wasm32")] live_elements: Option<&HashMap<NodeId, web_sys::Element>>,
        #[cfg(target_arch = "wasm32")] retagged: &[NodeId],
    ) -> u32 {
        self.remove_plugins(changes, id_scope, #[cfg(target_arch = "wasm32")] live_elements);
        self.commit_plugins_active(store, changes, id_scope, #[cfg(target_arch = "wasm32")] live_elements, #[cfg(target_arch = "wasm32")] retagged)
    }
}

impl StoreBackend for WebStoreRenderer {
    fn name(&self) -> &'static str {
        "web-store"
    }

    fn set_viewport(&mut self, _surface_id: nativeview_abi::SurfaceId, _viewport: nativeview_engine::Viewport) {}

    fn commit(&mut self, store: &NodeStore, changes: &ChangeSet) -> Result<BackendApplyStats, BackendError> {
        let mut mutations = self.commit_core(store, changes);
        mutations += self.commit_plugins(store, changes, None, #[cfg(target_arch = "wasm32")] None, #[cfg(target_arch = "wasm32")] &[]);
        let _ = Typography::KEY;
        Ok(BackendApplyStats { op_count: mutations, mutation_count: mutations, ..Default::default() })
    }

    fn reset(&mut self) {
        self.registry.reset();
        self.realized.clear();
        self.slot_data.clear();
        self.write_seq = 0;
        #[cfg(any(target_arch = "wasm32", test))]
        self.retag_committed_scratch.clear();
        self.connected_sync.clear();
        #[cfg(any(target_arch = "wasm32", test))]
        self.connected_seen.clear();
        #[cfg(any(target_arch = "wasm32", test))]
        self.connected_stack.clear();
        #[cfg(any(target_arch = "wasm32", test))]
        self.connected_visited.clear();
        #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
        self.deferred_controls.clear();
        #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
        self.hydrating_nodes.clear();
        self.events.clear();
    }
}

