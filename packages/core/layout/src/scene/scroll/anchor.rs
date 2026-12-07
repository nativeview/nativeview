//! Layer-1 Engine Scroll Anchoring (`overflow-anchor: auto` and `maintainVisibleContentPosition`)
//! for [`super::LaidOutScene`].
//!
//! Captures one pre-layout live visible in-flow anchor child per eligible scroll container right
//! before `compute_layout`, skipping newly inserted nodes, `Overlay` nodes, `display: none`,
//! `Position::{Absolute, Fixed, Sticky}`, zero-size/clipped boxes (RN #55545, #58187), and
//! leading indices `< maintain_min_index` when `maintainVisibleContentPosition` is enabled.
//!
//! Immediately after layout, `reconcile_scroll_offsets` compensates `(sx, sy)` synchronously
//! BEFORE scene publication / paint (including partially-above anchor size changes per RN #58912
//! and `autoscroll_to_top_threshold` leading-edge pinning) whenever `requested_scroll_seq` did
//! not seek this frame, giving every native host zero-jump pre-paint anchor preservation with
//! zero steady-state heap allocations.

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::semantics::{is_subtree_closed_overlay, SemanticStyleOracle};
use nativeview_tables::tables::{Display, Overflow, OverflowAnchor, Overlay, Position, Scroll};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::style_cascade::StackingStyle;
use super::super::LaidOutScene;
use super::extent::{AxisAnchorTarget, axis_anchor_is_partial, compute_axis_anchor_target};
use super::ScrollOffsets;

const ANCHOR_AXIS_X: u8 = 1 << 0;
const ANCHOR_AXIS_Y: u8 = 1 << 1;
const ANCHOR_MAINTAIN_MODE: u8 = 1 << 2;
const ANCHOR_PARTIAL_X: u8 = 1 << 3;
const ANCHOR_PARTIAL_Y: u8 = 1 << 4;
const ANCHOR_RTL_X: u8 = 1 << 5;

/// Pre-layout container-relative anchor snapshot (`Copy`, stored in reusable `Vec`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CapturedScrollAnchor {
    pub container: NodeId,
    pub anchor: NodeId,
    pub pre_rel_x: f32,
    pub pre_rel_y: f32,
    pub pre_w: f32,
    pub pre_h: f32,
    pub pre_top_spacer: f32,
    pub prev_scroll_x: f32,
    pub prev_scroll_y: f32,
    pub autoscroll_threshold: f32,
    pub flags: u8,
}

/// Post-layout scroll offset compensation returned by [`LaidOutScene::scroll_anchor_adjustment`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ScrollAnchorAdjustment {
    pub dx: f32,
    pub dy: f32,
    pub snap_to_start_x: bool,
    pub snap_to_start_y: bool,
}

/// A scroll container or a box whose cascaded overflow clips (anchoring stops descending).
#[inline]
fn is_clip_box(store: &NodeStore, id: NodeId, style: &StackingStyle) -> bool {
    let clips = |o: Option<Overflow>| o.is_some_and(|o| o != Overflow::Visible);
    store.has::<Scroll>(id) || clips(style.overflow_x) || clips(style.overflow_y)
}

#[inline]
fn rect_is_finite(r: LayoutRect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
}

/// Returns `true` when `candidate` is still a live descendant of `ancestor` in `store`.
pub(crate) fn is_descendant_of(store: &NodeStore, candidate: NodeId, ancestor: NodeId) -> bool {
    let mut cur = store.parent(candidate);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = cur else {
            return false;
        };
        if p == ancestor {
            return true;
        }
        cur = store.parent(p).filter(|&next| next != p);
    }
    false
}

#[derive(Clone, Copy)]
struct AnchorSearchViewport {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    allow_x: bool,
    allow_y: bool,
}

impl AnchorSearchViewport {
    #[inline]
    fn intersects(&self, r: LayoutRect) -> bool {
        let vis_y = !self.allow_y || (r.y + r.height > self.top + 0.5 && r.y < self.bottom - 0.5);
        let vis_x = !self.allow_x || (r.x + r.width > self.left + 0.5 && r.x < self.right - 0.5);
        vis_x && vis_y
    }

    #[inline]
    fn fully_contains(&self, r: LayoutRect) -> bool {
        let in_y = !self.allow_y || (r.y >= self.top - 0.5 && r.y + r.height <= self.bottom + 0.5);
        let in_x = !self.allow_x || (r.x >= self.left - 0.5 && r.x + r.width <= self.right + 0.5);
        in_x && in_y
    }

    #[inline]
    fn has_active_extent(&self, r: LayoutRect) -> bool {
        if r.width <= 0.0 && r.height <= 0.0 {
            return false;
        }
        if self.allow_y && !self.allow_x && r.height <= 0.0 {
            return false;
        }
        if self.allow_x && !self.allow_y && r.width <= 0.0 {
            return false;
        }
        true
    }
}

fn find_first_visible_anchor<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    parent: NodeId,
    vp: AnchorSearchViewport,
    depth: usize,
) -> Option<(NodeId, LayoutRect)> {
    if depth > MAX_TREE_DEPTH {
        return None;
    }
    let cascade = scene.style_cascade();
    for &cid in store.children(parent) {
        if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
            continue;
        }
        // One cascade visit: display, position and overflow as layout and paint see them.
        let style = cascade.stacking_style(store, cid);
        match style.display {
            Display::None => continue,
            Display::Contents => {
                if let Some(found) = find_first_visible_anchor(scene, store, cid, vp, depth + 1) {
                    return Some(found);
                }
                continue;
            }
            _ => {}
        }
        // Out-of-flow boxes are never anchor candidates (CSS Scroll Anchoring 1 §2.2).
        if matches!(style.position, Position::Absolute | Position::Fixed | Position::Sticky) {
            continue;
        }
        let Some(r) = scene.layout.layout_of(cid) else {
            // Newly inserted nodes lack a pre-layout rect and must be skipped.
            continue;
        };
        if !rect_is_finite(r) || !vp.has_active_extent(r) || !vp.intersects(r) {
            continue;
        }
        // CSS Scroll Anchoring Level 1 §2.2: descend through partially-visible unclipped in-flow
        // wrapper boxes (e.g. `scrollview > column > items`), stopping at scroll or clipping boxes.
        if !vp.fully_contains(r)
            && !is_clip_box(store, cid, &style)
            && !store.children(cid).is_empty()
            && let Some(inner) = find_first_visible_anchor(scene, store, cid, vp, depth + 1)
        {
            return Some(inner);
        }
        return Some((cid, r));
    }
    None
}

/// Returns `true` when `parent` contains at least one live non-inline, in-flow box child
/// (flattening `Display::Contents`), preventing 1-item lists with inline-only content from
/// descending into their single item.
fn has_non_inline_box_child<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    parent: NodeId,
    depth: usize,
) -> bool {
    if depth > MAX_TREE_DEPTH {
        return false;
    }
    let cascade = scene.style_cascade();
    for &cid in store.children(parent) {
        if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
            continue;
        }
        let style = cascade.stacking_style(store, cid);
        match style.display {
            Display::None => continue,
            Display::Contents => {
                if has_non_inline_box_child(scene, store, cid, depth + 1) {
                    return true;
                }
            }
            _ => {
                if !matches!(style.position, Position::Absolute | Position::Fixed | Position::Sticky) {
                    return true;
                }
            }
        }
    }
    false
}

/// Resolves the item-list parent for `maintainVisibleContentPosition`: descends through single
/// unclipped in-flow box wrappers (`ScrollView > Outer > ContentColumn > [items...]`) while
/// ignoring out-of-flow / `Display::None` siblings, counting newly inserted siblings (so a 1-item
/// list receiving a prepended sibling stays on the list parent), and requiring wrapper candidates
/// to contain at least one non-inline box child.
fn resolve_maintain_list_parent<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    container: NodeId,
) -> NodeId {
    let cascade = scene.style_cascade();
    let mut cur = container;
    for _ in 0..MAX_TREE_DEPTH {
        let mut single: Option<(NodeId, StackingStyle)> = None;
        let mut multiple = false;
        for &cid in store.children(cur) {
            if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
                continue;
            }
            let style = cascade.stacking_style(store, cid);
            if style.display == Display::None
                || matches!(style.position, Position::Absolute | Position::Fixed | Position::Sticky)
            {
                continue;
            }
            if single.is_some() {
                multiple = true;
                break;
            }
            single = Some((cid, style));
        }
        if multiple {
            return cur;
        }
        let Some((only, style)) = single else {
            return cur;
        };
        if style.display != Display::Contents
            && scene.layout.layout_of(only).is_some()
            && !is_clip_box(store, only, &style)
            && has_non_inline_box_child(scene, store, only, 0)
        {
            cur = only;
        } else {
            return cur;
        }
    }
    cur
}

fn find_maintain_visible_anchor<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    parent: NodeId,
    vp: AnchorSearchViewport,
    min_index: usize,
    child_index: &mut usize,
    depth: usize,
) -> Option<(NodeId, LayoutRect)> {
    if depth > MAX_TREE_DEPTH {
        return None;
    }
    let cascade = scene.style_cascade();
    for &cid in store.children(parent) {
        if !store.is_live(cid) || store.is_inline(cid) || store.has::<Overlay>(cid) {
            continue;
        }
        let style = cascade.stacking_style(store, cid);
        if style.display == Display::Contents {
            if let Some(found) = find_maintain_visible_anchor(
                scene,
                store,
                cid,
                vp,
                min_index,
                child_index,
                depth + 1,
            ) {
                return Some(found);
            }
            continue;
        }
        let Some(r) = scene.layout.layout_of(cid) else {
            // Newly inserted nodes were absent on the previous frame and must not shift `min_index`.
            continue;
        };
        let idx = *child_index;
        *child_index += 1;
        if idx < min_index {
            continue;
        }
        if style.display == Display::None
            || matches!(style.position, Position::Absolute | Position::Fixed | Position::Sticky)
        {
            continue;
        }
        // Reject zero-area candidates on both single-axis and `ScrollAxes::Both` (RN #55545/#58187).
        if !rect_is_finite(r) || r.width <= 0.0 || r.height <= 0.0 || !vp.intersects(r) {
            continue;
        }
        // Descend through oversized/partially-visible unclipped wrappers (e.g. `[Header,
        // ListColumn > [items]]`, nested wrappers, 2D grids) with `min_index = 0`.
        if !vp.fully_contains(r)
            && !is_clip_box(store, cid, &style)
            && !store.children(cid).is_empty()
        {
            let mut inner_idx = 0usize;
            if let Some(inner) = find_maintain_visible_anchor(
                scene,
                store,
                cid,
                vp,
                0,
                &mut inner_idx,
                depth + 1,
            ) {
                return Some(inner);
            }
        }
        return Some((cid, r));
    }
    None
}

impl ScrollOffsets {
    #[inline]
    pub(crate) fn ensure_maintain_nodes(&mut self, store: &NodeStore) {
        if !self.maintain_nodes_dirty {
            return;
        }
        self.maintain_nodes_dirty = false;
        self.maintain_nodes.clear();
        let Some(nativeview_store::TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Scroll::slot())
        else {
            return;
        };
        if row_count == 0 {
            return;
        }
        if !owners.is_empty() {
            for &id in &owners[..row_count.min(owners.len())] {
                if store.is_live(id)
                    && store
                        .try_row::<Scroll>(id)
                        .is_some_and(|s| s.maintain_visible_content_position())
                {
                    self.maintain_nodes.push(id);
                }
            }
        } else {
            for idx in 1..store.capacity() {
                if let Some(id) = store.id_at(idx)
                    && store
                        .try_row::<Scroll>(id)
                        .is_some_and(|s| s.maintain_visible_content_position())
                {
                    self.maintain_nodes.push(id);
                }
            }
        }
    }

    #[inline]
    pub(crate) fn sync_maintain_node(&mut self, id: NodeId, enabled: bool) {
        let pos = self.maintain_nodes.iter().position(|&n| n == id);
        match (enabled, pos) {
            (true, None) => self.maintain_nodes.push(id),
            (false, Some(i)) => {
                self.maintain_nodes.swap_remove(i);
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn last_top_spacer(&self, id: NodeId) -> f32 {
        self.last_top_spacers
            .iter()
            .find(|&&(n, _)| n == id)
            .map_or(0.0, |&(_, v)| v)
    }

    #[inline]
    pub(crate) fn set_last_top_spacer(&mut self, id: NodeId, val: f32) {
        if let Some(i) = self.last_top_spacers.iter().position(|&(n, _)| n == id) {
            if val > 0.0 {
                self.last_top_spacers[i].1 = val;
            } else {
                self.last_top_spacers.swap_remove(i);
            }
        } else if val > 0.0 {
            self.last_top_spacers.push((id, val));
        }
    }

    #[inline]
    pub(crate) fn remove_maintain_node(&mut self, id: NodeId) {
        if let Some(i) = self.maintain_nodes.iter().position(|&n| n == id) {
            self.maintain_nodes.swap_remove(i);
        }
        if let Some(i) = self.last_top_spacers.iter().position(|&(n, _)| n == id) {
            self.last_top_spacers.swap_remove(i);
        }
        self.captured_anchors.retain(|c| c.container != id);
    }

    pub(crate) fn prune_maintain_nodes(&mut self, store: &NodeStore) {
        self.maintain_nodes.retain(|&id| {
            store.is_live(id)
                && store
                    .try_row::<Scroll>(id)
                    .is_some_and(|sc| sc.maintain_visible_content_position())
        });
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    fn capture_anchor_for_container(
        &self,
        store: &NodeStore,
        container: NodeId,
        raw_scroll: (f32, f32),
        captured: &mut Vec<CapturedScrollAnchor>,
    ) {
        if !store.is_live(container)
            || self.style_cascade().is_subtree_display_none(store, container)
            || is_subtree_closed_overlay(store, container)
        {
            return;
        }
        let Some(sc) = store.try_row::<Scroll>(container) else {
            return;
        };
        let maintain = sc.maintain_visible_content_position();
        if !maintain && sc.overflow_anchor() == OverflowAnchor::None {
            return;
        }
        let (allow_x, allow_y) = self.scroll_axes_allow(store, container);
        let is_rtl = self.style_cascade().is_rtl(store, container);
        let sx = if raw_scroll.0.is_finite() {
            if is_rtl { raw_scroll.0.min(0.0) } else { raw_scroll.0.max(0.0) }
        } else {
            0.0
        };
        let sy = if raw_scroll.1.is_finite() { raw_scroll.1.max(0.0) } else { 0.0 };
        let leading_x = if is_rtl { (-sx).max(0.0) } else { sx };
        let active_x = allow_x && (maintain || leading_x > 0.5);
        let active_y = allow_y && (maintain || sy > 0.5);
        if !active_x && !active_y {
            return;
        }
        let Some(vp_rect) = self.layout.layout_of(container) else {
            return;
        };
        if !rect_is_finite(vp_rect) || vp_rect.width <= 0.0 || vp_rect.height <= 0.0 {
            return;
        }
        let pre_top_spacer = self.scroll.last_top_spacer(container);
        let (shift_x, shift_y) = if pre_top_spacer > 0.0 {
            (sx, (sy - pre_top_spacer).max(0.0))
        } else {
            (sx, sy)
        };
        let search_vp = AnchorSearchViewport {
            left: vp_rect.x + shift_x,
            right: vp_rect.x + shift_x + vp_rect.width,
            top: vp_rect.y + shift_y,
            bottom: vp_rect.y + shift_y + vp_rect.height,
            allow_x: active_x,
            allow_y: active_y,
        };
        let found = if maintain {
            let list_parent = resolve_maintain_list_parent(self, store, container);
            let mut idx = 0usize;
            find_maintain_visible_anchor(
                self,
                store,
                list_parent,
                search_vp,
                sc.maintain_min_index().as_usize(),
                &mut idx,
                0,
            )
        } else {
            find_first_visible_anchor(self, store, container, search_vp, 0)
        };
        let Some((anchor, r)) = found else {
            return;
        };
        let partial_x = maintain
            && active_x
            && axis_anchor_is_partial(r.x, r.x + r.width, search_vp.left, search_vp.right, is_rtl);
        let partial_y = maintain
            && active_y
            && axis_anchor_is_partial(r.y, r.y + r.height, search_vp.top, search_vp.bottom, false);
        let flags = (if active_x { ANCHOR_AXIS_X } else { 0 })
            | (if active_y { ANCHOR_AXIS_Y } else { 0 })
            | (if maintain { ANCHOR_MAINTAIN_MODE } else { 0 })
            | (if partial_x { ANCHOR_PARTIAL_X } else { 0 })
            | (if partial_y { ANCHOR_PARTIAL_Y } else { 0 })
            | (if is_rtl { ANCHOR_RTL_X } else { 0 });
        let autoscroll_threshold = if maintain {
            sc.autoscroll_to_top_threshold()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(f32::NAN)
        } else {
            f32::NAN
        };
        let vp_origin_x = if is_rtl { vp_rect.x + vp_rect.width } else { vp_rect.x };
        captured.push(CapturedScrollAnchor {
            container,
            anchor,
            pre_rel_x: r.x - vp_origin_x,
            pre_rel_y: r.y - vp_rect.y,
            pre_w: r.width,
            pre_h: r.height,
            pre_top_spacer,
            prev_scroll_x: sx,
            prev_scroll_y: sy,
            autoscroll_threshold,
            flags,
        });
    }

    /// Captures pre-layout scroll anchors for every live scrolled container (`overflow-anchor: auto`)
    /// and every `maintainVisibleContentPosition` container right before `compute_layout`.
    /// O(1) no-op when no container is scrolled or configured; 0 steady-state heap allocations.
    pub fn capture_scroll_anchors(&mut self, store: &NodeStore) {
        self.scroll.captured_anchors.clear();
        self.scroll.ensure_maintain_nodes(store);
        if self.scroll.offsets_is_empty() && self.scroll.maintain_nodes.is_empty() {
            return;
        }
        let mut captured = std::mem::take(&mut self.scroll.captured_anchors);
        for (container, (sx, sy)) in self.scroll.iter() {
            self.capture_anchor_for_container(store, container, (sx, sy), &mut captured);
        }
        for &container in &self.scroll.maintain_nodes {
            if self.scroll.contains(container) {
                continue;
            }
            self.capture_anchor_for_container(store, container, (0.0, 0.0), &mut captured);
        }
        self.scroll.captured_anchors = captured;
    }

    /// Computes post-layout scroll anchor compensation for `container` from its pre-layout anchor
    /// snapshot (if captured and still a live visible descendant).
    #[inline]
    pub(crate) fn scroll_anchor_adjustment(
        &self,
        store: &NodeStore,
        container: NodeId,
        new_vp_rect: LayoutRect,
        allow_x: bool,
        allow_y: bool,
    ) -> ScrollAnchorAdjustment {
        let Some(cap) = self
            .scroll
            .captured_anchors
            .iter()
            .find(|c| c.container == container)
        else {
            return ScrollAnchorAdjustment::default();
        };
        if !rect_is_finite(new_vp_rect) || new_vp_rect.width <= 0.0 || new_vp_rect.height <= 0.0 {
            return ScrollAnchorAdjustment::default();
        }
        if !store.is_live(cap.anchor)
            || self.style_cascade().is_subtree_display_none(store, cap.anchor)
            || is_subtree_closed_overlay(store, cap.anchor)
            || !is_descendant_of(store, cap.anchor, container)
        {
            return ScrollAnchorAdjustment::default();
        }
        let Some(new_r) = self.layout.layout_of(cap.anchor) else {
            return ScrollAnchorAdjustment::default();
        };
        let maintain = (cap.flags & ANCHOR_MAINTAIN_MODE) != 0;
        let degenerate = if maintain {
            new_r.width <= 0.0 || new_r.height <= 0.0
        } else {
            new_r.width <= 0.0 && new_r.height <= 0.0
        };
        if !rect_is_finite(new_r) || degenerate {
            return ScrollAnchorAdjustment::default();
        }

        let active_x = allow_x && (cap.flags & ANCHOR_AXIS_X) != 0;
        let active_y = allow_y && (cap.flags & ANCHOR_AXIS_Y) != 0;
        let is_rtl = (cap.flags & ANCHOR_RTL_X) != 0;
        let threshold = if maintain { cap.autoscroll_threshold } else { f32::NAN };

        let mut adj = ScrollAnchorAdjustment::default();
        if active_x {
            let vp_origin_x = if is_rtl { new_vp_rect.x + new_vp_rect.width } else { new_vp_rect.x };
            let new_rel_x = new_r.x - vp_origin_x;
            // LTR: normal pins left (start), partial pins right (end).
            // RTL: normal pins right (leading), partial pins left (trailing).
            let pin_end = ((cap.flags & ANCHOR_PARTIAL_X) != 0) ^ is_rtl;
            let raw_dx = if pin_end {
                (new_rel_x + new_r.width) - (cap.pre_rel_x + cap.pre_w)
            } else {
                new_rel_x - cap.pre_rel_x
            };
            match compute_axis_anchor_target(raw_dx, raw_dx, cap.prev_scroll_x, threshold, is_rtl) {
                Some(AxisAnchorTarget::SnapToStart) => adj.snap_to_start_x = true,
                Some(AxisAnchorTarget::Delta(dx)) => adj.dx = dx,
                None => {}
            }
        }
        if active_y {
            let new_rel_y = new_r.y - new_vp_rect.y;
            let base_dy = if (cap.flags & ANCHOR_PARTIAL_Y) != 0 {
                (new_rel_y + new_r.height) - (cap.pre_rel_y + cap.pre_h)
            } else {
                new_rel_y - cap.pre_rel_y
            };
            let new_top_spacer = store
                .try_row::<Scroll>(container)
                .and_then(|s| s.virtual_top_spacer())
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0);
            let raw_dy = base_dy + (new_top_spacer - cap.pre_top_spacer);
            match compute_axis_anchor_target(raw_dy, raw_dy, cap.prev_scroll_y, threshold, false) {
                Some(AxisAnchorTarget::SnapToStart) => adj.snap_to_start_y = true,
                Some(AxisAnchorTarget::Delta(dy)) => adj.dy = dy,
                None => {}
            }
        }
        adj
    }
}
