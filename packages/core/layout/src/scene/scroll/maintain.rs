//! Pure `NodeStore` + `LayoutRect` `maintainVisibleContentPosition` policy shared across core
//! layout and live DOM backends (`nativeview-backend-web`).
//!
//! Keeps wrapper-resolution, 1D binary-search + last-anchor hint lookup, oversized-wrapper
//! recursive descent, RTL direction walk, and subtree mutation gating single-sourced in core
//! with zero DOM dependencies and zero heap allocations.

use nativeview_abi::table::effect;
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{
    Direction, Display, FlexDirection, FlexWrap, Layout, Overflow, Overlay, Position, Scroll, Visual,
};

use crate::MAX_TREE_DEPTH;

#[inline]
fn is_out_of_flow(pos: Position) -> bool {
    matches!(pos, Position::Absolute | Position::Fixed | Position::Sticky)
}

#[inline]
fn rect_finite_non_empty(r: LayoutRect) -> bool {
    r.x.is_finite()
        && r.y.is_finite()
        && r.width.is_finite()
        && r.height.is_finite()
        && r.width > 0.0
        && r.height > 0.0
}

#[inline]
fn rect_visible(r: LayoutRect, vp: LayoutRect, ax: bool, ay: bool) -> bool {
    (!ay || (r.y + r.height > vp.y + 0.5 && r.y < vp.y + vp.height - 0.5))
        && (!ax || (r.x + r.width > vp.x + 0.5 && r.x < vp.x + vp.width - 0.5))
}

#[inline]
fn rect_fully_contained(r: LayoutRect, vp: LayoutRect, ax: bool, ay: bool) -> bool {
    (!ay || (r.y >= vp.y - 0.5 && r.y + r.height <= vp.y + vp.height + 0.5))
        && (!ax || (r.x >= vp.x - 0.5 && r.x + r.width <= vp.x + vp.width + 0.5))
}

#[inline]
fn rect_before_leading(r: LayoutRect, vp: LayoutRect, ax: bool, is_rtl: bool) -> bool {
    if !ax {
        r.y + r.height <= vp.y + 0.5
    } else if is_rtl {
        r.x >= vp.x + vp.width - 0.5
    } else {
        r.x + r.width <= vp.x + 0.5
    }
}

/// Resolves inherited `Layout::direction` (`Direction::Rtl` -> `true`) by walking `store` parents.
pub fn store_is_rtl(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(node) = cur else { break };
        match store
            .try_row::<Layout>(node)
            .map_or(Direction::Inherit, |l| l.direction())
        {
            Direction::Rtl => return true,
            Direction::Ltr => return false,
            Direction::Inherit => cur = store.parent(node).filter(|&p| p != node),
        }
    }
    false
}

/// Returns `true` when `changes` contains any layout/measure/structural mutation (or pending CSS)
/// that could affect scroll anchor geometry inside or around `container`.
pub fn store_maintain_container_affected(
    store: &NodeStore,
    changes: &ChangeSet,
    container: NodeId,
    pending_css: bool,
) -> bool {
    if pending_css {
        return true;
    }
    let is_anc = |anc: NodeId, mut node: NodeId| {
        for _ in 0..MAX_TREE_DEPTH {
            let Some(p) = store.parent(node).filter(|&p| p != node) else {
                return false;
            };
            if p == anc {
                return true;
            }
            node = p;
        }
        false
    };
    let related = |m: NodeId| m == container || is_anc(container, m) || is_anc(m, container);
    if changes.children.iter().any(|&m| related(m)) || changes.created.iter().any(|&m| related(m)) {
        return true;
    }
    if changes.children.is_empty() && !changes.removed.is_empty() {
        return true;
    }
    changes
        .touched
        .iter()
        .zip(changes.effects.iter())
        .any(|(&id, &fx)| {
            (fx & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0 && related(id)
        })
}

#[inline]
fn store_is_clip_node(store: &NodeStore, id: NodeId) -> bool {
    store.has::<Scroll>(id)
        || store.try_row::<Visual>(id).is_some_and(|v| {
            v.overflow_x() != Overflow::Visible || v.overflow_y() != Overflow::Visible
        })
}

fn store_has_non_inline_box_child(store: &NodeStore, parent: NodeId, depth: usize) -> bool {
    if depth > MAX_TREE_DEPTH {
        return false;
    }
    for &cid in store.children(parent) {
        if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
            continue;
        }
        let l = store.try_row::<Layout>(cid);
        let disp = l.as_ref().map_or(Display::Flex, |l| l.display());
        if disp == Display::None {
            continue;
        }
        if disp == Display::Contents {
            if store_has_non_inline_box_child(store, cid, depth + 1) {
                return true;
            }
            continue;
        }
        if !is_out_of_flow(l.as_ref().map_or(Position::Relative, |l| l.position())) {
            return true;
        }
    }
    false
}

/// Descends through single unclipped in-flow box wrappers (`ScrollView > Outer > List > [items]`)
/// while ignoring `Display::None` / out-of-flow siblings and counting newly inserted siblings so a
/// 1-item list receiving a prepended sibling stays on its true list parent.
pub fn store_resolve_maintain_list_parent(
    store: &NodeStore,
    container: NodeId,
    is_prev_connected: impl Fn(NodeId) -> bool,
) -> NodeId {
    let mut cur = container;
    for _ in 0..MAX_TREE_DEPTH {
        let mut single: Option<(NodeId, Display)> = None;
        let mut multiple = false;
        for &cid in store.children(cur) {
            if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
                continue;
            }
            let l = store.try_row::<Layout>(cid);
            let disp = l.as_ref().map_or(Display::Flex, |l| l.display());
            let pos = l.as_ref().map_or(Position::Relative, |l| l.position());
            if disp == Display::None || is_out_of_flow(pos) {
                continue;
            }
            if single.is_some() {
                multiple = true;
                break;
            }
            single = Some((cid, disp));
        }
        let Some((only, disp)) = single.filter(|_| !multiple) else {
            return cur;
        };
        if disp != Display::Contents
            && is_prev_connected(only)
            && !store_is_clip_node(store, only)
            && store_has_non_inline_box_child(store, only, 0)
        {
            cur = only;
        } else {
            return cur;
        }
    }
    cur
}

fn is_monotonic_1d(store: &NodeStore, parent: NodeId, ax: bool, ay: bool) -> bool {
    if ax == ay {
        return false;
    }
    let Some(l) = store.try_row::<Layout>(parent) else {
        return ay;
    };
    matches!(l.display(), Display::Flex | Display::Block)
        && l.flex_wrap() == FlexWrap::NoWrap
        && ((ay && l.flex_direction() == FlexDirection::Column)
            || (ax && l.flex_direction() == FlexDirection::Row))
}

fn eligible_rect(
    store: &NodeStore,
    cid: NodeId,
    rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
) -> Option<LayoutRect> {
    if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
        return None;
    }
    let l = store.try_row::<Layout>(cid);
    let disp = l.as_ref().map_or(Display::Flex, |l| l.display());
    let pos = l.as_ref().map_or(Position::Relative, |l| l.position());
    if matches!(disp, Display::None | Display::Contents) || is_out_of_flow(pos) {
        return None;
    }
    rect_of(cid).filter(|&r| rect_finite_non_empty(r))
}

#[allow(clippy::too_many_arguments)]
fn descend_if_oversized(
    store: &NodeStore,
    cid: NodeId,
    r: LayoutRect,
    vp: LayoutRect,
    ax: bool,
    ay: bool,
    depth: usize,
    is_prev_connected: &impl Fn(NodeId) -> bool,
    rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
) -> (NodeId, LayoutRect) {
    if !rect_fully_contained(r, vp, ax, ay)
        && !store_is_clip_node(store, cid)
        && !store.children(cid).is_empty()
    {
        let mut inner_idx = 0usize;
        if let Some(inner) = find_maintain_anchor_linear(
            store,
            cid,
            vp,
            ax,
            ay,
            0,
            &mut inner_idx,
            depth + 1,
            is_prev_connected,
            rect_of,
        ) {
            return inner;
        }
    }
    (cid, r)
}

#[allow(clippy::too_many_arguments)]
fn find_maintain_anchor_fast_1d(
    store: &NodeStore,
    parent: NodeId,
    vp: LayoutRect,
    ax: bool,
    is_rtl: bool,
    min_index: usize,
    hint: Option<NodeId>,
    is_prev_connected: &impl Fn(NodeId) -> bool,
    rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
) -> Option<Option<(NodeId, LayoutRect)>> {
    let kids = store.children(parent);
    if kids.len() < 16 || !is_monotonic_1d(store, parent, ax, !ax) {
        return None;
    }
    let mut start = 0usize;
    let mut seen = 0usize;
    while start < kids.len() && seen < min_index {
        let cid = kids[start];
        if store.is_live(cid) && !store.is_inline(cid) && !store.has::<Overlay>(cid) {
            if store
                .try_row::<Layout>(cid)
                .is_some_and(|l| l.display() == Display::Contents)
            {
                return None;
            }
            if is_prev_connected(cid) {
                seen += 1;
            }
        }
        start += 1;
    }
    let slice = &kids[start..];
    if slice.is_empty() {
        return Some(None);
    }

    let (mut lo, mut hi) = (0usize, slice.len());
    if let Some(hid) = hint
        && let Some(hp) = slice.iter().position(|&c| c == hid)
        && let Some(hr) = eligible_rect(store, hid, rect_of)
    {
        if rect_before_leading(hr, vp, ax, is_rtl) {
            lo = hp + 1;
        } else if rect_visible(hr, vp, ax, !ax) {
            let prev_before = slice[..hp]
                .iter()
                .rev()
                .find_map(|&c| eligible_rect(store, c, rect_of))
                .is_none_or(|pr| rect_before_leading(pr, vp, ax, is_rtl));
            if prev_before {
                return Some(Some(descend_if_oversized(
                    store,
                    hid,
                    hr,
                    vp,
                    ax,
                    !ax,
                    0,
                    is_prev_connected,
                    rect_of,
                )));
            }
            hi = hp;
        } else {
            hi = hp;
        }
    }

    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let mut found = None;
        for step in 0..=(hi - lo) {
            for idx in [mid.checked_add(step), mid.checked_sub(step)] {
                let Some(i) = idx.filter(|&i| i >= lo && i < hi) else {
                    continue;
                };
                let cid = slice[i];
                if store
                    .try_row::<Layout>(cid)
                    .is_some_and(|l| l.display() == Display::Contents)
                {
                    return None;
                }
                if let Some(r) = eligible_rect(store, cid, rect_of) {
                    found = Some((i, r));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        let Some((idx, r)) = found else {
            lo = hi;
            break;
        };
        if rect_before_leading(r, vp, ax, is_rtl) {
            lo = idx + 1;
        } else {
            hi = idx;
        }
    }

    for &cid in &slice[lo..] {
        if store
            .try_row::<Layout>(cid)
            .is_some_and(|l| l.display() == Display::Contents)
        {
            return None;
        }
        if let Some(r) = eligible_rect(store, cid, rect_of) {
            if rect_visible(r, vp, ax, !ax) {
                return Some(Some(descend_if_oversized(
                    store,
                    cid,
                    r,
                    vp,
                    ax,
                    !ax,
                    0,
                    is_prev_connected,
                    rect_of,
                )));
            }
            if !rect_before_leading(r, vp, ax, is_rtl) {
                break;
            }
        }
    }
    Some(None)
}

#[allow(clippy::too_many_arguments)]
fn find_maintain_anchor_linear(
    store: &NodeStore,
    parent: NodeId,
    vp: LayoutRect,
    ax: bool,
    ay: bool,
    min_index: usize,
    child_index: &mut usize,
    depth: usize,
    is_prev_connected: &impl Fn(NodeId) -> bool,
    rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
) -> Option<(NodeId, LayoutRect)> {
    if depth > MAX_TREE_DEPTH {
        return None;
    }
    for &cid in store.children(parent) {
        if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
            continue;
        }
        let l = store.try_row::<Layout>(cid);
        let disp = l.as_ref().map_or(Display::Flex, |l| l.display());
        if disp == Display::Contents {
            if let Some(found) = find_maintain_anchor_linear(
                store,
                cid,
                vp,
                ax,
                ay,
                min_index,
                child_index,
                depth + 1,
                is_prev_connected,
                rect_of,
            ) {
                return Some(found);
            }
            continue;
        }
        if !is_prev_connected(cid) {
            continue;
        }
        let idx = *child_index;
        *child_index += 1;
        if idx < min_index
            || disp == Display::None
            || is_out_of_flow(l.as_ref().map_or(Position::Relative, |l| l.position()))
        {
            continue;
        }
        let Some(r) = rect_of(cid).filter(|&r| rect_finite_non_empty(r)) else {
            continue;
        };
        if !rect_visible(r, vp, ax, ay) {
            continue;
        }
        return Some(descend_if_oversized(
            store,
            cid,
            r,
            vp,
            ax,
            ay,
            depth,
            is_prev_connected,
            rect_of,
        ));
    }
    None
}

/// Finds the first visible `maintainVisibleContentPosition` anchor inside `list_parent`, using
/// O(1) hint verification + O(log N) binary search for large monotonic 1D lists and falling back
/// cleanly to recursive traversal for `ScrollAxes::Both`, grids, wrapping containers, and
/// `Display::Contents` subtrees.
#[allow(clippy::too_many_arguments)]
pub fn store_find_maintain_anchor(
    store: &NodeStore,
    list_parent: NodeId,
    vp: LayoutRect,
    ax: bool,
    ay: bool,
    is_rtl: bool,
    min_index: usize,
    hint: Option<NodeId>,
    is_prev_connected: impl Fn(NodeId) -> bool,
    rect_of: impl Fn(NodeId) -> Option<LayoutRect>,
) -> Option<(NodeId, LayoutRect)> {
    if let Some(res) = find_maintain_anchor_fast_1d(
        store,
        list_parent,
        vp,
        ax,
        is_rtl,
        min_index,
        hint,
        &is_prev_connected,
        &rect_of,
    ) {
        return res;
    }
    let mut idx = 0usize;
    find_maintain_anchor_linear(
        store,
        list_parent,
        vp,
        ax,
        ay,
        min_index,
        &mut idx,
        0,
        &is_prev_connected,
        &rect_of,
    )
}
