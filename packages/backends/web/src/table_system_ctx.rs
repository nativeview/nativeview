//! Per-commit mutable context ([`WebSystemCommitCtx`]) passed into [`super::WebTableSystem`] hooks.

use nve_abi::hash::HashMap;
use nve_store::{EventBatchBuf, IndexVec, NodeId, NodeIndex, TableSlot};

#[cfg(any(target_arch = "wasm32", test))]
use crate::table_system::WebStoreRenderer;
use crate::table_system::WebTableRegistry;

/// SSR attribute carrying the 16-hex XXH64 digest of plugin-owned inner HTML so the first
/// hydrated commit skips clobbering matching server-rendered DOM subtrees.
#[cfg(any(target_arch = "wasm32", feature = "ssr", test))]
pub(crate) const INNER_HTML_HASH_ATTR: &str = "data-nve-html-hash";

/// Whether `set_inner_html` must write to the live DOM element: skips when non-retagged and
/// either (a) the Rust `inner_html` mirror already equals `html`, or (b) an adopted SSR element's
/// `data-nve-html-hash` matches `xxh64(html.as_bytes(), 0)`.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn should_write_inner_html(is_retagged: bool, mirror: Option<&str>, ssr_hash_attr: Option<&str>, html: &str) -> bool {
    is_retagged
        || (mirror != Some(html)
            && !ssr_hash_attr.is_some_and(|hex| u64::from_str_radix(hex, 16).is_ok_and(|h| h == nve_abi::xxh64(html.as_bytes(), 0))))
}

/// Whether placing `cid` via a non-state-preserving insert into a connected parent needs a
/// connected-sync subtree walk. Childless newly created leaves already committed in Step 4 (where
/// plugins call `request_connected_sync` when needed) and have no pre-existing descendants.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn needs_connected_sync_on_place(
    created: &nve_abi::hash::HashSet<NodeId>,
    store: &nve_store::NodeStore,
    cid: NodeId,
) -> bool {
    !(created.contains(&cid) && store.children(cid).is_empty())
}

#[cfg(any(target_arch = "wasm32", test))]
impl WebStoreRenderer {
    /// Queues [`super::WebTableSystem::sync_connected`] for every plugin table on `node` (its
    /// element was retagged, so imperative state such as the top layer must be re-applied).
    pub(crate) fn queue_connected_sync_node(&mut self, store: &nve_store::NodeStore, node: NodeId) {
        let active = self.registry.active_mask(store, node);
        if active == 0 {
            return;
        }
        let connected_sync = &mut self.connected_sync;
        self.registry.for_each_in_mask(active, |sys| {
            connected_sync.push((sys.slot(), node));
        });
    }

    /// [`Self::queue_connected_sync_node`] for `root` and every descendant not yet visited during
    /// this commit: a fallback DOM move of `root` ran the removing steps on its whole subtree (a
    /// `Dialog`'s scrim wrapper moving evicts the `<dialog>` inside it from the top layer). The
    /// reusable per-commit `connected_visited` set ensures $O(N)$ worst-case traversal even on
    /// top-down `NVE2` child lists, with zero steady-state allocations. Returns newly visited count.
    pub(crate) fn queue_connected_sync_subtree(
        &mut self,
        store: &nve_store::NodeStore,
        root: NodeId,
    ) -> usize {
        if self.registry.is_empty() || !self.connected_visited.insert(root) {
            return 0;
        }
        let mut stack = std::mem::take(&mut self.connected_stack);
        stack.clear();
        stack.push(root);
        let mut visited = 0usize;
        while let Some(node) = stack.pop() {
            visited += 1;
            self.queue_connected_sync_node(store, node);
            for &child in store.children(node).iter().rev() {
                if self.connected_visited.insert(child) {
                    stack.push(child);
                }
            }
        }
        self.connected_stack = stack;
        visited
    }

    /// Target-neutral connected-sync drainer shared by `wasm32` Step 6 and native unit tests.
    /// Clears the per-commit `connected_visited` guard and invokes `on_sync` once per `(slot, node)`
    /// (first-queued order, so top-layer stacking follows request order) for still-live nodes.
    pub(crate) fn drain_connected_sync<E>(
        &mut self,
        store: &nve_store::NodeStore,
        live: &HashMap<NodeId, E>,
        mut on_sync: impl FnMut(&dyn crate::table_system::WebTableSystem, NodeId, &E),
    ) {
        if !self.connected_visited.is_empty() {
            self.connected_visited.clear();
        }
        if !self.connected_seen.is_empty() {
            self.connected_seen.clear();
        }
        for entry @ (slot, node) in self.connected_sync.drain(..) {
            if self.connected_seen.insert(entry)
                && store.is_live(node)
                && let (Some(sys), Some(el)) = (self.registry.get(slot), live.get(&node))
            {
                on_sync(sys.as_ref(), node, el);
            }
        }
    }

    /// Drains the queued connected syncs once the commit has connected and placed every element,
    /// calling [`super::WebTableSystem::sync_connected`] once per `(slot, node)` (first-queued
    /// order, so top-layer stacking follows request order) for still-live nodes. Pushes never
    /// scan; duplicates coalesce here in O(1) each.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn sync_connected_plugins(
        &mut self,
        store: &nve_store::NodeStore,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        self.drain_connected_sync(store, live, |sys, node, el| {
            sys.sync_connected(store, node, el);
        });
    }
}

/// Attribute value owned by a single `(NodeId, TableSlot)` tagged with its global write sequence.
pub(crate) struct OwnedAttr {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) seq: u64,
}

/// Inline CSS string owned by a single `(NodeId, TableSlot)` tagged with its global write sequence.
pub(crate) struct OwnedInlineCss {
    pub(crate) css: String,
    pub(crate) seq: u64,
}

pub(crate) struct NodeSlotAttrs { pub(crate) slot: TableSlot, pub(crate) attrs: Vec<OwnedAttr> }
pub(crate) struct NodeSlotInlineCss { pub(crate) slot: TableSlot, pub(crate) css: OwnedInlineCss }

#[derive(Default)]
pub(crate) struct NodeSlotData {
    pub(crate) owner: NodeId,
    pub(crate) attrs: Vec<NodeSlotAttrs>,
    pub(crate) inline_css: Vec<NodeSlotInlineCss>,
}

/// Dense `NodeIndex`-indexed per-slot plugin attribute and inline-CSS ownership storage
/// (zero `HashMap<(NodeId, TableSlot), ...>`, `[INV:zero-overhead-component-dispatch]`).
#[derive(Default)]
pub(crate) struct DenseNodeSlotStore { nodes: IndexVec<NodeIndex, NodeSlotData> }

impl DenseNodeSlotStore {
    #[inline] fn get(&self, node: NodeId) -> Option<&NodeSlotData> { self.nodes.get(node.node_index()).filter(|d| d.owner == node) }
    #[inline] fn get_mut(&mut self, node: NodeId) -> Option<&mut NodeSlotData> { self.nodes.get_mut(node.node_index()).filter(|d| d.owner == node) }
    #[inline] pub(crate) fn clear(&mut self) { self.nodes.truncate(0); }

    #[inline]
    fn entry_mut(&mut self, node: NodeId) -> &mut NodeSlotData {
        let idx = node.node_index();
        while self.nodes.len() <= idx.as_usize() { self.nodes.push(NodeSlotData::default()); }
        let d = &mut self.nodes[idx];
        if d.owner != node { d.owner = node; d.attrs.clear(); d.inline_css.clear(); }
        d
    }

    #[inline]
    pub(crate) fn clear_node(&mut self, node: NodeId) {
        if let Some(d) = self.get_mut(node) { d.owner = NodeId::NULL; d.attrs.clear(); d.inline_css.clear(); }
    }

    #[inline] fn attrs_of(&self, node: NodeId, slot: TableSlot) -> Option<&[OwnedAttr]> { self.get(node)?.attrs.iter().find(|e| e.slot == slot).map(|e| e.attrs.as_slice()) }
    #[inline] fn attrs_mut(&mut self, node: NodeId, slot: TableSlot) -> Option<&mut Vec<OwnedAttr>> { self.get_mut(node)?.attrs.iter_mut().find(|e| e.slot == slot).map(|e| &mut e.attrs) }

    #[inline]
    fn attrs_or_insert(&mut self, node: NodeId, slot: TableSlot) -> &mut Vec<OwnedAttr> {
        let d = self.entry_mut(node);
        if let Some(pos) = d.attrs.iter().position(|e| e.slot == slot) { return &mut d.attrs[pos].attrs; }
        d.attrs.push(NodeSlotAttrs { slot, attrs: Vec::new() });
        &mut d.attrs.last_mut().expect("pushed").attrs
    }

    #[inline]
    fn remove_attrs(&mut self, node: NodeId, slot: TableSlot) -> Option<Vec<OwnedAttr>> {
        let d = self.get_mut(node)?;
        Some(d.attrs.swap_remove(d.attrs.iter().position(|e| e.slot == slot)?).attrs)
    }

    #[inline]
    fn prune_empty_attrs(&mut self, node: NodeId, slot: TableSlot) {
        if let Some(d) = self.get_mut(node)
            && let Some(pos) = d.attrs.iter().position(|e| e.slot == slot && e.attrs.is_empty())
        { d.attrs.swap_remove(pos); }
    }

    #[inline]
    fn set_inline_css(&mut self, node: NodeId, slot: TableSlot, css: OwnedInlineCss) {
        let d = self.entry_mut(node);
        if let Some(e) = d.inline_css.iter_mut().find(|e| e.slot == slot) { e.css = css; }
        else { d.inline_css.push(NodeSlotInlineCss { slot, css }); }
    }

    #[inline]
    fn remove_inline_css(&mut self, node: NodeId, slot: TableSlot) -> Option<OwnedInlineCss> {
        let d = self.get_mut(node)?;
        Some(d.inline_css.swap_remove(d.inline_css.iter().position(|e| e.slot == slot)?).css)
    }

    #[inline]
    fn find_latest_other_attr(&self, node: NodeId, cur: TableSlot, name: &str) -> Option<(String, u64)> {
        self.get(node)?.attrs.iter().filter(|e| e.slot != cur)
            .filter_map(|e| e.attrs.iter().find(|a| a.name == name))
            .max_by_key(|a| a.seq).map(|a| (a.value.clone(), a.seq))
    }

    #[inline]
    fn has_newer_other_attr(&self, node: NodeId, cur: TableSlot, name: &str, owned_seq: u64) -> bool {
        self.get(node).is_some_and(|d| d.attrs.iter().filter(|e| e.slot != cur)
            .any(|e| e.attrs.iter().any(|a| a.name == name && a.seq > owned_seq)))
    }

    #[inline]
    fn find_latest_other_inline_css(&self, node: NodeId, cur: TableSlot) -> Option<(String, u64)> {
        self.get(node)?.inline_css.iter().filter(|e| e.slot != cur && !e.css.css.is_empty())
            .max_by_key(|e| e.css.seq).map(|e| (e.css.css.clone(), e.css.seq))
    }

    #[cfg(any(target_arch = "wasm32", test))]
    #[inline]
    pub(crate) fn latest_attr_seq(&self, node: NodeId, name: &str) -> u64 {
        self.get(node).map_or(0, |d| d.attrs.iter().flat_map(|e| e.attrs.iter().filter(|a| a.name == name)).map(|a| a.seq).max().unwrap_or(0))
    }

    #[cfg(any(target_arch = "wasm32", test))]
    #[inline]
    pub(crate) fn latest_inline_css_seq(&self, node: NodeId) -> u64 {
        self.get(node).map_or(0, |d| d.inline_css.iter().map(|e| e.css.seq).max().unwrap_or(0))
    }
}

/// Context passed into [`super::WebTableSystem`] hooks during `commit` and command dispatch.
pub struct WebSystemCommitCtx<'a> {
    pub attrs: &'a mut HashMap<NodeId, Vec<(String, String)>>,
    pub(crate) inner_html: &'a mut HashMap<NodeId, String>,
    pub inline_css: &'a mut HashMap<NodeId, String>,
    pub events: &'a mut EventBatchBuf,
    pub(crate) current_slot: TableSlot,
    pub(crate) registry: &'a WebTableRegistry,
    pub(crate) id_scope: Option<&'a str>,
    pub(crate) slot_data: &'a mut DenseNodeSlotStore,
    pub(crate) inner_html_owner: &'a mut HashMap<NodeId, (TableSlot, u64)>,
    pub(crate) write_seq: &'a mut u64,
    #[cfg(target_arch = "wasm32")]
    pub live_element: Option<&'a web_sys::Element>,
    pub(crate) is_retagged: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) track_connected_sync: bool,
    pub(crate) connected_sync: &'a mut Vec<(TableSlot, NodeId)>,
}

impl<'a> WebSystemCommitCtx<'a> {
    /// Returns the currently mirrored plugin `innerHTML` for `node`, if any.
    #[inline]
    pub fn current_inner_html(&self, node: NodeId) -> Option<&str> {
        self.inner_html.get(&node).map(String::as_str)
    }

    /// Returns the owning surface's optional DOM `id` / ARIA IDREF / CSS anchor scope prefix.
    #[inline]
    pub fn id_scope(&self) -> Option<&'a str> {
        self.id_scope
    }

    #[inline]
    fn next_seq(&mut self) -> u64 {
        *self.write_seq += 1;
        *self.write_seq
    }

    #[inline]
    /// Effective-value mirror write only (retag replay source); the live element is untouched.
    fn write_mirror_attr(&mut self, node: NodeId, name: &str, value: &str) {
        let list = self.attrs.entry(node).or_default();
        if let Some((_, v)) = list.iter_mut().find(|(k, _)| k == name) {
            v.clear();
            v.push_str(value);
        } else {
            list.push((name.to_owned(), value.to_owned()));
        }
    }

    fn write_effective_attr(&mut self, node: NodeId, name: &str, value: &str) {
        self.write_mirror_attr(node, name, value);
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = self.live_element {
            let _ = el.set_attribute(name, value);
        }
    }

    #[inline]
    fn remove_mirror_attr(&mut self, node: NodeId, name: &str) {
        if let Some(list) = self.attrs.get_mut(&node) {
            list.retain(|(k, _)| k != name);
            if list.is_empty() {
                self.attrs.remove(&node);
            }
        }
    }

    #[inline]
    fn restore_or_remove_attr(&mut self, node: NodeId, name: &str, removed_seq: u64) {
        match self.slot_data.find_latest_other_attr(node, self.current_slot, name) {
            Some((_, max_seq)) if max_seq > removed_seq => {}
            Some((fallback, _)) => self.write_effective_attr(node, name, &fallback),
            None => {
                self.remove_mirror_attr(node, name);
                #[cfg(target_arch = "wasm32")]
                if let Some(el) = self.live_element {
                    let _ = el.remove_attribute(name);
                }
            }
        }
    }

    #[inline]
    fn restore_or_remove_inline_css(&mut self, node: NodeId, removed_seq: u64) {
        match self.slot_data.find_latest_other_inline_css(node, self.current_slot) {
            Some((_, max_seq)) if max_seq > removed_seq => {}
            Some((fallback, _)) => {
                #[cfg(target_arch = "wasm32")]
                if let Some(el) = self.live_element {
                    let _ = el.set_attribute("data-nve-mod-style", &fallback);
                }
                self.inline_css.insert(node, fallback);
            }
            None => {
                self.inline_css.remove(&node);
                #[cfg(target_arch = "wasm32")]
                if let Some(el) = self.live_element {
                    let _ = el.remove_attribute("data-nve-mod-style");
                }
            }
        }
    }

    pub fn set_attr(&mut self, node: NodeId, name: &str, value: &str) {
        // Short-circuit unchanged steady-state writes ONLY for NVE-owned `data-*` attributes on
        // non-retagged elements when this slot already holds the newest `OwnedAttr::seq` for
        // `name` (never skip browser-mutable HTML attributes like `open`, and preserve multi-slot
        // `seq` ordering whenever another slot wrote `name` more recently).
        if !self.is_retagged
            && name.starts_with("data-")
            && let Some(owned_seq) = self
                .slot_data
                .attrs_of(node, self.current_slot)
                .and_then(|o| o.iter().find(|e| e.name == name && e.value == value))
                .map(|e| e.seq)
            && self.attrs.get(&node).is_some_and(|l| l.iter().any(|(k, v)| k == name && v == value))
            && !self.slot_data.has_newer_other_attr(node, self.current_slot, name, owned_seq)
        {
            return;
        }
        let seq = self.next_seq();
        self.write_effective_attr(node, name, value);
        let owned = self.slot_data.attrs_or_insert(node, self.current_slot);
        if let Some(entry) = owned.iter_mut().find(|e| e.name == name) {
            entry.value.clear();
            entry.value.push_str(value);
            entry.seq = seq;
        } else {
            owned.push(OwnedAttr { name: name.to_owned(), value: value.to_owned(), seq });
        }
    }

    pub fn remove_attr(&mut self, node: NodeId, name: &str) {
        let removed_seq = {
            let Some(owned) = self.slot_data.attrs_mut(node, self.current_slot) else {
                return;
            };
            let Some(pos) = owned.iter().position(|e| e.name == name) else {
                return;
            };
            owned.swap_remove(pos).seq
        };
        self.slot_data.prune_empty_attrs(node, self.current_slot);
        self.restore_or_remove_attr(node, name, removed_seq);
    }

    /// Removes every attribute previously written by the current plugin slot on `node` for which
    /// `keep(attr_name)` returns `false`, restoring any value still owned by another plugin slot.
    pub fn retain_slot_attrs(&mut self, node: NodeId, mut keep: impl FnMut(&str) -> bool) {
        let mut to_remove: Vec<(String, u64)> = Vec::new();
        if let Some(owned) = self.slot_data.attrs_mut(node, self.current_slot) {
            let mut i = 0;
            while i < owned.len() {
                if keep(&owned[i].name) {
                    i += 1;
                } else {
                    let removed = owned.swap_remove(i);
                    to_remove.push((removed.name, removed.seq));
                }
            }
        }
        self.slot_data.prune_empty_attrs(node, self.current_slot);
        for (removed, seq) in to_remove {
            self.restore_or_remove_attr(node, &removed, seq);
        }
    }

    pub fn set_inner_html(&mut self, node: NodeId, html: String) {
        let seq = self.next_seq();
        let mirror = self.inner_html.get(&node).map(String::as_str);
        let same = !self.is_retagged && mirror == Some(html.as_str());
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = self.live_element
            && !same
        {
            let ssr_hash = el.get_attribute(INNER_HTML_HASH_ATTR);
            if should_write_inner_html(self.is_retagged, mirror, ssr_hash.as_deref(), &html) {
                el.set_inner_html(&html);
            }
            if ssr_hash.is_some() {
                let _ = el.remove_attribute(INNER_HTML_HASH_ATTR);
            }
        }
        if !same {
            self.inner_html.insert(node, html);
        }
        self.inner_html_owner.insert(node, (self.current_slot, seq));
    }

    pub fn clear_inner_html(&mut self, node: NodeId) {
        let owned = self
            .inner_html_owner
            .get(&node)
            .is_some_and(|&(slot, _)| slot == self.current_slot);
        if owned {
            self.inner_html_owner.remove(&node);
            self.inner_html.remove(&node);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = self.live_element
            && (owned
                || (!self.inner_html_owner.contains_key(&node)
                    && el.has_attribute(INNER_HTML_HASH_ATTR)))
        {
            el.set_inner_html("");
            let _ = el.remove_attribute(INNER_HTML_HASH_ATTR);
        }
    }

    pub fn set_inline_css(&mut self, node: NodeId, css: String) {
        if css.is_empty() {
            let Some(removed) = self.slot_data.remove_inline_css(node, self.current_slot) else {
                return;
            };
            self.restore_or_remove_inline_css(node, removed.seq);
        } else {
            let seq = self.next_seq();
            #[cfg(target_arch = "wasm32")]
            if let Some(el) = self.live_element {
                let _ = el.set_attribute("data-nve-mod-style", &css);
            }
            self.slot_data.set_inline_css(node, self.current_slot, OwnedInlineCss { css: css.clone(), seq });
            self.inline_css.insert(node, css);
        }
    }

    /// Queues [`super::WebTableSystem::sync_connected`] for `node` (current slot), run in Step 6
    /// once child reconciliation has connected and placed every element (a Step-5 move would
    /// otherwise evict state applied earlier, e.g. `:modal`). Duplicate requests coalesce at
    /// drain time. No-op when no live DOM element is mounted (prevents unbounded queue growth).
    pub fn request_connected_sync(&mut self, node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        if self.live_element.is_none() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.track_connected_sync {
            return;
        }
        self.connected_sync.push((self.current_slot, node));
    }

    /// Drops the current slot's mirrored `name` on `node` WITHOUT touching the live element, for
    /// state the plugin now owns imperatively (a `<dialog>`'s `open`), so retag mirror replay
    /// never writes the stale value back. When an older write by another slot remains, the
    /// mirror falls back to it (mirror only: the live element stays plugin-owned).
    pub fn forget_attr(&mut self, node: NodeId, name: &str) {
        let mut removed_seq = None;
        if let Some(owned) = self.slot_data.attrs_mut(node, self.current_slot)
            && let Some(i) = owned.iter().position(|e| e.name == name)
        {
            removed_seq = Some(owned.swap_remove(i).seq);
        }
        self.slot_data.prune_empty_attrs(node, self.current_slot);
        match self.slot_data.find_latest_other_attr(node, self.current_slot, name) {
            None => self.remove_mirror_attr(node, name),
            Some((fallback, max_seq)) if removed_seq.is_some_and(|seq| max_seq < seq) => {
                self.write_mirror_attr(node, name, &fallback);
            }
            Some(_) => {}
        }
    }

    /// Synchronizes an attribute that defers to core table ownership: calls [`Self::forget_attr`]
    /// when `core_owned` is true (preserving live DOM written by core), else [`Self::set_attr`]
    /// for `Some(value)` or [`Self::remove_attr`] for `None`.
    #[inline]
    pub fn sync_fallback_attr(&mut self, node: NodeId, name: &str, core_owned: bool, value: Option<&str>) {
        match (core_owned, value) {
            (true, _) => self.forget_attr(node, name),
            (false, Some(v)) => self.set_attr(node, name, v),
            (false, None) => self.remove_attr(node, name),
        }
    }

    /// Element tag `node` resolves to across every registered plugin and the core tables.
    #[inline]
    pub fn resolved_tag<'s>(&self, store: &'s nve_store::NodeStore, node: NodeId) -> &'s str {
        self.registry.resolve_tag(store, node).0
    }

    /// Automatic cleanup when `current_slot` detaches from `node`: clears all attrs, `inner_html`,
    /// and `inline_css` owned by `current_slot` and restores any values still owned by other slots.
    pub(crate) fn cleanup_current_slot(&mut self, node: NodeId) {
        if let Some(owned) = self.slot_data.remove_attrs(node, self.current_slot) {
            for attr in owned {
                self.restore_or_remove_attr(node, &attr.name, attr.seq);
            }
        }
        self.clear_inner_html(node);
        if let Some(removed) = self.slot_data.remove_inline_css(node, self.current_slot) {
            self.restore_or_remove_inline_css(node, removed.seq);
        }
    }
}

/// Target-neutral DOM sink for replaying authoritative plugin mirrors onto retagged elements.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) trait RetagElementSink {
    fn set_attr(&self, name: &str, value: &str);
    fn set_inner_html(&self, html: &str);
}

#[cfg(target_arch = "wasm32")]
impl RetagElementSink for web_sys::Element {
    #[inline]
    fn set_attr(&self, name: &str, value: &str) {
        let _ = self.set_attribute(name, value);
    }

    #[inline]
    fn set_inner_html(&self, html: &str) {
        web_sys::Element::set_inner_html(self, html);
    }
}

#[cfg(any(target_arch = "wasm32", test))]
impl crate::table_system::WebStoreRenderer {
    /// Replays authoritative resolved plugin mirrors (`attrs`, `inline_css`, `inner_html`) onto
    /// freshly retagged DOM elements without disturbing `write_seq` or per-slot ownership.
    /// Effective values whose winning write has `seq > written_after` were written by this
    /// commit's Steps 1-2 straight onto the (already fresh) live element and are skipped.
    pub(crate) fn replay_retagged_mirrors<E: RetagElementSink>(
        &self,
        retagged: &[NodeId],
        live: &HashMap<NodeId, E>,
        written_after: u64,
    ) {
        for &nid in retagged {
            let Some(el) = live.get(&nid) else {
                continue;
            };
            if let Some(attrs) = self.plugin_attrs.get(&nid) {
                for (k, v) in attrs {
                    if self.slot_data.latest_attr_seq(nid, k) <= written_after {
                        el.set_attr(k, v);
                    }
                }
            }
            if let Some(css) = self.plugin_inline_css.get(&nid)
                && !css.is_empty()
                && self.slot_data.latest_inline_css_seq(nid) <= written_after
            {
                el.set_attr("data-nve-mod-style", css);
            }
            if let Some(html) = self.plugin_inner_html.get(&nid)
                && self.inner_html_owner.get(&nid).map_or(0, |&(_, seq)| seq) <= written_after
            {
                el.set_inner_html(html);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn latest_attr_seq_for_test(&self, node: NodeId, name: &str) -> u64 {
        self.slot_data.latest_attr_seq(node, name)
    }
}

/// Step 2b: O(1)-gated retag sync for attached tables not already committed in Step 2.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn dispatch_retagged_sync<E>(
    registry: &WebTableRegistry,
    store: &nve_store::NodeStore,
    retagged: &[NodeId],
    live: &HashMap<NodeId, E>,
    committed: &nve_abi::hash::HashSet<(TableSlot, NodeId)>,
    mut on_sync: impl FnMut(&dyn crate::table_system::WebTableSystem, NodeId, &E),
) {
    for &nid in retagged {
        let Some(el) = live.get(&nid) else {
            continue;
        };
        let active = registry.active_mask(store, nid);
        registry.for_each_in_mask(active, |sys| {
            let slot = sys.slot();
            if !committed.contains(&(slot, nid)) {
                on_sync(sys.as_ref(), nid, el);
            }
        });
    }
}
