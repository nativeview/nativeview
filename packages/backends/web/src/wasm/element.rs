//! Per-element live sync: realizing `id`'s element and writing its core attributes and own text
//! through the renderer's [`DomShadow`], so only values that changed since the backend's own
//! last write cross into JS and nothing is read back ([INV:web-no-dom-readback]).

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    DebugId, DragDrop, Interaction, InteractionRef, Layout, Overlay, PointerCaptureMode,
};
use wasm_bindgen::JsCast;

use crate::css::write_compositor_css;
use crate::table_system::shadow::{plugin_owns, AttrWrite, CoreAttr, DomShadow};
use crate::WebBackend;

/// One element's core-attribute writes, each skipped when the shadow already holds the value
/// or a plugin owns the name.
pub(crate) struct AttrSync<'a> {
    pub(crate) shadow: &'a mut DomShadow,
    pub(crate) plugin_attrs: &'a [(String, String)],
    pub(crate) el: &'a web_sys::Element,
    pub(crate) id: NodeId,
}

impl AttrSync<'_> {
    /// Sets `attr` to `value` (`None` removes it) unless that is what the backend last wrote or
    /// a plugin owns the name.
    #[inline]
    pub(crate) fn set(&mut self, attr: CoreAttr, value: Option<&str>) {
        if plugin_owns(self.plugin_attrs, attr.name()) {
            return;
        }
        match self.shadow.attr(self.id, attr, value) {
            AttrWrite::Keep => {}
            AttrWrite::Set => {
                let _ = self.el.set_attribute(attr.name(), value.unwrap_or_default());
            }
            AttrWrite::Remove => {
                let _ = self.el.remove_attribute(attr.name());
            }
        }
    }
}

/// Nodes whose only change this commit is their `TextContent` row: no other table changed or
/// detached, and the row neither attached nor detached. Their classes, inline style, attributes
/// and ARIA cannot have changed (none of them reads `TextContent`), so the sync writes just the
/// own text.
#[derive(Default)]
pub(crate) struct TextOnlyLane {
    text: Vec<u64>,
    other: Vec<u64>,
}

impl TextOnlyLane {
    fn mark(bits: &mut Vec<u64>, id: NodeId) {
        let (w, b) = (id.index() / 64, id.index() % 64);
        if w >= bits.len() {
            bits.resize(w + 1, 0);
        }
        bits[w] |= 1 << b;
    }

    fn has(bits: &[u64], id: NodeId) -> bool {
        bits.get(id.index() / 64).is_some_and(|w| w & (1 << (id.index() % 64)) != 0)
    }

    pub(crate) fn compute(&mut self, changes: &nativeview_store::ChangeSet) {
        self.text.iter_mut().chain(self.other.iter_mut()).for_each(|w| *w = 0);
        let text_slot = <nativeview_tables::tables::TextContent as nativeview_store::NvTable>::slot();
        for tc in changes.tables() {
            let bits = if tc.slot == text_slot { &mut self.text } else { &mut self.other };
            for &id in &tc.nodes {
                Self::mark(bits, id);
            }
            for &id in &tc.detached {
                Self::mark(&mut self.other, id);
            }
        }
        for &id in &changes.created {
            Self::mark(&mut self.other, id);
        }
    }

    pub(crate) fn contains(&self, id: NodeId) -> bool {
        Self::has(&self.text, id) && !Self::has(&self.other, id)
    }
}

/// A string attribute: absent when empty.
#[inline]
const fn non_empty(v: &str) -> Option<&str> {
    if v.is_empty() { None } else { Some(v) }
}

/// A boolean attribute: present with an empty value.
#[inline]
const fn flag(on: bool) -> Option<&'static str> {
    if on { Some("") } else { None }
}

impl WebBackend {
    /// Re-syncs the nodes whose plugin released a core-owned attribute name this commit.
    pub(crate) fn sync_released_core_attrs(&mut self, store: &NodeStore) {
        for id in self.renderer.dom_shadow.take_resync() {
            if store.is_live(id) && let Some(el) = self.live_elements.get(&id).cloned() {
                let (tag, _) = self.renderer.registry().resolve_tag(store, id);
                self.sync_full_element(store, id, &el, tag, false);
            }
        }
    }

    /// Reuse a matching element or the mount container itself. A root *inside* the
    /// container belongs to the renderer and can retag just like any other node.
    /// Returns the element and whether the replaced element held focus.
    pub(crate) fn ensure_element(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        id: NodeId,
        tag: &str,
        ns: Option<&'static str>,
        retagged: &mut Vec<NodeId>,
    ) -> (web_sys::Element, bool) {
        let key = self.renderer.dom_shadow.tag_key(ns, tag);
        match self.live_elements.get(&id).cloned() {
            Some(existing) if self.renderer.dom_shadow.tag_is(id, key)
                || (id == NodeId::ROOT && self.mount_root.as_ref() == Some(&existing)) => (existing, false),
            Some(existing) => {
                let fresh = nv_create_element(doc, tag, ns, id.raw());
                let was_active = self.retag_live(store, id, &existing, &fresh);
                self.renderer.dom_shadow.retagged(id, key);
                // Retagging connects the replacement before the first sync. Its
                // connectedCallback may already have added tokens. We own none yet.
                if tag.contains('-') {
                    self.renderer.dom_shadow.set_class_text(id, String::new());
                }
                retagged.push(id);
                (fresh, was_active)
            }
            None => {
                let fresh = nv_create_element(doc, tag, ns, id.raw());
                self.live_elements.insert(id, fresh.clone());
                self.renderer.dom_shadow.created(id, key);
                self.own_text.set(id, None);
                (fresh, false)
            }
        }
    }

    pub(crate) fn sync_element_tabindex(&mut self, store: &NodeStore, id: NodeId, el: &web_sys::Element, tag: &str, inter: InteractionRef<'_>) {
        let mut buf = [0u8; 8];
        let skip = self.renderer.registry().owns_tabindex(store, id);
        // `href` is plugin-written (`nv.link`): its mirror is the source, never the DOM.
        let has_href = !skip
            && tag.eq_ignore_ascii_case("a")
            && self.renderer.plugin_attrs(id).iter().any(|(k, v)| k == "href" && !v.is_empty());
        let ti = (!skip)
            .then(|| crate::table_system::effective_tab_index(tag, has_href, inter.focusable(), inter.disabled(), inter.tab_index()))
            .flatten()
            .map(|idx| format_tab_index(idx, &mut buf));
        // A focused roving item losing `tabindex="0"` (composite ARIA widgets) hands focus to
        // the group's new `tabindex="0"` item after the commit.
        if ti == Some("-1")
            && self.renderer.dom_shadow.attr_is(id, CoreAttr::TabIndex, Some("0"))
            && el
                .owner_document()
                .and_then(|d| d.active_element())
                .is_some_and(|active| active.is_same_node(Some(el)))
        {
            self.pending_roving_focus.push(id);
        }
        let (shadow, plugin_attrs) = self.renderer.shadow_and_plugin_attrs(id);
        AttrSync { shadow, plugin_attrs, el, id }.set(CoreAttr::TabIndex, ti);
    }

    /// Syncs `id`'s class, inline style, core attributes, ARIA, scroll request and own text onto
    /// `el`. Returns `true` when `defer_anchor_tabindex` deferred an `<a>` `tabindex` sync until
    /// after Step 4 (plugin-written `href`).
    pub(crate) fn sync_full_element(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
        tag: &str,
        defer_anchor_tabindex: bool,
    ) -> bool {
        let active = self.renderer.registry().active_mask(store, id);
        let mut inline = String::new();
        let (classes_owned, compositor_in_stylesheet);
        let mut resolved_rc = None;
        let classes_ref: &str;
        if let Some(sheet) = crate::wasm::hooks::ensure_stylesheet(
            &mut self.stylesheet,
            self.id_scope.as_deref(),
            self.class_naming,
            self.naming_explicit,
        ) {
            let resolved = resolved_rc.insert(sheet.resolve_node_with_active(
                store,
                id,
                self.renderer.registry(),
                active,
            ));
            inline.push_str(&resolved.inline_fallback);
            classes_ref = &resolved.classes;
            compositor_in_stylesheet = resolved.compositor_in_stylesheet;
        } else {
            let mut cls = String::from(crate::css::class_tokens::structural_classes(store, id));
            self.renderer.registry().append_class_tokens(store, id, active, &mut cls);
            classes_owned = cls;
            classes_ref = &classes_owned;
            compositor_in_stylesheet = false;
        }
        // The `class` attribute, never `className`: SVG-namespace elements (`nv.svg`) expose
        // `className` as a read-only `SVGAnimatedString`, so assigning it throws.
        let write = self.renderer.dom_shadow.class(id, classes_ref);
        // A custom element's own code adds class tokens of its own (`hydrated`, state classes):
        // there the core adds and removes only its own tokens.
        if write != AttrWrite::Keep {
            // An adopted mount root stays in place even when a later commit requests a
            // different tag. Its saved class list belongs to that live element. Ordinary
            // retags clear the saved list when replacing the element.
            let custom = tag.contains('-');
            let previous = if custom || id == NodeId::ROOT {
                self.renderer.dom_shadow.class_text(id)
            } else {
                None
            };
            if let Some(prev) = previous {
                apply_class_diff(el, prev, classes_ref);
            } else if write == AttrWrite::Set {
                let _ = el.set_attribute("class", classes_ref);
            } else {
                let _ = el.remove_attribute("class");
            }
            if custom || previous.is_some() {
                self.renderer.dom_shadow.set_class_text(id, classes_ref.to_owned());
            }
        }
        if !compositor_in_stylesheet && nativeview_tables::usage::runtime_css_used() {
            write_compositor_css(store, id, &mut inline);
        }
        if let Some(vt_name) = self.view_transitions.as_deref().and_then(|v| v.name_of(id)) {
            inline.push_str("view-transition-name:");
            inline.push_str(vt_name);
            inline.push(';');
        }
        self.renderer.registry().write_inline_css(store, id, active, &mut inline);
        // Exiting the JS anchor fallback clears its positioning properties BEFORE the style write
        // and invalidates `style` so author values come back. Staying active across a retarget must
        // NOT wipe inline `style` (which would strip `left`/`top`/`width`/`height` before Phase 1
        // and snap CSS `transition: inset` from `auto`).
        let ov = store.try_row::<Overlay>(id);
        let resp = store.try_row::<nativeview_tables::tables::Responsive>(id);
        let fb_state = if let Some(anchors) = crate::wasm::hooks::ensure_anchor_fallback(&mut self.anchor_fallback) {
            if ov.is_some() || resp.as_ref().is_some_and(|r| r.has_anchor_target()) {
                anchors.sync_node(store, id, el)
            } else {
                anchors.remove(id)
            }
        } else {
            crate::overlay_anchor::FallbackSyncState::Inactive
        };
        if fb_state == crate::overlay_anchor::FallbackSyncState::Exited {
            self.renderer.dom_shadow.invalidate_attr(id, "style");
        }
        let dbg = store.try_row::<DebugId>(id);
        let dom_id = dbg.map_or("", |d| d.id());
        // An adopted mount container (`<div id="app" data-nv-id="1">`) keeps its host `id`.
        let scoped_id = (!dom_id.is_empty() || id != NodeId::ROOT || self.mount_root.as_ref() != Some(el))
            .then(|| crate::document_host::scope::scope_dom_id(self.id_scope.as_deref(), dom_id));
        let inter = store.try_row::<Interaction>(id);
        let disabled = inter.as_ref().is_some_and(|i| i.disabled());
        let draggable = !disabled && store.try_row::<DragDrop>(id).is_some_and(|d| d.draggable());
        let dir_attr = store
            .try_row::<Layout>(id)
            .and_then(|l| crate::table_system::direction_attr(l.direction()));
        let until_found = store
            .try_row::<nativeview_tables::tables::Accessibility>(id)
            .is_some_and(|a| a.until_found());
        let static_hidden = store
            .try_row::<Layout>(id)
            .is_some_and(|l| l.display() == nativeview_tables::tables::Display::None)
            && !nativeview_tables::interaction::style_rules_of(store, id)
                .is_some_and(|r| r.has_any(nativeview_tables::rules::RuleSummaryMask::AFFECTS_BOX));
        let id_scope = self.id_scope.as_deref();
        let (shadow, plugin_attrs) = self.renderer.shadow_and_plugin_attrs(id);
        let mut reapply_fallback = false;
        let mut style_rewritten = false;
        if !plugin_owns(plugin_attrs, CoreAttr::Style.name()) {
            let style_val = non_empty(&inline);
            let write = shadow.attr(id, CoreAttr::Style, style_val);
            match crate::overlay_anchor::fallback_style_sync_action(fb_state, write != AttrWrite::Keep) {
                crate::overlay_anchor::FallbackStyleAction::Skip => {}
                crate::overlay_anchor::FallbackStyleAction::RewriteWhole => match write {
                    AttrWrite::Set => {
                        crate::events::wasm_helpers::set_style_text(el, style_val.unwrap_or_default());
                        style_rewritten = true;
                    }
                    AttrWrite::Remove => {
                        let _ = el.remove_attribute("style");
                        style_rewritten = true;
                    }
                    AttrWrite::Keep => {}
                },
                crate::overlay_anchor::FallbackStyleAction::RewriteAndReapplyFallback => {
                    match write {
                        AttrWrite::Set => {
                            crate::events::wasm_helpers::set_style_text(el, style_val.unwrap_or_default());
                            style_rewritten = true;
                        }
                        AttrWrite::Remove => {
                            let _ = el.remove_attribute("style");
                            style_rewritten = true;
                        }
                        AttrWrite::Keep => {}
                    }
                    reapply_fallback = true;
                }
            }
        }
        let mut attrs = AttrSync { shadow, plugin_attrs, el, id };
        attrs.set(CoreAttr::Overlay, crate::overlay_anchor::overlay_state_attr(ov.as_ref()));
        if let Some(scoped) = &scoped_id {
            attrs.set(CoreAttr::Id, non_empty(scoped));
        }
        attrs.set(CoreAttr::TestId, non_empty(dbg.map_or("", |d| d.test_id())));
        attrs.set(CoreAttr::Slot, non_empty(dbg.map_or("", |d| d.slot())));
        attrs.set(CoreAttr::Theme, store.tokens().node_theme_attr(id));
        attrs.set(CoreAttr::Draggable, draggable.then_some("true"));
        attrs.set(CoreAttr::Dir, dir_attr);
        // `DomShadow::attr` skips unchanged attribute writes (no DOM readback;
        // `[INV:web-no-dom-readback]`), preserving browser-revealed `hidden="until-found"` after
        // `beforematch` until the authored `until_found` state actually changes.
        attrs.set(
            CoreAttr::Hidden,
            if until_found { Some("until-found") } else { flag(static_hidden) },
        );
        attrs.set(
            CoreAttr::AnchorName,
            resp.as_ref().filter(|r| r.has_anchor_name()).map(|r| r.anchor_name()),
        );
        attrs.set(
            CoreAttr::AnchorScope,
            resp.as_ref().is_some_and(|r| r.is_anchor_scope_all()).then_some("all"),
        );
        let sel_view = nativeview_tables::interaction::node_selectors_of(store, id);
        let desired_attrs = sel_view
            .iter()
            .flat_map(|s| s.iter_attrs())
            .map(|a| (a.key, a.value.map_or("", |(_, v)| v)));
        attrs.shadow.sync_data_attrs(
            id,
            desired_attrs,
            |name, val| {
                if !plugin_owns(attrs.plugin_attrs, name) {
                    let _ = attrs.el.set_attribute(name, val);
                }
            },
            |name| {
                if !plugin_owns(attrs.plugin_attrs, name) {
                    let _ = attrs.el.remove_attribute(name);
                }
            },
        );
        let mut autofocus_added = false;
        let mut focus_requested = false;
        let mut blur_requested = false;
        if let Some(inter) = &inter {
            attrs.set(CoreAttr::Disabled, flag(disabled));
            attrs.set(CoreAttr::AriaDisabled, disabled.then_some("true"));
            attrs.set(CoreAttr::Inert, flag(inter.inert()));
            let capture = !disabled && inter.capture_mode() == PointerCaptureMode::OnPrimaryDown;
            attrs.set(CoreAttr::Capture, capture.then_some("primary"));
            attrs.set(CoreAttr::KeepFocus, flag(inter.keep_focus_on_press()));
            let want_autofocus = inter.autofocus() && !disabled;
            autofocus_added = want_autofocus && attrs.shadow.attr_is(id, CoreAttr::Autofocus, None);
            attrs.set(CoreAttr::Autofocus, flag(want_autofocus));
            let tok = inter.focus_request();
            let blur_tok = inter.blur_request();
            let raw = (tok as u8) | ((blur_tok as u8) << 2);
            let idx = id.index() as usize;
            let prev = self
                .last_focus_request
                .get(idx)
                .copied()
                .filter(|&(nid, _)| nid == id)
                .map_or(0, |(_, t)| t);
            if raw != prev {
                if idx >= self.last_focus_request.len() {
                    self.last_focus_request.resize(idx + 1, (NodeId::NULL, 0));
                }
                self.last_focus_request[idx] = (id, raw);
                focus_requested = tok.is_some() && tok as u8 != (prev & 0x03) && !disabled;
                blur_requested = blur_tok.is_some() && blur_tok as u8 != ((prev >> 2) & 0x03);
            }
        } else {
            let idx = id.index() as usize;
            if self.last_focus_request.get(idx).is_some_and(|&(nid, _)| nid == id) {
                self.last_focus_request[idx] = (NodeId::NULL, 0);
            }
            for attr in [CoreAttr::Disabled, CoreAttr::AriaDisabled, CoreAttr::Inert, CoreAttr::TabIndex, CoreAttr::Capture, CoreAttr::KeepFocus, CoreAttr::Autofocus] {
                attrs.set(attr, None);
            }
        }
        if id != NodeId::ROOT {
            crate::aria::sync_accessibility_dom_attrs(attrs.shadow, store, id, el, id_scope, plugin_attrs);
        }
        if reapply_fallback && let Some(anchors) = self.anchor_fallback.as_deref() {
            anchors.reapply_cached_inline(id, el);
        }
        if style_rewritten && let Some(shapes) = self.box_shapes.as_deref() && shapes.is_tracked(id) {
            shapes.reapply_cached_inline(id, el);
        }
        if style_rewritten && let Some(conc) = self.concentric.as_deref() && conc.is_tracked(id) {
            conc.reapply_cached_inline(id, el);
        }
        if style_rewritten {
            self.fading_edges.reapply_cached_inline(id, el);
        }
        if autofocus_added {
            self.pending_autofocus.push(id);
        }
        if focus_requested {
            self.pending_focus_request.push(id);
        }
        if blur_requested {
            self.pending_blur_request.push(id);
        }
        let defer_tabindex = defer_anchor_tabindex && tag.eq_ignore_ascii_case("a");
        if let Some(inter) = inter
            && !defer_tabindex
        {
            self.sync_element_tabindex(store, id, el, tag, inter);
        }
        self.sync_requested_scroll(store, id, el, true);
        self.sync_own_text_node(store, id, el, tag);
        defer_tabindex && store.has::<Interaction>(id)
    }
}

/// Recomputes document-unique `view-transition-name` values across all visible native
/// `SharedTransition` nodes in document order (matching SSR), returning live nodes whose
/// assigned name changed and must re-sync inline `style`.
pub(crate) fn refresh_view_transition_names_inner(
    names: &mut nativeview_abi::hash::HashMap<NodeId, String>,
    store: &NodeStore,
    changes: &nativeview_store::ChangeSet,
) -> Vec<NodeId> {
    use nativeview_store::NvTable;
    use nativeview_tables::tables::{
        is_node_display_none, Layout, Overlay, SharedTransition, HeroTransitionMode,
        SharedTransitionRole,
    };
    use crate::css::ViewTransitionNameScope;
    let has_rows = store
        .table_storage(SharedTransition::slot())
        .is_some_and(|s| !s.owners.is_empty());
    if !has_rows && names.is_empty() {
        return Vec::new();
    }
    let dirty = changes.table(SharedTransition::slot()).is_some()
        || changes.table(Layout::slot()).is_some()
        || changes.table(Overlay::slot()).is_some()
        || !changes.children.is_empty()
        || !changes.removed.is_empty();
    if !dirty {
        return Vec::new();
    }
    let mut next: nativeview_abi::hash::HashMap<NodeId, String> = Default::default();
    if has_rows && store.is_live(NodeId::ROOT) {
        let mut scope = ViewTransitionNameScope::new();
        let mut stack: Vec<(NodeId, bool)> = vec![(NodeId::ROOT, false)];
        while let Some((id, anc_hidden)) = stack.pop() {
            if !store.is_live(id) {
                continue;
            }
            let hidden = anc_hidden || is_node_display_none(store, id);
            if !hidden
                && let Some(st) = store.try_row::<SharedTransition>(id)
                && st.mode() == HeroTransitionMode::Native
                && st.role() == SharedTransitionRole::Element
                && let Some(name) = scope.allocate(st.tag())
            {
                next.insert(id, name);
            }
            for &cid in store.children(id).iter().rev() {
                stack.push((cid, hidden));
            }
        }
    }
    let mut changed = Vec::new();
    for (id, prev) in names.iter() {
        if next.get(id) != Some(prev) {
            changed.push(*id);
        }
    }
    for (id, cur) in &next {
        if names.get(id) != Some(cur) {
            changed.push(*id);
        }
    }
    *names = next;
    changed
}

// Use the browser's variadic classList API for large changes. Only the two owned
// strings cross the boundary. Bound each call below the JS argument limit.
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function nv_patch_classes(el, prev, next) {
  const tokens = /[^\t\n\f\r ]+/g;
  const removed = new Set(prev.match(tokens));
  const added = [];
  for (const token of next.match(tokens) || []) {
    if (!removed.delete(token)) added.push(token);
  }
  const batch = 1024;
  const apply = (op, values) => {
    for (let i = 0; i < values.length; i += batch) {
      el.classList[op](...values.slice(i, i + batch));
    }
  };
  apply("remove", [...removed]);
  apply("add", added);
}
"#)]
extern "C" {
    fn nv_patch_classes(el: &web_sys::Element, prev: &str, next: &str);
}

/// Applies only the difference between the two recorded class lists, with no DOM readback.
fn apply_class_diff(el: &web_sys::Element, prev: &str, next: &str) {
    use crate::css::class_tokens::many_tokens;
    if many_tokens(prev) || many_tokens(next) {
        nv_patch_classes(el, prev, next);
        return;
    }
    let list = el.class_list();
    for token in prev.split_ascii_whitespace().filter(|t| !next.split_ascii_whitespace().any(|n| n == *t)) {
        let _ = list.remove_1(token);
    }
    for token in next.split_ascii_whitespace().filter(|t| !prev.split_ascii_whitespace().any(|p| p == *t)) {
        let _ = list.add_1(token);
    }
}

#[inline]
fn format_tab_index(idx: i16, buf: &mut [u8; 8]) -> &str {
    match idx {
        0 => "0",
        -1 => "-1",
        n => {
            let (mut pos, mut v) = (buf.len(), n.unsigned_abs());
            while v > 0 { pos -= 1; buf[pos] = b'0' + (v % 10) as u8; v /= 10; }
            if n < 0 { pos -= 1; buf[pos] = b'-'; }
            std::str::from_utf8(&buf[pos..]).unwrap_or("")
        }
    }
}

// Stamp the numeric identity before a retag connects the element. Keep creation and
// the constant attribute name in JS so neither the name nor a formatted ID crosses Wasm.
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function nv_create_element(doc, tag, ns, id) {
  let el;
  try {
    el = ns == null ? doc.createElement(tag) : doc.createElementNS(ns, tag);
  } catch {
    el = doc.createElement("div");
  }
  el.setAttribute("data-nv-id", id);
  return el;
}
"#)]
extern "C" {
    fn nv_create_element(doc: &web_sys::Document, tag: &str, ns: Option<&str>, id: u32) -> web_sys::Element;
}

impl WebBackend {
    /// Drains pending `Interaction::blur_request` candidates: blurs `activeElement` iff it sits
    /// inside a requested node and no focus move ran on the same commit, clearing `focus_anchor`.
    pub(crate) fn flush_pending_blur_requests(
        &mut self,
        doc: &web_sys::Document,
        mount_root: &web_sys::Element,
        store: &NodeStore,
        focus_moved: bool,
    ) -> bool {
        if self.pending_blur_request.is_empty() {
            return false;
        }
        let targets: Vec<NodeId> = self.pending_blur_request.drain(..).collect();
        if focus_moved {
            return false;
        }
        let Some((active_id, _, active_el)) = super::focus_recovery::active_node_in_surface(doc, mount_root) else {
            return false;
        };
        if !targets.into_iter().any(|id| store.is_live(id) && nativeview_engine::is_within_subtree(store, active_id, id)) {
            return false;
        }
        if let Some(html) = active_el.dyn_ref::<web_sys::HtmlElement>() {
            let _ = html.blur();
            self.focus_anchor.focused = None;
            return true;
        }
        false
    }
}
