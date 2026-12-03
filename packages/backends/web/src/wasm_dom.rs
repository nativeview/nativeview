//! Live `wasm32` DOM mounting, deferred element creation (adopting SSR elements staged by
//! positional hydration), `COMPOSITE`-only 120 Hz fast lane, and `WebTableRegistry` plugin DOM
//! synchronization.

use crate::css::Keyword;
use nve_abi::table::effect;
use nve_tables::tables::{
    DebugId, DragDrop, Image, ImageSrc, Interaction, Link, LinkRel, LinkTarget, Overlay,
    PointerCaptureMode, Scroll, StreamBoundary, TableSemantics, TextInput, NVE_STREAM_SLOT_ATTR,
    NVE_STREAM_SLOT_ROLE_ATTR, NVE_SUSPENSE_ATTR,
};
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};
use wasm_bindgen::JsCast;

use crate::css::write_compositor_css;
use crate::events::RootEventDelegator;
use crate::scroll_dom::apply_compositor_properties_live;
use crate::table_system::is_safe_web_url;
use crate::WebBackend;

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
        let _ = container.set_attribute(crate::document_host::MOUNT_ROOT_ATTR, "");
        if let Some(scope) = container
            .get_attribute(crate::document_host::MOUNT_ROOT_SCOPE_ATTR)
            .filter(|s| !s.trim().is_empty())
        {
            backend.set_id_scope(Some(scope));
        }
        let delegator = RootEventDelegator::attach(container.clone(), &backend);
        backend.delegated_events = Some(delegator);
        backend.mount_root = Some(container);
        backend.attach_visual_viewport_listener();
        backend
    }

    /// Immediately tears down all root DOM listeners, key surface registration, native event
    /// bridges, visual-viewport listeners, and overlay fallback observers for surface unmount.
    pub fn detach_dom(&mut self) {
        self.delegated_events = None;
        self.native_event_bridges = crate::native_events::NativeEventBridges::default();
        self.visual_viewport_tracker = None;
        self.overlay_anchors.clear();
        self.overlay_anchor_targets.clear();
        self.table_semantics_nodes.clear();
        self.pending_events.borrow_mut().clear();
        self.live_elements.clear();
        self.mount_root = None;
    }

    /// Pauses or resumes this surface's key-dispatcher registration (when suspended, keys bypass
    /// this surface and route directly to any enclosing surface).
    pub fn set_suspended(&mut self, suspended: bool) {
        if suspended {
            self.pending_events.borrow_mut().clear();
        }
        if let Some(ref mut delegator) = self.delegated_events {
            delegator.set_suspended(suspended, &self.event_state.borrow(), &self.live_elements);
        }
    }

    pub(crate) fn clear_live_dom(&mut self) {
        if let Some(ref root) = self.mount_root {
            root.set_inner_html("");
        }
        self.live_elements.clear();
        self.last_requested_scroll_seq.clear();
        self.pending_scroll_sync.clear();
        self.pending_autofocus.clear();
        self.pending_roving_focus.clear();
        self.focus_anchor.clear();
        self.focus_dfs_scratch.clear();
        self.last_input_modality = nve_tables::FocusModality::Pointer;
        self.programmatic_scroll_guard.borrow_mut().clear();
        self.overlay_anchors.clear();
        self.overlay_anchor_targets.clear();
        self.table_semantics_nodes.clear();
        self.dropped_files.borrow_mut().clear();
        if let Some(ref mut delegator) = self.delegated_events {
            delegator.clear_pointer_state();
        }
    }

    pub(crate) fn commit_live_dom(&mut self, store: &NodeStore, changes: &ChangeSet) -> u32 {
        let Some(mount_root) = self.mount_root.clone() else {
            return 0;
        };
        let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
            return 0;
        };
        if self.native_event_bridges.is_stale(self.renderer.registry()) {
            let sinks = self.event_sinks();
            self.native_event_bridges
                .refresh(self.renderer.registry(), &mount_root, &sinks);
        }

        // 0. Snapshot pre-removal DOM focus anchor and immediately recover to any pre-existing
        //    surviving target BEFORE Step 1 calls `el.remove()`, preserving native `:focus-visible`.
        let deferred_focus_recovery = self.pre_commit_focus_recovery(&doc, &mount_root, store);

        // 1. Prune removed/invalidated pointer capture & hover state, notify plugins BEFORE
        //    removing destroyed DOM elements so `remove_node` sees `live_element: Some(el)`.
        if let Some(ref mut delegator) = self.delegated_events {
            let invalidated = delegator.prune_pointer_state(store, &self.event_state.borrow());
            if let Some((pid, cap_id)) = invalidated
                && let Some(cap_el) = self.live_elements.get(&cap_id)
            {
                let _ = cap_el.release_pointer_capture(pid);
            }
        }
        let mut core_muts = 0u32;
        self.renderer
            .remove_plugins(changes, self.id_scope.as_deref(), Some(&self.live_elements));
        for &id in &changes.removed {
            self.clear_scroll_seq(id);
            self.overlay_anchors.remove(id);
            self.table_semantics_nodes.remove(&id);
            if let Some(el) = self.live_elements.remove(&id) {
                el.remove();
            }
            core_muts += 1;
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached {
                self.clear_scroll_seq(id);
            }
        }
        if let Some(tc) = changes.table(Overlay::slot()) {
            for &id in &tc.detached {
                self.overlay_anchors.remove(id);
            }
        }

        // 2. Deferred DOM creation: create/adopt elements ONCE after all initial tables attach.
        let mut created_set = std::mem::take(&mut self.created_scratch);
        created_set.clear();
        let mut retagged = std::mem::take(&mut self.retagged_scratch);
        retagged.clear();
        for &id in &changes.created {
            if !store.is_live(id) {
                continue;
            }
            created_set.insert(id);
            let (tag, ns) = self.renderer.registry().resolve_tag(store, id);
            let (el, restore_focus) = if let Some(adopted) = self.live_elements.get(&id).cloned() {
                if adopted.tag_name().eq_ignore_ascii_case(tag) {
                    (adopted, false)
                } else {
                    let fresh = create_dom_element(&doc, id, tag, ns);
                    let was_active = self.retag_live(store, id, &adopted, &fresh);
                    retagged.push(id);
                    (fresh, was_active)
                }
            } else {
                let fresh = create_dom_element(&doc, id, tag, ns);
                self.live_elements.insert(id, fresh.clone());
                (fresh, false)
            };
            self.sync_full_element(store, id, &el, tag);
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

        // 3. Touched nodes: non-destructive COMPOSITE-only fast lane vs full sync.
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if !store.is_live(id) || created_set.contains(&id) {
                continue;
            }
            if fx == effect::COMPOSITE {
                if let Some(el) = self.live_elements.get(&id).cloned() {
                    apply_compositor_properties_live(store, id, &el);
                    self.sync_requested_scroll(store, id, &el, true);
                    self.renderer.composite_fast_lane_hits += 1;
                    core_muts += 1;
                }
                continue;
            }
            let (tag, ns) = if id == NodeId::ROOT {
                ("div", None)
            } else {
                self.renderer.registry().resolve_tag(store, id)
            };
            let had_inline_cls = self
                .live_elements
                .get(&id)
                .is_some_and(|e| crate::wasm_dom_inline::has_css_class(e, "nve-p"));
            let (el, restore_focus) = if let Some(existing) = self.live_elements.get(&id).cloned() {
                if id != NodeId::ROOT && !existing.tag_name().eq_ignore_ascii_case(tag) {
                    let fresh = create_dom_element(&doc, id, tag, ns);
                    let was_active = self.retag_live(store, id, &existing, &fresh);
                    retagged.push(id);
                    (fresh, was_active)
                } else {
                    (existing, false)
                }
            } else {
                let fresh = create_dom_element(&doc, id, tag, ns);
                self.live_elements.insert(id, fresh.clone());
                (fresh, false)
            };
            self.sync_full_element(store, id, &el, tag);
            self.renderer.full_style_rebuilds += 1;
            core_muts += 1;
            if restore_focus && let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html_el.focus();
            }
            if !store.children(id).is_empty()
                && (had_inline_cls != store.is_inline_context_root(id)
                    || fx & effect::REALIZE != 0)
            {
                self.resync_inline_subtree(&doc, store, id, &mut retagged);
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
        // A retagged element is a fresh element: imperative plugin state must be re-applied.
        for &id in &retagged {
            self.renderer.queue_connected_sync_node(store, id);
        }
        self.created_scratch = created_set;
        self.retagged_scratch = retagged;

        // 5. Reconcile DOM children order (skipping plugin-owned inner HTML and removing stray Text nodes).
        for &parent in &changes.children {
            if self.renderer.plugin_inner_html(parent).is_some()
                || self.renderer.registry().owns_children(store, parent)
            {
                continue;
            }
            let Some(parent_el) = self.live_elements.get(&parent).cloned() else {
                continue;
            };
            let wanted = store.children(parent);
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
                        && parent_el.is_connected()
                        && crate::table_system::needs_connected_sync_on_place(
                            &self.created_scratch,
                            store,
                            cid,
                        )
                    {
                        let _ = self.renderer.queue_connected_sync_subtree(store, cid);
                    }
                }
            }
            while let Some(extra) = cursor {
                cursor = extra.next_element_sibling();
                extra.remove();
            }
            let (ptag, _) = if parent == NodeId::ROOT {
                ("div", None)
            } else {
                self.renderer.registry().resolve_tag(store, parent)
            };
            self.sync_own_text_node(&doc, store, parent, &parent_el, ptag);
            // Recursively resync `.nve-p` / `.nve-i` and `div <-> span` tags across transitions.
            let mut inline_retagged = Vec::new();
            self.resync_inline_subtree(&doc, store, parent, &mut inline_retagged);
            for &cid in wanted {
                self.resync_inline_subtree(&doc, store, cid, &mut inline_retagged);
            }
            if !inline_retagged.is_empty() {
                self.renderer
                    .replay_retagged_nodes(store, &self.live_elements, &inline_retagged);
            }
            for id in inline_retagged {
                self.renderer.queue_connected_sync_node(store, id);
            }
        }

        // 6. Flush compiled CSS rules BEFORE Step-6 measurements (`getBoundingClientRect`),
        //    `showModal()`/`showPopover()`, and `scrollLeft`/`scrollTop` writes so newly mounted
        //    classes (dimensions, overflow, anchor-name) are active before any layout read.
        self.stylesheet.flush_to_dom(&doc);

        // 7. Reconcile overlay anchor-name ownership (O(M + D), stripping stale `anchor-name`
        //    on detach/remove/retarget), re-flushing only if anchor re-sync generated new rules.
        self.reconcile_overlay_anchor_targets(store, changes);
        if self.stylesheet.has_pending_rules() {
            self.stylesheet.flush_to_dom(&doc);
        }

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
        let mut scroll_synced = false;
        for id in pending_scroll {
            if store.is_live(id)
                && let Some(el) = self.live_elements.get(&id).cloned()
                && el.is_connected()
            {
                self.sync_requested_scroll(store, id, &el, false);
                scroll_synced = true;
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
            self.overlay_anchors.reposition_all();
        }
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

    pub(crate) fn sync_full_element(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
        tag: &str,
    ) {
        let active = self.renderer.registry().active_mask(store, id);
        let resolved =
            self.stylesheet
                .resolve_node_with_active(store, id, self.renderer.registry(), active);
        // The `class` attribute, never `className`: SVG-namespace elements (`nve.svg`) expose
        // `className` as a read-only `SVGAnimatedString`, so assigning it throws.
        if el.get_attribute("class").as_deref().unwrap_or_default() != resolved.classes {
            let _ = el.set_attribute("class", &resolved.classes);
        }
        let mut inline = String::new();
        if !resolved.inline_fallback.is_empty() {
            inline.push_str(&resolved.inline_fallback);
        }
        write_compositor_css(store, id, &mut inline);
        let inline_mask = active & self.renderer.registry().inline_css_mask();
        if inline_mask != 0 {
            self.renderer.registry().for_each_in_mask(inline_mask, |sys| {
                sys.write_inline_css(store, id, &mut inline);
            });
        }
        crate::overlay_anchor::apply_overlay_and_inline_style(
            store,
            id,
            &inline,
            |ov| {
                if ov.is_some() {
                    self.overlay_anchors.sync_node(store, id, el);
                } else {
                    self.overlay_anchors.remove(id);
                }
            },
            |style| {
                if style.is_empty() {
                    let _ = el.remove_attribute("style");
                } else {
                    let _ = el.set_attribute("style", style);
                }
            },
            |state| {
                if let Some(s) = state {
                    let _ = el.set_attribute("data-nve-overlay", s);
                } else {
                    let _ = el.remove_attribute("data-nve-overlay");
                }
            },
        );

        let dbg = store.try_row::<DebugId>(id);
        let dom_id = dbg.map_or("", |d| d.id());
        // An adopted mount container (`<div id="app" data-nve-id="1">`) keeps its host `id`.
        if !dom_id.is_empty() || id != NodeId::ROOT || self.mount_root.as_ref() != Some(el) {
            let scoped = crate::document_host::scope::scope_dom_id(self.id_scope(), dom_id);
            set_or_remove_attr(el, "id", &scoped);
        }
        set_or_remove_attr(el, "data-testid", dbg.map_or("", |d| d.test_id()));
        set_or_remove_attr(el, "slot", dbg.map_or("", |d| d.slot()));
        let boundary = store.try_row::<StreamBoundary>(id);
        set_or_remove_attr(el, NVE_STREAM_SLOT_ATTR, boundary.map_or("", |b| b.stream_slot()));
        set_or_remove_attr(el, NVE_SUSPENSE_ATTR, boundary.map_or("", |b| b.suspense()));
        set_or_remove_attr(
            el,
            NVE_STREAM_SLOT_ROLE_ATTR,
            boundary.and_then(|b| b.slot_role()).map_or("", |r| r.as_attr()),
        );

        if let Some(link) = store.try_row::<Link>(id) {
            let href = link.href();
            if is_safe_web_url(href) {
                let _ = el.set_attribute("href", href);
            } else {
                let _ = el.remove_attribute("href");
            }
            let is_blank = link.target() == LinkTarget::Blank;
            let target_str = match link.target() {
                LinkTarget::Default | LinkTarget::Self_ => "",
                LinkTarget::Blank => "_blank",
                LinkTarget::Parent => "_parent",
            };
            set_or_remove_attr(el, "target", target_str);
            let rel_flags = if is_blank {
                link.rel() | LinkRel::NOOPENER | LinkRel::NOREFERRER
            } else {
                link.rel()
            };
            if !rel_flags.is_empty() {
                let mut rel = String::new();
                for (flag, kw) in [
                    (LinkRel::NOOPENER, "noopener"),
                    (LinkRel::NOREFERRER, "noreferrer"),
                    (LinkRel::NOFOLLOW, "nofollow"),
                ] {
                    if rel_flags.contains(flag) {
                        if !rel.is_empty() {
                            rel.push(' ');
                        }
                        rel.push_str(kw);
                    }
                }
                set_or_remove_attr(el, "rel", &rel);
            } else {
                let _ = el.remove_attribute("rel");
            }
        } else {
            let _ = el.remove_attribute("href");
            let _ = el.remove_attribute("target");
            let _ = el.remove_attribute("rel");
        }

        if let Some(img) = store.try_row::<Image>(id) {
            if !img.src().is_none()
                && let Some(nve_tables::tables::ImageSrcView::Url(url)) =
                    store.resource::<ImageSrc>(img.src())
                && is_safe_web_url(url)
            {
                let _ = el.set_attribute("src", url);
            } else {
                let _ = el.remove_attribute("src");
            }
            set_or_remove_attr(el, "alt", img.alt());
        } else {
            let _ = el.remove_attribute("alt");
        }

        if let Some(ti) = store.try_row::<TextInput>(id) {
            let val = ti.value();
            // Adopted SSR controls keep their pre-hydration `.value` until 3-way reconciliation.
            #[cfg(feature = "hydrate")]
            let defer_value = self.deferred_controls.contains(&id);
            #[cfg(not(feature = "hydrate"))]
            let defer_value = false;
            let write_value = self
                .input_sync
                .borrow_mut()
                .on_backend_value_commit(id, val, defer_value);
            if write_value {
                crate::input_attrs::write_dom_control_value(el, val);
            }
            if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
                if nve_tables::tables::is_password_input(ti) {
                    inp.set_type("password");
                } else if ti.input_kind() == nve_tables::tables::InputKind::Text {
                    let _ = el.remove_attribute("type");
                } else {
                    inp.set_type(ti.input_kind().keyword());
                }
            }
            set_or_remove_attr(el, "placeholder", ti.placeholder());
            set_or_remove_attr(el, "autocomplete", ti.autofill().map_or("", |a| a.whatwg_token()));
            let im = if ti.input_mode() != nve_tables::InputMode::Text { ti.input_mode().whatwg_token() } else { "" };
            set_or_remove_attr(el, "inputmode", im);
            set_bool_attr(el, "required", ti.required());
            set_bool_attr(el, "readonly", ti.read_only());
            let ml_str = ti.max_length().map(|ml| ml.to_string());
            set_or_remove_attr(el, "maxlength", ml_str.as_deref().unwrap_or(""));
        }
        if let Some(inter) = store.try_row::<Interaction>(id) {
            set_bool_attr(el, "disabled", inter.disabled());
            if inter.disabled() || crate::aria::should_remove_core_attr("aria-disabled", self.renderer.plugin_attrs(id)) {
                set_or_remove_attr(el, "aria-disabled", if inter.disabled() { "true" } else { "" });
            }
            let ti_str = crate::table_system::effective_tab_index(
                &el.tag_name(),
                el.get_attribute("href").is_some_and(|h| !h.is_empty()),
                inter.focusable(),
                inter.disabled(),
                inter.tab_index(),
            )
            .map(|idx| idx.to_string());
            self.record_roving_tabindex_loss(id, el, ti_str.as_deref());
            set_or_remove_attr(el, "tabindex", ti_str.as_deref().unwrap_or(""));
            let cap = if !inter.disabled() && inter.capture_mode() == PointerCaptureMode::OnPrimaryDown { "primary" } else { "" };
            set_or_remove_attr(el, "data-nve-capture", cap);
            set_bool_attr(el, "data-nve-keep-focus", inter.keep_focus_on_press());
            let want_autofocus = inter.autofocus() && !inter.disabled();
            if want_autofocus && !el.has_attribute("autofocus") {
                let _ = el.set_attribute("autofocus", "");
                self.pending_autofocus.push(id);
            } else if !want_autofocus && el.has_attribute("autofocus") {
                let _ = el.remove_attribute("autofocus");
            }
        } else {
            let pa = self.renderer.plugin_attrs(id);
            for attr in ["disabled", "aria-disabled", "tabindex", "data-nve-capture", "data-nve-keep-focus", "autofocus"] {
                if crate::aria::should_remove_core_attr(attr, pa) { let _ = el.remove_attribute(attr); }
            }
        }
        let node_disabled = store.try_row::<Interaction>(id).is_some_and(|i| i.disabled());
        set_or_remove_attr(el, "draggable", if !node_disabled && store.try_row::<DragDrop>(id).is_some_and(|d| d.draggable()) { "true" } else { "" });
        if id != NodeId::ROOT {
            let sync_table = if store.has::<TableSemantics>(id) {
                self.table_semantics_nodes.insert(id);
                true
            } else {
                !self.table_semantics_nodes.is_empty() && self.table_semantics_nodes.remove(&id)
            };
            crate::aria::sync_accessibility_dom_attrs(
                store,
                id,
                el,
                self.id_scope(),
                self.renderer.plugin_attrs(id),
                sync_table,
            );
        }
        self.sync_requested_scroll(store, id, el, true);
        if let Some(doc) = el.owner_document() {
            self.sync_own_text_node(&doc, store, id, el, tag);
        }
    }
}

#[inline]
fn set_or_remove_attr(el: &web_sys::Element, name: &str, value: &str) {
    if value.is_empty() {
        let _ = el.remove_attribute(name);
    } else {
        let _ = el.set_attribute(name, value);
    }
}

#[inline]
fn set_bool_attr(el: &web_sys::Element, name: &str, enabled: bool) {
    if enabled {
        let _ = el.set_attribute(name, "");
    } else {
        let _ = el.remove_attribute(name);
    }
}

pub(crate) fn create_dom_element(
    doc: &web_sys::Document,
    id: NodeId,
    tag: &str,
    ns: Option<&'static str>,
) -> web_sys::Element {
    let el = if let Some(ns_uri) = ns {
        doc.create_element_ns(Some(ns_uri), tag)
            .unwrap_or_else(|_| doc.create_element("div").expect("create fallback div"))
    } else {
        doc.create_element(tag)
            .unwrap_or_else(|_| doc.create_element("div").expect("create fallback div"))
    };
    let _ = el.set_attribute("data-nve-id", &id.raw().to_string());
    el
}
