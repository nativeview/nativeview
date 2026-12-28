//! Pure `NodeStore` + `LayoutRect` `maintainVisibleContentPosition` policy shared across core
//! layout and live DOM backends (`nativeview-backend-web`).
//!
//! Keeps wrapper-resolution, 1D binary-search + last-anchor hint lookup, oversized-wrapper
//! recursive descent, and subtree mutation gating single-sourced in core
//! with zero DOM dependencies and zero heap allocations.

use nativeview_abi::table::effect;
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Display, Overflow, Overlay, Position, Scroll, ScrollChildIndex};

use super::super::{ResponsivePatches, StyleCascade};

use crate::MAX_TREE_DEPTH;

#[inline]
pub(super) fn is_out_of_flow(pos: Position) -> bool {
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

/// Effective box properties used to select scroll anchors.
#[derive(Debug, Clone, Copy)]
pub struct ScrollAnchorBox {
    /// Effective display, including hidden and boxless nodes.
    pub display: Display,
    /// Effective positioning mode.
    pub position: Position,
    /// Whether overflow clips on either axis.
    pub clips_overflow: bool,
}

impl ScrollAnchorBox {
    /// Reads the effective box and overflow through the scene's cascade.
    #[inline]
    pub fn from_cascade<R: ResponsivePatches + ?Sized>(
        cascade: &StyleCascade<'_, R>,
        store: &NodeStore,
        id: NodeId,
    ) -> Self {
        let style = cascade.stacking_style(store, id);
        let clips = |o: Option<Overflow>| o.is_some_and(|o| o != Overflow::Visible);
        Self {
            display: style.display,
            position: style.position,
            clips_overflow: clips(style.overflow_x) || clips(style.overflow_y),
        }
    }

    #[inline]
    pub(super) fn stops_descent(self, store: &NodeStore, id: NodeId) -> bool {
        self.clips_overflow || store.has::<Scroll>(id)
    }
}

#[inline]
pub(super) fn is_anchor_node(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id) && !store.is_inline(id) && !store.has::<Overlay>(id)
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

fn has_non_inline_box_child(
    store: &NodeStore,
    parent: NodeId,
    style_of: &impl Fn(NodeId) -> ScrollAnchorBox,
    depth: usize,
) -> bool {
    if depth > MAX_TREE_DEPTH {
        return false;
    }
    store.children(parent).iter().copied().any(|id| {
        if !is_anchor_node(store, id) {
            return false;
        }
        let style = style_of(id);
        match style.display {
            Display::None => false,
            Display::Contents => has_non_inline_box_child(store, id, style_of, depth + 1),
            _ => !is_out_of_flow(style.position),
        }
    })
}

/// Descends through single unclipped in-flow box wrappers (`ScrollView > Outer > List > [items]`)
/// while ignoring `Display::None` / out-of-flow siblings and counting newly inserted siblings so a
/// 1-item list receiving a prepended sibling stays on its true list parent.
pub fn store_resolve_maintain_list_parent(
    store: &NodeStore,
    container: NodeId,
    style_of: &impl Fn(NodeId) -> ScrollAnchorBox,
    is_prev_connected: impl Fn(NodeId) -> bool,
) -> NodeId {
    let mut cur = container;
    for _ in 0..MAX_TREE_DEPTH {
        let mut single = None;
        for &cid in store.children(cur) {
            if !is_anchor_node(store, cid) {
                continue;
            }
            let style = style_of(cid);
            if style.display == Display::None || is_out_of_flow(style.position) {
                continue;
            }
            if single.is_some() {
                return cur;
            }
            single = Some((cid, style));
        }
        let Some((only, style)) = single else {
            return cur;
        };
        if style.display != Display::Contents
            && is_prev_connected(only)
            && !style.stops_descent(store, only)
            && has_non_inline_box_child(store, only, style_of, 0)
        {
            cur = only;
        } else {
            return cur;
        }
    }
    cur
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
    pub min_index: ScrollChildIndex,
    /// Optional previously anchored child used as an O(1) fast-path hint.
    pub hint: Option<NodeId>,
    /// Whether in-flow sibling boxes are ordered along the active axis in tree order.
    pub monotonic_1d: bool,
}

struct MaintainSearchCtx<'a, F, G, S, C> {
    store: &'a NodeStore,
    vp: LayoutRect,
    ax: bool,
    ay: bool,
    is_rtl: bool,
    is_prev_connected: &'a F,
    rect_of: &'a G,
    style_of: &'a S,
    is_contents: &'a C,
}

impl<F, G, S, C> MaintainSearchCtx<'_, F, G, S, C>
where
    F: Fn(NodeId) -> bool,
    G: Fn(NodeId) -> Option<LayoutRect>,
    S: Fn(NodeId) -> ScrollAnchorBox,
    C: Fn(NodeId) -> bool,
{
    fn eligible_rect(&self, id: NodeId) -> Option<(LayoutRect, ScrollAnchorBox)> {
        if !is_anchor_node(self.store, id) || !(self.is_prev_connected)(id) {
            return None;
        }
        let style = (self.style_of)(id);
        if matches!(style.display, Display::None | Display::Contents)
            || is_out_of_flow(style.position)
        {
            return None;
        }
        let rect = (self.rect_of)(id).filter(|r| r.is_finite_non_empty())?;
        Some((rect, style))
    }

    fn descend_if_oversized(
        &self,
        cid: NodeId,
        r: LayoutRect,
        style: ScrollAnchorBox,
        depth: usize,
    ) -> (NodeId, LayoutRect) {
        if !rect_fully_contained(r, self.vp, self.ax, self.ay)
            && !style.stops_descent(self.store, cid)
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
        // A boxless sibling can contribute an entire subtree off the binary-search probe path.
        // Check wrappers before searching. Leaf contents only affect the min-index prefix.
        if kids.len() < 16
            || self.ax == self.ay
            || kids.iter().copied().any(|id| {
                is_anchor_node(self.store, id)
                    && self
                        .store
                        .children(id)
                        .iter()
                        .any(|&child| is_anchor_node(self.store, child))
                    && (self.is_contents)(id)
            })
        {
            return None;
        }
        let mut start = 0usize;
        let mut seen = 0usize;
        while start < kids.len() && seen < min_index {
            let cid = kids[start];
            if is_anchor_node(self.store, cid)
                && (self.is_prev_connected)(cid)
                && !(self.is_contents)(cid)
            {
                seen += 1;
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
            && let Some((hr, style)) = self.eligible_rect(hid)
        {
            if rect_before_leading(hr, self.vp, self.ax, self.is_rtl) {
                lo = hp + 1;
            } else if rect_visible(hr, self.vp, self.ax, !self.ax) {
                let prev_before = slice[..hp]
                    .iter()
                    .rev()
                    .find_map(|&c| self.eligible_rect(c))
                    .is_none_or(|(pr, _)| rect_before_leading(pr, self.vp, self.ax, self.is_rtl));
                if prev_before {
                    return Some(Some(self.descend_if_oversized(hid, hr, style, 0)));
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
                    if let Some((r, _)) = self.eligible_rect(cid) {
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
            if let Some((r, style)) = self.eligible_rect(cid) {
                if rect_visible(r, self.vp, self.ax, !self.ax) {
                    return Some(Some(self.descend_if_oversized(cid, r, style, 0)));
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
            if !is_anchor_node(self.store, cid) {
                continue;
            }
            let style = (self.style_of)(cid);
            if style.display == Display::Contents {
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
            if idx < min_index || style.display == Display::None || is_out_of_flow(style.position) {
                continue;
            }
            let Some(r) = (self.rect_of)(cid).filter(|&r| r.is_finite_non_empty()) else {
                continue;
            };
            if !rect_visible(r, self.vp, self.ax, self.ay) {
                continue;
            }
            return Some(self.descend_if_oversized(cid, r, style, depth));
        }
        None
    }
}

/// Finds the first visible `maintainVisibleContentPosition` anchor inside `list_parent`, using
/// constant geometry reads for a verified hint and logarithmic geometry reads for large monotonic
/// 1D lists of eligible boxes, falling back
/// cleanly to recursive traversal for `ScrollAxes::Both`, grids, wrapping containers, and
/// `Display::Contents` subtrees.
///
/// `is_contents` must agree with the display reported by `style_of`. It allows callers to answer
/// the topology question without reading the full box style of every sibling.
pub fn store_find_maintain_anchor(
    store: &NodeStore,
    list_parent: NodeId,
    params: MaintainAnchorParams,
    style_of: &impl Fn(NodeId) -> ScrollAnchorBox,
    is_contents: impl Fn(NodeId) -> bool,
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
        style_of,
        is_contents: &is_contents,
    };
    if params.monotonic_1d
        && let Some(res) = ctx.find_fast_1d(list_parent, params.min_index.as_usize(), params.hint)
    {
        return res;
    }
    let mut idx = 0usize;
    ctx.find_linear(list_parent, params.min_index.as_usize(), &mut idx, 0)
}
