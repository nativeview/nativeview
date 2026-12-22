//! Live `wasm32` DOM mounting, deferred element creation (adopting SSR elements staged by
//! positional hydration), `COMPOSITE`-only 120 Hz fast lane, and `WebTableRegistry` plugin DOM
//! synchronization.

use nativeview_abi::table::effect;
use nativeview_tables::tables::{Interaction, Overlay, Responsive, Scroll};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::JsCast;

use crate::events::RootEventDelegator;
use crate::scroll_dom::apply_compositor_properties_live;
use crate::WebBackend;

#[wasm_bindgen]
extern "C" {
    /// An `Element` viewed through `checkVisibility()` (not yet in `web-sys`).
    #[wasm_bindgen(extends = web_sys::Element, js_name = Element)]
    type VisibilityElement;
    /// `Element.checkVisibility()`; throws where unsupported.
    #[wasm_bindgen(method, catch, js_name = checkVisibility)]
    fn check_visibility(this: &VisibilityElement) -> Result<bool, wasm_bindgen::JsValue>;
}

#[wasm_bindgen(inline_js = r#"
export function nv_install_view_transition_listeners() {
  const win = typeof window !== "undefined" ? window : null;
  const doc = typeof document !== "undefined" ? document : null;
  if (!win || !doc || win.__nvVtInit) return;
  win.__nvVtInit = 1;
  const KEY = "__nv_vt_dir";
  const resolveDir = (act) => {
    if (!act) return null;
    const t = act.navigationType;
    if (t === "traverse") {
      const f = act.from?.index, to = act.entry?.index;
      if (typeof f === "number" && typeof to === "number" && f >= 0 && to >= 0) {
        if (to < f) return "back";
        if (to > f) return "forward";
      }
      return "traverse";
    }
    if (t === "push") return "forward";
    if (t === "replace" || t === "reload") return t;
    return null;
  };
  const apply = (vt, dir) => {
    if (!vt) return;
    const root = doc.documentElement;
    if (win.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches) {
      root.dataset.nvVtReduced = "1";
      delete root.dataset.nvVtDir;
      try { vt.types?.add?.("reduced-motion"); } catch {}
      try { vt.skipTransition?.(); } catch {}
      vt.finished?.finally?.(() => { delete root.dataset.nvVtReduced; delete root.dataset.nvVtDir; });
      return;
    }
    delete root.dataset.nvVtReduced;
    root.dataset.nvVtDir = dir;
    try { vt.types?.add?.(dir); } catch {}
    vt.finished?.finally?.(() => { delete root.dataset.nvVtDir; });
  };
  win.addEventListener("pageswap", (ev) => {
    const dir = resolveDir(ev.activation) ?? "forward";
    try { sessionStorage.setItem(KEY, JSON.stringify({ d: dir, u: ev.activation?.entry?.url ?? "", t: Date.now() })); } catch {}
    apply(ev.viewTransition, dir);
  });
  win.addEventListener("pagereveal", (ev) => {
    let dir = resolveDir(win.navigation?.activation);
    if (!dir) {
      try {
        const raw = sessionStorage.getItem(KEY);
        if (raw) {
          sessionStorage.removeItem(KEY);
          const p = JSON.parse(raw);
          if (p && typeof p.d === "string" && Date.now() - (p.t ?? 0) < 5000 && (!p.u || p.u === location.href)) dir = p.d;
        }
      } catch {}
    } else {
      try { sessionStorage.removeItem(KEY); } catch {}
    }
    apply(ev.viewTransition, dir ?? "forward");
  });
}
"#)]
extern "C" {
    fn nv_install_view_transition_listeners();
}

/// Queries the browser's default visibility check, which includes whether an element has a box.
#[inline]
pub(super) fn check_visibility(el: &web_sys::Element) -> Option<bool> {
    el.unchecked_ref::<VisibilityElement>().check_visibility().ok()
}

impl WebBackend {
    /// Mounts a new live [`WebBackend`] into `container` on `wasm32`, clearing any static loading
    /// placeholder and installing the single root event delegator.
    pub fn mount_into(container: web_sys::Element) -> Self {
        Self::attach_into(container, true)
    }

    pub(crate) fn attach_into(container: web_sys::Element, clear_existing: bool) -> Self {
        if clear_existing {
            container.set_inner_html("");
        }
        let mut backend = Self::new();
        backend.renderer.dom_shadow = crate::table_system::shadow::DomShadow::new(random_seed());
        if container.get_attribute(crate::document_host::MOUNT_ROOT_ATTR).as_deref() != Some("") {
            let _ = container.set_attribute(crate::document_host::MOUNT_ROOT_ATTR, "");
        }
        if let Some(scope) = container
            .get_attribute(crate::document_host::MOUNT_ROOT_SCOPE_ATTR)
            .filter(|s| !s.trim().is_empty())
        {
            backend.set_id_scope(Some(scope));
        }
        let delegator = RootEventDelegator::attach(container.clone(), &backend);
        backend.delegated_events = Some(delegator);
        backend
            .layout_observer
            .attach(container.clone(), backend.event_sinks());
        backend.mount_root = Some(container);
        nv_install_view_transition_listeners();
        backend
    }

    /// Returns `true` when the lazy per-node `ResizeObserver` is currently active (`wasm32` only).
    #[inline]
    pub fn has_layout_observer(&self) -> bool {
        self.layout_observer.is_active()
    }

    /// Returns the number of live non-root DOM elements currently observed for `LayoutEvent::Layout` (`wasm32` only).
    #[inline]
    pub fn layout_observer_count(&self) -> usize {
        self.layout_observer.observed_count()
    }

    /// Immediately tears down all root DOM listeners, key surface registration, native event
    /// bridges, and overlay fallback observers for surface unmount.
    pub fn detach_dom(&mut self) {
        self.delegated_events = None;
        self.layout_observer.detach();
        self.native_event_bridges = crate::native_events::NativeEventBridges::default();
        self.overlay_anchors.clear();
        self.overlay_anchor_targets.clear();
        self.box_shapes.clear();
        self.view_transition_names.clear();
        self.maintain_scroll_nodes.clear();
        self.captured_maintain_anchors.clear();
        self.pending_events.borrow_mut().clear();
        self.live_elements.clear();
        self.renderer.dom_shadow.clear();
        self.renderer.registry().reset();
        self.own_text.clear();
        self.stylesheet.release_palette_sheet();
        crate::wasm::transition_suppress::clear_now(self.mount_root.as_ref(), &self.transition_suppress_epoch);
        if let Some(doc) = &self.doc {
            self.document_color_scheme.release(doc);
        }
        self.mount_root = None;
        self.doc = None;
    }

    /// Pauses or resumes this surface's key-dispatcher registration (when suspended, keys bypass
    /// this surface and route directly to any enclosing surface).
    pub fn set_suspended(&mut self, suspended: bool) {
        if suspended {
            self.pending_events.borrow_mut().clear();
        }
        if let Some(ref mut delegator) = self.delegated_events {
            delegator.set_suspended(
                suspended,
                &self.event_state.borrow(),
                self.renderer.registry(),
            );
        }
    }

    pub(crate) fn clear_live_dom(&mut self) {
        if let Some(ref root) = self.mount_root {
            root.set_inner_html("");
        }
        self.live_elements.clear();
        self.renderer.dom_shadow.clear();
        self.own_text.clear();
        self.last_requested_scroll_seq.clear();
        self.pending_scroll_sync.clear();
        self.maintain_scroll_nodes.clear();
        self.captured_maintain_anchors.clear();
        self.pending_autofocus.clear();
        self.pending_roving_focus.clear();
        self.focus_anchor.clear();
        self.focus_dfs_scratch.clear();
        self.last_input_modality = nativeview_tables::FocusModality::Pointer;
        self.programmatic_scroll_guard.borrow_mut().clear();
        self.programmatic_snap_guard.borrow_mut().clear();
        self.overlay_anchors.clear();
        self.overlay_anchor_targets.clear();
        self.box_shapes.clear();
        self.view_transition_names.clear();
        self.layout_observer.clear();
        self.dropped_files.borrow_mut().clear();
        if let Some(ref mut delegator) = self.delegated_events {
            delegator.clear_pointer_state();
        }
    }

    pub(crate) fn commit_live_dom(&mut self, store: &NodeStore, changes: &ChangeSet) -> u32 {
        let Some(mount_root) = self.mount_root.clone() else {
            return 0;
        };
        if self.native_event_bridges.is_stale(self.renderer.registry()) {
            let sinks = self.event_sinks();
            self.native_event_bridges
                .refresh(self.renderer.registry(), &mount_root, &sinks);
        }
        // Nothing the store owns changed, so no element, attribute, text or focus anchor needs a
        // write: only overlay fallback geometry dirtied between commits (resize, scroll) moves.
        if changes.is_empty() && !self.stylesheet.has_pending_rules() {
            if self.overlay_anchors.take_dirty() && !self.overlay_anchors.is_empty() {
                self.overlay_anchors.reposition_all();
            }
            return 0;
        }
        // The mount's document, cached at mount (no global `window` / `document` lookups).
        let doc = match &self.doc {
            Some(doc) => doc.clone(),
            None => match mount_root.owner_document() {
                Some(doc) => self.doc.insert(doc).clone(),
                None => return 0,
            },
        };

        // 0. Snapshot pre-removal DOM focus anchor and immediately recover to any pre-existing
        //    surviving target BEFORE Step 1 calls `el.remove()`, preserving native `:focus-visible`.
        //    Sync `maintainVisibleContentPosition` membership BEFORE capture so same-frame
        //    enable + prepend works, skipping all DOM reads on composite/paint-only commits.
        let deferred_focus_recovery = self.pre_commit_focus_recovery(&doc, &mount_root, store);
        self.sync_maintain_scroll_nodes(store, changes);
        self.capture_maintain_scroll_anchors(store, changes);

        // 0b. Frame hooks observe the previous frame's DOM (e.g. FLIP "first" measurements).
        self.renderer.registry().for_each_frame_hook(|sys| sys.before_live_commit(store, changes, &self.live_elements));

        // 1. Prune removed/invalidated pointer capture & hover state, notify plugins BEFORE
        //    removing destroyed DOM elements so `remove_node` sees `live_element: Some(el)`.
        if let Some(ref mut delegator) = self.delegated_events {
            delegator.prune_pointer_state(store);
        }
        let mut core_muts = 0u32;
        self.renderer
            .remove_plugins(changes, self.id_scope.as_deref(), Some(&self.live_elements));
        // `removed` lists descendants before ancestors: walking it backwards detaches each removed
        // subtree once at its root, and its descendants are already out of the document (one live
        // DOM mutation per subtree instead of one per node).
        for &id in changes.removed.iter().rev() {
            self.clear_scroll_seq(id);
            let _ = self.overlay_anchors.remove(id);
            let _ = self.box_shapes.remove(id);
            self.renderer.dom_shadow.removed(id);
            self.own_text.set(id, None);
            if let Some(el) = self.live_elements.remove(&id)
                && el.is_connected()
            {
                el.remove();
            }
            core_muts += 1;
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached {
                self.clear_scroll_seq(id);
            }
        }
        for slot in [Overlay::slot(), Responsive::slot()] {
            if let Some(tc) = changes.table(slot) {
                for &id in &tc.detached {
                    if self.overlay_anchors.remove(id)
                        == crate::overlay_anchor::FallbackSyncState::Exited
                    {
                        self.renderer.dom_shadow.invalidate_attr(id, "style");
                    }
                }
            }
        }

        // 1b. Recompute document-unique `view-transition-name` assignments when any
        //     `SharedTransition` row is live or was just removed/detached.
        let vt_changed = self.refresh_view_transition_names(store, changes);

        // 2. Deferred DOM creation: create/adopt elements ONCE after all initial tables attach.
        let mut created_set = std::mem::take(&mut self.created_scratch);
        created_set.clear();
        let mut retagged = std::mem::take(&mut self.retagged_scratch);
        retagged.clear();
        let mut deferred_anchors = Vec::new();
        for &id in &changes.created {
            if !store.is_live(id) || !created_set.insert(id) {
                continue;
            }
            let (tag, ns) = self.renderer.registry().resolve_tag(store, id);
            let (el, restore_focus) = self.ensure_element(&doc, store, id, tag, ns, &mut retagged);
            if self.sync_full_element(store, id, &el, tag, true) { deferred_anchors.push(id); }
            self.renderer.full_style_rebuilds += 1;
            core_muts += 1;
            if restore_focus && let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html_el.focus();
            }
        }

        // Ensure ROOT is mounted into `mount_root` (unless the mount container IS the adopted root).
        if let Some(root_el) = self.live_elements.get(&NodeId::ROOT)
            && root_el != &mount_root
            && root_el.parent_element().as_ref() != Some(&mount_root)
        {
            let _ = mount_root.append_child(root_el);
        }

        // 3. Touched nodes: non-destructive COMPOSITE-only and text-only fast lanes vs full sync.
        for id in vt_changed {
            if !store.is_live(id) || created_set.contains(&id) {
                continue;
            }
            if let Some(el) = self.live_elements.get(&id).cloned() {
                let (tag, _) = self.renderer.registry().resolve_tag(store, id);
                let _ = self.sync_full_element(store, id, &el, tag, false);
                core_muts += 1;
            }
        }
        let mut text_lane = std::mem::take(&mut self.text_lane);
        text_lane.compute(changes);
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if !store.is_live(id) || created_set.contains(&id) {
                continue;
            }
            if text_lane.contains(id)
                && self.renderer.dom_shadow.inline_flags(id) == Some(crate::css::class_tokens::inline_flags(store, id))
                && let Some(el) = self.live_elements.get(&id).cloned()
            {
                let (tag, ns) = self.renderer.registry().resolve_tag(store, id);
                if self.renderer.dom_shadow.tag_is(id, self.renderer.dom_shadow.tag_key(ns, tag)) {
                    self.sync_own_text_node(store, id, &el, tag);
                    core_muts += 1;
                    continue;
                }
            }
            if fx == effect::COMPOSITE
                && !crate::css::layout_ext::node_uses_stylesheet_compositor(store, id)
            {
                if let Some(el) = self.live_elements.get(&id).cloned() {
                    apply_compositor_properties_live(store, id, &el);
                    // The CSSOM write changed the `style` attribute behind the shadow's back.
                    self.renderer.dom_shadow.invalidate_attr(id, "style");
                    self.sync_requested_scroll(store, id, &el, true);
                    self.renderer.composite_fast_lane_hits += 1;
                    core_muts += 1;
                }
                continue;
            }
            let (tag, ns) = self.renderer.registry().resolve_tag(store, id);
            // Unknown class flags (adopted element) count as a flip.
            let para_flipped = self
                .renderer
                .dom_shadow
                .inline_flags(id)
                .is_none_or(|(_, para)| para != crate::css::class_tokens::inline_flags(store, id).1);
            let (el, restore_focus) = self.ensure_element(&doc, store, id, tag, ns, &mut retagged);
            if self.sync_full_element(store, id, &el, tag, true) { deferred_anchors.push(id); }
            self.renderer.full_style_rebuilds += 1;
            core_muts += 1;
            if restore_focus && let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html_el.focus();
            }
            if !store.children(id).is_empty()
                && (para_flipped || fx & effect::REALIZE != 0)
            {
                self.resync_inline_subtree(&doc, store, id, &mut retagged);
            }
        }

        self.text_lane = text_lane;

        // A reversed list without `start` counts down from its item count (inline counter reset).
        for &parent in &changes.children {
            if crate::css::list::counts_items(store, parent)
                && let Some(el) = self.live_elements.get(&parent).cloned()
            {
                let (tag, _) = self.renderer.registry().resolve_tag(store, parent);
                if self.sync_full_element(store, parent, &el, tag, true) { deferred_anchors.push(parent); }
            }
        }

        // 4. Sync plugin live elements (`WebTableRegistry`), commands, and retagged nodes ONCE.
        let plugin_muts = self.renderer.commit_plugins_active(
            store,
            changes,
            self.id_scope.as_deref(),
            Some(&self.live_elements),
            &retagged,
        );
        // A plugin that released a core-owned attribute name hands it back to the core.
        self.sync_released_core_attrs(store);
        // Sync deferred `<a>` `tabindex` ONCE after Step 4 so plugin-written `href` is present.
        for id in deferred_anchors {
            if let Some(el) = self.live_elements.get(&id).cloned() && let Some(inter) = store.try_row::<Interaction>(id) {
                self.sync_element_tabindex(store, id, &el, "a", inter);
            }
        }
        // A retagged element is a fresh element: imperative plugin state must be re-applied.
        for &id in &retagged {
            self.renderer.queue_connected_sync_node(store, id);
        }
        self.created_scratch = created_set;
        self.retagged_scratch = retagged;

        // 5. Reconcile element children order (skipping plugin-owned inner HTML and plugin-owned
        //    children); own text keeps its shape through `sync_own_text_node`.
        // A plugin can return ownership without a store-side text or child-list edit.
        let mut released = std::mem::take(&mut self.renderer.dom_shadow.released_children);
        for &parent in changes.children.iter().chain(&released) {
            let Some(parent_el) = self.live_elements.get(&parent).cloned() else {
                continue;
            };
            if self.renderer.plugin_inner_html(parent).is_some()
                || self.renderer.registry().owns_children(store, parent)
            {
                continue;
            }
            let wanted = store.children(parent);
            let has_decos = self.renderer.has_plugin_decorations(parent);
            let has_shape_chrome = self.box_shapes.has_chrome_element(parent);
            let mut cursor = parent_el.first_element_child();
            for &cid in wanted {
                let Some(child_el) = self.live_elements.get(&cid) else {
                    continue;
                };
                if cursor.as_ref() == Some(child_el) {
                    cursor = cursor.and_then(|c| c.next_element_sibling());
                } else {
                    let ref_node: Option<&web_sys::Node> = cursor.as_deref().map(AsRef::as_ref);
                    if !crate::dom_move::place_child(&parent_el, child_el, ref_node)
                        && crate::table_system::needs_connected_sync_on_place(
                            &self.created_scratch,
                            store,
                            cid,
                        )
                        && parent_el.is_connected()
                    {
                        let _ = self.renderer.queue_connected_sync_subtree(store, cid);
                    }
                }
            }
            while let Some(extra) = cursor {
                cursor = extra.next_element_sibling();
                if (has_decos && self.renderer.is_decoration_element(parent, &extra))
                    || (has_shape_chrome && self.box_shapes.is_chrome_element(parent, &extra))
                {
                    continue;
                }
                extra.remove();
            }
            let (ptag, _) = self.renderer.registry().resolve_tag(store, parent);
            self.sync_own_text_node(store, parent, &parent_el, ptag);
            // Recursively resync `.nv-p` / `.nv-i` and `div <-> span` tags across transitions.
            let mut inline_retagged = Vec::new();
            self.resync_inline_subtree(&doc, store, parent, &mut inline_retagged);
            for &cid in wanted {
                // Step 2 used the final store for every newly created or adopted node.
                // Existing children can have moved between inline contexts this frame.
                if !self.created_scratch.contains(&cid) {
                    self.resync_inline_subtree(&doc, store, cid, &mut inline_retagged);
                }
            }
            if !inline_retagged.is_empty() {
                self.renderer
                    .replay_retagged_nodes(store, &self.live_elements, &inline_retagged);
                self.retagged_scratch.extend_from_slice(&inline_retagged);
            }
            for id in inline_retagged {
                self.renderer.queue_connected_sync_node(store, id);
            }
        }

        released.clear();
        self.renderer.dom_shadow.released_children = released;

        // 6. Flush compiled CSS rules BEFORE Step-6 measurements (`getBoundingClientRect`),
        //    `showModal()`/`showPopover()`, and `scrollLeft`/`scrollTop` writes so newly mounted
        //    classes (dimensions, overflow, anchor-name) are active before any layout read.
        let suppress_gen = changes.suppress_transitions.then(|| crate::wasm::transition_suppress::begin(&mount_root, &self.transition_suppress_epoch));
        if changes.tokens_changed || !changes.created.is_empty() {
            self.stylesheet.sync_token_palettes(store);
        }
        self.stylesheet.flush_to_dom(&doc);

        // 6b. Reconcile lazy per-node `ResizeObserver` after children attach and CSS rules flush.
        self.layout_observer.sync(
            store,
            changes,
            &self.event_state.borrow(),
            &self.live_elements,
            &self.retagged_scratch,
        );

        // 6c. Reconcile sparse custom `Visual::border_shape` `ResizeObserver` + `<svg>` overlays.
        self.box_shapes.sync(
            &doc,
            store,
            changes,
            &self.live_elements,
            &self.retagged_scratch,
            &mut self.renderer.dom_shadow,
        );

        // 7. Reconcile overlay anchor-name ownership (O(M + D), stripping stale `anchor-name`
        //    on detach/remove/retarget), re-flushing only if anchor re-sync generated new rules.
        self.reconcile_overlay_anchor_targets(store, changes);
        if self.stylesheet.has_pending_rules() {
            self.stylesheet.flush_to_dom(&doc);
        }

        // 7b. Restore `maintainVisibleContentPosition` scroll anchors AFTER styles flush and
        //     strictly BEFORE focus/autofocus recovery so focus-into-view scrolls are never undone.
        let mut scroll_synced = self.restore_maintain_scroll_anchors(store);

        // 8. Imperative state needing connected styled elements (`showModal()`, popovers,
        //    deferred `autofocus` focus(), and `requested_scroll_seq` sync BEFORE gated overlay
        //    fallback positioning).
        self.renderer.sync_connected_plugins(store, &self.live_elements);
        self.sync_roving_tabindex_focus(&doc, store);
        let pending_focus = std::mem::take(&mut self.pending_autofocus);
        let mut autofocus_moved = false;
        for id in pending_focus {
            if store.is_live(id)
                && store
                    .try_row::<Interaction>(id)
                    .is_some_and(|i| i.autofocus() && !i.disabled())
            {
                autofocus_moved |=
                    crate::focus_recovery::focus_dom_node(&doc, &self.live_elements, id, false);
            }
        }
        self.post_commit_focus_recovery(
            &doc,
            &mount_root,
            store,
            deferred_focus_recovery,
            autofocus_moved,
        );
        let pending_scroll = std::mem::take(&mut self.pending_scroll_sync);
        for id in pending_scroll {
            if store.is_live(id)
                && let Some(el) = self.live_elements.get(&id).cloned()
                && el.is_connected()
            {
                self.sync_requested_scroll(store, id, &el, false);
                scroll_synced = true;
            }
        }
        // If descendant `@container anchored(fallback: ...)` rules changed, re-evaluate enclosing
        // anchored elements so JS fallback activates/deactivates when `Side*`/tactic rules appear.
        if let Some(tc) = changes.table(Responsive::slot()) {
            for &nid in tc.nodes.iter().chain(&tc.detached) {
                let mut cur = store.parent(nid).filter(|&p| p != nid);
                for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
                    let Some(anc) = cur else { break };
                    if store.is_live(anc)
                        && (store.has::<Overlay>(anc)
                            || store
                                .try_row::<Responsive>(anc)
                                .is_some_and(|r| r.has_anchor_target()))
                    {
                        if let Some(ael) = self.live_elements.get(&anc).cloned() {
                            if self.overlay_anchors.sync_node(store, anc, &ael)
                                == crate::overlay_anchor::FallbackSyncState::Exited
                            {
                                self.renderer.dom_shadow.invalidate_attr(anc, "style");
                            }
                        }
                        break;
                    }
                    cur = store.parent(anc).filter(|&p| p != anc);
                }
            }
        }
        let fallback_dirty = self.overlay_anchors.take_dirty();
        if crate::overlay_anchor::should_reposition_overlay_anchors(
            !self.overlay_anchors.is_empty(),
            fallback_dirty,
            scroll_synced,
            store,
            changes,
            &self.overlay_anchor_targets,
        ) {
            self.overlay_anchors
                .resolve_anchor_elements(store, &self.live_elements);
            self.overlay_anchors.reposition_all();
        }
        // 9. Frame hooks observe the committed, styled DOM before the browser paints.
        self.renderer.registry().for_each_frame_hook(|sys| sys.after_live_commit(store, &self.live_elements));
        // 10. The page surface's colour scheme styles the browser's own chrome.
        if self.id_scope.is_none() {
            self.document_color_scheme.sync(&doc, store, changes);
        }
        if let Some(epoch) = suppress_gen { crate::wasm::transition_suppress::schedule_clear(&mount_root, &self.transition_suppress_epoch, epoch); }
        core_muts + plugin_muts
    }

    /// Swaps `id`'s live element for `fresh` (a tag change), returning `true` if `old` held
    /// `document.activeElement` so the caller restores focus right after `sync_full_element` sets
    /// `tabindex`.
    pub(crate) fn retag_live(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        old: &web_sys::Element,
        fresh: &web_sys::Element,
    ) -> bool {
        let was_active = old
            .owner_document()
            .and_then(|d| d.active_element())
            .is_some_and(|active| active.is_same_node(Some(old)));
        if !crate::dom_move::retag_element(old, fresh) {
            for &child in store.children(id) {
                let _ = self.renderer.queue_connected_sync_subtree(store, child);
            }
        }
        self.live_elements.insert(id, fresh.clone());
        was_active
    }
}

/// A per-backend secret seed for the `DomShadow` keys (`crypto.getRandomValues`), so page text
/// cannot be crafted to collide with the value it replaces.
fn random_seed() -> u64 {
    let mut bytes = [0u8; 8];
    if let Some(crypto) = web_sys::window().and_then(|w| w.crypto().ok()) {
        let _ = crypto.get_random_values_with_u8_array(&mut bytes);
    }
    match nativeview_codec::ByteReader::new(&bytes).read_u64() {
        Ok(seed) if seed != 0 => seed,
        _ => (js_sys::Math::random() * 9_007_199_254_740_992.0) as u64,
    }
}
