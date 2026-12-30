//! Which nodes a scroll container snaps to.

use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_tables::tables::{Display, Overlay, Position, ScrollSnapAlign, ScrollSnapStop};

use super::super::super::style_cascade::{ResponsivePatches, StyleCascade};

/// Calls `visit` with every snap item of scroll container `container` in document order, with its
/// `scroll-snap-align` and `scroll-snap-stop` (zero heap allocations).
///
/// As in CSS, an item belongs to its nearest scroll container, however many boxes are between
/// them. The walk goes down through every box without `scroll-snap-align`, and leaves out:
///
/// - what `display: none` hides (`display: contents` has no box, but its children do),
/// - what does not scroll with the container: `position: fixed` and top-layer nodes,
/// - what is in a nested scroll container, as that snaps to its own items. The nested container
///   itself can be an item,
/// - what is in another item. Nested snap areas are not supported.
///
/// This is the reference of the walks in the native hosts ([INV:scroll-snap-conformance]).
pub fn for_each_snap_item<R: ResponsivePatches + ?Sized>(
    store: &NodeStore,
    cascade: StyleCascade<'_, R>,
    container: NodeId,
    visit: &mut impl FnMut(NodeId, ScrollSnapAlign, ScrollSnapStop),
) {
    walk(store, cascade, container, 0, visit);
}

fn walk<R: ResponsivePatches + ?Sized>(
    store: &NodeStore,
    cascade: StyleCascade<'_, R>,
    parent: NodeId,
    depth: usize,
    visit: &mut impl FnMut(NodeId, ScrollSnapAlign, ScrollSnapStop),
) {
    // Nothing below this depth is laid out.
    if depth > MAX_TREE_DEPTH {
        return;
    }
    for &id in store.children(parent) {
        if !store.is_live(id) {
            continue;
        }
        let shape = cascade.effective_box(store, id);
        match shape.display {
            Display::None => continue,
            Display::Contents => {}
            // An overlay with a box is in the top layer: one that is closed has no box.
            _ if shape.position == Position::Fixed || store.has::<Overlay>(id) => continue,
            _ => {
                let (align, stop) = cascade.scroll_snap_item(store, id);
                if align != ScrollSnapAlign::None {
                    visit(id, align, stop);
                    continue;
                }
                if cascade.is_scroll_box(store, id) {
                    continue;
                }
            }
        }
        walk(store, cascade, id, depth + 1, visit);
    }
}
