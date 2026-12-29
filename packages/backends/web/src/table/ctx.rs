//! Per-commit mutable context ([`WebSystemCommitCtx`]) passed into [`super::WebTableSystem`] hooks.

#[cfg(any(target_arch = "wasm32", test))]
use nativeview_abi::hash::HashMap;
use nativeview_store::{EventBatchBuf, NodeId, TableSlot};

use crate::table_system::WebStoreRenderer;
use super::registry::WebTableRegistry;
use super::slot_store::{DenseNodeSlotStore, NodeSlotAttrs, OwnedAttr};

/// SSR attribute carrying the 16-hex XXH64 digest of plugin-owned inner HTML so the first
/// hydrated commit skips clobbering matching server-rendered DOM subtrees.
#[cfg(any(target_arch = "wasm32", feature = "ssr", test))]
pub(crate) const INNER_HTML_HASH_ATTR: &str = "data-nv-html-hash";

/// Whether `set_inner_html` must write to the live DOM element: skips when non-retagged and
/// either (a) the Rust `inner_html` mirror already equals `html`, or (b) an adopted SSR element's
/// `data-nv-html-hash` (parsed by [`parse_ssr_inner_hash`] at adoption) matches
/// `xxh64(html.as_bytes(), 0)`.
#[cfg(any(target_arch = "wasm32", all(test, feature = "hydrate", feature = "ssr")))]
#[inline]
pub(crate) fn should_write_inner_html(is_retagged: bool, mirror: Option<&str>, ssr_hash: Option<u64>, html: &str) -> bool {
    is_retagged || (mirror != Some(html) && ssr_hash.is_none_or(|hash| hash != nativeview_abi::xxh64(html.as_bytes(), 0)))
}

/// The `data-nv-html-hash` value of an adopted SSR element; malformed hex maps to 0, which
/// matches no real hash, so the plugin's inner HTML is written.
#[cfg(all(feature = "hydrate", any(target_arch = "wasm32", test)))]
pub(crate) fn parse_ssr_inner_hash(hex: &str) -> u64 {
    u64::from_str_radix(hex, 16).unwrap_or(0)
}

/// Whether placing `cid` via a non-state-preserving insert into a connected parent needs a
/// connected-sync subtree walk. Childless newly created leaves already committed in Step 4 (where
/// plugins call `request_connected_sync` when needed) and have no pre-existing descendants.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn needs_connected_sync_on_place(
    created: &nativeview_abi::hash::HashSet<NodeId>,
    store: &nativeview_store::NodeStore,
    cid: NodeId,
) -> bool {
    !(created.contains(&cid) && store.children(cid).is_empty())
}

#[cfg(any(target_arch = "wasm32", test))]
impl WebStoreRenderer {
    /// Queues [`super::WebTableSystem::sync_connected`] for every plugin table on `node` (its
    /// element was retagged, so imperative state such as the top layer must be re-applied).
    pub(crate) fn queue_connected_sync_node(&mut self, store: &nativeview_store::NodeStore, node: NodeId) {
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
    /// top-down `NV02` child lists, with zero steady-state allocations. Returns newly visited count.
    pub(crate) fn queue_connected_sync_subtree(
        &mut self,
        store: &nativeview_store::NodeStore,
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
        store: &nativeview_store::NodeStore,
        live: &HashMap<NodeId, E>,
        mut on_sync: impl FnMut(&dyn crate::table_system::WebTableEntry, NodeId, &E),
    ) {
        if !self.connected_visited.is_empty() {
            self.connected_visited.clear();
        }
        if !self.connected_seen.is_empty() {
            self.connected_seen.clear();
        }
        for (slot, node) in self.connected_sync.drain(..) {
            let mask = self.connected_seen.entry(node).or_default();
            let bit = slot.bit();
            if (*mask & bit) == 0 {
                *mask |= bit;
                if store.is_connected(node)
                    && let (Some(sys), Some(el)) = (self.registry.get(slot), live.get(&node))
                {
                    on_sync(sys.as_ref(), node, el);
                }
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
        store: &nativeview_store::NodeStore,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        self.drain_connected_sync(store, live, |sys, node, el| {
            if el.is_connected() { sys.sync_connected(store, node, el); }
        });
    }
}

/// Context passed into [`super::WebTableSystem`] hooks during `commit` and command dispatch.
pub struct WebSystemCommitCtx<'a> {
    /// Event batch buffer plugins can push synthetic events into during commit.
    pub events: &'a mut EventBatchBuf,
    pub(crate) current_slot: TableSlot,
    pub(crate) registry: &'a WebTableRegistry,
    pub(crate) id_scope: Option<&'a str>,
    pub(crate) slot_data: &'a mut DenseNodeSlotStore,
    pub(crate) write_seq: &'a mut u64,
    /// Live DOM element of the node being committed (`None` during SSR or before mount).
    #[cfg(target_arch = "wasm32")]
    pub live_element: Option<&'a web_sys::Element>,
    /// The core sync's record of `live_element`; plugin writes invalidate what they overwrite.
    #[cfg(target_arch = "wasm32")]
    pub(crate) dom_shadow: &'a mut super::shadow::DomShadow,
    #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
    pub(crate) hydrating_nodes: &'a nativeview_abi::hash::HashSet<NodeId>,
    pub(crate) is_retagged: bool,
    pub(crate) hydration_deferred: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) track_connected_sync: bool,
    pub(crate) connected_sync: &'a mut Vec<(TableSlot, NodeId)>,
}

impl<'a> WebSystemCommitCtx<'a> {
    /// Returns the currently mirrored plugin `innerHTML` for `node`, if any.
    #[inline]
    pub fn current_inner_html(&self, node: NodeId) -> Option<&str> {
        self.slot_data.inner_html(node)
    }

    /// Returns the owning surface's optional DOM `id` / ARIA IDREF / CSS anchor scope prefix.
    #[inline]
    pub fn id_scope(&self) -> Option<&'a str> {
        self.id_scope
    }

    /// Returns `true` when this node's live DOM element was freshly retagged during this commit.
    #[inline]
    pub fn is_retagged(&self) -> bool {
        self.is_retagged
    }

    /// Whether this commit is adopting an existing server-rendered element.
    pub fn is_hydrating(&self, _node: NodeId) -> bool {
        #[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
        { !self.is_retagged && self.dom_shadow.is_hydrating(_node) }
        #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
        { !self.is_retagged && self.hydrating_nodes.contains(&_node) }
        #[cfg(not(any(
            all(target_arch = "wasm32", feature = "hydrate"),
            all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr")
        )))]
        { false }
    }

    /// Returns `true` when this node is an adopted SSR form control still awaiting 3-way
    /// hydration reconciliation (plugins must preserve the user's pre-hydration DOM value).
    #[inline]
    pub fn is_hydration_deferred(&self) -> bool {
        self.hydration_deferred
    }

    #[inline]
    fn next_seq(&mut self) -> u64 {
        *self.write_seq += 1;
        *self.write_seq
    }

    #[inline]
    fn write_effective_attr(&mut self, node: NodeId, name: &str, value: &str) {
        self.slot_data.entry_mut(node).write_mirror_attr(name, value);
        self.write_dom_attr(node, name, Some(value));
    }

    /// Writes (`Some`) or removes `name` on the live element. A written name is the plugin's
    /// (the core skips names in the mirror); a removed core-owned name goes back to the core.
    #[inline]
    fn write_dom_attr(&mut self, _node: NodeId, _name: &str, _value: Option<&str>) {
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = self.live_element {
            match _value {
                Some(v) => {
                    #[cfg(feature = "hydrate")]
                    let skip = !self.is_retagged
                        && self.dom_shadow.take_matching_ssr_attr(_node, _name, v);
                    #[cfg(not(feature = "hydrate"))]
                    let skip = false;
                    if !skip {
                        let _ = el.set_attribute(_name, v);
                    }
                    self.dom_shadow.invalidate_attr(_node, _name);
                }
                None => {
                    #[cfg(feature = "hydrate")]
                    self.dom_shadow.clear_ssr_attr(_node, _name);
                    let _ = el.remove_attribute(_name);
                    self.dom_shadow.release_attr(_node, _name);
                }
            }
        }
    }

    #[inline]
    fn remove_mirror_attr(&mut self, node: NodeId, name: &str) {
        if let Some(d) = self.slot_data.get_mut(node) {
            d.remove_mirror_attr(name);
        }
    }

    #[inline]
    fn restore_or_remove_attr(&mut self, node: NodeId, name: &str, removed_seq: u64) {
        match self.slot_data.find_latest_other_attr(node, self.current_slot, name) {
            Some((_, max_seq)) if max_seq > removed_seq => {}
            Some((fallback, _)) => self.write_effective_attr(node, name, &fallback),
            None => {
                self.remove_mirror_attr(node, name);
                self.write_dom_attr(node, name, None);
            }
        }
    }

    /// Sets or updates HTML attribute `name = value` for the current plugin slot on `node`.
    pub fn set_attr(&mut self, node: NodeId, name: &str, value: &str) {
        if name.starts_with("data-") {
            self.set_attr_if_changed(node, name, value);
        } else {
            // Browser-mutable state such as `open` must be reasserted.
            self.write_slot_attr(node, name, value);
        }
    }

    /// Sets a declarative attribute unless this slot already owns its current value.
    /// Use for stable inputs such as observed component attributes. Retags and
    /// ownership changes always write. No browser state is read back.
    pub fn set_attr_if_changed(&mut self, node: NodeId, name: &str, value: &str) {
        if !self.is_retagged
            && let Some(d) = self.slot_data.get(node)
            && let Some(owned_seq) = d
                .attrs_of(self.current_slot)
                .and_then(|o| o.iter().find(|e| e.name == name && e.value == value))
                .map(|e| e.seq)
            && d.effective_attrs.iter().any(|(k, v)| k == name && v == value)
            && !d.has_newer_other_attr(self.current_slot, name, owned_seq)
        {
            return;
        }
        self.write_slot_attr(node, name, value);
    }

    fn write_slot_attr(&mut self, node: NodeId, name: &str, value: &str) {
        let seq = self.next_seq();
        self.write_dom_attr(node, name, Some(value));
        let d = self.slot_data.entry_mut(node);
        d.write_mirror_attr(name, value);
        let owned = if let Some(pos) = d.attrs.iter().position(|e| e.slot == self.current_slot) {
            &mut d.attrs[pos].attrs
        } else {
            d.attrs.push(NodeSlotAttrs { slot: self.current_slot, attrs: Vec::new() });
            &mut d.attrs.last_mut().expect("pushed").attrs
        };
        if let Some(entry) = owned.iter_mut().find(|e| e.name == name) {
            entry.value.clear();
            entry.value.push_str(value);
            entry.seq = seq;
        } else {
            owned.push(OwnedAttr { name: name.to_owned(), value: value.to_owned(), seq });
        }
    }

    /// Removes HTML attribute `name` owned by the current plugin slot on `node`.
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

    /// Sets plugin-owned `innerHTML` on `node` (synced to live DOM on `wasm32` and mirrored natively).
    /// Only pass trusted or sanitized markup. A live surface can clone a previously parsed
    /// fragment for the same tag and namespace. Each node owns its own copy of the DOM.
    pub fn set_inner_html(&mut self, node: NodeId, html: String) {
        let seq = self.next_seq();
        let mirror = self.slot_data.inner_html(node);
        let same = !self.is_retagged && mirror == Some(html.as_str());
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = self.live_element
            && !same
        {
            let ssr_hash = self.dom_shadow.ssr_inner_hash(node);
            if should_write_inner_html(self.is_retagged, mirror, ssr_hash, &html) {
                self.dom_shadow.write_inner_html(node, el, &html);
                self.dom_shadow.invalidate_text(node);
                self.reappend_decorations(node, el);
            }
            if ssr_hash.is_some() {
                let _ = el.remove_attribute(INNER_HTML_HASH_ATTR);
                self.dom_shadow.claim_ssr_inner(node);
            }
        }
        let d = self.slot_data.entry_mut(node);
        if same {
            if let Some((_, ref mut slot, ref mut write_seq)) = d.inner_html {
                *slot = self.current_slot;
                *write_seq = seq;
            }
        } else {
            d.inner_html = Some((html, self.current_slot, seq));
        }
    }

    /// [`Self::set_inner_html`] for a plugin that patches the children it rendered in place
    /// (keeping focus, hover and CSS transitions): when the live element still holds exactly the
    /// inner HTML this slot last wrote, `patch` updates those children to match `html`, which
    /// becomes the mirror (replayed on retag, compared by the next write) without a DOM write;
    /// otherwise (retag, SSR adoption, another owner) `html` is written. The plugin knows the
    /// children from what it rendered, never from reading them back ([INV:web-no-dom-readback]).
    #[cfg(target_arch = "wasm32")]
    pub fn patch_inner_html(&mut self, node: NodeId, html: String, patch: impl FnOnce(&web_sys::Element)) {
        let own = !self.is_retagged
            && self.dom_shadow.ssr_inner_hash(node).is_none()
            && self.slot_data.get(node).and_then(|d| d.inner_html.as_ref()).is_some_and(|&(_, slot, _)| slot == self.current_slot);
        let Some(el) = self.live_element.filter(|_| own) else {
            return self.set_inner_html(node, html);
        };
        if self.slot_data.inner_html(node) != Some(html.as_str()) {
            patch(el);
        }
        let seq = self.next_seq();
        self.slot_data.entry_mut(node).inner_html = Some((html, self.current_slot, seq));
    }

    /// Clears plugin-owned `innerHTML` on `node`.
    pub fn clear_inner_html(&mut self, node: NodeId) {
        let _owned = self.slot_data.get_mut(node).is_some_and(|d| {
            if d.inner_html.as_ref().is_some_and(|&(_, slot, _)| slot == self.current_slot) {
                d.inner_html = None;
                true
            } else {
                false
            }
        });
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = self.live_element {
            let ssr = self.dom_shadow.ssr_inner_hash(node).is_some();
            if _owned || (ssr && !self.slot_data.has_inner_html_owner(node)) {
                el.set_inner_html("");
                self.dom_shadow.invalidate_text(node);
                self.dom_shadow.released_children.push(node);
                self.reappend_decorations(node, el);
            }
            if ssr {
                let _ = el.remove_attribute(INNER_HTML_HASH_ATTR);
                self.dom_shadow.claim_ssr_inner(node);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn reappend_decorations(&self, node: NodeId, el: &web_sys::Element) {
        if let Some(d) = self.slot_data.get(node) {
            for deco in &d.decorations {
                if let Some(ref deco_el) = deco.element {
                    let _ = el.append_child(deco_el);
                }
            }
        }
    }

    /// Queues `WebTableSystem::sync_connected` for `node` (current slot), run in Step 6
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
                self.slot_data.entry_mut(node).write_mirror_attr(name, &fallback);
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
    pub fn resolved_tag<'s>(&self, store: &'s nativeview_store::NodeStore, node: NodeId) -> &'s str {
        self.registry.resolve_tag(store, node).0
    }

    /// Automatic cleanup when `current_slot` detaches from `node`: clears all attrs, decorations,
    /// and `inner_html` owned by `current_slot` and restores any values still owned by other slots.
    pub(crate) fn cleanup_current_slot(&mut self, node: NodeId) {
        if let Some(owned) = self.slot_data.remove_attrs(node, self.current_slot) {
            for attr in owned {
                self.restore_or_remove_attr(node, &attr.name, attr.seq);
            }
        }
        let _ = self.clear_decoration(node);
        self.clear_inner_html(node);
    }
}

/// Target-neutral DOM sink for replaying authoritative plugin mirrors onto retagged elements.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) trait RetagElementSink {
    fn set_attr(&self, name: &str, value: &str);
    fn set_inner_html(&self, renderer: &WebStoreRenderer, node: NodeId, html: &str);
    #[cfg(target_arch = "wasm32")]
    fn append_decoration_el(&self, _el: &web_sys::Element) {}
    #[cfg(not(target_arch = "wasm32"))]
    fn append_decoration_tag(&self, _tag: &str) {}
}

#[cfg(target_arch = "wasm32")]
impl RetagElementSink for web_sys::Element {
    #[inline]
    fn set_attr(&self, name: &str, value: &str) {
        let _ = self.set_attribute(name, value);
    }

    #[inline]
    fn set_inner_html(&self, renderer: &WebStoreRenderer, node: NodeId, html: &str) {
        renderer.dom_shadow.write_inner_html(node, self, html);
    }

    #[inline]
    fn append_decoration_el(&self, el: &web_sys::Element) {
        if el.parent_element().as_ref() != Some(self) {
            let _ = self.append_child(el);
        }
    }
}

#[cfg(any(target_arch = "wasm32", test))]
impl crate::table_system::WebStoreRenderer {
    /// Replays authoritative resolved plugin mirrors (`attrs`, `inner_html`, `decorations`) onto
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
            let Some(d) = self.slot_data.get(nid) else {
                continue;
            };
            for (k, v) in &d.effective_attrs {
                if d.latest_attr_seq(k) <= written_after {
                    el.set_attr(k, v);
                }
            }
            if let Some((html, _, seq)) = d.inner_html.as_ref()
                && *seq <= written_after
            {
                el.set_inner_html(self, nid, html);
            }
            for deco in &d.decorations {
                #[cfg(target_arch = "wasm32")]
                if let Some(ref deco_el) = deco.element {
                    el.append_decoration_el(deco_el);
                }
                #[cfg(not(target_arch = "wasm32"))]
                el.append_decoration_tag(&deco.tag);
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
    store: &nativeview_store::NodeStore,
    retagged: &[NodeId],
    live: &HashMap<NodeId, E>,
    committed: &HashMap<NodeId, u128>,
    mut on_sync: impl FnMut(&dyn crate::table_system::WebTableEntry, NodeId, &str, &E),
) {
    for &nid in retagged {
        let Some(el) = live.get(&nid) else {
            continue;
        };
        let all = registry.active_mask(store, nid);
        let active = all & !committed.get(&nid).copied().unwrap_or(0);
        if active == 0 {
            continue;
        }
        // The tag the element was just created with: plugins never read it back.
        let (tag, _) = registry.resolve_tag_with_active(store, nid, all);
        registry.for_each_in_mask(active, |sys| {
            on_sync(sys.as_ref(), nid, tag, el);
        });
    }
}

impl WebStoreRenderer {
    /// Propagates `changes.resources_defined` and `changes.resources_released` to referencing
    /// plugin owners (matching `SkiaBackend::commit`) so in-place resource updates refresh live
    /// DOM and mirror plugin state even when no table row words changed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn commit_resource_changed_plugins(
        &mut self,
        store: &nativeview_store::NodeStore,
        changes: &nativeview_store::ChangeSet,
        id_scope: Option<&str>,
        #[cfg(any(target_arch = "wasm32", test))] retagged: &[NodeId],
        #[cfg(target_arch = "wasm32")] live_elements: Option<&HashMap<NodeId, web_sys::Element>>,
    ) -> u32 {
        if (changes.resources_defined.is_empty() && changes.resources_released.is_empty())
            || self.registry.is_empty()
        {
            return 0;
        }
        let mut pairs = Vec::new();
        store.for_each_slot_owner_referencing_changed_resources(
            &self.registry.order_slots()[..self.registry.len()],
            changes,
            |slot, nid| pairs.push((slot, nid)),
        );
        let mut mutations = 0u32;
        for (slot, nid) in pairs {
            let res_mask = store.table_desc(slot).map_or(0, |d| d.resource_words);
            if changes.table(slot).and_then(|tc| tc.iter().find(|&(n, _)| n == nid)).is_some_and(|(_, m)| m == 0 || m == u32::MAX || (res_mask != 0 && (m & res_mask) == res_mask)) {
                continue;
            }
            let Some(sys) = self.registry.get(slot).cloned() else { continue };
            self.commit_one_plugin_node(store, sys.as_ref(), slot, nid, 0, id_scope, #[cfg(any(target_arch = "wasm32", test))] retagged, #[cfg(target_arch = "wasm32")] live_elements);
            mutations += 1;
        }
        mutations
    }
}
