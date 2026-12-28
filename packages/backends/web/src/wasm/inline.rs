//! Live `wasm32` DOM own-text node and `box <-> inline` subtree reconciliation.
//!
//! Keeps leading own `TextContent` synchronized alongside inline element children (matching
//! `ssr.rs` and `ParagraphStore::compile_paragraph`) and re-syncs `.nv-p`/`.nv-i` classes and
//! `div <-> span` tags across deep `box <-> inline` transitions (including `TextContent`
//! attach/detach without child-list edits). Both decide from the renderer's `DomShadow`, never
//! from the DOM ([INV:web-no-dom-readback]).

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::html::is_void_html_tag;
use crate::table_system::shadow::TextWrite;
use crate::WebBackend;

#[wasm_bindgen(inline_js = "
export function nv_own_text_insert(el, s) {
  const t = document.createTextNode(s);
  el.prepend(t);
  return t;
}
export function nv_own_text_set(el, t, s, leaf) {
  if (t.parentNode === el) { t.data = s; return t; }
  // Someone else moved or replaced the backend's text node (e.g. page translation wrapping it
  // in <font>): a leaf is rewritten whole, a container gets a fresh leading text node.
  if (leaf) { el.textContent = s; return el.firstChild; }
  return nv_own_text_insert(el, s);
}
")]
extern "C" {
    /// Prepends a new text node `s` to `el`; the node.
    fn nv_own_text_insert(el: &web_sys::Element, s: &str) -> web_sys::Text;
    /// Sets the backend's own text node `t` of `el` to `s` (one crossing); the node holding it.
    fn nv_own_text_set(el: &web_sys::Element, t: &web_sys::Text, s: &str, leaf: bool) -> web_sys::Text;
}

/// The own text node the backend created (or adopted) for each element, by node slot index, so
/// a text change writes that node without locating it in the DOM.
#[derive(Default)]
pub(crate) struct OwnTextNodes(Vec<Option<(NodeId, web_sys::Text)>>);

impl OwnTextNodes {
    fn get(&self, id: NodeId) -> Option<&web_sys::Text> {
        self.0.get(id.index()).and_then(|e| e.as_ref()).filter(|(n, _)| *n == id).map(|(_, t)| t)
    }

    pub(crate) fn set(&mut self, id: NodeId, node: Option<web_sys::Text>) {
        let idx = id.index();
        if idx >= self.0.len() {
            if node.is_none() {
                return;
            }
            self.0.resize(idx + 1, None);
        }
        self.0[idx] = node.map(|t| (id, t));
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

impl WebBackend {
    /// Synchronizes `id`'s own `TextContent` onto `el`. The own text node is the element's
    /// leading text node (the only child node of a leaf; none for empty text); the shadow records
    /// its text and `own_text` holds the node, so a change is one DOM call that never locates or
    /// reads anything. Void HTML tags (e.g. `<br>`, `<img>`, `<input>`) and plugin-owned-children
    /// / plugin-inner-HTML nodes (including adopted SSR inner HTML no plugin claimed yet) never get
    /// text-node children.
    pub(crate) fn sync_own_text_node(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
        tag: &str,
    ) {
        if self.renderer.plugin_inner_html(id).is_some()
            || self.renderer.registry().owns_children(store, id)
            || self.renderer.dom_shadow.ssr_inner_hash(id).is_some()
        {
            return;
        }
        // Retags move existing children. A span becoming a br must drop its old text
        // and record the absence so the reverse transition can insert it again.
        let text = if is_void_html_tag(tag) {
            ""
        } else {
            store.try_row::<TextContent>(id).map_or("", |tc| tc.text())
        };
        // Backend-owned children (vector border overlay, plugin decorations) make it a container:
        // a leaf rewrite (`textContent`) would delete them.
        let leaf = store.children(id).is_empty()
            && !self.box_shapes.as_deref().is_some_and(|s| s.has_chrome_element(id))
            && !self.renderer.has_plugin_decorations(id);
        let node = match (self.renderer.dom_shadow.text(id, text), self.own_text.get(id)) {
            (TextWrite::Keep, _) => return,
            (TextWrite::Insert, _) => Some(nv_own_text_insert(el, text)),
            (TextWrite::Replace, Some(t)) => Some(nv_own_text_set(el, t, text, leaf)),
            (TextWrite::Remove, Some(t)) => {
                t.remove();
                None
            }
            // No node although text was written (it cannot happen while the shadow and
            // `own_text` agree) or an adopted element: shape the child nodes once.
            (TextWrite::Replace | TextWrite::Remove | TextWrite::Canonicalize, _) => canonicalize_own_text(el, text),
        };
        self.own_text.set(id, node);
    }

    /// Walks `root` and descendants whenever an inline-context flag (`nv-i` / `nv-p`) or
    /// resolved tag (`div <-> span`/`br`) changed, retagging and re-syncing every flipped node.
    pub(crate) fn resync_inline_subtree(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        root: NodeId,
        retagged: &mut Vec<NodeId>,
    ) {
        let mut stack: Vec<NodeId> = vec![root];
        let mut visited = 0usize;
        let cap = store.capacity().max(1);
        while let Some(nid) = stack.pop() {
            if visited > cap || !store.is_live(nid) || !self.live_elements.contains_key(&nid) {
                continue;
            }
            visited += 1;
            let (tag, ns) = self.renderer.registry().resolve_tag(store, nid);
            let tag_changed = nid != NodeId::ROOT
                && !self.renderer.dom_shadow.tag_is(nid, self.renderer.dom_shadow.tag_key(ns, tag));
            if tag_changed || self.inline_flags_stale(store, nid) {
                let (el, restore_focus) = self.ensure_element(doc, store, nid, tag, ns, retagged);
                self.sync_full_element(store, nid, &el, tag, false);
                if restore_focus && let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
                    let _ = html_el.focus();
                }
                stack.extend_from_slice(store.children(nid));
            } else if nid == root {
                for &child in store.children(nid) {
                    if store.is_live(child) && self.live_elements.contains_key(&child) && self.inline_flags_stale(store, child) {
                        stack.push(child);
                    }
                }
            }
        }
    }

    /// Whether `id`'s written `nv-i` / `nv-p` classes (unknown counts as stale) disagree with the
    /// store's inline context.
    fn inline_flags_stale(&self, store: &NodeStore, id: NodeId) -> bool {
        self.renderer
            .dom_shadow
            .inline_flags(id)
            .is_none_or(|flags| flags != crate::css::class_tokens::inline_flags(store, id))
    }

    /// Moves DOM focus to the newly active `[tabindex="0"]` sibling inside the same composite
    /// roving-focus container (`is_composite_aria_group`, covering `radiogroup`, `tablist`,
    /// `menu`, `listbox`, `tree`, and any `Interaction::roving_focus_group(true)` container such
    /// as `role="group"` toggle/choice groups) whenever a focused item lost roving `tabindex="0"`
    /// in this commit and focus has not already moved elsewhere.
    pub(crate) fn sync_roving_tabindex_focus(&mut self, doc: &web_sys::Document, store: &NodeStore) {
        let pending = std::mem::take(&mut self.pending_roving_focus);
        for id in pending {
            if !store.is_live(id) {
                continue;
            }
            let Some(lost_el) = self.live_elements.get(&id) else {
                continue;
            };
            if !lost_el.is_connected()
                || !doc
                    .active_element()
                    .is_some_and(|active| active.is_same_node(Some(lost_el)))
            {
                continue;
            }
            let mut group_info = None;
            let mut cur = store.parent(id);
            for _ in 0..nativeview_store::MAX_TREE_DEPTH {
                let Some(p) = cur else {
                    break;
                };
                if nativeview_engine::is_composite_aria_group(store, p) {
                    if let Some(el) = self.live_elements.get(&p) {
                        group_info = Some((p, el));
                    }
                    break;
                }
                let next = store.parent(p);
                if next == Some(p) {
                    break;
                }
                cur = next;
            }
            let Some((group_id, group)) = group_info else {
                continue;
            };
            if let Ok(candidates) = group
                .query_selector_all("[tabindex=\"0\"]:not([disabled]):not([aria-disabled=\"true\"])")
            {
                let len = candidates.length();
                for i in 0..len {
                    let Some(cand) = candidates.item(i) else { continue };
                    let Ok(cand_el) = cand.dyn_into::<web_sys::Element>() else { continue };
                    if cand_el.is_same_node(Some(lost_el)) {
                        continue;
                    }
                    if crate::wasm::scroll_dom::computed_style(&cand_el).is_some_and(|st| {
                        let disp = crate::wasm::scroll_dom::css_keyword(&st, "display");
                        let vis = crate::wasm::scroll_dom::css_keyword(&st, "visibility");
                        disp == "none" || vis == "hidden" || vis == "collapse"
                    }) {
                        continue;
                    }
                    if let Some(html_el) = cand_el.dyn_ref::<web_sys::HtmlElement>() {
                        let _ = html_el.focus();
                        self.reveal_element_in_scroll_ancestors(store, group_id, &cand_el);
                        break;
                    }
                }
            }
        }
    }

    /// Reveals `cand_el` inside enclosing `Scroll` ancestors using canonical
    /// `nativeview_abi::reveal` geometry (`scroll_padding_*`, nearest alignment) so roving focus
    /// clears fading edges and focus rings without jumping outer scrollports.
    fn reveal_element_in_scroll_ancestors(
        &self,
        store: &NodeStore,
        start_ancestor: NodeId,
        cand_el: &web_sys::Element,
    ) {
        use nativeview_abi::reveal::{RevealAlign, inset_scroll_padding, reveal_delta_aligned};
        use nativeview_tables::tables::{Direction, Layout, Scroll, is_open_overlay};

        let mut cur = Some(start_ancestor);
        for _ in 0..nativeview_store::MAX_TREE_DEPTH {
            let Some(anc_id) = cur else {
                break;
            };
            if let Some(sc) = store.try_row::<Scroll>(anc_id)
                && let Some(anc_el) = self.live_elements.get(&anc_id)
            {
                let (allow_x, allow_y) = sc.axes().allow();
                let is_rtl = store
                    .try_row::<Layout>(anc_id)
                    .is_some_and(|l| l.direction() == Direction::Rtl);
                let ar = anc_el.get_bounding_client_rect();
                let cr = cand_el.get_bounding_client_rect();
                if allow_x {
                    let (v_lo, v_hi) = inset_scroll_padding(
                        ar.left() as f32,
                        ar.right() as f32,
                        f32::from(sc.scroll_padding_left()),
                        f32::from(sc.scroll_padding_right()),
                    );
                    let dx = reveal_delta_aligned(
                        cr.left() as f32,
                        cr.right() as f32,
                        v_lo,
                        v_hi,
                        RevealAlign::Nearest,
                        is_rtl,
                    );
                    if dx.abs() > 0.5 {
                        anc_el.set_scroll_left((anc_el.scroll_left() as f32 + dx).round() as i32);
                    }
                }
                if allow_y {
                    let (v_lo, v_hi) = inset_scroll_padding(
                        ar.top() as f32,
                        ar.bottom() as f32,
                        f32::from(sc.scroll_padding_top()),
                        f32::from(sc.scroll_padding_bottom()),
                    );
                    let dy = reveal_delta_aligned(
                        cr.top() as f32,
                        cr.bottom() as f32,
                        v_lo,
                        v_hi,
                        RevealAlign::Nearest,
                        false,
                    );
                    if dy.abs() > 0.5 {
                        anc_el.set_scroll_top((anc_el.scroll_top() as f32 + dy).round() as i32);
                    }
                }
            }
            if is_open_overlay(store, anc_id) {
                break;
            }
            let next = store.parent(anc_id);
            if next == Some(anc_id) {
                break;
            }
            cur = next;
        }
    }
}

/// Puts `el` (an element whose child nodes the backend did not write) into the own-text shape:
/// keeps the first text node before the first element child (`text` written into it, so an
/// adopted SSR text node survives, also across comment siblings), removes every other
/// non-element node before or after it, and inserts the text node when there was none. Returns
/// the own text node.
fn canonicalize_own_text(el: &web_sys::Element, text: &str) -> Option<web_sys::Text> {
    let mut kept: Option<web_sys::Text> = None;
    let mut seen_element = false;
    let mut cur = el.first_child();
    while let Some(node) = cur {
        cur = node.next_sibling();
        match node.node_type() {
            web_sys::Node::ELEMENT_NODE => seen_element = true,
            web_sys::Node::TEXT_NODE if kept.is_none() && !seen_element && !text.is_empty() => {
                if node.node_value().as_deref() != Some(text) {
                    node.set_node_value(Some(text));
                }
                kept = node.dyn_into::<web_sys::Text>().ok();
            }
            _ => {
                let _ = el.remove_child(&node);
            }
        }
    }
    if kept.is_none() && !text.is_empty() {
        kept = Some(nv_own_text_insert(el, text));
    }
    kept
}
