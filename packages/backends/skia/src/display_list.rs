//! Shared geometry, clipping, scrollbar thumb, typography inheritance, and `display: none` /
//! `display: contents` helpers for [`crate::CompositorScene`] and the test display-list oracle.

use nve_abi::{ColorRgba, NodeId};
use nve_backend_headless::HeadlessBackend;
use nve_engine::LayoutRect;
use nve_layout::StoreLayoutEngine;
use nve_store::{NodeStore, ResolvedRow, ResourceId, Rgba};
use nve_tables::snapshots::VisualSnapshot;
use nve_tables::tables::{
    is_closed_overlay, is_hidden_text_input, Display, Layout, TextAlign, Typography, Visual,
};

use crate::frame_hook::SkiaFrameHooks;
use crate::retained::ResolvedChunkText;
use crate::text_cache::normalize_text_align;
use crate::{MAX_HIT_TEST_DEPTH, SCROLLBAR_THUMB_COLOR};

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
    let has_v = ch > rect.height + 0.5;
    let has_h = cw > rect.width + 0.5;
    if !has_v && !has_h {
        return;
    }
    let corner_gap = if has_v && has_h {
        SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN
    } else {
        0.0
    };
    if has_v
        && rect.height > SCROLLBAR_MARGIN * 2.0 + corner_gap + 4.0
        && rect.width > SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN * 2.0
    {
        let track_h = (rect.height - SCROLLBAR_MARGIN * 2.0 - corner_gap).max(1.0);
        let base_h =
            ((rect.height / ch) * track_h).clamp(SCROLLBAR_MIN_THUMB.min(track_h), track_h);
        let (thumb_y, thumb_h) = if overscroll_y.abs() > 0.25 {
            let min_h = (SCROLLBAR_THICKNESS * 2.0).min(base_h);
            let h = (base_h * (rect.height / (rect.height + overscroll_y.abs() * 1.5)))
                .clamp(min_h, base_h);
            let y = if overscroll_y < 0.0 {
                rect.y + SCROLLBAR_MARGIN
            } else {
                rect.y + SCROLLBAR_MARGIN + (track_h - h)
            };
            (y, h)
        } else {
            let max_sy = (ch - rect.height).max(1.0);
            let ratio_y = (sy / max_sy).clamp(0.0, 1.0);
            (rect.y + SCROLLBAR_MARGIN + ratio_y * (track_h - base_h), base_h)
        };
        let thumb_x = rect.x + rect.width - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN;
        emit(
            LayoutRect {
                x: thumb_x,
                y: thumb_y,
                width: SCROLLBAR_THICKNESS,
                height: thumb_h,
            },
            SCROLLBAR_THICKNESS * 0.5,
            SCROLLBAR_THUMB_COLOR,
        );
    }
    if has_h
        && rect.width > SCROLLBAR_MARGIN * 2.0 + corner_gap + 4.0
        && rect.height > SCROLLBAR_THICKNESS + SCROLLBAR_MARGIN * 2.0
    {
        let track_w = (rect.width - SCROLLBAR_MARGIN * 2.0 - corner_gap).max(1.0);
        let base_w =
            ((rect.width / cw) * track_w).clamp(SCROLLBAR_MIN_THUMB.min(track_w), track_w);
        let (thumb_x, thumb_w) = if overscroll_x.abs() > 0.25 {
            let min_w = (SCROLLBAR_THICKNESS * 2.0).min(base_w);
            let w = (base_w * (rect.width / (rect.width + overscroll_x.abs() * 1.5)))
                .clamp(min_w, base_w);
            let x = if overscroll_x < 0.0 {
                rect.x + SCROLLBAR_MARGIN
            } else {
                rect.x + SCROLLBAR_MARGIN + (track_w - w)
            };
            (x, w)
        } else {
            let max_sx = (cw - rect.width).max(1.0);
            let ratio_x = (sx / max_sx).clamp(0.0, 1.0);
            (rect.x + SCROLLBAR_MARGIN + ratio_x * (track_w - base_w), base_w)
        };
        let thumb_y = rect.y + rect.height - SCROLLBAR_THICKNESS - SCROLLBAR_MARGIN;
        emit(
            LayoutRect {
                x: thumb_x,
                y: thumb_y,
                width: thumb_w,
                height: SCROLLBAR_THICKNESS,
            },
            SCROLLBAR_THICKNESS * 0.5,
            SCROLLBAR_THUMB_COLOR,
        );
    }
}

/// Returns `true` if `id` itself is hidden via dead handle, `InputKind::Hidden`, `StateRules`
/// `display: none`, or `Layout::display == Display::None`.
#[inline]
pub(crate) fn is_node_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> bool {
    if !store.is_live(id) || is_hidden_text_input(store, id) || is_closed_overlay(store, id) {
        return true;
    }
    let mut patched_display: Option<Display> = None;
    layout_tree.visit_effective_state_patches(store, id, |pv| {
        if let Some(d) = pv.get_prop(Layout::DISPLAY) {
            patched_display = Some(d);
        }
    });
    patched_display == Some(Display::None)
        || (patched_display.is_none()
            && store
                .try_row::<Layout>(id)
                .is_some_and(|l| l.display() == Display::None))
}

/// Returns `true` if `id` itself is effectively `display: contents` (including `StateRules`
/// overrides) and is neither root nor `InputKind::Hidden`.
#[inline]
pub(crate) fn is_node_display_contents_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> bool {
    if id == NodeId::ROOT
        || !store.is_live(id)
        || is_hidden_text_input(store, id)
        || is_closed_overlay(store, id)
    {
        return false;
    }
    let mut patched_display: Option<Display> = None;
    layout_tree.visit_effective_state_patches(store, id, |pv| {
        if let Some(d) = pv.get_prop(Layout::DISPLAY) {
            patched_display = Some(d);
        }
    });
    patched_display == Some(Display::Contents)
        || (patched_display.is_none()
            && store
                .try_row::<Layout>(id)
                .is_some_and(|l| l.display() == Display::Contents))
}

/// Returns `true` if `id` or any ancestor up to root is effectively `display: none` (including
/// `StateRules` pseudo-state overrides and `InputKind::Hidden`).
#[inline]
pub(crate) fn is_subtree_display_none_effective<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> bool {
    let mut cur = Some(id);
    let mut depth = 0usize;
    while let Some(nid) = cur {
        if depth > MAX_HIT_TEST_DEPTH {
            return true;
        }
        depth += 1;
        if is_node_display_none_effective(store, layout_tree, nid) {
            return true;
        }
        cur = store.parent(nid);
    }
    false
}

/// Resolves the effective `BackgroundFillRes` resource id for `id`, respecting `StateRules`
/// overrides (including solid `bg(...)` overrides clearing a base gradient).
#[inline]
pub(crate) fn effective_background_fill_res<L: StoreLayoutEngine>(
    store: &NodeStore,
    layout_tree: &HeadlessBackend<L>,
    id: NodeId,
) -> Option<ResourceId> {
    let mut patched_bg_fill: Option<ResourceId> = None;
    layout_tree.visit_effective_state_patches(store, id, |pv| {
        if let Some(rid) = pv.get_res_id(Visual::BACKGROUND_FILL) {
            patched_bg_fill = Some(rid);
        } else if pv.get_prop(Visual::BACKGROUND).is_some() {
            patched_bg_fill = Some(ResourceId::NONE);
        }
    });
    match patched_bg_fill {
        Some(rid) => (!rid.is_none()).then_some(rid),
        None => store
            .try_row::<Visual>(id)
            .map(|v| v.background_fill())
            .filter(|rid| !rid.is_none()),
    }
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
    let mut parent_row = ResolvedRow::<Typography>::root(store);
    if let Some(pt) = parent_text {
        parent_row.override_prop(Typography::COLOR, Rgba(pt.text_color.to_u32()));
        parent_row.override_prop(Typography::FONT_SIZE, pt.font_size);
        parent_row.override_prop(Typography::FONT_WEIGHT, pt.font_weight);
        parent_row.override_prop(Typography::TEXT_ALIGN, pt.text_align);
    }
    let resolved_typo = ResolvedRow::<Typography>::resolve(store, id, &parent_row);
    let typo = resolved_typo.get();

    let mut color_override = frame_hooks.overrides_text_color(id);
    let mut font_size_override = false;
    let mut weight_override: Option<u16> = None;
    let mut align_override: Option<TextAlign> = None;
    layout_tree.visit_effective_state_patches(store, id, |pv| {
        if pv.get_prop(Typography::COLOR).is_some() {
            color_override = true;
        }
        if pv.get_prop(Typography::FONT_SIZE).is_some() {
            font_size_override = true;
        }
        if let Some(w) = pv.get_prop(Typography::FONT_WEIGHT) {
            weight_override = Some(w);
        }
        if let Some(a) = pv.get_prop(Typography::TEXT_ALIGN) {
            align_override = Some(normalize_text_align(a));
        }
    });

    ResolvedChunkText {
        font_weight: weight_override.unwrap_or_else(|| typo.font_weight()),
        text_align: align_override.unwrap_or_else(|| normalize_text_align(typo.text_align())),
        text_color: if color_override {
            style.text_color
        } else {
            ColorRgba::from_u32(typo.color().0)
        },
        font_size: if font_size_override {
            style.font_size
        } else {
            typo.font_size()
        },
    }
}
