//! Top-layer `Overlay` accessibility helpers: `aria-hidden` exclusion of top-layer roots,
//! root-level top-layer hoisting, modal background inerting, viewport affine translation, and
//! scroll-anchored dirty propagation.

use accesskit::{Affine, NodeId as AccessKitNodeId};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, MAX_TREE_DEPTH};
use nativeview_tables::tables::Accessibility;

use crate::geometry::{
    is_node_display_contents_transparent, is_node_excluded, is_node_visibility_hidden,
    A11yGeometryProvider,
};
use crate::id::{encode_store_node_id, StoreEpoch};
use crate::inline::is_semantic_inline_node;

/// Resolved top-layer geometry and modality for one open `Overlay` in the accessibility tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct A11yOverlayInfo {
    /// Root `NodeId` of the open overlay.
    pub node: NodeId,
    /// Resolved viewport-relative X origin in logical pixels.
    pub origin_x: f32,
    /// Resolved viewport-relative Y origin in logical pixels.
    pub origin_y: f32,
    /// Resolved overlay width in logical pixels.
    pub width: f32,
    /// Resolved overlay height in logical pixels.
    pub height: f32,
    /// Whether this overlay is modal (inerting background document content and lower overlays).
    pub is_modal: bool,
}

/// Whether top-layer root `id` sits beneath an `aria-hidden` ancestor. Top-layer roots are
/// emitted at the tree root, away from their DOM ancestors, so this is the one ancestor rule the
/// accessibility tree adds: `aria-hidden` hides a subtree from assistive tech without changing
/// layout. Whether `id` is hoisted at all (effective `display` on its chain) is decided by the
/// host scene's `TopLayerIndex` and read through [`A11yGeometryProvider::resolved_overlay`].
#[inline]
fn is_under_aria_hidden_ancestor(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = cur.filter(|&p| p != NodeId::ROOT) else {
            return false;
        };
        if store
            .try_row::<Accessibility>(p)
            .is_some_and(|a| a.hidden())
        {
            return true;
        }
        cur = store.parent(p).filter(|&gp| gp != p);
    }
    false
}

/// Returns `true` when `id` is a top-layer root (as resolved by the host's layout scene) that is
/// emitted at the tree root rather than beneath its DOM parent.
#[inline]
pub(crate) fn is_open_top_layer_overlay(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
) -> bool {
    id != NodeId::ROOT && geo.resolved_overlay(id).is_some() && !is_node_excluded(store, geo, id)
}

/// Index into `0..geo.open_overlay_count()` (paint order) of the scene's topmost modal
/// ([`A11yGeometryProvider::topmost_modal`], i.e. `TopLayerIndex::topmost_modal`), if any. When
/// `Some(idx)`, root emits ONLY `idx..count` overlays: the background document and overlays
/// painted below the modal are inert, exactly as `LaidOutScene::is_inert_under_modal` and the
/// hit-test modal block decide. A modal under an `aria-hidden` ancestor still inerts the
/// background (it is visible and blocks pointers) but is itself hidden from assistive tech.
pub(crate) fn active_modal_start_index(geo: &dyn A11yGeometryProvider) -> Option<usize> {
    let modal = geo.topmost_modal()?;
    (0..geo.open_overlay_count()).find(|&i| geo.open_overlay_at(i).is_some_and(|ov| ov.node == modal))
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
            && !is_under_aria_hidden_ancestor(store, ov.node)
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
        if let Some(modal_idx) = active_modal_start_index(geo) {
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
    if depth >= MAX_TREE_DEPTH {
        return;
    }
    for &child in store.children(parent) {
        if is_node_excluded(store, geo, child) || is_open_top_layer_overlay(store, geo, child) {
            continue;
        }
        if is_node_display_contents_transparent(store, geo, child)
            || is_node_visibility_hidden(store, geo, child)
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
