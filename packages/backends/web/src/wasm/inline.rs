//! Live `wasm32` DOM own-text node and `box <-> inline` subtree reconciliation.
//!
//! Keeps leading own `TextContent` synchronized alongside inline element children (matching
//! `ssr.rs` and `ParagraphStore::compile_paragraph`) and re-syncs `.nv-p`/`.nv-i` classes and
//! `div <-> span` tags across deep `box <-> inline` transitions (including `TextContent`
//! attach/detach without child-list edits). Both decide from the renderer's `DomShadow`, never
//! from the DOM ([INV:web-no-dom-readback]).

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use wasm_bindgen::JsCast;

use crate::html::is_void_html_tag;
use crate::table_system::shadow::TextWrite;
use crate::WebBackend;

impl WebBackend {
    /// Synchronizes `id`'s own `TextContent` onto `el`. The own text node is the element's only
    /// child node for a leaf, else one leading `TEXT_NODE` before the first element child (none
    /// for empty text); the shadow records what is there, so a change is one DOM write. Void HTML
    /// tags (e.g. `<br>`, `<img>`, `<input>`) and plugin-owned-children / plugin-inner-HTML nodes
    /// (including adopted SSR inner HTML no plugin claimed yet) never get text-node children.
    pub(crate) fn sync_own_text_node(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
        tag: &str,
    ) {
        if is_void_html_tag(tag)
            || self.renderer.plugin_inner_html(id).is_some()
            || self.renderer.registry().owns_children(store, id)
            || self.renderer.dom_shadow.ssr_inner_hash(id).is_some()
        {
            return;
        }
        let text = store.try_row::<TextContent>(id).map_or("", |tc| tc.text());
        let leaf = store.children(id).is_empty();
        match self.renderer.dom_shadow.text(id, text) {
            TextWrite::Keep => {}
            TextWrite::Insert | TextWrite::Replace | TextWrite::Remove if leaf => {
                el.set_text_content((!text.is_empty()).then_some(text));
            }
            TextWrite::Insert => {
                let _ = el.insert_before(&doc.create_text_node(text), el.first_child().as_ref());
            }
            TextWrite::Replace => {
                if let Some(node) = el.first_child() {
                    node.set_node_value(Some(text));
                }
            }
            TextWrite::Remove => {
                if let Some(node) = el.first_child() {
                    let _ = el.remove_child(&node);
                }
            }
            TextWrite::Canonicalize => canonicalize_own_text(doc, el, text),
        }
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
            let (tag, ns) = if nid == NodeId::ROOT {
                ("div", None)
            } else {
                self.renderer.registry().resolve_tag(store, nid)
            };
            let tag_changed = nid != NodeId::ROOT && !self.renderer.dom_shadow.tag_is(nid, tag);
            if tag_changed || self.inline_flags_stale(store, nid) {
                let (el, restore_focus) = self.ensure_element(doc, store, nid, tag, ns, true, retagged);
                self.sync_full_element(doc, store, nid, &el, tag, false);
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
            .is_none_or(|flags| flags != (store.is_inline(id), store.is_inline_context_root(id)))
    }

    /// Moves DOM focus to the newly active `[tabindex="0"]` sibling inside the same composite
    /// ARIA container (`radiogroup`, `tablist`, `menu`, `listbox`) whenever a focused item lost
    /// roving `tabindex="0"` in this commit and focus has not already moved elsewhere.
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
            let Ok(Some(group)) =
                lost_el.closest("[role=\"radiogroup\"],[role=\"tablist\"],[role=\"menu\"],[role=\"listbox\"]")
            else {
                continue;
            };
            if let Ok(Some(next)) =
                group.query_selector("[tabindex=\"0\"]:not([disabled]):not([aria-disabled=\"true\"])")
                && !next.is_same_node(Some(lost_el))
                && let Some(html_el) = next.dyn_ref::<web_sys::HtmlElement>()
            {
                let _ = html_el.focus();
            }
        }
    }
}

/// Puts `el` (an adopted element whose child nodes the backend never wrote) into the own-text
/// shape: keeps the first text node before the first element child (`text` written into it, so
/// an adopted SSR text node survives), removes every other non-element node, and inserts the
/// text node when there was none.
fn canonicalize_own_text(doc: &web_sys::Document, el: &web_sys::Element, text: &str) {
    let first_el: Option<web_sys::Node> = el.first_element_child().map(Into::into);
    let mut kept = false;
    let mut cur = el.first_child();
    while let Some(node) = cur {
        cur = node.next_sibling();
        match node.node_type() {
            web_sys::Node::ELEMENT_NODE => {}
            web_sys::Node::TEXT_NODE if !kept && !text.is_empty() && node.next_sibling() == first_el => {
                node.set_node_value(Some(text));
                kept = true;
            }
            _ => {
                let _ = el.remove_child(&node);
            }
        }
    }
    if !kept && !text.is_empty() {
        let _ = el.insert_before(&doc.create_text_node(text), first_el.as_ref());
    }
}
