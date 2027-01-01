//! Live `wasm32` DOM mounting, deferred element creation (adopting SSR elements staged by
//! positional hydration), `COMPOSITE`-only 120 Hz fast lane, and `WebTableRegistry` plugin DOM
//! synchronization.

use nativeview_abi::table::effect;
use nativeview_tables::tables::{Interaction, Scroll};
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
        // Lets the surface stop queued work at a time budget (`nativeview_view::FrameJob`).
        nativeview_engine::ext::frame::set_work_clock(Some(|| crate::events::wasm_helpers::now_us().0));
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
        if nativeview_tables::usage::layout_events_used() {
            let sinks = backend.event_sinks();
            if let Some(obs) = crate::wasm::hooks::ensure_layout_observer(&mut backend.layout_observer) {
                obs.attach(container.clone(), sinks);
            }
        }
        backend.mount_root = Some(container);
        if nativeview_tables::usage::shared_transition_used() {
            crate::wasm::hooks::install_view_transition_listeners();
        }
        backend
    }

    /// Returns `true` when the lazy per-node `ResizeObserver` is currently active (`wasm32` only).
    #[inline]
    pub fn has_layout_observer(&self) -> bool {
        self.layout_observer.as_deref().is_some_and(|o| o.is_active())
    }

    /// Returns the number of live non-root DOM elements currently observed for `LayoutEvent::Layout` (`wasm32` only).
    #[inline]
    pub fn layout_observer_count(&self) -> usize {
        self.layout_observer.as_deref().map_or(0, |o| o.observed_count())
    }

    /// Immediately tears down all root DOM listeners, key surface registration, native event
    /// bridges, and overlay fallback observers for surface unmount.
    pub fn detach_dom(&mut self) {
        self.delegated_events = None;
        if let Some(obs) = self.layout_observer.as_deref_mut() {
            obs.detach();
        }
        self.native_event_bridges = crate::native_events::NativeEventBridges::default();
        if let Some(a) = self.anchor_fallback.as_deref_mut() { a.clear(); }
        if let Some(s) = self.box_shapes.as_deref_mut() { s.clear(); }
        if let Some(c) = self.concentric.as_deref_mut() { c.clear(); }
        if let Some(v) = self.view_transitions.as_deref_mut() { v.clear(); }
        if let Some(m) = self.maintain_scroll.as_deref_mut() { m.clear(); }
        self.fading_edges.clear();
        self.pending_events.borrow_mut().clear();
        self.live_elements.clear();
        self.renderer.dom_shadow.clear();
        self.renderer.registry().reset();
        self.own_text.clear();
        self.clear_focus_state();
        if let Some(sheet) = self.stylesheet.as_deref_mut() {
            sheet.release_palette_sheet();
        }
        crate::wasm::transition_suppress::clear_now(self.mount_root.as_ref(), &self.transition_suppress_epoch);
        if let Some(doc) = &self.doc && let Some(cs) = self.document_color_scheme.as_deref_mut() {
            cs.release(doc);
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
                &self.live_elements,
            );
        }
    }

    fn clear_focus_state(&mut self) {
        self.pending_autofocus.clear(); self.last_focus_request.clear(); self.pending_focus_request.clear(); self.pending_blur_request.clear();
        self.pending_roving_focus.clear(); self.focus_anchor.clear(); self.focus_dfs_scratch.clear();
    }

    pub(crate) fn clear_live_dom(&mut self) {
        if let Some(ref root) = self.mount_root { root.set_inner_html(""); }
        self.live_elements.clear(); self.renderer.dom_shadow.clear(); self.own_text.clear();
        self.last_requested_scroll_seq.clear(); self.pending_scroll_sync.clear(); self.held_scrolls.clear(); self.fading_edges.clear();
        if let Some(ms) = self.maintain_scroll.as_deref_mut() { ms.clear(); }
        self.clear_focus_state();
        self.last_input_modality = nativeview_tables::FocusModality::Pointer;
        self.programmatic_scroll_guard.borrow_mut().clear();
        self.programmatic_snap_guard.borrow_mut().clear();
        if let Some(a) = self.anchor_fallback.as_deref_mut() { a.clear(); }
        if let Some(s) = self.box_shapes.as_deref_mut() { s.clear(); }
        if let Some(c) = self.concentric.as_deref_mut() { c.clear(); }
        if let Some(v) = self.view_transitions.as_deref_mut() { v.clear(); }
        if let Some(o) = self.layout_observer.as_deref_mut() { o.clear(); }
        self.dropped_files.borrow_mut().clear();
        self.interaction_tracker.borrow_mut().clear();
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
        // Empty commit: only reposition dirty overlay anchors and re-evaluate env-driven visibility.
        let has_pending_css = self.stylesheet.as_deref().is_some_and(|s| s.has_pending_rules());
        if changes.is_empty() && !has_pending_css {
            if let Some(anchors) = self.anchor_fallback.as_deref_mut() { anchors.reposition_if_dirty(); }
            if let Some(obs) = self.layout_observer.as_deref_mut() {
                { let (st, tr) = (self.event_state.borrow(), self.interaction_tracker.borrow()); obs.refresh_style_visibility(store, &st, crate::wasm::layout_observer::ShownWhen { media: &self.media_env, interaction: Some(&tr) }); }
                obs.flush_visibility_transitions();
            }
            self.sync_dom_listeners();
            if nativeview_tables::usage::list_style_used() { crate::wasm::list_markers::sync(&mount_root); }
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
        if let Some(ms) = crate::wasm::hooks::ensure_maintain_scroll(&mut self.maintain_scroll) {
            ms.sync_nodes(store, changes);
            ms.capture_anchors(store, changes, has_pending_css, &self.live_elements);
        }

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
            let idx = id.index();
            if self.last_focus_request.get(idx).is_some_and(|&(nid, _)| nid == id) { self.last_focus_request[idx] = (NodeId::NULL, 0); }
            if let Some(a) = self.anchor_fallback.as_deref_mut() { let _ = a.remove(id); }
            if let Some(s) = self.box_shapes.as_deref_mut() { s.remove(id); }
            if let Some(c) = self.concentric.as_deref_mut() { c.remove(id); }
            self.renderer.dom_shadow.removed(id);
            self.own_text.set(id, None);
            if let Some(el) = self.live_elements.remove(&id) && el.is_connected() { el.remove(); }
            core_muts += 1;
        }
        if let Some(tc) = changes.table(Interaction::slot()) {
            for &id in &tc.detached {
                let idx = id.index();
                if self.last_focus_request.get(idx).is_some_and(|&(nid, _)| nid == id) { self.last_focus_request[idx] = (NodeId::NULL, 0); }
            }
        }
        if nativeview_tables::usage::scroll_used() && let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached { self.clear_scroll_seq(id); }
        }
        if let Some(anchors) = self.anchor_fallback.as_deref_mut() {
            anchors.on_detached(changes, &mut self.renderer.dom_shadow);
        }

        // 1b. Recompute document-unique `view-transition-name` assignments when any
        //     `SharedTransition` row is live or was just removed/detached.
        let vt_changed = if let Some(vt) = crate::wasm::hooks::ensure_view_transition(&mut self.view_transitions) {
            vt.refresh(store, changes)
        } else {
            Vec::new()
        };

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
            let has_shape_chrome = self.box_shapes.as_deref().is_some_and(|s| s.has_chrome_element(parent));
            let mut cursor = parent_el.first_element_child();
            for &cid in wanted {
                let Some(child_el) = self.live_elements.get(&cid) else { continue; };
                if crate::dom_move::is_portaled_toast_in_modal(child_el) { continue; }
                while cursor.as_ref().is_some_and(crate::document_host::is_portaled_toast) {
                    cursor = cursor.and_then(|c| c.next_element_sibling());
                }
                if cursor.as_ref() == Some(child_el) {
                    cursor = cursor.and_then(|c| c.next_element_sibling());
                } else {
                    let ref_node: Option<&web_sys::Node> = cursor.as_deref().map(AsRef::as_ref);
                    if !crate::dom_move::place_child(&parent_el, child_el, ref_node)
                        && crate::table_system::needs_connected_sync_on_place(&self.created_scratch, store, cid)
                        && parent_el.is_connected()
                    {
                        let _ = self.renderer.queue_connected_sync_subtree(store, cid);
                    }
                }
            }
            while let Some(extra) = cursor {
                cursor = extra.next_element_sibling();
                if (has_decos && self.renderer.is_decoration_element(parent, &extra))
                    || (has_shape_chrome && self.box_shapes.as_deref().is_some_and(|s| s.is_chrome_element(parent, &extra)))
                    || crate::document_host::is_portaled_toast(&extra)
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
        if let Some(sheet) = crate::wasm::hooks::ensure_stylesheet(
            &mut self.stylesheet,
            self.id_scope.as_deref(),
            self.class_naming,
            self.naming_explicit,
        ) {
            if nativeview_tables::usage::token_palette_used()
                && (changes.tokens_changed || !changes.created.is_empty())
            {
                sheet.sync_token_palettes(store);
            }
            sheet.flush_to_dom(&doc);
        }

        // 6b. Sync live interaction tracker (`removed`/`disabled`) and lazy visibility/resize observers.
        if !changes.removed.is_empty() { self.interaction_tracker.borrow_mut().prune_disconnected(|id| store.is_live(id) && store.is_connected(id)); }
        if let Some(tc) = changes.table(Interaction::slot()) {
            let mut tr = self.interaction_tracker.borrow_mut();
            for &id in tc.nodes.iter().chain(&tc.detached) { if store.is_live(id) { tr.set_disabled_slice(id, store.try_row::<Interaction>(id).is_some_and(|i| i.disabled())); } }
        }
        if nativeview_tables::usage::layout_events_used() {
            let need_attach = self.layout_observer.is_none();
            let sinks = need_attach.then(|| self.event_sinks());
            if let Some(obs) = crate::wasm::hooks::ensure_layout_observer(&mut self.layout_observer) {
                if let Some(sinks) = sinks { obs.attach(mount_root.clone(), sinks); }
                { let (st, tr) = (self.event_state.borrow(), self.interaction_tracker.borrow()); obs.sync(store, changes, &st, &self.live_elements, &self.retagged_scratch, crate::wasm::layout_observer::ShownWhen { media: &self.media_env, interaction: Some(&tr) }); }
                obs.flush_visibility_transitions();
            }
        }

        // 6c. Reconcile sparse custom `BoxShape` / `DashPattern` / `Cutout` `<svg>` overlays and
        //     `CornerRadiusMode::Concentric` geometric radii, restoring any inline fallback style
        //     on nodes whose WASM-managed cutout/clip/concentric inline properties just tore down.
        let mut overlay_resync = Vec::new();
        if let Some(shapes) = crate::wasm::hooks::ensure_box_shape(&mut self.box_shapes) {
            shapes.sync(&doc, self.id_scope.as_deref(), store, changes, &self.live_elements, &self.retagged_scratch, &mut self.renderer.dom_shadow, &mut overlay_resync);
        }
        let bs_sink = nativeview_tables::usage::concentric_corners_used()
            .then(|| crate::wasm::hooks::ensure_box_shape(&mut self.box_shapes).map(|b| b.concentric_sink()))
            .flatten();
        if let Some(conc) = crate::wasm::hooks::ensure_concentric(&mut self.concentric, self.display_corners) {
            conc.sync(store, changes, &self.live_elements, &self.retagged_scratch, &mut self.renderer.dom_shadow, bs_sink, &mut overlay_resync);
        }
        if !overlay_resync.is_empty() {
            overlay_resync.sort_unstable();
            overlay_resync.dedup();
            for nid in overlay_resync {
                if store.is_live(nid) && let Some(el) = self.live_elements.get(&nid).cloned() {
                    let (tag, _) = self.renderer.registry().resolve_tag(store, nid);
                    let _ = self.sync_full_element(store, nid, &el, tag, false);
                }
            }
        }

        // 7. Reconcile overlay anchor-name ownership (O(M + D), stripping stale `anchor-name`
        //    on detach/remove/retarget), re-flushing only if anchor re-sync generated new rules.
        if let Some(anchors) = crate::wasm::hooks::ensure_anchor_fallback(&mut self.anchor_fallback) {
            let to_resync = anchors.reconcile_targets(store, changes, &self.created_scratch);
            for aid in to_resync {
                if store.is_connected(aid) && let Some(ael) = self.live_elements.get(&aid).cloned() {
                    let (tag, _) = self.renderer.registry().resolve_tag(store, aid);
                    self.sync_full_element(store, aid, &ael, tag, false);
                }
            }
        }
        if let Some(sheet) = self.stylesheet.as_deref_mut()
            && sheet.has_pending_rules()
        {
            sheet.flush_to_dom(&doc);
        }

        // 7b. Restore `maintainVisibleContentPosition` scroll anchors AFTER styles flush and
        //     strictly BEFORE focus/autofocus recovery so focus-into-view scrolls are never undone.
        let mut scroll_synced = if let Some(mut ms) = self.maintain_scroll.take() {
            let live = &self.live_elements;
            let seqs = &self.last_requested_scroll_seq;
            let event_state = &self.event_state;
            let scroll_guard = &self.programmatic_scroll_guard;
            let snap_guard = &self.programmatic_snap_guard;
            let res = ms.restore_anchors(store, live, seqs, &mut |id, el, nx, ny| {
                let before = crate::wasm::scroll_dom::read_scroll_xy_f64(el);
                if (nx - before.0).abs() <= 1e-4 && (ny - before.1).abs() <= 1e-4 {
                    return false;
                }
                el.scroll_to_with_x_and_y(nx, ny);
                let after = crate::wasm::scroll_dom::read_scroll_xy_f64(el);
                if (after.0 - before.0).abs() > 1e-4 || (after.1 - before.1).abs() > 1e-4 {
                    let st = event_state.borrow();
                    if st.listens::<Scroll>(id, nativeview_abi::ScrollEvent::Scroll) {
                        scroll_guard.borrow_mut().record(id, after.0, after.1);
                    }
                    if st.listens::<Scroll>(id, nativeview_abi::ScrollEvent::Snap) {
                        snap_guard.borrow_mut().record(id, after.0, after.1);
                    }
                    return true;
                }
                false
            });
            self.maintain_scroll = Some(ms);
            res
        } else {
            false
        };

        // 8. Imperative state needing connected styled elements (`showModal()`, popovers,
        //    deferred `autofocus` focus(), and `requested_scroll_seq` sync BEFORE gated overlay
        //    fallback positioning).
        self.renderer.sync_connected_plugins(store, &self.live_elements);
        self.sync_roving_tabindex_focus(&doc, store);
        // An element with `autofocus` wins over the one around it (a field in a dialog), as in `LaidOutScene`.
        let mut autofocused = None;
        for id in self.pending_autofocus.drain(..) {
            if store.is_live(id)
                && store.try_row::<Interaction>(id).is_some_and(|i| i.autofocus() && !i.disabled())
                && !autofocused.is_some_and(|auto| nativeview_engine::is_within_subtree(store, auto, id))
                && crate::focus_recovery::focus_dom_node(&doc, &self.live_elements, id, false)
            {
                autofocused = Some(id);
            }
        }
        self.pending_focus_request.retain(|&id| !autofocused.is_some_and(|auto| nativeview_engine::is_within_subtree(store, auto, id)));
        let focus_moved = self.flush_pending_focus_requests(&doc, store) || autofocused.is_some();
        let autofocus_moved = focus_moved || self.flush_pending_blur_requests(&doc, &mount_root, store, focus_moved);
        self.post_commit_focus_recovery(&doc, &mount_root, store, deferred_focus_recovery, autofocus_moved);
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
        if nativeview_tables::usage::scroll_used() {
            let sinks = self.event_sinks();
            self.held_scrolls.seed_newly_subscribed(
                store,
                changes,
                &self.event_state.borrow(),
                &self.live_elements,
                &sinks,
            );
            self.held_scrolls.follow_commit(&self.programmatic_scroll_guard, &sinks);
        }
        self.fading_edges.post_commit_refresh(store, changes);
        // If descendant `@container anchored(fallback: ...)` rules changed, re-evaluate enclosing
        // anchored elements so JS fallback activates/deactivates when `Side*`/tactic rules appear.
        if let Some(anchors) = self.anchor_fallback.as_deref_mut() {
            anchors.post_commit_reposition(
                store,
                changes,
                scroll_synced,
                &self.live_elements,
                &mut self.renderer.dom_shadow,
            );
        }
        // 9. Attach root listeners (seeding any first-commit autofocus into `interaction_tracker`),
        //    refresh visibility via its zero-alloc `EnvSig` fast-path, then notify frame hooks.
        self.sync_dom_listeners();
        self.refresh_visibility(store);
        if nativeview_tables::usage::list_style_used() { crate::wasm::list_markers::sync(&mount_root); }
        self.renderer.registry().for_each_frame_hook(|sys| sys.after_live_commit(store, &self.live_elements));
        // 10. The page surface's colour scheme styles the browser's own chrome.
        if self.id_scope.is_none()
            && let Some(cs) = crate::wasm::hooks::ensure_theme_color(&mut self.document_color_scheme)
        {
            cs.sync(&doc, store, changes);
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
