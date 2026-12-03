//! Live `wasm32` DOM inline-paragraph text node and `box <-> inline` subtree reconciliation.
//!
//! Keeps leading own `TextContent` synchronized alongside inline element children (matching
//! `ssr.rs` and `ParagraphStore::compile_paragraph`) and re-syncs `.nve-p`/`.nve-i` classes and
//! `div <-> span` tags across deep `box <-> inline` transitions (including `TextContent`
//! attach/detach without child-list edits).

use nve_store::{NodeId, NodeStore};
use nve_tables::tables::{TextContent, TextInput};
use wasm_bindgen::JsCast;

use crate::html::is_void_html_tag;
use crate::wasm_dom::create_dom_element;
use crate::WebBackend;

/// `classList.contains`: valid on every `Element`. `Element::class_name` is not: on an SVG
/// element `className` is an `SVGAnimatedString`, which wasm-bindgen cannot read as a string.
pub(crate) fn has_css_class(el: &web_sys::Element, cls: &str) -> bool {
    el.class_list().contains(cls)
}

impl WebBackend {
    /// Synchronizes `id`'s own `TextContent` onto `el`:
    /// - For leaf nodes (`children.is_empty()`), sets `text_content` directly.
    /// - For container/paragraph nodes with element children, maintains at most one leading
    ///   `TEXT_NODE` before `first_element_child` for non-empty own text and removes stray text
    ///   nodes elsewhere.
    /// - Void HTML tags (e.g. `<br>`, `<img>`, `<input>`) and `TextInput` / plugin-inner-HTML
    ///   nodes are never given text-node children.
    pub(crate) fn sync_own_text_node(
        &self,
        doc: &web_sys::Document,
        store: &NodeStore,
        id: NodeId,
        el: &web_sys::Element,
        tag: &str,
    ) {
        if is_void_html_tag(tag)
            || store.has::<TextInput>(id)
            || self.renderer.plugin_inner_html(id).is_some()
            || self.renderer.registry().owns_children(store, id)
            || el.has_attribute(crate::table_system::INNER_HTML_HASH_ATTR)
        {
            return;
        }
        let own_text = store
            .try_row::<TextContent>(id)
            .map_or("", |tc| tc.text());
        if store.children(id).is_empty() {
            if (!own_text.is_empty() || el.first_child().is_some())
                && el.text_content().as_deref() != Some(own_text)
            {
                el.set_text_content(Some(own_text));
            }
            return;
        }

        let first_el: Option<web_sys::Node> = el.first_element_child().map(Into::into);
        let mut kept_leading: Option<web_sys::Node> = None;
        let mut cur = el.first_child();
        while let Some(node) = cur {
            cur = node.next_sibling();
            if node.node_type() == web_sys::Node::ELEMENT_NODE {
                continue;
            }
            let is_leading_text = !own_text.is_empty()
                && kept_leading.is_none()
                && node.node_type() == web_sys::Node::TEXT_NODE
                && node.next_sibling() == first_el;
            if is_leading_text {
                if node.node_value().as_deref() != Some(own_text) {
                    node.set_node_value(Some(own_text));
                }
                kept_leading = Some(node);
            } else {
                let _ = el.remove_child(&node);
            }
        }
        if !own_text.is_empty() && kept_leading.is_none() {
            let text_node = doc.create_text_node(own_text);
            let _ = el.insert_before(&text_node, first_el.as_ref());
        }
    }

    /// Walks `root` and descendants whenever an inline-context flag (`nve-i` / `nve-p`) or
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
            if visited > cap || !store.is_live(nid) {
                continue;
            }
            visited += 1;
            let Some(existing) = self.live_elements.get(&nid).cloned() else {
                continue;
            };
            let want_inline = store.is_inline(nid);
            let want_para = store.is_inline_context_root(nid);
            let has_inline = has_css_class(&existing, "nve-i");
            let has_para = has_css_class(&existing, "nve-p");
            let (tag, ns) = if nid == NodeId::ROOT {
                ("div", None)
            } else {
                self.renderer.registry().resolve_tag(store, nid)
            };
            let tag_changed = nid != NodeId::ROOT && !existing.tag_name().eq_ignore_ascii_case(tag);
            let flipped = has_inline != want_inline || has_para != want_para || tag_changed;
            if flipped {
                let (el, restore_focus) = if tag_changed {
                    let fresh = create_dom_element(doc, nid, tag, ns);
                    let was_active = self.retag_live(store, nid, &existing, &fresh);
                    retagged.push(nid);
                    (fresh, was_active)
                } else {
                    (existing, false)
                };
                self.sync_full_element(store, nid, &el, tag);
                if restore_focus && let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() {
                    let _ = html_el.focus();
                }
                for &child in store.children(nid) {
                    stack.push(child);
                }
            } else if nid == root {
                for &child in store.children(nid) {
                    if store.is_live(child)
                        && let Some(cel) = self.live_elements.get(&child)
                        && (has_css_class(cel, "nve-i") != store.is_inline(child)
                            || has_css_class(cel, "nve-p") != store.is_inline_context_root(child))
                    {
                        stack.push(child);
                    }
                }
            }
        }
    }

    /// Records when the currently focused DOM element's `tabindex` transitions from `"0"` to
    /// `"-1"` (roving tabindex in composite ARIA widgets such as `radiogroup`/`tablist`).
    pub(crate) fn record_roving_tabindex_loss(
        &mut self,
        id: NodeId,
        el: &web_sys::Element,
        next_tabindex: Option<&str>,
    ) {
        if next_tabindex == Some("-1")
            && el.get_attribute("tabindex").as_deref() == Some("0")
            && el
                .owner_document()
                .and_then(|d| d.active_element())
                .is_some_and(|active| active.is_same_node(Some(el)))
        {
            self.pending_roving_focus.push(id);
        }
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
