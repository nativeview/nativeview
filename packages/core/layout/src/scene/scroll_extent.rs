//! Scroll content extents: the union of a scroll container's in-flow box children (flattening
//! `display: contents`) and its virtualized totals.

use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore};
use nve_tables::tables::{Display, Scroll};

use crate::MAX_TREE_DEPTH;

/// Computes `(content_width, content_height)` for a scroll container node.
/// `display_of` is the cascaded `display` (`@media` / `@container` / state rules), so children a
/// rule hides or turns into `display: contents` are skipped or flattened exactly like layout.
pub fn compute_scroll_content_size(
    store: &NodeStore,
    layout_of: impl Fn(NodeId) -> Option<LayoutRect>,
    display_of: impl Fn(NodeId) -> Display,
    node_id: NodeId,
) -> Option<(f32, f32)> {
    let rect = layout_of(node_id)?;
    let mut extent = Extent {
        origin_x: rect.x,
        origin_y: rect.y,
        max_w: rect.width,
        max_h: rect.height,
    };
    if let Some(scroll) = store.try_row::<Scroll>(node_id) {
        if let Some(vw) = scroll.virtual_total_width().filter(|v| v.is_finite()) {
            extent.max_w = extent.max_w.max(vw);
        }
        if let Some(vh) = scroll.virtual_total_height().filter(|v| v.is_finite()) {
            extent.max_h = extent.max_h.max(vh);
        }
    }
    extent.visit_box_children(store, &layout_of, &display_of, node_id, 0);
    Some((extent.max_w.max(0.0), extent.max_h.max(0.0)))
}

/// Running union of box children, relative to the scroll container's origin.
struct Extent {
    origin_x: f32,
    origin_y: f32,
    max_w: f32,
    max_h: f32,
}

impl Extent {
    fn visit_box_children(
        &mut self,
        store: &NodeStore,
        layout_of: &impl Fn(NodeId) -> Option<LayoutRect>,
        display_of: &impl Fn(NodeId) -> Display,
        parent: NodeId,
        depth: usize,
    ) {
        if depth > MAX_TREE_DEPTH {
            return;
        }
        for &cid in store.children(parent) {
            if !store.is_live(cid) {
                continue;
            }
            match display_of(cid) {
                Display::None => {}
                Display::Contents => {
                    self.visit_box_children(store, layout_of, display_of, cid, depth + 1);
                }
                _ => {
                    if let Some(cr) = layout_of(cid) {
                        self.max_w = self.max_w.max((cr.x - self.origin_x) + cr.width);
                        self.max_h = self.max_h.max((cr.y - self.origin_y) + cr.height);
                    }
                }
            }
        }
    }
}
