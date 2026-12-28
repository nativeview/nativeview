//! Scroll content extents: the union of a scroll container's in-flow box children (flattening
//! `display: contents`) and its virtualized totals.

use nativeview_abi::{
    ColorRgba, NvScrollContainer, NV_SCROLL_CONTAINER_ALLOW_X, NV_SCROLL_CONTAINER_ALLOW_Y,
    NV_SCROLL_CONTAINER_RTL,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Display, Scroll, Scrollbars, Visual};

use crate::{LaidOutScene, StoreLayoutEngine, MAX_TREE_DEPTH};

/// Computes `(content_width, content_height)` for a scroll container node.
/// `display_of` is the cascaded `display` (`@media` / `@container` / state rules), so children a
/// rule hides or turns into `display: contents` are skipped or flattened exactly like layout.
pub fn compute_scroll_content_size(
    store: &NodeStore,
    layout_of: impl Fn(NodeId) -> Option<LayoutRect>,
    display_of: impl Fn(NodeId) -> Display,
    node_id: NodeId,
) -> Option<(f32, f32)> {
    compute_scroll_content_size_rtl(store, layout_of, display_of, node_id, false)
}

/// [`compute_scroll_content_size`] with RTL horizontal overflow support (`is_rtl = true` includes
/// children overflowing past the container's left edge, i.e., `cr.x < rect.x`).
pub(crate) fn compute_scroll_content_size_rtl(
    store: &NodeStore,
    layout_of: impl Fn(NodeId) -> Option<LayoutRect>,
    display_of: impl Fn(NodeId) -> Display,
    node_id: NodeId,
    is_rtl: bool,
) -> Option<(f32, f32)> {
    let rect = layout_of(node_id)?;
    let mut extent = Extent {
        origin_x: rect.x,
        origin_y: rect.y,
        min_x: 0.0,
        max_w: rect.width,
        max_h: rect.height,
        is_rtl,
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
    let cw = if is_rtl {
        extent.max_w.max(rect.width - extent.min_x)
    } else {
        extent.max_w
    };
    Some((cw.max(0.0), extent.max_h.max(0.0)))
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Returns the cascaded [`NvScrollContainer`] snapshot for `id` (`None` when `id` is not a
    /// live, visible scroll container on either axis). Single source shared by `SurfaceRuntime`
    /// and `SkiaBackend`.
    pub fn scroll_container_state(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> Option<NvScrollContainer> {
        if !store.is_live(id) {
            return None;
        }
        let cascade = self.style_cascade();
        let (allow_x, allow_y) = cascade.scroll_axes_allow(store, id);
        if !(allow_x || allow_y) {
            return None;
        }
        let (content_width, content_height) = self.scroll_content_size(store, id)?;
        let is_rtl = cascade.is_rtl(store, id);
        let bw = cascade.scalar(store, id, Visual::BORDER_WIDTH);
        let bs = cascade.scalar(store, id, Visual::BORDER_STYLE);
        let bb = cascade.effective_box_borders(store, id);
        let [bt, br, bb_w, bl] = nativeview_tables::tables::BoxBorders::resolve_layout_widths(
            bw,
            bs,
            bb.as_ref(),
            is_rtl,
        );
        let border_width = (bt + bb_w).max(bl + br) * 0.5;
        let virtual_top_spacer = store
            .try_row::<Scroll>(id)
            .and_then(|s| s.virtual_top_spacer())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.0);
        let mut flags = 0u32;
        if allow_x {
            flags |= NV_SCROLL_CONTAINER_ALLOW_X;
        }
        if allow_y {
            flags |= NV_SCROLL_CONTAINER_ALLOW_Y;
        }
        if is_rtl {
            flags |= NV_SCROLL_CONTAINER_RTL;
        }
        Some(NvScrollContainer {
            node_id: id,
            flags,
            content_width,
            content_height,
            border_width,
            virtual_top_spacer,
        })
    }
}

/// Running union of box children, relative to the scroll container's origin.
struct Extent {
    origin_x: f32,
    origin_y: f32,
    min_x: f32,
    max_w: f32,
    max_h: f32,
    is_rtl: bool,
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
                        let rel_x = cr.x - self.origin_x;
                        if self.is_rtl {
                            self.min_x = self.min_x.min(rel_x);
                        }
                        self.max_w = self.max_w.max(rel_x + cr.width);
                        self.max_h = self.max_h.max((cr.y - self.origin_y) + cr.height);
                    }
                }
            }
        }
    }
}

const SCROLLBAR_THICKNESS: f32 = 6.0;
const SCROLLBAR_MARGIN: f32 = 3.0;
const SCROLLBAR_MIN_THUMB: f32 = 20.0;
/// Overlay scrollbar thumb colour every self-drawing backend (Skia, Windows D2D) paints.
pub const SCROLLBAR_THUMB_COLOR: ColorRgba = ColorRgba::rgba(148, 163, 184, 150);

/// Computes the non-empty intersection rectangle of `a` and `b`, or `None` if disjoint.
#[inline]
pub fn intersect_rects(a: LayoutRect, b: LayoutRect) -> Option<LayoutRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    (x1 > x0 && y1 > y0).then_some(LayoutRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// Returns `true` if `r` (expanded outward by `pad` on all sides) intersects `clip`.
#[inline]
pub fn intersects_clip(clip: LayoutRect, r: LayoutRect, pad: f32) -> bool {
    let x0 = r.x - pad;
    let y0 = r.y - pad;
    let x1 = r.x + r.width + pad;
    let y1 = r.y + r.height + pad;
    x1 > clip.x && x0 < clip.x + clip.width && y1 > clip.y && y0 < clip.y + clip.height
}

/// Space the other axis's bar takes from a track when both axes overflow.
#[inline]
fn scrollbar_corner_gap(rect: LayoutRect, (cw, ch): (f32, f32)) -> f32 {
    if ch > rect.height + 0.5 && cw > rect.width + 0.5 {
        SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN
    } else {
        0.0
    }
}

/// `(track, thumb)` lengths of one axis at rest (no overscroll).
#[inline]
fn scrollbar_track_and_thumb(view: f32, content: f32, corner_gap: f32) -> (f32, f32) {
    let track = (view - SCROLLBAR_MARGIN * 2.0 - corner_gap).max(1.0);
    let base = ((view / content) * track).clamp(SCROLLBAR_MIN_THUMB.min(track), track);
    (track, base)
}

#[inline]
fn scrollbar_thumb_axis(
    origin: f32,
    view: f32,
    content: f32,
    scroll: f32,
    overscroll: f32,
    corner_gap: f32,
    is_rtl: bool,
) -> (f32, f32) {
    let (track, base) = scrollbar_track_and_thumb(view, content, corner_gap);
    // In RTL horizontal mode, the vertical bar sits on the left edge, so reserve the corner gap on the left.
    let start = origin + SCROLLBAR_MARGIN + if is_rtl { corner_gap } else { 0.0 };
    if overscroll.abs() > 0.25 {
        let len = (base * (view / (view + overscroll.abs() * 1.5)))
            .clamp((SCROLLBAR_THICKNESS * 2.0).min(base), base);
        let pos = start + if overscroll < 0.0 { 0.0 } else { track - len };
        (pos, len)
    } else {
        let max_scroll = (content - view).max(1.0);
        let ratio = if is_rtl {
            ((scroll + max_scroll) / max_scroll).clamp(0.0, 1.0)
        } else {
            (scroll / max_scroll).clamp(0.0, 1.0)
        };
        (start + ratio * (track - base), base)
    }
}

/// Returns `true` when `id` carries a `Scroll` row whose scrollbars are not hidden
/// (`Scrollbars::Never`). Single source for Skia/Compositor/Windows overlay thumb visibility
/// and core scrollbar thumb pointer interaction.
#[inline]
pub fn shows_scrollbars(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Scroll>(id)
        .is_some_and(|s| s.scrollbars() != Scrollbars::Never)
}

/// Computes overlay vertical & horizontal scrollbar thumb geometry for a `Scroll` container and
/// yields each visible `(thumb_rect, corner_radius)` to `emit` (vertical first).
#[inline]
pub fn for_each_scrollbar_thumb_geom(
    rect: LayoutRect,
    scroll: (f32, f32),
    content: (f32, f32),
    overscroll: (f32, f32),
    emit: impl FnMut(LayoutRect, f32),
) {
    for_each_scrollbar_thumb_geom_rtl(rect, scroll, content, overscroll, false, emit);
}

/// Direction-aware [`for_each_scrollbar_thumb_geom`]: places the vertical thumb on the inline-end
/// edge (left in RTL, right in LTR) and maps negative RTL horizontal scroll offsets onto `[0, 1]`.
#[inline]
pub fn for_each_scrollbar_thumb_geom_rtl(
    rect: LayoutRect,
    scroll: (f32, f32),
    content: (f32, f32),
    overscroll: (f32, f32),
    is_rtl: bool,
    mut emit: impl FnMut(LayoutRect, f32),
) {
    let (v, h) = scrollbar_thumbs_rtl(rect, scroll, content, overscroll, is_rtl);
    for thumb in [v, h].into_iter().flatten() {
        emit(thumb, SCROLLBAR_THICKNESS * 0.5);
    }
}

/// Clamps `content` to `rect`'s dimensions on any axis disallowed by `scroll_axes_allow` so
/// overlay scrollbar painting and hit-testing agree on `Scroll::axes` / CSS `overflow-{x,y}`.
#[inline]
pub fn effective_scrollbar_content(
    rect: LayoutRect,
    content: (f32, f32),
    (allow_x, allow_y): (bool, bool),
) -> (f32, f32) {
    (
        if allow_x { content.0 } else { rect.width },
        if allow_y { content.1 } else { rect.height },
    )
}

/// `(vertical, horizontal)` overlay thumb rects of a `Scroll` container (`None` when that axis
/// does not overflow or the container is too small for a bar); corner radius is half the
/// thickness.
#[inline]
pub fn scrollbar_thumbs(
    rect: LayoutRect,
    scroll: (f32, f32),
    content: (f32, f32),
    overscroll: (f32, f32),
) -> (Option<LayoutRect>, Option<LayoutRect>) {
    scrollbar_thumbs_rtl(rect, scroll, content, overscroll, false)
}

/// Direction-aware [`scrollbar_thumbs`]: under `is_rtl == true`, places the vertical thumb along
/// the left edge (`rect.x + SCROLLBAR_MARGIN`) and maps RTL horizontal `sx ∈ [-max_x, 0.0]` from
/// right-start (`sx = 0.0`) to left-end (`sx = -max_x`).
#[inline]
pub fn scrollbar_thumbs_rtl(
    rect: LayoutRect,
    (sx, sy): (f32, f32),
    (cw, ch): (f32, f32),
    (overscroll_x, overscroll_y): (f32, f32),
    is_rtl: bool,
) -> (Option<LayoutRect>, Option<LayoutRect>) {
    let (has_v, has_h) = (ch > rect.height + 0.5, cw > rect.width + 0.5);
    let (mut v, mut h) = (None, None);
    if !has_v && !has_h {
        return (v, h);
    }
    let corner_gap = scrollbar_corner_gap(rect, (cw, ch));
    let min_cross = SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN * 2.0;
    let min_main = SCROLLBAR_MARGIN * 2.0 + corner_gap + 4.0;
    if has_v && rect.height > min_main && rect.width > min_cross {
        let (y, height) =
            scrollbar_thumb_axis(rect.y, rect.height, ch, sy, overscroll_y, corner_gap, false);
        let x = if is_rtl {
            rect.x + SCROLLBAR_MARGIN
        } else {
            rect.x + rect.width - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN
        };
        v = Some(LayoutRect {
            x,
            y,
            width: SCROLLBAR_THICKNESS,
            height,
        });
    }
    if has_h && rect.width > min_main && rect.height > min_cross {
        let (x, width) =
            scrollbar_thumb_axis(rect.x, rect.width, cw, sx, overscroll_x, corner_gap, is_rtl);
        h = Some(LayoutRect {
            x,
            y: rect.y + rect.height - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN,
            width,
            height: SCROLLBAR_THICKNESS,
        });
    }
    (v, h)
}

/// Scroll offset along one axis after its thumb (from [`for_each_scrollbar_thumb_geom`]) was
/// dragged `delta` px from a press made at offset `start`: thumb travel maps linearly onto the
/// scroll range, clamped to `0..=content - view`. Returns `start` when the axis does not overflow.
#[inline]
pub fn scrollbar_thumb_drag_offset(
    rect: LayoutRect,
    content: (f32, f32),
    vertical: bool,
    start: f32,
    delta: f32,
) -> f32 {
    scrollbar_thumb_drag_offset_rtl(rect, content, vertical, start, delta, false)
}

/// Direction-aware [`scrollbar_thumb_drag_offset`]: clamps horizontal RTL drags to `[-max, 0.0]`.
#[inline]
pub fn scrollbar_thumb_drag_offset_rtl(
    rect: LayoutRect,
    content: (f32, f32),
    vertical: bool,
    start: f32,
    delta: f32,
    is_rtl: bool,
) -> f32 {
    let (view, extent) = if vertical {
        (rect.height, content.1)
    } else {
        (rect.width, content.0)
    };
    let max = extent - view;
    if max.is_nan() || max <= 0.5 || !start.is_finite() || !delta.is_finite() {
        return start;
    }
    let (track, thumb) = scrollbar_track_and_thumb(view, extent, scrollbar_corner_gap(rect, content));
    let travel = (track - thumb).max(1.0);
    let (lo, hi) = if !vertical && is_rtl { (-max, 0.0) } else { (0.0, max) };
    (start + delta * (max / travel)).clamp(lo, hi)
}

/// Single-axis scroll anchor compensation outcome shared by core layout and live DOM backends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AxisAnchorTarget {
    /// Snap scroll offset on this axis back to the leading edge (`0.0` in both LTR and RTL).
    SnapToStart,
    /// Advance scroll offset by signed `delta` (`< 0` for RTL horizontal prepends).
    Delta(f32),
}

/// Returns `true` when an anchor's leading edge is scrolled past the viewport's leading edge
/// while its trailing edge remains inside the viewport (RN #58912), accounting for `rtl`.
#[inline]
pub fn axis_anchor_is_partial(
    item_start: f32,
    item_end: f32,
    vp_start: f32,
    vp_end: f32,
    rtl: bool,
) -> bool {
    if rtl {
        item_end > vp_end + 0.5 && item_start >= vp_start - 0.5
    } else {
        item_start < vp_start - 0.5 && item_end <= vp_end + 0.5
    }
}

/// Evaluates single-axis `maintainVisibleContentPosition` / scroll anchor compensation.
///
/// - `delta`: residual visual/layout shift (`post - pre`, signed).
/// - `content_delta`: total content movement since pre-mutation (equals `delta` in core layout,
///   and `(cur_scroll - prev_scroll) + jump` on Web to account for browser-native `overflow-anchor`).
/// - `prev_scroll`: pre-mutation scroll offset (signed: `<= 0` for RTL horizontal, `>= 0` otherwise).
/// - `autoscroll_threshold`: `NaN` when disabled, otherwise `>= 0.0`.
/// - `rtl`: `true` for RTL horizontal axes where leading edge is `0.0` and scroll grows negative.
#[inline]
pub fn compute_axis_anchor_target(
    delta: f32,
    content_delta: f32,
    prev_scroll: f32,
    autoscroll_threshold: f32,
    rtl: bool,
) -> Option<AxisAnchorTarget> {
    let has_threshold = autoscroll_threshold.is_finite() && autoscroll_threshold >= 0.0;
    let leading_dist = if rtl { (-prev_scroll).max(0.0) } else { prev_scroll.max(0.0) };
    let shifted_from_leading = if rtl { content_delta < -0.5 } else { content_delta > 0.5 };
    if has_threshold && leading_dist <= autoscroll_threshold && shifted_from_leading {
        return Some(AxisAnchorTarget::SnapToStart);
    }
    if delta.is_finite() && delta.abs() > 0.5 {
        return Some(AxisAnchorTarget::Delta(delta));
    }
    None
}
