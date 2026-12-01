//! Shared geometry, clipping, scrollbar thumb, typography inheritance, and `display: none` /
//! `display: contents` helpers for [`crate::CompositorScene`] and the test display-list oracle.

use nve_abi::{ColorRgba, NodeId};
use nve_backend_headless::HeadlessBackend;
use nve_engine::LayoutRect;
use nve_layout::StoreLayoutEngine;
use nve_store::{NodeStore, ResourceId, Rgba};
use nve_tables::snapshots::VisualSnapshot;

use crate::frame_hook::SkiaFrameHooks;
use crate::retained::ResolvedChunkText;
use crate::text_cache::normalize_text_align;
use crate::SCROLLBAR_THUMB_COLOR;

const SCROLLBAR_THICKNESS: f32 = 6.0;
const SCROLLBAR_MARGIN: f32 = 3.0;
const SCROLLBAR_MIN_THUMB: f32 = 20.0;

#[inline]
pub(crate) fn intersect_rects(a: LayoutRect, b: LayoutRect) -> Option<LayoutRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    if x1 > x0 && y1 > y0 {
        Some(LayoutRect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    } else {
        None
    }
}

#[inline]
pub(crate) fn intersects_clip(clip: LayoutRect, r: LayoutRect, pad: f32) -> bool {
    let x0 = r.x - pad;
    let y0 = r.y - pad;
    let x1 = r.x + r.width + pad;
    let y1 = r.y + r.height + pad;
    x1 > clip.x && x0 < clip.x + clip.width && y1 > clip.y && y0 < clip.y + clip.height
}

#[inline]
fn scrollbar_thumb_axis(
    origin: f32,
    view: f32,
    content: f32,
    scroll: f32,
    overscroll: f32,
    corner_gap: f32,
) -> (f32, f32) {
    let track = (view - SCROLLBAR_MARGIN * 2.0 - corner_gap).max(1.0);
    let base = ((view / content) * track).clamp(SCROLLBAR_MIN_THUMB.min(track), track);
    if overscroll.abs() > 0.25 {
        let len = (base * (view / (view + overscroll.abs() * 1.5)))
            .clamp((SCROLLBAR_THICKNESS * 2.0).min(base), base);
        let pos = origin + SCROLLBAR_MARGIN + if overscroll < 0.0 { 0.0 } else { track - len };
        (pos, len)
    } else {
        let ratio = (scroll / (content - view).max(1.0)).clamp(0.0, 1.0);
        (origin + SCROLLBAR_MARGIN + ratio * (track - base), base)
    }
}

/// Computes overlay vertical & horizontal scrollbar thumb geometry for a `Scroll` container and
/// yields each visible `(thumb_rect, corner_radius, color)` to `emit`.
#[inline]
pub(crate) fn for_each_scrollbar_thumb(
    rect: LayoutRect,
    (sx, sy): (f32, f32),
    (cw, ch): (f32, f32),
    (overscroll_x, overscroll_y): (f32, f32),
    mut emit: impl FnMut(LayoutRect, f32, ColorRgba),
) {
    let (has_v, has_h) = (ch > rect.height + 0.5, cw > rect.width + 0.5);
    if !has_v && !has_h {
        return;
    }
    let corner_gap = if has_v && has_h { SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN } else { 0.0 };
    let min_cross = SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN * 2.0;
    let min_main = SCROLLBAR_MARGIN * 2.0 + corner_gap + 4.0;
    if has_v && rect.height > min_main && rect.width > min_cross {
        let (y, height) = scrollbar_thumb_axis(rect.y, rect.height, ch, sy, overscroll_y, corner_gap);
        emit(
            LayoutRect { x: rect.x + rect.width - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN, y, width: SCROLLBAR_THICKNESS, height },
            SCROLLBAR_THICKNESS * 0.5,
            SCROLLBAR_THUMB_COLOR,
        );
    }
    if has_h && rect.width > min_main && rect.height > min_cross {
        let (x, width) = scrollbar_thumb_axis(rect.x, rect.width, cw, sx, overscroll_x, corner_gap);
        emit(
            LayoutRect { x, y: rect.y + rect.height - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN, width, height: SCROLLBAR_THICKNESS },
            SCROLLBAR_THICKNESS * 0.5,
            SCROLLBAR_THUMB_COLOR,
        );
    }
}

/// Returns `true` if `id` itself is effectively `display: none` (dead handle, hidden input,
/// closed overlay, failing `show_on`, `@media` / `@container` or `StateRules` patch): the shared
/// `StyleCascade` under the scene's committed inputs.
#[inline]
pub(crate) fn is_node_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> bool {
    nve_tables::semantics::SemanticStyleOracle::is_display_none(
        &layout_tree.scene().style_cascade(),
        store,
        id,
    )
}

/// Returns `true` if `id` itself is effectively `display: contents` (non-root; same cascade).
#[inline]
pub(crate) fn is_node_display_contents_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> bool {
    nve_tables::semantics::SemanticStyleOracle::is_display_contents(
        &layout_tree.scene().style_cascade(),
        store,
        id,
    )
}

/// Returns `true` if `id` or any ancestor up to root is effectively `display: none` (including
/// `StateRules` pseudo-state overrides and `InputKind::Hidden`).
#[inline]
pub(crate) fn is_subtree_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> bool {
    nve_tables::semantics::SemanticStyleOracle::is_subtree_display_none(&layout_tree.scene().style_cascade(), store, id)
}

/// Resolves the effective `BackgroundFillRes` resource id for `id`, respecting `StateRules`
/// overrides (including solid `bg(...)` overrides clearing a base gradient).
#[inline]
pub(crate) fn effective_background_fill_res<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> Option<ResourceId> {
    layout_tree.scene().effective_background_fill_res(store, id)
}

/// Resolves effective typography for `id` using branchless `ResolvedRow<Typography>` inheritance
/// over `parent_text`, layered with `StateRules` patches and active `SkiaFrameHooks` overrides.
#[inline]
pub(crate) fn resolve_node_text_style<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    frame_hooks: &SkiaFrameHooks,
    id: NodeId,
    style: &VisualSnapshot,
    parent_text: Option<ResolvedChunkText>,
) -> ResolvedChunkText {
    let pt = parent_text.map(|p| (p.font_weight, p.text_align, Rgba::from(p.text_color), p.font_size));
    let (font_weight, align, color, font_size) = layout_tree.scene().resolve_text_style_fields(
        store,
        id,
        style,
        pt,
        frame_hooks.overrides_text_color(id),
    );
    ResolvedChunkText {
        font_weight,
        text_align: normalize_text_align(align),
        text_color: ColorRgba::from(color),
        font_size,
    }
}
