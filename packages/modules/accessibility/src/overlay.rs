//! Top-layer [`Overlay`] accessibility helpers: exclusion of closed/hidden-ancestor overlays,
//! root-level top-layer hoisting, modal background inerting, viewport affine translation, and
//! scroll-anchored dirty propagation.

use accesskit::{Affine, NodeId as AccessKitNodeId};
use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore};
use nve_tables::tables::{
    is_closed_overlay, is_open_overlay, Accessibility, Overlay, OverlayFlags,
};

use crate::geometry::{
    is_node_display_contents_transparent, is_node_excluded, A11yGeometryProvider,
};
use crate::id::{encode_store_node_id, StoreEpoch};
use crate::inline::is_semantic_inline_node;

const MAX_OVERLAY_ANCESTOR_DEPTH: usize = 256;

/// Resolved top-layer geometry and modality for one open [`Overlay`] in the accessibility tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct A11yOverlayInfo {
    pub node: NodeId,
    pub origin_x: f32,
    pub origin_y: f32,
    pub width: f32,
    pub height: f32,
    pub is_modal: bool,
}

/// Returns `true` when `id` is a closed [`Overlay`] or an open [`Overlay`] beneath any
/// `display: none`, closed-overlay, or `aria-hidden` DOM ancestor.
#[inline]
pub(crate) fn is_overlay_hidden_or_under_hidden_ancestor(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
) -> bool {
    if is_closed_overlay(store, id) {
        return true;
    }
    if !is_open_overlay(store, id) {
        return false;
    }
    let mut cur = store.parent(id);
    for _ in 0..MAX_OVERLAY_ANCESTOR_DEPTH {
        let Some(p) = cur else {
            break;
        };
        if p == NodeId::ROOT {
            break;
        }
        if !store.is_live(p)
            || geo.is_display_none(store, p)
            || is_closed_overlay(store, p)
            || store
                .try_row::<Accessibility>(p)
                .is_some_and(|a| a.hidden())
        {
            return true;
        }
        cur = store.parent(p).filter(|&gp| gp != p);
    }
    false
}

/// Returns `true` when `id` is a non-root open top-layer overlay that should be emitted at root
/// rather than beneath its DOM parent.
#[inline]
pub(crate) fn is_open_top_layer_overlay(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
) -> bool {
    if id == NodeId::ROOT || is_node_excluded(store, geo, id) {
        return false;
    }
    geo.resolved_overlay(id).is_some()
        || store
            .try_row::<Overlay>(id)
            .is_some_and(|ov| ov.options().contains(OverlayFlags::OPEN))
}

/// Index into `0..geo.open_overlay_count()` of the topmost non-excluded open modal overlay, if
/// any. When `Some(idx)`, root emits ONLY `idx..count` overlays (inerting the background document).
pub(crate) fn active_modal_start_index(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
) -> Option<usize> {
    let count = geo.open_overlay_count();
    for i in (0..count).rev() {
        if let Some(ov) = geo.open_overlay_at(i)
            && ov.is_modal
            && !is_node_excluded(store, geo, ov.node)
        {
            return Some(i);
        }
    }
    None
}

/// Appends open top-layer overlays in `start_idx..geo.open_overlay_count()` to `visible_ids` and
/// `child_buf` in deterministic back-to-front paint order.
pub(crate) fn append_root_top_layer_overlays(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    epoch: StoreEpoch,
    start_idx: usize,
    visible_ids: &mut Vec<NodeId>,
    child_buf: &mut Vec<AccessKitNodeId>,
) {
    let count = geo.open_overlay_count();
    for i in start_idx..count {
        if let Some(ov) = geo.open_overlay_at(i)
            && ov.node != NodeId::ROOT
            && !is_node_excluded(store, geo, ov.node)
            && !visible_ids.contains(&ov.node)
        {
            visible_ids.push(ov.node);
            child_buf.push(encode_store_node_id(epoch, ov.node));
        }
    }
}

/// Computes `(local_bounds, viewport_translation, is_modal)` for an open top-layer overlay node.
///
/// Keeps `bounds` in local layout base coordinates `(base.x, base.y, ov.width, ov.height)` and
/// expresses the top-layer viewport offset as `Affine::translate((ov.origin_x - base.x,
/// ov.origin_y - base.y))` composed BEFORE local `Transform2D` so all descendants inherit the exact
/// viewport placement automatically.
#[inline]
pub(crate) fn overlay_bounds_and_affine(
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
    base: LayoutRect,
) -> Option<(LayoutRect, Option<Affine>, bool)> {
    let ov = geo.resolved_overlay(id)?;
    if !ov.origin_x.is_finite()
        || !ov.origin_y.is_finite()
        || !ov.width.is_finite()
        || !ov.height.is_finite()
    {
        return None;
    }
    let dx = f64::from(ov.origin_x - base.x);
    let dy = f64::from(ov.origin_y - base.y);
    let translate = (dx.abs() > 1e-6 || dy.abs() > 1e-6).then(|| Affine::translate((dx, dy)));
    let bounds = LayoutRect {
        x: base.x,
        y: base.y,
        width: ov.width.max(0.0),
        height: ov.height.max(0.0),
    };
    Some((bounds, translate, ov.is_modal))
}

/// Collects visible children of `parent`, elevating open overlays to `NodeId::ROOT` and inerting
/// background content behind open modals.
pub(crate) fn collect_visible_children(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    epoch: StoreEpoch,
    parent: NodeId,
    visible_ids: &mut Vec<NodeId>,
    child_buf: &mut Vec<AccessKitNodeId>,
) {
    visible_ids.clear();
    child_buf.clear();
    if parent == NodeId::ROOT {
        if let Some(modal_idx) = active_modal_start_index(store, geo) {
            append_root_top_layer_overlays(store, geo, epoch, modal_idx, visible_ids, child_buf);
            return;
        }
        collect_visible_children_rec(store, geo, epoch, parent, 0, visible_ids, child_buf);
        append_root_top_layer_overlays(store, geo, epoch, 0, visible_ids, child_buf);
        return;
    }
    collect_visible_children_rec(store, geo, epoch, parent, 0, visible_ids, child_buf);
}

fn collect_visible_children_rec(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    epoch: StoreEpoch,
    parent: NodeId,
    depth: usize,
    visible_ids: &mut Vec<NodeId>,
    child_buf: &mut Vec<AccessKitNodeId>,
) {
    if depth >= MAX_OVERLAY_ANCESTOR_DEPTH {
        return;
    }
    for &child in store.children(parent) {
        if is_node_excluded(store, geo, child) || is_open_top_layer_overlay(store, geo, child) {
            continue;
        }
        if is_node_display_contents_transparent(store, geo, child)
            || (store.is_inline(child) && !is_semantic_inline_node(store, child))
        {
            collect_visible_children_rec(
                store,
                geo,
                epoch,
                child,
                depth + 1,
                visible_ids,
                child_buf,
            );
        } else {
            visible_ids.push(child);
            child_buf.push(encode_store_node_id(epoch, child));
        }
    }
}
