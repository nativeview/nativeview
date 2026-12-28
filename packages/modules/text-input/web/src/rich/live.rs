//! From the row of a field to its live element.

use nativeview_abi::NodeId;
use nativeview_abi::hash::HashMap;
use nativeview_store::NodeStore;
use nativeview_text_input::{TextInput, TextInputRef, TextRegion, region_of};

use super::events::lock;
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
    use wasm_bindgen::JsCast;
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
    let (s_node, s_off) = super::dom::place_in_dom(el, live_text, lo);
    let (e_node, e_off) = super::dom::place_in_dom(el, live_text, hi);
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
            let (p_node, p_off) = super::dom::place_in_dom(el, live_text, prev);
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
