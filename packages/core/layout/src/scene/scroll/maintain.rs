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
    rect_of(cid).filter(|&r| r.is_finite_non_empty())
}

/// Query parameters for [`store_find_maintain_anchor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaintainAnchorParams {
    /// Visible scroll viewport rectangle in the same coordinate space as `rect_of`.
    pub viewport: LayoutRect,
    /// Whether horizontal scrolling is enabled on the container.
    pub allow_x: bool,
    /// Whether vertical scrolling is enabled on the container.
    pub allow_y: bool,
    /// Whether horizontal layout direction is right-to-left.
    pub is_rtl: bool,
    /// Minimum eligible child index to anchor (`maintainVisibleContentPosition.minIndexForVisible`).
    pub min_index: usize,
    /// Optional previously anchored child used as an O(1) fast-path hint.
    pub hint: Option<NodeId>,
}

struct MaintainSearchCtx<'a, F, G> {
    store: &'a NodeStore,
    vp: LayoutRect,
    ax: bool,
    ay: bool,
    is_rtl: bool,
    is_prev_connected: &'a F,
    rect_of: &'a G,
}

impl<F, G> MaintainSearchCtx<'_, F, G>
where
    F: Fn(NodeId) -> bool,
    G: Fn(NodeId) -> Option<LayoutRect>,
{
    fn descend_if_oversized(&self, cid: NodeId, r: LayoutRect, depth: usize) -> (NodeId, LayoutRect) {
        if !rect_fully_contained(r, self.vp, self.ax, self.ay)
            && !store_is_clip_node(self.store, cid)
            && !self.store.children(cid).is_empty()
        {
            let mut inner_idx = 0usize;
            if let Some(inner) = self.find_linear(cid, 0, &mut inner_idx, depth + 1) {
                return inner;
            }
        }
        (cid, r)
    }

    fn find_fast_1d(
        &self,
        parent: NodeId,
        min_index: usize,
        hint: Option<NodeId>,
    ) -> Option<Option<(NodeId, LayoutRect)>> {
        let kids = self.store.children(parent);
        if kids.len() < 16 || !is_monotonic_1d(self.store, parent, self.ax, !self.ax) {
            return None;
        }
        let mut start = 0usize;
        let mut seen = 0usize;
        while start < kids.len() && seen < min_index {
            let cid = kids[start];
            if self.store.is_live(cid) && !self.store.is_inline(cid) && !self.store.has::<Overlay>(cid) {
                if self
                    .store
                    .try_row::<Layout>(cid)
                    .is_some_and(|l| l.display() == Display::Contents)
                {
                    return None;
                }
                if (self.is_prev_connected)(cid) {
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
            && let Some(hr) = eligible_rect(self.store, hid, self.rect_of)
        {
            if rect_before_leading(hr, self.vp, self.ax, self.is_rtl) {
                lo = hp + 1;
            } else if rect_visible(hr, self.vp, self.ax, !self.ax) {
                let prev_before = slice[..hp]
                    .iter()
                    .rev()
                    .find_map(|&c| eligible_rect(self.store, c, self.rect_of))
                    .is_none_or(|pr| rect_before_leading(pr, self.vp, self.ax, self.is_rtl));
                if prev_before {
                    return Some(Some(self.descend_if_oversized(hid, hr, 0)));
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
                    if self
                        .store
                        .try_row::<Layout>(cid)
                        .is_some_and(|l| l.display() == Display::Contents)
                    {
                        return None;
                    }
                    if let Some(r) = eligible_rect(self.store, cid, self.rect_of) {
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
            if rect_before_leading(r, self.vp, self.ax, self.is_rtl) {
                lo = idx + 1;
            } else {
                hi = idx;
            }
        }

        for &cid in &slice[lo..] {
            if self
                .store
                .try_row::<Layout>(cid)
                .is_some_and(|l| l.display() == Display::Contents)
            {
                return None;
            }
            if let Some(r) = eligible_rect(self.store, cid, self.rect_of) {
                if rect_visible(r, self.vp, self.ax, !self.ax) {
                    return Some(Some(self.descend_if_oversized(cid, r, 0)));
                }
                if !rect_before_leading(r, self.vp, self.ax, self.is_rtl) {
                    break;
                }
            }
        }
        Some(None)
    }

    fn find_linear(
        &self,
        parent: NodeId,
        min_index: usize,
        child_index: &mut usize,
        depth: usize,
    ) -> Option<(NodeId, LayoutRect)> {
        if depth > MAX_TREE_DEPTH {
            return None;
        }
        for &cid in self.store.children(parent) {
            if !self.store.is_live(cid) || self.store.is_inline(cid) || self.store.has::<Overlay>(cid) {
                continue;
            }
            let l = self.store.try_row::<Layout>(cid);
            let disp = l.as_ref().map_or(Display::Flex, |l| l.display());
            if disp == Display::Contents {
                if let Some(found) = self.find_linear(cid, min_index, child_index, depth + 1) {
                    return Some(found);
                }
                continue;
            }
            if !(self.is_prev_connected)(cid) {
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
            let Some(r) = (self.rect_of)(cid).filter(|&r| r.is_finite_non_empty()) else {
                continue;
            };
            if !rect_visible(r, self.vp, self.ax, self.ay) {
                continue;
            }
            return Some(self.descend_if_oversized(cid, r, depth));
        }
        None
    }
}

/// Finds the first visible `maintainVisibleContentPosition` anchor inside `list_parent`, using
/// O(1) hint verification + O(log N) binary search for large monotonic 1D lists and falling back
/// cleanly to recursive traversal for `ScrollAxes::Both`, grids, wrapping containers, and
/// `Display::Contents` subtrees.
pub fn store_find_maintain_anchor(
    store: &NodeStore,
    list_parent: NodeId,
    params: MaintainAnchorParams,
    is_prev_connected: impl Fn(NodeId) -> bool,
    rect_of: impl Fn(NodeId) -> Option<LayoutRect>,
) -> Option<(NodeId, LayoutRect)> {
    let ctx = MaintainSearchCtx {
        store,
        vp: params.viewport,
        ax: params.allow_x,
        ay: params.allow_y,
        is_rtl: params.is_rtl,
        is_prev_connected: &is_prev_connected,
        rect_of: &rect_of,
    };
    if let Some(res) = ctx.find_fast_1d(list_parent, params.min_index, params.hint) {
        return res;
    }
    let mut idx = 0usize;
    ctx.find_linear(list_parent, params.min_index, &mut idx, 0)
}
