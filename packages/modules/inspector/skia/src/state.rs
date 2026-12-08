//! Live Visual Layout & Recomposition Overlay Inspector for [`SkiaBackend`].
//!
//! Renders strictly in a post-scene backend debug pass (never via `NodeStore` `Overlay` nodes),
//! so inspecting or flashing nodes causes zero `ChangeSet` mutations and zero observer effect.
//! When disabled (`SkiaBackend::inspector` is `None`), overhead is 8 B and `< 1 ns` (single
//! predicted-not-taken branch, 0 heap allocations). When enabled, [`InspectorOverlayList`] reuses
//! flat scratch buffers (`rects`, `labels`, `text_buf`) for **0 steady-state heap allocations**.


use core::fmt::{self, Write as _};

use nativeview_abi::table::effect;
use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};

pub use nativeview_layout::{
    InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot, LayoutWarningFlags, NodeHeat,
    ResolvedBoxEdges, StackingReasonFlags, ZOrder, DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};

use nativeview_backend_skia::{bitmap_font_metrics, SceneDirtyKind, SkiaBackend};

use crate::build;

/// Warm amber fill for the margin band of an inspected node's box model.
pub const INSPECTOR_MARGIN_COLOR: ColorRgba = ColorRgba::rgba(249, 115, 22, 90);
/// Yellow fill for the border band of an inspected node's box model.
pub const INSPECTOR_BORDER_COLOR: ColorRgba = ColorRgba::rgba(250, 204, 21, 110);
/// Emerald fill for the padding band of an inspected node's box model.
pub const INSPECTOR_PADDING_COLOR: ColorRgba = ColorRgba::rgba(34, 197, 94, 95);
/// Sky blue fill for the content box of an inspected node's box model.
pub const INSPECTOR_CONTENT_COLOR: ColorRgba = ColorRgba::rgba(56, 189, 248, 100);
/// Crisp accent outline drawn around the inspected node's border box.
pub const INSPECTOR_OUTLINE_COLOR: ColorRgba = ColorRgba::rgba(56, 189, 248, 220);

/// Paint-flash border RGB for `CompositeOnly` updates (sky blue).
pub const INSPECTOR_FLASH_COMPOSITE_RGB: (u8, u8, u8) = (56, 189, 248);
/// Paint-flash border RGB for `PaintOnly` updates (amber).
pub const INSPECTOR_FLASH_PAINT_RGB: (u8, u8, u8) = (245, 158, 11);
/// Paint-flash border RGB for `LayoutOrTree` updates (red).
pub const INSPECTOR_FLASH_LAYOUT_RGB: (u8, u8, u8) = (239, 68, 68);

/// One filled and/or stroked overlay rectangle in logical viewport points (`Copy` POD).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InspectorRect {
    pub rect: LayoutRect,
    pub fill: ColorRgba,
    pub stroke: ColorRgba,
    pub stroke_width: f32,
    pub radius: f32,
}

/// One compact pill label referencing a UTF-8 slice inside [`InspectorOverlayList::text_buf`]
/// (`Copy` POD — zero per-label `String` allocations).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InspectorLabel {
    pub x: f32,
    pub y: f32,
    pub bg: ColorRgba,
    pub border: ColorRgba,
    pub fg: ColorRgba,
    pub font_size: f32,
    pub text_start: u32,
    pub text_len: u32,
    /// When `true`, `x` is the right edge anchor (used for top-right HUD pill).
    pub anchor_right: bool,
}

/// Unified post-scene overlay command list shared by Skia Software and GPU Skia renderers.
///
/// Retains `Vec` and `String` capacity across frames so steady-state builds perform **0 allocs**.
#[derive(Debug, Clone, Default)]
pub struct InspectorOverlayList {
    pub rects: Vec<InspectorRect>,
    pub labels: Vec<InspectorLabel>,
    pub text_buf: String,
}

impl InspectorOverlayList {
    pub fn with_default_capacity() -> Self {
        Self {
            rects: Vec::with_capacity(MAX_FLASH_RECTS + 32),
            labels: Vec::with_capacity(MAX_FLASH_RECTS + 40),
            text_buf: String::with_capacity(4096),
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        self.rects.clear();
        self.labels.clear();
        self.text_buf.clear();
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty() && self.labels.is_empty()
    }

    #[inline]
    pub fn label_text(&self, label: &InspectorLabel) -> &str {
        let start = label.text_start as usize;
        let end = start + label.text_len as usize;
        self.text_buf.get(start..end).unwrap_or("")
    }

    #[inline]
    pub fn push_rect(&mut self, rect: InspectorRect) {
        let r = rect.rect;
        if r.x.is_finite()
            && r.y.is_finite()
            && r.width.is_finite()
            && r.height.is_finite()
            && rect.stroke_width.is_finite()
            && rect.radius.is_finite()
            && r.width > 0.0
            && r.height > 0.0
        {
            self.rects.push(rect);
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn push_label_fmt(
        &mut self,
        x: f32,
        y: f32,
        bg: ColorRgba,
        border: ColorRgba,
        fg: ColorRgba,
        font_size: f32,
        anchor_right: bool,
        args: fmt::Arguments<'_>,
    ) {
        if !x.is_finite() || !y.is_finite() || !font_size.is_finite() || font_size <= 0.0 {
            return;
        }
        let start = self.text_buf.len();
        let _ = self.text_buf.write_fmt(args);
        let len = self.text_buf.len().saturating_sub(start);
        if len == 0 {
            return;
        }
        self.labels.push(InspectorLabel {
            x,
            y,
            bg,
            border,
            fg,
            font_size,
            text_start: start as u32,
            text_len: len as u32,
            anchor_right,
        });
    }
}

/// Horizontal padding inside each inspector label pill in logical pixels.
pub const LABEL_PILL_PAD_X: f32 = 6.0;
/// Vertical padding inside each inspector label pill in logical pixels.
pub const LABEL_PILL_PAD_Y: f32 = 3.0;

/// Shared measured pill geometry for native Skia inspector renderers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelPillLayout {
    pub pill_rect: LayoutRect,
    pub text_rect: LayoutRect,
}

/// Measures the unwrapped logical `(width, height)` painted by `draw_bitmap_text_skia`
/// (regular weight, explicit `\n` line breaks only) for `text` at `font_size`.
#[inline]
pub fn measure_bitmap_pill_text(text: &str, font_size: f32) -> (f32, f32) {
    if text.is_empty() || !font_size.is_finite() || font_size <= 0.0 {
        return (0.0, 0.0);
    }
    let metrics = bitmap_font_metrics(font_size.min(4096.0));
    let mut max_chars = 0usize;
    let mut lines = 0usize;
    for line in text.split('\n') {
        max_chars = max_chars.max(line.chars().count());
        lines += 1;
    }
    let w = if max_chars == 0 {
        0.0
    } else {
        // Full glyph advance always covers the last glyph's ink (`glyph_w <= advance_x`)
        // plus integer-pixel headroom against non-AA Skia clip rounding.
        (max_chars as f32 * metrics.advance_x).ceil()
    };
    let h = if lines <= 1 {
        metrics.glyph_h.ceil()
    } else {
        ((lines - 1) as f32 * metrics.line_height + metrics.glyph_h).ceil()
    };
    (w, h)
}

/// Computes clamped logical pill and text rects for an [`InspectorLabel`], matching the
/// 5x7 bitmap font metrics used by `paint_inspector_overlays` (`draw_bitmap_text_skia`).
#[inline]
pub fn layout_label_pill(
    lbl: &InspectorLabel,
    text: &str,
    vp_w: f32,
    vp_h: f32,
) -> Option<LabelPillLayout> {
    if text.is_empty()
        || !lbl.x.is_finite()
        || !lbl.y.is_finite()
        || !lbl.font_size.is_finite()
        || lbl.font_size <= 0.0
        || !vp_w.is_finite()
        || !vp_h.is_finite()
    {
        return None;
    }
    let pad_x = LABEL_PILL_PAD_X;
    let pad_y = LABEL_PILL_PAD_Y;
    let margin = 4.0f32;
    let (measured_w, measured_h) = measure_bitmap_pill_text(text, lbl.font_size);
    let pill_w = (measured_w + pad_x * 2.0).min((vp_w - margin * 2.0).max(16.0));
    let pill_h = (measured_h + pad_y * 2.0).max(lbl.font_size + pad_y * 2.0);
    let raw_x = if lbl.anchor_right {
        lbl.x - pill_w
    } else {
        lbl.x
    };
    let pill_x = raw_x.clamp(margin, (vp_w - pill_w - margin).max(margin));
    let pill_y = lbl.y.clamp(margin, (vp_h - pill_h - margin).max(margin));
    Some(LabelPillLayout {
        pill_rect: LayoutRect {
            x: pill_x,
            y: pill_y,
            width: pill_w,
            height: pill_h,
        },
        text_rect: LayoutRect {
            x: pill_x + pad_x,
            y: pill_y + pad_y,
            width: (pill_w - pad_x * 2.0).max(1.0),
            height: (pill_h - pad_y * 2.0).max(1.0),
        },
    })
}

/// Optional post-scene debug & drag-ghost overlays passed as one value to Skia software & GPU presenters.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameDebugOverlays<'a> {
    pub hud_banner: Option<&'a str>,
    pub inspector: Option<&'a InspectorOverlayList>,
    pub drag_ghost: Option<&'a InspectorOverlayList>,
}

impl<'a> FrameDebugOverlays<'a> {
    #[inline]
    pub const fn new(
        hud_banner: Option<&'a str>,
        inspector: Option<&'a InspectorOverlayList>,
    ) -> Self {
        Self {
            hud_banner,
            inspector,
            drag_ghost: None,
        }
    }

    #[inline]
    pub const fn with_drag_ghost(mut self, drag_ghost: Option<&'a InspectorOverlayList>) -> Self {
        self.drag_ghost = drag_ghost;
        self
    }

    #[inline]
    pub const fn hud(hud_banner: Option<&'a str>) -> Self {
        Self {
            hud_banner,
            inspector: None,
            drag_ghost: None,
        }
    }

    #[inline]
    pub const fn inspector(inspector: Option<&'a InspectorOverlayList>) -> Self {
        Self {
            hud_banner: None,
            inspector,
            drag_ghost: None,
        }
    }
}

/// Cache key invalidating per-epoch layout warnings `(store_id, commit_epoch, vp_w, vp_h, scroll_seq)`.
pub(crate) type WarningsCacheKey = (u64, u64, u32, u32, u64);

/// Heap-boxed inspector state owned lazily by [`SkiaBackend`] (`Option<Box<InspectorState>>`).
#[derive(Debug, Clone)]
pub struct InspectorState {
    pub flags: InspectorFlags,
    pub heat: InspectorHeatTracker,
    pub hovered_node: Option<NodeId>,
    pub pinned_node: Option<NodeId>,
    pub last_frame_us: u64,
    pub last_commit_chunks: u32,
    pub(crate) cached_warnings: Vec<(NodeId, LayoutWarningFlags)>,
    pub(crate) warnings_cache_key: Option<WarningsCacheKey>,
    pub overlays: InspectorOverlayList,
}

impl InspectorState {
    pub fn new(flags: InspectorFlags) -> Self {
        Self {
            flags,
            heat: InspectorHeatTracker::new(),
            hovered_node: None,
            pinned_node: None,
            last_frame_us: 0,
            last_commit_chunks: 0,
            cached_warnings: Vec::with_capacity(16),
            warnings_cache_key: None,
            overlays: InspectorOverlayList::with_default_capacity(),
        }
    }

    #[inline]
    pub fn active_node(&self) -> Option<NodeId> {
        self.pinned_node.or(self.hovered_node)
    }

    pub(crate) fn record_commit_head(&mut self, store: &NodeStore, changes: &ChangeSet) {
        self.heat
            .begin_commit(store.capacity(), SceneDirtyKind::None);
        for &id in &changes.removed {
            self.heat.record_removed(id);
        }
    }

    pub(crate) fn record_commit_tail(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        dirty_kind: SceneDirtyKind,
        chunks_delta: u32,
    ) {
        self.heat.set_last_commit_kind(dirty_kind);
        self.last_commit_chunks = chunks_delta;
        if dirty_kind != SceneDirtyKind::None {
            for &id in &changes.created {
                if store.is_live(id) {
                    self.heat.record_dirty(id, SceneDirtyKind::LayoutOrTree);
                }
            }
            for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
                if !store.is_live(id) {
                    continue;
                }
                let node_kind = if (fx & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0 {
                    SceneDirtyKind::LayoutOrTree
                } else if fx == effect::COMPOSITE {
                    SceneDirtyKind::CompositeOnly
                } else if (fx & effect::PAINT) != 0 || fx != 0 {
                    SceneDirtyKind::PaintOnly
                } else {
                    continue;
                };
                self.heat.record_dirty(id, node_kind);
            }
        }
        if let Some(id) = self.hovered_node
            && !store.is_live(id)
        {
            self.hovered_node = None;
        }
        if let Some(id) = self.pinned_node
            && !store.is_live(id)
        {
            self.pinned_node = None;
        }
        self.warnings_cache_key = None;
    }

    pub(crate) fn reset(&mut self) {
        self.heat.clear();
        self.hovered_node = None;
        self.pinned_node = None;
        self.cached_warnings.clear();
        self.warnings_cache_key = None;
        self.overlays.clear();
    }
}

/// Optional live Visual Layout Inspector handle (`8 B` / 1 branch when disabled).
#[derive(Default)]
pub struct SkiaInspector(pub(crate) Option<Box<InspectorState>>);

impl SkiaInspector {
    #[inline]
    pub const fn new() -> Self {
        Self(None)
    }

    /// Returns the active [`InspectorFlags`] (`InspectorFlags::NONE` when disabled).
    #[inline]
    pub fn flags(&self) -> InspectorFlags {
        self.0.as_deref().map_or(InspectorFlags::NONE, |i| i.flags)
    }

    /// Enables, reconfigures, or disables the live Visual Layout Inspector.
    pub fn set_flags<L: StoreLayoutEngine>(
        &mut self,
        backend: &mut SkiaBackend<L>,
        flags: InspectorFlags,
    ) {
        if flags.is_empty() {
            self.0 = None;
            backend.layout_tree_mut().layout_engine_mut().set_capture_box_edges(false);
            return;
        }
        match self.0.as_deref_mut() {
            Some(insp) => insp.flags = flags,
            None => self.0 = Some(Box::new(InspectorState::new(flags))),
        }
        let want_edges = flags.contains(InspectorFlags::BOX_MODEL)
            || flags.contains(InspectorFlags::LAYOUT_WARNINGS);
        backend
            .layout_tree_mut()
            .layout_engine_mut()
            .set_capture_box_edges(want_edges);
    }

    /// Like [`Self::set_flags`], immediately running a layout pass against `store` when opt-in
    /// `box_edges` capture just activated.
    pub fn set_flags_with_store<L: StoreLayoutEngine>(
        &mut self,
        backend: &mut SkiaBackend<L>,
        store: &NodeStore,
        flags: InspectorFlags,
    ) {
        let was_capturing = backend.layout_tree().layout_engine().capture_box_edges();
        self.set_flags(backend, flags);
        let now_capturing = backend.layout_tree().layout_engine().capture_box_edges();
        if !was_capturing && now_capturing && store.is_live(NodeId::ROOT) {
            let vp = backend.viewport();
            backend
                .layout_tree_mut()
                .layout_engine_mut()
                .compute_layout(store, NodeId::ROOT, vp);
        }
    }

    #[inline]
    pub fn state(&self) -> Option<&InspectorState> {
        self.0.as_deref()
    }

    #[inline]
    pub fn overlays(&self) -> Option<&InspectorOverlayList> {
        self.0.as_deref().map(|i| &i.overlays)
    }

    /// Records commit heat & chunk delta after `backend.commit(store, changes)`.
    #[inline]
    pub fn record_commit<L: StoreLayoutEngine>(
        &mut self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
    ) {
        if let Some(insp) = self.0.as_deref_mut() {
            insp.record_commit_head(store, changes);
            insp.record_commit_tail(
                store,
                changes,
                backend.last_commit_dirty_kind(),
                backend.last_commit_chunks_delta(),
            );
        }
    }

    /// Updates the hovered inspected node by hit-testing any visible node at logical `(x, y)`.
    pub fn hover_at<L: StoreLayoutEngine>(
        &mut self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        let hit = backend.hit_test_any(store, x, y);
        if let Some(insp) = self.0.as_deref_mut() {
            insp.hovered_node = hit;
        }
        hit
    }

    /// Pins the deepest visible node at logical `(x, y)` for persistent box-model inspection.
    pub fn pin_at<L: StoreLayoutEngine>(
        &mut self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        let hit = backend.hit_test_any(store, x, y);
        if let Some(insp) = self.0.as_deref_mut() {
            insp.pinned_node = hit;
            insp.hovered_node = hit;
        }
        hit
    }

    pub fn set_hovered_node(&mut self, id: Option<NodeId>) {
        if let Some(insp) = self.0.as_deref_mut() {
            insp.hovered_node = id;
        }
    }

    pub fn set_inspected_node(&mut self, id: Option<NodeId>) {
        if let Some(insp) = self.0.as_deref_mut() {
            insp.pinned_node = id;
            insp.hovered_node = id;
        }
    }

    pub fn clear_pin(&mut self) {
        if let Some(insp) = self.0.as_deref_mut() {
            insp.pinned_node = None;
        }
    }

    #[inline]
    pub fn needs_next_frame(&self) -> bool {
        self.0.as_deref().is_some_and(|i| i.heat.needs_next_frame())
    }

    #[inline]
    pub fn advance_frame(&mut self) -> bool {
        self.0.as_deref_mut().is_some_and(|i| i.heat.decay_frame())
    }

    pub fn reset(&mut self) {
        if let Some(insp) = self.0.as_deref_mut() {
            insp.reset();
        }
    }

    /// Builds a stack-allocated [`InspectorNodeSnapshot`] for `id` (0 heap allocations).
    pub fn node_snapshot<L: StoreLayoutEngine>(
        &self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        id: NodeId,
    ) -> Option<InspectorNodeSnapshot> {
        let heat = self.0.as_deref().map(|i| &i.heat);
        build::snapshot_from_parts(
            backend.layout_tree(),
            backend.frame_hooks(),
            backend.viewport(),
            heat,
            store,
            id,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_label(x: f32, y: f32, font_size: f32, anchor_right: bool) -> InspectorLabel {
        InspectorLabel {
            x,
            y,
            bg: ColorRgba::BLACK,
            border: ColorRgba::WHITE,
            fg: ColorRgba::WHITE,
            font_size,
            text_start: 0,
            text_len: 0,
            anchor_right,
        }
    }

    #[test]
    fn layout_label_pill_covers_full_bitmap_glyph_advance_without_clipping() {
        let cases: &[(&str, f32, bool)] = &[
            ("SC z=4", 9.0, true),
            ("!CLIP", 9.0, false),
            (
                "node#12 [sample-box-card] 240x120 | m:12/10/8/14 b:2 p:14/18 | SC(z=4) | p:3 | Layout",
                10.0,
                false,
            ),
            (
                "INSPECT | 48 nodes | 0.4ms | Last: Layout (3 chunks) | F12",
                10.5,
                true,
            ),
            ("line 1\nlonger line 2", 10.0, false),
        ];

        for &(text, font_size, anchor_right) in cases {
            let lbl = mk_label(if anchor_right { 950.0 } else { 20.0 }, 24.0, font_size, anchor_right);
            let lay = layout_label_pill(&lbl, text, 1200.0, 800.0)
                .unwrap_or_else(|| panic!("expected pill layout for `{text}`"));
            let m = bitmap_font_metrics(font_size);
            let max_chars = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(0);
            let lines = text.split('\n').count().max(1);
            let rendered_advance_w = max_chars as f32 * m.advance_x;
            let rendered_ink_w = (max_chars - 1) as f32 * m.advance_x + m.glyph_w;
            let rendered_h = (lines - 1) as f32 * m.line_height + m.glyph_h;

            assert!(
                lay.pill_rect.width >= rendered_advance_w + 2.0 * LABEL_PILL_PAD_X,
                "`{text}` @ {font_size}pt: pill width {} < advance {} + 2*pad {}",
                lay.pill_rect.width,
                rendered_advance_w,
                2.0 * LABEL_PILL_PAD_X,
            );
            assert!(
                lay.text_rect.width >= rendered_ink_w,
                "`{text}` @ {font_size}pt: text_rect width {} < rendered ink width {}",
                lay.text_rect.width,
                rendered_ink_w,
            );
            assert!(
                lay.text_rect.height >= rendered_h,
                "`{text}` @ {font_size}pt: text_rect height {} < rendered height {}",
                lay.text_rect.height,
                rendered_h,
            );
        }
    }

    #[test]
    fn layout_label_pill_rejects_empty_and_non_finite_and_clamps_to_viewport() {
        let valid = mk_label(10.0, 10.0, 9.0, false);
        assert!(layout_label_pill(&valid, "", 800.0, 600.0).is_none());
        assert!(layout_label_pill(&mk_label(f32::NAN, 10.0, 9.0, false), "SC", 800.0, 600.0).is_none());
        assert!(layout_label_pill(&mk_label(10.0, 10.0, 0.0, false), "SC", 800.0, 600.0).is_none());

        let clamped = layout_label_pill(&valid, "very long tooltip string exceeding viewport", 80.0, 40.0)
            .expect("clamped pill");
        assert!(clamped.pill_rect.x >= 4.0);
        assert!(clamped.pill_rect.x + clamped.pill_rect.width <= 76.0 + 1e-3);
    }
}
