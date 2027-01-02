//! From the row of a field to its live element.

use nativeview_abi::NodeId;
use nativeview_abi::hash::HashMap;
use nativeview_store::NodeStore;
use nativeview_text_input::{
    TextInput, TextInputRef, TextRegion, region_of, utf8_byte_to_utf16_offset,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, Node, Text};

use super::events::lock;
use super::runs::{FILLER, MONOSPACE, RunStyle, write_color};
use super::{Rules, spans_of};
use crate::TextInputWebSystem;
use crate::region::lets_write;

fn rules_of(store: &NodeStore, node: NodeId, ti: TextInputRef<'_>) -> Rules {
    let locked = crate::attrs::is_disabled(store, node) || !lets_write(store, node);
    Rules::of(ti, locked)
}

impl TextInputWebSystem {
    /// Takes the live element of a region, and what the app says about it.
    pub(crate) fn mount_region(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<TextRegion>(node) else {
            return;
        };
        let mut fields = lock(&self.rich_fields);
        if !fields.mount_region(node, el, row) {
            return;
        }
        fields.for_each(|id, field| {
            if let Some(ti) = store.try_row::<TextInput>(id) {
                field.rules = rules_of(store, id, ti);
            }
        });
    }

    pub(crate) fn unmount_region(&self, node: NodeId) {
        lock(&self.rich_fields).regions.remove(&node);
    }

    /// Before a commit. `moves` when the nodes of the regions change with it.
    pub(crate) fn before_commit(&self, moves: bool) {
        let mut fields = lock(&self.rich_fields);
        fields.guard.take_back();
        fields.unsealed |= moves;
    }

    /// After a commit: what is no text is out of reach, and the caret is where the app wants it.
    pub(crate) fn settle_regions(
        &self,
        store: &NodeStore,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        let mut fields = lock(&self.rich_fields);
        if std::mem::take(&mut fields.unsealed) {
            fields.seal(store, live);
        }
        fields.select_wanted(self.ime.is_composing());
        fields.guard.keep();
    }

    /// Takes `el` as the element of a rich field; `true` when it is new.
    pub(crate) fn mount_rich(
        &self,
        store: &NodeStore,
        node: NodeId,
        ti: TextInputRef<'_>,
        el: &web_sys::Element,
    ) -> bool {
        let mut fields = lock(&self.rich_fields);
        let fresh = fields.get(node).is_none_or(|f| f.element() != el);
        let field = fields.mount(node, el);
        field.rules = rules_of(store, node, ti);
        field.in_region = region_of(store, node).is_some();
        fresh
    }

    /// Shows the row's text and spans; its spans alone when the field already shows its text.
    pub(crate) fn show_rich(
        &self,
        store: &NodeStore,
        node: NodeId,
        ti: TextInputRef<'_>,
        write: bool,
        composing: bool,
    ) -> bool {
        let mut fields = lock(&self.rich_fields);
        let Some(field) = fields.get_mut(node) else {
            return false;
        };
        let differs = field.shown() != ti.value();
        if composing {
            field.show_later(spans_of(store, ti));
        } else if write || !differs {
            field.show(ti.value(), spans_of(store, ti));
        }
        write && differs && !composing
    }
}

/// Measures client-space bounds for a rich `<div contenteditable>` field, checking
/// `get_client_rects()`, `<br>`/child element boxes, and trailing-newline line stepping when a
/// collapsed `Range::get_bounding_client_rect()` returns an empty box.
pub(super) fn measure_rich_client_rect(
    el: &web_sys::Element,
    live_text: &str,
    (lo, hi): (usize, usize),
    composing: bool,
    live_query: bool,
    (line_height_px, content_left): (f32, f32),
) -> Option<crate::rect::BoxRect> {
    let to_box = |br: web_sys::DomRect| {
        let (x, y, w, h) = (br.left() as f32, br.top() as f32, br.width() as f32, br.height() as f32);
        (x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && (w > 0.0 || h > 0.0))
            .then(|| crate::rect::BoxRect::new(x, y, w, h))
    };
    let range_box = |r: &web_sys::Range| -> Option<crate::rect::BoxRect> {
        if let Some(b) = to_box(r.get_bounding_client_rect()) {
            return Some(b);
        }
        let rects = r.get_client_rects()?;
        for i in 0..rects.length() {
            if let Some(br) = rects.item(i)
                && let Some(b) = to_box(br)
            {
                return Some(b);
            }
        }
        None
    };
    if composing
        && live_query
        && let Some(sel) = super::dom::selection_of(el)
        && sel.range_count() > 0
        && let Ok(r) = sel.get_range_at(0)
        && r.start_container().ok().is_some_and(|n| el.contains(Some(&n)))
        && let Some(b) = range_box(&r)
    {
        return Some(b);
    }
    let doc = el.owner_document()?;
    let dom_range = doc.create_range().ok()?;
    let (s_node, s_off) = place_in_dom(el, live_text, lo);
    let (e_node, e_off) = place_in_dom(el, live_text, hi);
    let _ = dom_range.set_start(&s_node, s_off);
    let _ = dom_range.set_end(&e_node, e_off);
    if let Some(b) = range_box(&dom_range) {
        return Some(b);
    }
    if lo == hi {
        if let Some(container) = s_node.dyn_ref::<web_sys::Element>() {
            let kids = container.child_nodes();
            let pick = kids.item(s_off).or_else(|| s_off.checked_sub(1).and_then(|i| kids.item(i)));
            if let Some(child) = pick.and_then(|n| n.dyn_into::<web_sys::Element>().ok())
                && let Some(b) = to_box(child.get_bounding_client_rect())
            {
                return Some(b);
            }
        }
        if lo > 0 && live_text[..lo].ends_with('\n') {
            let prev = live_text[..lo - 1].floor_char_boundary(lo - 1);
            let (p_node, p_off) = place_in_dom(el, live_text, prev);
            let _ = dom_range.set_start(&p_node, p_off);
            let _ = dom_range.set_end(&p_node, p_off);
            if let Some(pb) = range_box(&dom_range) {
                let lh = line_height_px.max(pb.height).max(1.0);
                return Some(crate::rect::BoxRect::new(content_left, pb.y + lh, 2.0, lh));
            }
        }
    }
    None
}

/// Walks live DOM nodes under `root` using the same `<br>` / block-boundary traversal as
/// [`push_text`] to locate UTF-8 byte `offset` in `live_text`.
pub(super) fn place_in_dom(root: &Element, live_text: &str, offset: usize) -> (Node, u32) {
    let units = utf8_byte_to_utf16_offset(live_text, offset) as u32;
    let root_node: Node = root.clone().into();
    crate::rect::place_utf16_in_dom::<WebDomTree>(&root_node, units).unwrap_or((root_node, 0))
}

pub(super) fn is_filler(node: &Node) -> bool {
    node.node_type() == Node::ELEMENT_NODE
        && node.unchecked_ref::<Element>().has_attribute(FILLER)
}

fn as_text(node: &Node) -> Option<&Text> {
    (node.node_type() == Node::TEXT_NODE).then(|| node.unchecked_ref::<Text>())
}

fn is_block(node: &Node) -> bool {
    matches!(
        node.node_name().as_str(),
        "DIV" | "P" | "LI" | "BLOCKQUOTE" | "PRE" | "H1" | "H2" | "H3"
    )
}

pub(super) struct WebDomTree;

impl crate::rect::DomTextTree for WebDomTree {
    type Node = Node;
    fn same_node(a: &Node, b: &Node) -> bool { a == b }
    fn text_data(node: &Node, out: &mut String) -> bool {
        let Some(t) = as_text(node) else { return false };
        out.push_str(&t.data());
        true
    }
    fn text_utf16_len(node: &Node) -> Option<u32> {
        as_text(node).map(|text| text.length())
    }
    fn text_ends_with_nl(node: &Node) -> bool {
        let Some(t) = as_text(node) else { return false };
        let len = t.length();
        len > 0 && t.substring_data(len - 1, 1).ok().as_deref() == Some("\n")
    }
    fn is_br(node: &Node) -> bool { node.node_name() == "BR" }
    fn is_filler_br(node: &Node) -> bool { is_filler(node) }
    fn is_block(node: &Node) -> bool { is_block(node) }
    fn parent_and_index(node: &Node) -> Option<(Node, u32)> {
        let parent = node.parent_node()?;
        let mut ix = 0u32;
        let mut sib = parent.first_child();
        while let Some(c) = sib {
            if c == *node { return Some((parent, ix)); }
            ix += 1;
            sib = c.next_sibling();
        }
        None
    }
    fn for_each_child(node: &Node, f: &mut impl FnMut(Node) -> bool) -> bool {
        let mut child = node.first_child();
        while let Some(c) = child {
            if !f(c.clone()) { return false; }
            child = c.next_sibling();
        }
        true
    }
}

pub(super) fn push_text(node: &Node, _root: bool, out: &mut String) {
    crate::rect::extract_dom_text::<WebDomTree>(node, out);
}

pub(super) fn style_of(node: &Node) -> (Option<String>, String) {
    let el: &HtmlElement = node.unchecked_ref();
    (el.get_attribute("style"), el.style().css_text())
}

/// Applies `next` onto a run `<span>` via single CSSOM property calls so a strict `style-src` CSP
/// without `'unsafe-inline'` never blocks rich-text styling. When `prev` is `Some`, only
/// properties that differ from `prev` are touched; when `prev` is `None`, any pre-existing `style`
/// attribute is first removed to drop foreign or SSR inline declarations.
pub(super) fn apply_run_style(el: &Element, prev: Option<RunStyle>, next: RunStyle) {
    if next.is_empty() {
        if el.has_attribute("style") {
            let _ = el.remove_attribute("style");
        }
        return;
    }
    if prev.is_none() && el.has_attribute("style") {
        let _ = el.remove_attribute("style");
    }
    let css = el.unchecked_ref::<HtmlElement>().style();
    let set_opt = |name: &str, val: Option<&str>| match val {
        Some(v) => {
            let _ = css.set_property(name, v);
        }
        None => {
            let _ = css.remove_property(name);
        }
    };
    let old = prev.unwrap_or(RunStyle::EMPTY);
    let mut color_buf = String::new();
    if old.color != next.color {
        let val = next.color.map(|c| {
            color_buf.clear();
            write_color(c, &mut color_buf);
            color_buf.as_str()
        });
        set_opt("color", val);
    }
    if old.background != next.background {
        let val = next.background.map(|c| {
            color_buf.clear();
            write_color(c, &mut color_buf);
            color_buf.as_str()
        });
        set_opt("background-color", val);
        set_opt("border-radius", next.background.map(|_| "3px"));
    }
    if old.font_weight != next.font_weight {
        let mut num_buf = [0u8; 10];
        let val = (next.font_weight > 0)
            .then(|| nativeview_abi::num::format_u32_ascii(u32::from(next.font_weight), &mut num_buf));
        set_opt("font-weight", val);
    }
    if old.italic != next.italic {
        set_opt("font-style", next.italic.then_some("italic"));
    }
    if old.monospace != next.monospace {
        set_opt("font-family", next.monospace.then_some(MONOSPACE));
    }
    if old.text_decoration() != next.text_decoration() {
        set_opt("text-decoration-line", next.text_decoration());
    }
}
