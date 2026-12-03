//! Uniform plugin system (`WebTableSystem` + `WebTableRegistry`) and word-table `WebStoreRenderer`.
//!
//! `nve-backend-web` has **zero dependencies** on any capability module (`svg`, `canvas`, `blur`,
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

use nve_abi::hash::HashMap;
use nve_abi::table::effect;
use nve_tables::tables::{Transform, Typography, Visual};
use nve_engine::{BackendApplyStats, BackendError, StoreBackend};
use nve_store::{ChangeSet, EventBatchBuf, NodeId, NodeStore, TableSlot};

#[path = "table_system_ctx.rs"]
mod ctx;
#[path = "table_system_registry.rs"]
mod registry;
#[path = "table_system_ssr.rs"]
mod ssr;

#[cfg(any(target_arch = "wasm32", feature = "ssr", test))]
pub(crate) use ctx::INNER_HTML_HASH_ATTR;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) use ctx::needs_connected_sync_on_place;
#[cfg(test)]
pub(crate) use ctx::{should_write_inner_html, RetagElementSink};
pub use ctx::WebSystemCommitCtx;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) use ssr::effective_tab_index;
#[cfg(feature = "ssr")]
pub(crate) use ssr::write_core_ssr_attrs;
pub use registry::{WebTableCaps, WebTableRegistry, WebTableSystem};
pub use crate::sanitize::{is_safe_custom_tag, is_safe_web_attr, is_safe_web_url};

/// Per-node retained DOM/mirror state maintained by [`WebStoreRenderer`].
#[derive(Debug, Clone)]
pub struct RealizedWebNode {
    pub tag: String,
    pub namespace: Option<&'static str>,
    pub opacity: f32,
    pub z_index: Option<i32>,
    pub transform_css: String,
    pub full_style_flushes: u64,
    pub composite_fast_flushes: u64,
    pub(crate) last_flushed_frame: u64,
}

/// Word-table `NodeStore` web renderer with deferred DOM creation, `COMPOSITE`-only fast lane,
/// uniform [`WebTableRegistry`] plugin dispatch, and deterministic SSR.
#[derive(Default)]
pub struct WebStoreRenderer {
    registry: WebTableRegistry,
    realized: HashMap<NodeId, RealizedWebNode>,
    slot_data: registry::DenseNodeSlotStore,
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
    connected_visited: nve_abi::hash::HashSet<NodeId>,
    pub events: EventBatchBuf,
    pub composite_fast_lane_hits: u64,
    pub full_style_rebuilds: u64,
}

impl WebStoreRenderer {
    /// Creates an empty renderer with ZERO built-in module special-casing.
    /// Register capability plugins uniformly via [`Self::with_table_system`].
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_table_system<S: WebTableSystem>(mut self, system: S) -> Self {
        self.registry.register(system);
        self
    }

    pub fn register_table_system<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        self.registry.register(system);
        self
    }

    pub fn registry(&self) -> &WebTableRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut WebTableRegistry {
        &mut self.registry
    }

    /// Returns the headless/SSR retained DOM mirror for `id`.
    ///
    /// On mounted `wasm32` surfaces, [`crate::WebBackend::commit`] reconciles live DOM elements
    /// directly in `commit_live_dom` and skips `commit_core` (avoiding dead `RealizedWebNode`
    /// `String` mirror allocations), so this method returns `None` while mounted in a browser.
    pub fn realized(&self, id: NodeId) -> Option<&RealizedWebNode> {
        self.realized.get(&id)
    }

    pub fn plugin_attrs(&self, id: NodeId) -> &[(String, String)] {
        self.slot_data.effective_attrs(id)
    }

    pub fn plugin_inner_html(&self, id: NodeId) -> Option<&str> {
        self.slot_data.inner_html(id)
    }

    pub fn plugin_inline_css(&self, id: NodeId) -> Option<&str> {
        self.slot_data.effective_inline_css(id)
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

pub(crate) fn write_transform_css(tf: nve_tables::tables::TransformRef<'_>, out: &mut String) {
    use core::fmt::Write as _;
    let (tx, ty) = (tf.translate_x(), tf.translate_y());
    let (sx, sy) = (tf.scale_x(), tf.scale_y());
    let rot = tf.rotate_deg();
    if tx != 0.0 || ty != 0.0 || sx != 1.0 || sy != 1.0 || rot != 0.0 {
        let _ = write!(
            out,
            "transform:translate({tx}px,{ty}px) scale({sx},{sy}) rotate({rot}deg);"
        );
    }
}

impl WebStoreRenderer {
    pub(crate) fn commit_core(&mut self, store: &NodeStore, changes: &ChangeSet) -> u32 {
        let mut mutations = 0u32;

        // 1. Remove destroyed nodes from mirror state.
        for &id in &changes.removed {
            self.realized.remove(&id);
            mutations += 1;
        }

        // 2. Deferred DOM creation: realize newly created nodes ONCE now that all initial tables exist.
        for &id in &changes.created {
            let (tag, ns) = self.registry.resolve_tag(store, id);
            let opacity = store.try_row::<Visual>(id).map_or(1.0, |v| v.opacity());
            let z_index = store.try_row::<Visual>(id).and_then(|v| v.z_index());
            let mut tf_css = String::new();
            if let Some(tf) = store.try_row::<Transform>(id) {
                write_transform_css(tf, &mut tf_css);
            }
            self.realized.insert(
                id,
                RealizedWebNode {
                    tag: tag.to_owned(),
                    namespace: ns,
                    opacity,
                    z_index,
                    transform_css: tf_css,
                    full_style_flushes: 1,
                    composite_fast_flushes: 0,
                    last_flushed_frame: changes.frame,
                },
            );
            self.full_style_rebuilds += 1;
            mutations += 1;
        }

        // 3. Process touched nodes: COMPOSITE-only fast lane vs full style/realize update.
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if !store.is_live(id) {
                continue;
            }
            if let Some(node) = self.realized.get(&id)
                && node.last_flushed_frame == changes.frame
            {
                continue;
            }
            if fx == effect::COMPOSITE {
                if let Some(node) = self.realized.get_mut(&id) {
                    if let Some(vis) = store.try_row::<Visual>(id) {
                        node.opacity = vis.opacity();
                        node.z_index = vis.z_index();
                    }
                    node.transform_css.clear();
                    if let Some(tf) = store.try_row::<Transform>(id) {
                        write_transform_css(tf, &mut node.transform_css);
                    }
                    node.composite_fast_flushes += 1;
                    node.last_flushed_frame = changes.frame;
                    self.composite_fast_lane_hits += 1;
                    mutations += 1;
                }
                continue;
            }

            // Full update (including tag re-realization whenever `resolve_tag` changed, e.g.
            // `TextContent` attach/detach or `<br>` transitions without `effect::REALIZE`).
            let (tag, ns) = self.registry.resolve_tag(store, id);
            if let Some(node) = self.realized.get_mut(&id) {
                if node.tag != tag || node.namespace != ns {
                    node.tag.clear();
                    node.tag.push_str(tag);
                    node.namespace = ns;
                }
                if let Some(vis) = store.try_row::<Visual>(id) {
                    node.opacity = vis.opacity();
                    node.z_index = vis.z_index();
                }
                node.transform_css.clear();
                if let Some(tf) = store.try_row::<Transform>(id) {
                    write_transform_css(tf, &mut node.transform_css);
                }
                node.full_style_flushes += 1;
                node.last_flushed_frame = changes.frame;
                self.full_style_rebuilds += 1;
                mutations += 1;
            }
        }

        mutations
    }

    /// Invokes `f` for each plugin slot in `mask` in priority order while permitting `&mut self`
    /// mutations (cloning the `Arc` only for matched slots; 0/1-bit fast path).
    fn for_each_slot_in_mask(
        &mut self,
        mask: u128,
        mut f: impl FnMut(&mut Self, TableSlot, &Arc<dyn WebTableSystem>),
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
    fn commit_ctx<'a>(
        &'a mut self,
        current_slot: TableSlot,
        id_scope: Option<&'a str>,
        is_retagged: bool,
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
            is_retagged,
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
        let record_committed = !retagged.is_empty();
        #[cfg(any(target_arch = "wasm32", test))]
        if record_committed {
            self.retag_committed_scratch.clear();
        }
        let mut mutations = 0u32;
        for tc in changes.tables() {
            let owner = self.registry.get(tc.slot).cloned();
            let watchers = self.registry.watchers_of(tc.slot);
            if owner.is_none() && watchers == 0 {
                continue;
            }
            let mut dispatch_sys = |this: &mut Self, sys: &Arc<dyn WebTableSystem>, own: bool| {
                let slot = sys.slot();
                let detached: &[NodeId] = if own { &[] } else { &tc.detached };
                for (nid, mask) in tc.iter().chain(detached.iter().map(|&nid| (nid, 0))) {
                    if !own && !(store.is_live(nid) && store.has_slot(nid, slot)) {
                        continue;
                    }
                    #[cfg(any(target_arch = "wasm32", test))]
                    if record_committed {
                        *this.retag_committed_scratch.entry(nid).or_default() |= slot.bit();
                    }
                    #[cfg(any(target_arch = "wasm32", test))]
                    let is_retagged = record_committed && retagged.contains(&nid);
                    #[cfg(not(any(target_arch = "wasm32", test)))]
                    let is_retagged = false;
                    let mut ctx = this.commit_ctx(
                        slot,
                        id_scope,
                        is_retagged,
                        #[cfg(target_arch = "wasm32")]
                        live_elements.and_then(|m| m.get(&nid)),
                    );
                    sys.commit_node(&mut ctx, store, nid, if own { mask } else { 0 });
                    mutations += 1;
                }
            };
            if let Some(ref sys) = owner {
                dispatch_sys(self, sys, true);
            }
            if watchers != 0 {
                self.for_each_slot_in_mask(watchers, |this, _, sys| {
                    dispatch_sys(this, sys, false);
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
        on_sync: impl FnMut(&dyn WebTableSystem, NodeId, &E),
    ) -> u32 {
        let written_after = self.write_seq;
        let mut mutations = self.detach_plugins_step1(
            changes,
            id_scope,
            #[cfg(target_arch = "wasm32")] live_dom,
        );
        let active_retagged: &[NodeId] = if retag_live.is_some() { retagged } else { &[] };
        mutations += self.commit_plugins_step2(
            store,
            changes,
            id_scope,
            active_retagged,
            #[cfg(target_arch = "wasm32")] live_dom,
        );
        if let Some(live) = retag_live
            && !retagged.is_empty()
        {
            self.replay_retagged_mirrors(retagged, live, written_after);
            ctx::dispatch_retagged_sync(
                &self.registry,
                store,
                retagged,
                live,
                &self.retag_committed_scratch,
                on_sync,
            );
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
        on_sync: impl FnMut(&dyn WebTableSystem, NodeId, &E),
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
        self.replay_retagged_nodes_with(store, live, retagged, |sys, nid, el| {
            sys.sync_retagged_element(store, nid, el);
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
            self.commit_plugins_active_with(store, changes, id_scope, live_elements, live_elements, retagged, |sys, nid, el| {
                sys.sync_retagged_element(store, nid, el);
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
        self.remove_plugins(
            changes,
            id_scope,
            #[cfg(target_arch = "wasm32")]
            live_elements,
        );
        self.commit_plugins_active(
            store,
            changes,
            id_scope,
            #[cfg(target_arch = "wasm32")]
            live_elements,
            #[cfg(target_arch = "wasm32")]
            retagged,
        )
    }
}

impl StoreBackend for WebStoreRenderer {
    fn name(&self) -> &'static str {
        "web-store"
    }

    fn set_viewport(&mut self, _surface_id: nve_abi::SurfaceId, _viewport: nve_engine::Viewport) {}

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        let mut mutations = self.commit_core(store, changes);
        mutations += self.commit_plugins(
            store,
            changes,
            None,
            #[cfg(target_arch = "wasm32")]
            None,
            #[cfg(target_arch = "wasm32")]
            &[],
        );

        // Ensure Typography is referenced cleanly if needed.
        let _ = Typography::KEY;

        Ok(BackendApplyStats {
            op_count: mutations,
            mutation_count: mutations,
            ..Default::default()
        })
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
        self.events.clear();
    }
}

/// Borrowed commit context passed to [`DomOverlayLayer::on_commit`].
pub struct DomOverlayCommitCtx<'a> {
    pub store: &'a NodeStore,
    pub changes: &'a ChangeSet,
    pub mutation_count: u32,
    pub commit_us: u64,
    #[cfg(target_arch = "wasm32")]
    pub mount_root: Option<&'a web_sys::Element>,
    #[cfg(target_arch = "wasm32")]
    pub live_elements: &'a HashMap<NodeId, web_sys::Element>,
}

/// Optional post-commit DOM overlay hook (e.g. visual layout inspector).
///
/// [`crate::WebBackend`] stores an attached layer inside `Option<Box<OverlaySlot>>` (`8 B`, 1
/// null-check branch when idle).
pub trait DomOverlayLayer {
    /// Called at the end of [`crate::WebBackend::commit`]. Returns `false` if the layer closed
    /// itself and should be detached by [`crate::WebBackend`].
    fn on_commit(&mut self, ctx: DomOverlayCommitCtx<'_>) -> bool;

    /// Called when [`crate::WebBackend::reset`] clears the live DOM.
    fn on_reset(&mut self);

    /// Downcast handle for host-side layer control.
    fn as_any(&self) -> &dyn std::any::Any;

    /// Mutable downcast handle for host-side layer control.
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

/// Thin indirection so `Option<Box<OverlaySlot>>` stays 1 pointer (`8 B`) on [`crate::WebBackend`].
pub(crate) struct OverlaySlot(pub(crate) Box<dyn DomOverlayLayer>);

