//! Shared geometry, clipping, scrollbar thumb, typography inheritance, and `display: none` /
//! `display: contents` helpers for [`crate::CompositorScene`] and the test display-list oracle.

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::LayoutRect;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeStore, Rgba};
use nativeview_tables::snapshots::VisualSnapshot;

use crate::frame_hook::SkiaFrameHooks;
use crate::retained::ResolvedChunkText;
use crate::text_cache::normalize_text_align;
pub(crate) use nativeview_layout::{intersect_rects, intersects_clip};

use crate::SCROLLBAR_THUMB_COLOR;

/// Computes overlay vertical & horizontal scrollbar thumb geometry for a `Scroll` container and
/// yields each visible `(thumb_rect, corner_radius, color)` to `emit`.
#[inline]
pub(crate) fn for_each_scrollbar_thumb(
    rect: LayoutRect,
    scroll: (f32, f32),
    content: (f32, f32),
    overscroll: (f32, f32),
    mut emit: impl FnMut(LayoutRect, f32, ColorRgba),
) {
    nativeview_layout::for_each_scrollbar_thumb_geom(rect, scroll, content, overscroll, |r, rad| {
        emit(r, rad, SCROLLBAR_THUMB_COLOR);
    });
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
    nativeview_tables::semantics::SemanticStyleOracle::is_display_none(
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
    nativeview_tables::semantics::SemanticStyleOracle::is_display_contents(
        &layout_tree.scene().style_cascade(),
        store,
        id,
    )
}

/// Returns `true` if `id` or any ancestor up to root is effectively `display: none` (including
/// `StateRules` pseudo-state overrides).
#[inline]
pub(crate) fn is_subtree_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> bool {
    nativeview_tables::semantics::SemanticStyleOracle::is_subtree_display_none(&layout_tree.scene().style_cascade(), store, id)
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
