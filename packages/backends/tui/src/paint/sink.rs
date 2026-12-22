//! Zero-allocation cell-grid [`ReplaySink`] implementation over [`CompositorScene`].
//!
//! Translates every core [`LocalPaintOp`], clip scope, opacity layer, affine translation,
//! scrollbar thumb, and modal backdrop into terminal cells inside a [`CellGrid`], sharing
//! [`crate::text::for_each_cell_line`] with [`crate::text::CellTextMeasurer`].

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_compositor::{CompositorScene, LocalPaintOp, ReplaySink};
use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_store::NodeStore;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BlendMode, MaskImage};
use nativeview_tables::transform::affine_concat;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::apply_opacity;
use crate::raster::PixelPresenter;
use crate::table_system::TuiTableRegistry;
use crate::units::{CellMetrics, CellRect};

use super::border::{stroke_box_border_styled, BorderGlyphs};
use super::compact::CompactFillTracker;
use super::enclosing::{compact_content_row, paint_thin_bar_or_dot, EnclosingBorders};
use super::helpers::{
    clamp_rounded_clip, fill_cell_rect, first_fill_color, paint_backdrop_cells, paint_plugin_op,
    paint_scrollbar_thumb_cells, paint_snapped_caret, snap_clip_rect, transform_world_rect,
};
use super::mask::TuiEffectStack;
use super::text::{nudge_clipped_text_rows, paint_paragraph, paint_plain_text_snapped};

const STACK_CAP: usize = 64;

type BorderEntry = Option<(LayoutRect, (i32, i32, i32, i32))>;
type PluginCtx<'a> = (
    &'a NodeStore,
    &'a TuiTableRegistry,
    Option<NodeId>,
    &'a InteractionTracker,
);

/// Cell-grid [`ReplaySink`] painting a retained [`CompositorScene`] into a [`CellGrid`] with zero
/// heap allocations.
pub struct CellReplaySink<'a> {
    grid: &'a mut CellGrid,
    metrics: CellMetrics,
    mode_2027: bool,
    opacity_stack: [f32; STACK_CAP],
    opacity_len: usize,
    opacity_overflow: usize,
    effective_opacity: f32,
    effects: TuiEffectStack,
    transform_stack: [[f32; 6]; STACK_CAP],
    transform_len: usize,
    transform_overflow: usize,
    cur_transform: [f32; 6],
    clip_stack: [CellRect; STACK_CAP],
    /// Uninflated top world Y for clips whose top edge was inset 1 cell to protect a border row.
    border_inset_top_stack: [Option<f32>; STACK_CAP],
    /// Optional rounded-rect world clip `(world_rect, radius)` parallel to `clip_stack`.
    rounded_clip_stack: [Option<(LayoutRect, f32)>; STACK_CAP],
    rounded_clip_count: usize,
    clip_len: usize,
    clip_overflow: usize,
    /// Clip-scoped 4-sided box border records cleared on `pop_clip` and `paint_backdrop`.
    enclosing_borders: EnclosingBorders,
    compact_fills: CompactFillTracker,
    last_caret: Option<(u16, u16)>,
    last_caret_color: Option<ColorRgba>,
    plugins: Option<PluginCtx<'a>>,
    presenter: Option<&'a mut PixelPresenter>,
}

impl<'a> CellReplaySink<'a> {
    /// Creates a new cell replay sink targeting `grid` with `metrics` and `mode_2027`.
    pub fn new(grid: &'a mut CellGrid, metrics: CellMetrics, mode_2027: bool) -> Self {
        Self::new_inner(grid, metrics, mode_2027, None, None)
    }

    /// Creates a new cell replay sink with plugin dispatch over `store`, `registry`, and
    /// `interaction`.
    #[allow(clippy::too_many_arguments)]
    pub fn with_plugins(
        grid: &'a mut CellGrid,
        metrics: CellMetrics,
        mode_2027: bool,
        store: &'a NodeStore,
        registry: &'a TuiTableRegistry,
        focused_node: Option<NodeId>,
        interaction: &'a InteractionTracker,
    ) -> Self {
        Self::new_inner(
            grid,
            metrics,
            mode_2027,
            Some((store, registry, focused_node, interaction)),
            None,
        )
    }

    /// Creates a new cell replay sink with plugin dispatch and an attached [`PixelPresenter`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_plugins_and_presenter(
        grid: &'a mut CellGrid,
        metrics: CellMetrics,
        mode_2027: bool,
        store: &'a NodeStore,
        registry: &'a TuiTableRegistry,
        focused_node: Option<NodeId>,
        interaction: &'a InteractionTracker,
        presenter: Option<&'a mut PixelPresenter>,
    ) -> Self {
        Self::new_inner(
            grid,
            metrics,
            mode_2027,
            Some((store, registry, focused_node, interaction)),
            presenter,
        )
    }

    fn new_inner(
        grid: &'a mut CellGrid,
        metrics: CellMetrics,
        mode_2027: bool,
        plugins: Option<PluginCtx<'a>>,
        presenter: Option<&'a mut PixelPresenter>,
    ) -> Self {
        let full_clip = CellRect::new(0, 0, grid.width(), grid.height());
        let mut clip_stack = [CellRect::default(); STACK_CAP];
        clip_stack[0] = full_clip;
        Self {
            grid,
            metrics,
            mode_2027,
            opacity_stack: [1.0; STACK_CAP],
            opacity_len: 0,
            opacity_overflow: 0,
            effective_opacity: 1.0,
            effects: TuiEffectStack::new(),
            transform_stack: [[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]; STACK_CAP],
            transform_len: 0,
            transform_overflow: 0,
            cur_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip_stack,
            border_inset_top_stack: [None; STACK_CAP],
            rounded_clip_stack: [None; STACK_CAP],
            rounded_clip_count: 0,
            clip_len: 1,
            clip_overflow: 0,
            enclosing_borders: EnclosingBorders::new(),
            compact_fills: CompactFillTracker::new(),
            last_caret: None,
            last_caret_color: None,
            plugins,
            presenter,
        }
    }

    /// Returns the last caret cell position painted via [`LocalPaintOp::FillSnappedRect`], if any.
    #[inline]
    pub const fn last_caret(&self) -> Option<(u16, u16)> {
        self.last_caret
    }

    /// Returns the last caret color captured via [`LocalPaintOp::FillSnappedRect`] or
    /// [`TuiPainter::set_caret_color`](crate::TuiPainter::set_caret_color), if any.
    #[inline]
    pub const fn last_caret_color(&self) -> Option<ColorRgba> {
        self.last_caret_color
    }

    #[inline]
    fn active_clip(&self) -> CellRect {
        self.clip_stack[self.clip_len.saturating_sub(1)]
    }

    #[inline]
    fn active_border_inset_top(&self) -> Option<f32> {
        self.border_inset_top_stack[self.clip_len.saturating_sub(1)]
    }

    #[inline]
    fn active_border(&self) -> BorderEntry {
        (self.clip_overflow == 0)
            .then(|| self.enclosing_borders.active_at_clip(self.clip_len))
            .flatten()
    }

    #[inline]
    fn world_rect(&self, local_rect: LayoutRect, wx: f32, wy: f32) -> LayoutRect {
        transform_world_rect(self.cur_transform, local_rect, wx, wy)
    }

    #[inline]
    fn clamp_text_clip(&self, world: LayoutRect) -> ((i32, i32, i32, i32), Option<usize>, CellRect) {
        let mut snapped =
            self.enclosing_borders.clamp_snapped(world, self.metrics.snap_rect_signed(world));
        let mut clip = self.active_clip();
        let mut max_cols_cap = None;
        if let Some((ix0, ix1)) = self.enclosing_borders.interior_x(world) {
            if snapped.0 < ix0 || snapped.0 >= ix1 {
                snapped.0 = snapped.0.clamp(ix0, ix1 - 1);
                snapped.2 = snapped.2.max(snapped.0 + 1).min(ix1);
            }
            let left = ix0.clamp(0, i32::from(u16::MAX)) as u16;
            let right = ix1.clamp(i32::from(left), i32::from(u16::MAX)) as u16;
            clip = clip.intersect(CellRect::new(left, clip.y, right.saturating_sub(left), clip.height));
            max_cols_cap = Some((ix1 - snapped.0) as usize);
        }
        let snapped = nudge_clipped_text_rows(
            world, snapped, clip, self.active_border_inset_top(), self.metrics,
        );
        (snapped, max_cols_cap, clip)
    }

    fn fill_world_rect(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba) {
        let effective = apply_opacity(color, self.effective_opacity);
        if effective.a == 0 {
            return;
        }
        let clip = self.active_clip();
        if clip.is_empty() {
            return;
        }
        let (x0, mut y0, x1, mut y1) =
            self.enclosing_borders.clamp_snapped(rect, self.metrics.snap_rect_signed(rect));
        let (sx, ex) = (x0.max(i32::from(clip.x)), x1.min(i32::from(clip.right())));
        let dot_visible = sx >= ex
            && rect.x.is_finite()
            && rect.width.is_finite()
            && rect.height.is_finite()
            && rect.width.min(rect.height) > 0.5
            && rect.width <= self.metrics.cell_width
            && rect.height <= self.metrics.cell_height * 0.6
            && {
                let mid_x = ((rect.x + rect.width * 0.5) / self.metrics.cell_width).floor() as i32;
                let (cx, _) = self.enclosing_borders.clamp_cell(rect, mid_x, y0);
                cx >= i32::from(clip.x) && cx < i32::from(clip.right())
            };
        let mut pill_row = None;
        if (sx < ex || dot_visible)
            && let Some(row) = self.compact_fills.try_collapse_pill_child(
                self.grid, clip, rect, radius, self.metrics.cell_height,
            )
        {
            pill_row = Some(row);
            y0 = row;
            y1 = row + 1;
        }
        let rounded_slice: &[Option<(LayoutRect, f32)>] =
            if self.rounded_clip_count > 0 { &self.rounded_clip_stack[..self.clip_len] } else { &[] };
        if !self.effects.is_active()
            && let Some((tx0, ty0, tx1, ty1)) = paint_thin_bar_or_dot(
                self.grid, self.metrics, clip, rounded_slice, &self.enclosing_borders,
                rect, radius, effective, pill_row,
            )
        {
            if tx0 < tx1 && ty0 < ty1 {
                self.compact_fills.taint_overlapping(rect, tx0, ty0, tx1, ty1);
            }
            return;
        }
        let (sy, ey) = (y0.max(i32::from(clip.y)), y1.min(i32::from(clip.bottom())));
        if sx >= ex || sy >= ey {
            return;
        }
        self.compact_fills.begin_two_row_fill(
            self.grid, self.clip_len, self.clip_overflow, rect, radius,
            self.metrics, y0, y1, sx, sy, ex, ey,
        );
        if self.effects.is_active() {
            self.effects.fill_cell_rect(self.grid, self.metrics, rounded_slice, rect, radius, effective, sx, sy, ex, ey);
        } else {
            fill_cell_rect(self.grid, self.metrics, rounded_slice, rect, radius, effective, sx, sy, ex, ey);
        }
    }

    fn stroke_world_rect(
        &mut self,
        rect: LayoutRect,
        node_world: LayoutRect,
        radius: f32,
        stroke_width: f32,
        color: ColorRgba,
        is_outline: bool,
        border_style: nativeview_tables::tables::BorderStyle,
    ) {
        if border_style == nativeview_tables::tables::BorderStyle::None {
            return;
        }
        let effective = apply_opacity(color, self.effective_opacity);
        if effective.a == 0 {
            return;
        }
        let border_cells = self
            .metrics
            .snap_border_cells(stroke_width, self.metrics.cell_width);
        if border_cells == 0 {
            return;
        }
        let (x0, y0, x1, y1) = if is_outline {
            let cw = self.metrics.cell_width;
            let ch = self.metrics.cell_height;
            let ox0 = (rect.x / cw).floor() as i32;
            let oy0 = (rect.y / ch).floor() as i32;
            let ox1 = ((rect.x + rect.width) / cw).ceil() as i32;
            let oy1 = ((rect.y + rect.height) / ch).ceil() as i32;
            // Outset focus rings expand symmetrically by at least 1 cell on all 4 sides around
            // the focused node's border box so they never collide with or clip one side of it.
            let is_outset = rect.x < node_world.x - 0.05 || rect.y < node_world.y - 0.05;
            if is_outset {
                let (nx0, ny0, nx1, ny1) = self.metrics.snap_rect_signed(node_world);
                (
                    ox0.min(nx0 - 1),
                    oy0.min(ny0 - 1),
                    ox1.max(nx1 + 1),
                    oy1.max(ny1 + 1),
                )
            } else {
                (ox0, oy0, ox1.max(ox0), oy1.max(oy0))
            }
        } else {
            self.enclosing_borders
                .clamp_snapped(rect, self.metrics.snap_rect_signed(rect))
        };
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let is_hairline = !is_outline && rect.height < self.metrics.cell_height * 0.5;
        let is_compact = !is_outline && !is_hairline && y1 - y0 <= 2;
        let suppressed_capsule =
            is_compact && x1 - x0 <= 4 && radius >= rect.width.min(rect.height) * 0.45;
        if suppressed_capsule || (is_compact && x1 - x0 == 2) {
            return;
        }
        let glyphs = BorderGlyphs::for_border_style(radius, stroke_width, is_outline, border_style);
        let attrs = if is_outline { CellAttrs::BOLD } else { CellAttrs::NONE };
        let content_row = compact_content_row(rect, self.metrics);
        if is_compact && (y1 - y0 == 1 || x1 - x0 > 1) {
            let row = if y1 - y0 == 2 {
                content_row.clamp(y0, y1 - 1)
            } else {
                y0
            };
            self.compact_fills.taint_overlapping(rect, x0, row, x1, row + 1);
        } else {
            self.compact_fills.taint_overlapping(rect, x0, y0, x1, y1);
        }
        stroke_box_border_styled(
            self.grid, x0, y0, x1, y1, self.active_clip(), glyphs, effective, attrs,
            Some(content_row), is_hairline, is_outline,
        );
        if !is_outline && x1 - x0 >= 3 && y1 - y0 >= 3 && self.clip_overflow == 0 {
            self.enclosing_borders.push(self.clip_len, rect, (x0, y0, x1, y1));
        }
    }

    fn push_clip_world(&mut self, world: LayoutRect, radius: f32) {
        let (snapped, own_inset_top) = snap_clip_rect(self.metrics, self.active_border(), world);
        let parent_clip = self.active_clip();
        let next = parent_clip.intersect(snapped);
        let inset_top = if next.y == snapped.y && own_inset_top.is_some() {
            own_inset_top
        } else if next.y > snapped.y {
            self.active_border_inset_top()
        } else {
            None
        };
        let rounded = clamp_rounded_clip(world, radius, self.metrics);
        if self.clip_len < STACK_CAP {
            self.clip_stack[self.clip_len] = next;
            self.border_inset_top_stack[self.clip_len] = inset_top;
            self.rounded_clip_stack[self.clip_len] = rounded;
            if rounded.is_some() {
                self.rounded_clip_count += 1;
            }
            self.clip_len += 1;
        } else {
            self.clip_overflow += 1;
        }
    }
}

impl ReplaySink for CellReplaySink<'_> {
    fn push_opacity(&mut self, alpha: f32) {
        let clamped = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if self.opacity_len < STACK_CAP {
            self.opacity_stack[self.opacity_len] = self.effective_opacity;
            self.opacity_len += 1;
            self.effective_opacity *= clamped;
        } else {
            self.opacity_overflow += 1;
        }
    }

    fn pop_opacity(&mut self) {
        if self.opacity_overflow > 0 {
            self.opacity_overflow -= 1;
        } else if self.opacity_len > 0 {
            self.opacity_len -= 1;
            self.effective_opacity = self.opacity_stack[self.opacity_len];
        }
    }

    fn push_blend_mode(&mut self, mode: BlendMode) { self.effects.push_blend_mode(mode); }
    fn pop_blend_mode(&mut self) { self.effects.pop_blend_mode(); }
    fn push_mask_layer(&mut self, rect: LayoutRect, mask: &MaskImage) {
        let world = self.world_rect(rect, 0.0, 0.0);
        self.effects.push_mask_layer(world, mask);
    }
    fn pop_mask_layer(&mut self) { self.effects.pop_mask_layer(); }

    fn push_transform(&mut self, matrix: [f32; 6]) {
        if self.transform_len < STACK_CAP {
            self.transform_stack[self.transform_len] = self.cur_transform;
            self.transform_len += 1;
            self.cur_transform = affine_concat(&self.cur_transform, &matrix);
        } else {
            self.transform_overflow += 1;
        }
    }

    fn pop_transform(&mut self) {
        if self.transform_overflow > 0 {
            self.transform_overflow -= 1;
        } else if self.transform_len > 0 {
            self.transform_len -= 1;
            self.cur_transform = self.transform_stack[self.transform_len];
        }
    }

    fn push_clip(&mut self, rect: LayoutRect, radius: f32) {
        let world = self.world_rect(rect, 0.0, 0.0);
        self.push_clip_world(world, radius);
    }

    fn pop_clip(&mut self) {
        if self.clip_overflow > 0 {
            self.clip_overflow -= 1;
        } else if self.clip_len > 1 {
            self.clip_len -= 1;
            self.enclosing_borders.pop_to_clip(self.clip_len);
            self.compact_fills.pop_to_clip(self.clip_len);
            self.border_inset_top_stack[self.clip_len] = None;
            if self.rounded_clip_stack[self.clip_len].take().is_some() {
                self.rounded_clip_count = self.rounded_clip_count.saturating_sub(1);
            }
        }
    }

    fn push_clip_path(&mut self, rect: LayoutRect, _shape: &BoxShape) {
        self.push_clip(rect, 0.0);
    }

    fn pop_clip_path(&mut self) {
        self.pop_clip();
    }

    fn push_border_shape_clip(&mut self, rect: LayoutRect, _shape: &BoxShape, _border_width: f32) {
        self.push_clip(rect, 0.0);
    }

    fn pop_border_shape_clip(&mut self) {
        self.pop_clip();
    }

    fn paint_local_op(
        &mut self,
        scene: &CompositorScene,
        op: LocalPaintOp,
        wx: f32,
        wy: f32,
        width: f32,
        height: f32,
    ) {
        if self.effective_opacity <= 0.0 {
            return;
        }
        match op {
            LocalPaintOp::FillRoundedRect { local_rect, radius, color, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                self.fill_world_rect(world, radius, color);
            }
            LocalPaintOp::FillShape { local_rect, color, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                self.fill_world_rect(world, 0.0, color);
            }
            LocalPaintOp::FillRoundedRectGradient { local_rect, radius, gradient_idx, .. } => {
                if let Some(color) = scene.arenas().gradient(gradient_idx).and_then(first_fill_color) {
                    let world = self.world_rect(local_rect, wx, wy);
                    self.fill_world_rect(world, radius, color);
                }
            }
            LocalPaintOp::FillShapeGradient { local_rect, gradient_idx, .. } => {
                if let Some(color) = scene.arenas().gradient(gradient_idx).and_then(first_fill_color) {
                    let world = self.world_rect(local_rect, wx, wy);
                    self.fill_world_rect(world, 0.0, color);
                }
            }
            LocalPaintOp::StrokeRoundedRect {
                local_rect, radius, width: stroke_w, color, border_style, ..
            } => {
                let is_outline = local_rect.x.abs() > 0.05
                    || local_rect.y.abs() > 0.05
                    || (local_rect.width - width).abs() > 0.05
                    || (local_rect.height - height).abs() > 0.05;
                let world = self.world_rect(local_rect, wx, wy);
                let node_world = self.world_rect(LayoutRect { x: 0.0, y: 0.0, width, height }, wx, wy);
                self.stroke_world_rect(world, node_world, radius, stroke_w, color, is_outline, border_style);
            }
            LocalPaintOp::StrokeShape { local_rect, width: stroke_w, inset_px, color, border_style, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                let node_world = self.world_rect(LayoutRect { x: 0.0, y: 0.0, width, height }, wx, wy);
                self.stroke_world_rect(world, node_world, 0.0, stroke_w, color, inset_px.abs() > 0.05, border_style);
            }
            LocalPaintOp::StrokeBoxBorders { local_rect, radius, borders_idx, .. } => {
                if let Some(b) = scene.arenas().box_borders(borders_idx) {
                    let world = self.world_rect(local_rect, wx, wy);
                    let (x0, y0, x1, y1) =
                        self.enclosing_borders.clamp_snapped(world, self.metrics.snap_rect_signed(world));
                    if x1 > x0 && y1 > y0 {
                        self.compact_fills.taint_overlapping(world, x0, y0, x1, y1);
                        super::border::stroke_per_side_box_border(
                            self.grid, x0, y0, x1, y1, self.active_clip(), radius, b, self.effective_opacity,
                        );
                    }
                }
            }
            LocalPaintOp::DrawFocusRing { local_rect, radius, borders_idx, .. } => {
                if let Some(b) = scene.arenas().box_borders(borders_idx)
                    && let Some(ring) = b.ring
                {
                    let nw = self.world_rect(local_rect, wx, wy);
                    let ext = if ring.inset { 0.0 } else { ring.offset_width.max(0.0) + ring.width };
                    let rw = LayoutRect { x: nw.x - ext, y: nw.y - ext, width: nw.width + 2.0 * ext, height: nw.height + 2.0 * ext };
                    self.stroke_world_rect(rw, nw, radius, ring.width, ColorRgba::from(ring.color), !ring.inset, nativeview_tables::tables::BorderStyle::Solid);
                }
            }
            LocalPaintOp::FillSnappedRect {
                local_rect, color, ..
            } => {
                let world = self.world_rect(local_rect, wx, wy);
                if let Some((pos, caret_color)) = paint_snapped_caret(
                    self.grid,
                    self.metrics,
                    self.effective_opacity,
                    self.active_clip(),
                    world,
                    color,
                ) {
                    self.compact_fills.taint_overlapping(
                        world,
                        i32::from(pos.0),
                        i32::from(pos.1),
                        i32::from(pos.0) + 1,
                        i32::from(pos.1) + 1,
                    );
                    self.last_caret = Some(pos);
                    self.last_caret_color = caret_color;
                }
            }
            LocalPaintOp::PushLocalClip { local_rect, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                self.push_clip_world(world, 0.0);
            }
            LocalPaintOp::PopLocalClip => {
                self.pop_clip();
            }
            LocalPaintOp::DrawText {
                local_rect, str_off, str_len, font_weight, text_align, color, ..
            } => {
                let text = scene.arenas().str_slice(str_off, str_len);
                let world = self.world_rect(local_rect, wx, wy);
                let (snapped, max_cols_cap, clip) = self.clamp_text_clip(world);
                if paint_plain_text_snapped(
                    self.grid, self.metrics, self.mode_2027, self.effective_opacity,
                    clip, text, world, snapped, max_cols_cap, font_weight, text_align, color,
                ) {
                    self.compact_fills.on_text_painted(self.grid, world, snapped.0, snapped.1, snapped.2, snapped.3);
                }
            }
            LocalPaintOp::DrawParagraph { local_rect, para_slot, .. } => {
                if let Some(para) = scene.arenas().paragraphs.get(para_slot as usize) {
                    let world = self.world_rect(local_rect, wx, wy);
                    let (snapped, max_cols_cap, clip) = self.clamp_text_clip(world);
                    if paint_paragraph(
                        self.grid, self.metrics, self.mode_2027, self.effective_opacity,
                        clip, para, world, snapped, max_cols_cap,
                    ) {
                        self.compact_fills.on_text_painted(self.grid, world, snapped.0, snapped.1, snapped.2, snapped.3);
                    }
                }
            }
            LocalPaintOp::Plugin {
                node_id,
                local_rect,
                inherited_text_color,
                phase,
                is_dark_color_scheme,
                ..
            } => {
                let Some((store, registry, focused_node, interaction)) = self.plugins else {
                    return;
                };
                let world = self.world_rect(local_rect, wx, wy);
                let snapped = self.enclosing_borders.clamp_snapped(world, self.metrics.snap_rect_signed(world));
                self.compact_fills.taint_overlapping(world, snapped.0, snapped.1, snapped.2, snapped.3);
                let inherited = ColorRgba::from_u32(inherited_text_color.to_word());
                if let Some((pos, caret_color)) = paint_plugin_op(
                    self.grid, self.metrics, self.mode_2027, self.effective_opacity,
                    self.active_clip(), snapped, store, registry, focused_node, interaction,
                    node_id, inherited, phase, is_dark_color_scheme, self.presenter.as_deref_mut(),
                ) {
                    self.last_caret = Some(pos);
                    self.last_caret_color = caret_color;
                }
            }
            LocalPaintOp::DrawShadow { .. } | LocalPaintOp::DrawShapeShadow { .. } => {}
        }
    }

    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, _radius: f32, color: ColorRgba) {
        let world = self.world_rect(rect, 0.0, 0.0);
        if let Some((tx0, ty0, tx1, ty1)) = paint_scrollbar_thumb_cells(
            self.grid, self.metrics, self.effective_opacity, self.active_clip(), self.active_border(), world, color,
        ) {
            self.compact_fills.taint_overlapping(world, tx0, ty0, tx1, ty1);
        }
    }

    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba) {
        self.enclosing_borders.clear();
        self.compact_fills.clear();
        let world = self.world_rect(rect, 0.0, 0.0);
        paint_backdrop_cells(self.grid, self.metrics, self.effective_opacity, self.active_clip(), world, color);
    }
}
