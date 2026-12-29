//! Zero-allocation cell-grid [`ReplaySink`] implementation over [`CompositorScene`].
//!
//! Translates every core [`LocalPaintOp`], clip scope, opacity layer, affine translation,
//! scrollbar thumb, and modal backdrop into terminal cells inside a [`CellGrid`], sharing
//! [`crate::text::for_each_cell_line`] with [`crate::text::CellTextMeasurer`].

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_store::NodeStore;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::apply_opacity;
use crate::raster::PixelPresenter;
use crate::table_system::TuiTableRegistry;
use crate::units::{CellMetrics, CellRect};

use super::border::{stroke_box_border_styled, BorderGlyphs};
use super::compact::CompactFillTracker;
use super::enclosing::{compact_content_row, paint_thin_bar_or_dot, EnclosingBorders};
use super::helpers::{clamp_rounded_clip, fill_cell_rect, snap_clip_rect, transform_world_rect};
use super::mask::TuiEffectStack;
use super::text::nudge_clipped_text_rows;

pub(super) const STACK_CAP: usize = 64;

type BorderEntry = Option<(LayoutRect, (i32, i32, i32, i32))>;
type PluginCtx<'a> = (
    &'a NodeStore,
    &'a TuiTableRegistry,
    Option<NodeId>,
    &'a InteractionTracker,
);

/// Cell-grid [`ReplaySink`](nativeview_compositor::ReplaySink) painting a retained
/// [`CompositorScene`](nativeview_compositor::CompositorScene) into a [`CellGrid`] with zero
/// heap allocations.
pub struct CellReplaySink<'a> {
    pub(super) grid: &'a mut CellGrid,
    pub(super) metrics: CellMetrics,
    pub(super) mode_2027: bool,
    pub(super) opacity_stack: [f32; STACK_CAP],
    pub(super) opacity_len: usize,
    pub(super) opacity_overflow: usize,
    pub(super) effective_opacity: f32,
    pub(super) effects: TuiEffectStack,
    pub(super) transform_stack: [[f32; 6]; STACK_CAP],
    pub(super) transform_len: usize,
    pub(super) transform_overflow: usize,
    pub(super) cur_transform: [f32; 6],
    pub(super) clip_stack: [CellRect; STACK_CAP],
    /// Uninflated top world Y for clips whose top edge was inset 1 cell to protect a border row.
    pub(super) border_inset_top_stack: [Option<f32>; STACK_CAP],
    /// Optional rounded-rect world clip `(world_rect, radius)` parallel to `clip_stack`.
    pub(super) rounded_clip_stack: [Option<(LayoutRect, f32)>; STACK_CAP],
    pub(super) rounded_clip_count: usize,
    pub(super) clip_len: usize,
    pub(super) clip_overflow: usize,
    /// Clip-scoped 4-sided box border records cleared on `pop_clip` and `paint_backdrop`.
    pub(super) enclosing_borders: EnclosingBorders,
    pub(super) compact_fills: CompactFillTracker,
    pub(super) last_caret: Option<(u16, u16)>,
    pub(super) last_caret_color: Option<ColorRgba>,
    pub(super) plugins: Option<PluginCtx<'a>>,
    pub(super) presenter: Option<&'a mut PixelPresenter>,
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
    pub(super) fn active_clip(&self) -> CellRect {
        self.clip_stack[self.clip_len.saturating_sub(1)]
    }

    #[inline]
    fn active_border_inset_top(&self) -> Option<f32> {
        self.border_inset_top_stack[self.clip_len.saturating_sub(1)]
    }

    #[inline]
    pub(super) fn active_border(&self) -> BorderEntry {
        (self.clip_overflow == 0)
            .then(|| self.enclosing_borders.active_at_clip(self.clip_len))
            .flatten()
    }

    #[inline]
    pub(super) fn world_rect(&self, local_rect: LayoutRect, wx: f32, wy: f32) -> LayoutRect {
        transform_world_rect(self.cur_transform, local_rect, wx, wy)
    }

    #[inline]
    pub(super) fn clamp_text_clip(&self, world: LayoutRect) -> ((i32, i32, i32, i32), Option<usize>, CellRect) {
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

    pub(super) fn fill_world_rect(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba) {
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

    pub(super) fn stroke_world_rect(
        &mut self,
        (rect, node_world): (LayoutRect, LayoutRect),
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

    pub(super) fn push_clip_world(&mut self, world: LayoutRect, radius: f32) {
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
