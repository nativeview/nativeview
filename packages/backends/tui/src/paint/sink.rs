//! Zero-allocation cell-grid [`ReplaySink`] implementation over [`CompositorScene`].
//!
//! Translates every core [`LocalPaintOp`], clip scope, opacity layer, affine translation,
//! scrollbar thumb, and modal backdrop into terminal cells inside a [`CellGrid`], sharing
//! [`crate::text::for_each_cell_line`] with [`crate::text::CellTextMeasurer`].

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_compositor::{CompositorScene, LocalPaintOp, ReplaySink};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::transform::affine_concat;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, TermColor};
use crate::table_system::{TuiPainter, TuiTableRegistry};
use crate::units::{CellMetrics, CellRect};

use super::border::{stroke_box_border_styled, BorderGlyphs};
use super::helpers::{first_fill_color, paint_backdrop_cells};
use super::text::{paint_paragraph, paint_plain_text};

const STACK_CAP: usize = 64;

type BorderEntry = Option<(LayoutRect, (i32, i32, i32, i32))>;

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
    transform_stack: [[f32; 6]; STACK_CAP],
    transform_len: usize,
    transform_overflow: usize,
    cur_transform: [f32; 6],
    clip_stack: [CellRect; STACK_CAP],
    clip_len: usize,
    clip_overflow: usize,
    /// Clip-scoped 4-sided box border records indexed parallel to `clip_stack`, cleared on
    /// `pop_clip` so nested containers never leak border insets into unrelated siblings.
    border_stack: [BorderEntry; STACK_CAP],
    last_caret: Option<(u16, u16)>,
    plugins: Option<(&'a NodeStore, &'a TuiTableRegistry, Option<NodeId>)>,
}

impl<'a> CellReplaySink<'a> {
    /// Creates a new cell replay sink targeting `grid` with `metrics` and `mode_2027`.
    pub fn new(grid: &'a mut CellGrid, metrics: CellMetrics, mode_2027: bool) -> Self {
        Self::new_inner(grid, metrics, mode_2027, None)
    }

    /// Creates a new cell replay sink with plugin dispatch over `store` and `registry`.
    pub fn with_plugins(
        grid: &'a mut CellGrid,
        metrics: CellMetrics,
        mode_2027: bool,
        store: &'a NodeStore,
        registry: &'a TuiTableRegistry,
        focused_node: Option<NodeId>,
    ) -> Self {
        Self::new_inner(grid, metrics, mode_2027, Some((store, registry, focused_node)))
    }

    fn new_inner(
        grid: &'a mut CellGrid,
        metrics: CellMetrics,
        mode_2027: bool,
        plugins: Option<(&'a NodeStore, &'a TuiTableRegistry, Option<NodeId>)>,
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
            transform_stack: [[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]; STACK_CAP],
            transform_len: 0,
            transform_overflow: 0,
            cur_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip_stack,
            clip_len: 1,
            clip_overflow: 0,
            border_stack: [None; STACK_CAP],
            last_caret: None,
            plugins,
        }
    }

    /// Returns the last caret cell position painted via [`LocalPaintOp::FillSnappedRect`], if any.
    #[inline]
    pub const fn last_caret(&self) -> Option<(u16, u16)> {
        self.last_caret
    }

    #[inline]
    fn active_clip(&self) -> CellRect {
        self.clip_stack[self.clip_len.saturating_sub(1)]
    }

    #[inline]
    fn active_border(&self) -> BorderEntry {
        self.border_stack[self.clip_len.saturating_sub(1)]
    }

    #[inline]
    fn world_rect(&self, local_rect: LayoutRect, wx: f32, wy: f32) -> LayoutRect {
        let rx = wx + local_rect.x;
        let ry = wy + local_rect.y;
        let [a, b, c, d, tx, ty] = self.cur_transform;
        let x0 = a * rx + c * ry + tx;
        let y0 = b * rx + d * ry + ty;
        let x1 = a * (rx + local_rect.width) + c * (ry + local_rect.height) + tx;
        let y1 = b * (rx + local_rect.width) + d * (ry + local_rect.height) + ty;
        LayoutRect {
            x: x0.min(x1),
            y: y0.min(y1),
            width: (x1 - x0).abs(),
            height: (y1 - y0).abs(),
        }
    }

    fn fill_world_rect(&mut self, rect: LayoutRect, color: ColorRgba) {
        let effective = apply_opacity(color, self.effective_opacity);
        if effective.a == 0 {
            return;
        }
        let (x0, y0, x1, y1) = self.metrics.snap_rect_signed(rect);
        let clip = self.active_clip();
        if clip.is_empty() {
            return;
        }
        let sx = x0.max(i32::from(clip.x));
        let ex = x1.min(i32::from(clip.right()));
        let sy = y0.max(i32::from(clip.y));
        let ey = y1.min(i32::from(clip.bottom()));
        if sx >= ex || sy >= ey {
            return;
        }

        for cy in sy..ey {
            let uy = cy as u16;
            for cx in sx..ex {
                let ux = cx as u16;
                let bg_rgba = self.grid.cell_bg_rgba(ux, uy);
                let blended = blend_over(effective, bg_rgba);
                self.grid.fill_cell_bg(ux, uy, TermColor::from_rgba(blended));
            }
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
    ) {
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
            self.metrics.snap_rect_signed(rect)
        };
        let glyphs = BorderGlyphs::for_style(radius, stroke_width, is_outline);
        let attrs = if is_outline {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };
        let is_hairline = !is_outline && rect.height < self.metrics.cell_height * 0.5;
        let content_row =
            ((rect.y + rect.height * 0.5) / self.metrics.cell_height - 0.5).round() as i32;
        stroke_box_border_styled(
            self.grid,
            x0,
            y0,
            x1,
            y1,
            self.active_clip(),
            glyphs,
            effective,
            attrs,
            Some(content_row),
            is_hairline,
            is_outline,
        );
        if !is_outline && x1 - x0 >= 3 && y1 - y0 >= 3 && self.clip_overflow == 0 {
            let depth = self.clip_len.saturating_sub(1);
            self.border_stack[depth] = Some((rect, (x0, y0, x1, y1)));
        }
    }

    /// Snaps a clip rect, insetting by 1 cell when it matches the owning 4-sided box border at
    /// the current clip depth so scrolled/clipped children never overwrite the border frame.
    fn snap_clip_rect(&self, world: LayoutRect) -> CellRect {
        let mut snapped = self.metrics.snap_rect(world);
        if let Some((b_world, (bx0, by0, bx1, by1))) = self.active_border() {
            let tol = 2.0;
            // Exact owning-box match: all 4 edges lie on or inset within 2pt of the border box.
            let owns_box = (world.x - b_world.x).abs() <= tol
                && (world.y - b_world.y).abs() <= tol
                && ((world.x + world.width) - (b_world.x + b_world.width)).abs() <= tol
                && ((world.y + world.height) - (b_world.y + b_world.height)).abs() <= tol;
            if owns_box {
                let ix0 = (bx0 + 1).max(0) as u16;
                let iy0 = (by0 + 1).max(0) as u16;
                let ix1 = (bx1 - 1).max(0) as u16;
                let iy1 = (by1 - 1).max(0) as u16;
                let inner =
                    CellRect::new(ix0, iy0, ix1.saturating_sub(ix0), iy1.saturating_sub(iy0));
                snapped = snapped.intersect(inner);
            }
        }
        snapped
    }

    fn push_clip_world(&mut self, world: LayoutRect) {
        let snapped = self.snap_clip_rect(world);
        let next = self.active_clip().intersect(snapped);
        if self.clip_len < STACK_CAP {
            self.clip_stack[self.clip_len] = next;
            self.border_stack[self.clip_len] = None;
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

    fn push_clip(&mut self, rect: LayoutRect, _radius: f32) {
        let world = self.world_rect(rect, 0.0, 0.0);
        self.push_clip_world(world);
    }

    fn pop_clip(&mut self) {
        if self.clip_overflow > 0 {
            self.clip_overflow -= 1;
        } else if self.clip_len > 1 {
            self.clip_len -= 1;
            self.border_stack[self.clip_len] = None;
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
            LocalPaintOp::FillRoundedRect {
                local_rect, color, ..
            }
            | LocalPaintOp::FillShape {
                local_rect, color, ..
            } => {
                let world = self.world_rect(local_rect, wx, wy);
                self.fill_world_rect(world, color);
            }
            LocalPaintOp::FillRoundedRectGradient {
                local_rect,
                gradient_idx,
                ..
            }
            | LocalPaintOp::FillShapeGradient {
                local_rect,
                gradient_idx,
                ..
            } => {
                if let Some(color) = scene
                    .arenas()
                    .gradient(gradient_idx)
                    .and_then(first_fill_color)
                {
                    let world = self.world_rect(local_rect, wx, wy);
                    self.fill_world_rect(world, color);
                }
            }
            LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: stroke_w,
                color,
                ..
            } => {
                // Borders always match the node's `(0, 0, width, height)` box; outlines (both
                // outset `outline_offset >= 0` and inset `outline_offset < 0`) differ from it.
                let is_outline = local_rect.x.abs() > 0.05
                    || local_rect.y.abs() > 0.05
                    || (local_rect.width - width).abs() > 0.05
                    || (local_rect.height - height).abs() > 0.05;
                let world = self.world_rect(local_rect, wx, wy);
                let node_world = self.world_rect(
                    LayoutRect {
                        x: 0.0,
                        y: 0.0,
                        width,
                        height,
                    },
                    wx,
                    wy,
                );
                self.stroke_world_rect(world, node_world, radius, stroke_w, color, is_outline);
            }
            LocalPaintOp::StrokeShape {
                local_rect,
                width: stroke_w,
                inset_px,
                color,
                ..
            } => {
                let is_outline = inset_px.abs() > 0.05;
                let world = self.world_rect(local_rect, wx, wy);
                let node_world = self.world_rect(
                    LayoutRect {
                        x: 0.0,
                        y: 0.0,
                        width,
                        height,
                    },
                    wx,
                    wy,
                );
                self.stroke_world_rect(world, node_world, 0.0, stroke_w, color, is_outline);
            }
            LocalPaintOp::FillSnappedRect {
                local_rect, color, ..
            } => {
                let effective = apply_opacity(color, self.effective_opacity);
                let world = self.world_rect(local_rect, wx, wy);
                let (x0, y0, _x1, _y1) = self.metrics.snap_rect_signed(world);
                let clip = self.active_clip();
                if x0 >= i32::from(clip.x)
                    && x0 < i32::from(clip.right())
                    && y0 >= i32::from(clip.y)
                    && y0 < i32::from(clip.bottom())
                {
                    let mut ux = x0 as u16;
                    let uy = y0 as u16;
                    if self.grid.get(ux, uy).is_some_and(|c| c.is_continuation()) && ux > clip.x {
                        ux -= 1;
                    }
                    self.last_caret = Some((ux, uy));
                    let bg_rgba = self.grid.cell_bg_rgba(ux, uy);
                    let blended = blend_over(effective, bg_rgba);
                    if let Some(cell) = self.grid.get_mut(ux, uy) {
                        cell.attrs = cell.attrs.union(CellAttrs::REVERSE);
                        if effective.a > 0 {
                            cell.fg = TermColor::from_rgba(blended);
                        }
                    }
                }
            }
            LocalPaintOp::PushLocalClip { local_rect, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                self.push_clip_world(world);
            }
            LocalPaintOp::PopLocalClip => {
                self.pop_clip();
            }
            LocalPaintOp::DrawText {
                local_rect,
                str_off,
                str_len,
                font_weight,
                text_align,
                color,
                ..
            } => {
                let text = scene.arenas().str_slice(str_off, str_len);
                let world = self.world_rect(local_rect, wx, wy);
                let clip = self.active_clip();
                paint_plain_text(
                    self.grid,
                    self.metrics,
                    self.mode_2027,
                    self.effective_opacity,
                    clip,
                    text,
                    world,
                    font_weight,
                    text_align,
                    color,
                );
            }
            LocalPaintOp::DrawParagraph {
                local_rect,
                para_slot,
                ..
            } => {
                if let Some(para) = scene.arenas().paragraphs.get(para_slot as usize) {
                    let world = self.world_rect(local_rect, wx, wy);
                    let clip = self.active_clip();
                    paint_paragraph(
                        self.grid,
                        self.metrics,
                        self.mode_2027,
                        self.effective_opacity,
                        clip,
                        para,
                        world,
                    );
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
                let Some((store, registry, focused_node)) = self.plugins else {
                    return;
                };
                let mask = registry.active_phase_mask(store, node_id, phase);
                if mask == 0 {
                    return;
                }
                let world = self.world_rect(local_rect, wx, wy);
                let bounds = self.metrics.snap_rect(world);
                let clip = self.active_clip();
                if bounds.is_empty() || clip.is_empty() || clip.intersect(bounds).is_empty() {
                    return;
                }
                let inherited = ColorRgba::from_u32(inherited_text_color.to_word());
                let is_focused = focused_node == Some(node_id);
                let metrics = self.metrics;
                let mode_2027 = self.mode_2027;
                let opacity = self.effective_opacity;
                let grid = &mut *self.grid;
                let mut caret = None;
                registry.for_each_in_mask(mask, |sys| {
                    let mut painter = TuiPainter::new(
                        grid,
                        bounds,
                        clip,
                        metrics,
                        mode_2027,
                        opacity,
                        inherited,
                        is_dark_color_scheme,
                        is_focused,
                    );
                    let _ = sys.paint(store, node_id, &mut painter);
                    if let Some(pos) = painter.caret() {
                        caret = Some(pos);
                    }
                });
                if let Some(pos) = caret {
                    self.last_caret = Some(pos);
                }
            }
            LocalPaintOp::DrawShadow { .. } | LocalPaintOp::DrawShapeShadow { .. } => {}
        }
    }

    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, _radius: f32, color: ColorRgba) {
        let effective = apply_opacity(color, self.effective_opacity);
        if effective.a == 0 {
            return;
        }
        let clip = self.active_clip();
        if clip.is_empty() {
            return;
        }
        let world = self.world_rect(rect, 0.0, 0.0);
        let (x0, y0, x1, y1) = self.metrics.snap_rect_signed(world);
        let eff_x1 = if x1 <= x0 { x0 + 1 } else { x1 };
        let eff_y1 = if y1 <= y0 { y0 + 1 } else { y1 };
        let vertical = world.height >= world.width;
        let mut sx = x0.max(i32::from(clip.x));
        let mut ex = eff_x1.min(i32::from(clip.right()));
        let mut sy = y0.max(i32::from(clip.y));
        let mut ey = eff_y1.min(i32::from(clip.bottom()));
        if let Some((b_world, (bx0, by0, bx1, by1))) = self.active_border() {
            let tol = 4.0;
            let inside_border = world.x >= b_world.x - tol
                && world.y >= b_world.y - tol
                && world.x + world.width <= b_world.x + b_world.width + tol
                && world.y + world.height <= b_world.y + b_world.height + tol;
            if inside_border {
                if vertical && bx1 - bx0 >= 4 && sx >= bx1 - 1 {
                    sx = (bx1 - 2).max(i32::from(clip.x));
                    ex = (sx + 1).min(i32::from(clip.right()));
                    let inner_top = (by0 + 1).max(i32::from(clip.y));
                    let inner_bot = (by1 - 1).min(i32::from(clip.bottom()));
                    sy = sy.max(inner_top);
                    ey = ey.min(inner_bot);
                    if sy >= ey && inner_bot > inner_top {
                        sy = inner_bot - 1;
                        ey = inner_bot;
                    }
                } else if !vertical && by1 - by0 >= 4 && sy >= by1 - 1 {
                    sy = (by1 - 2).max(i32::from(clip.y));
                    ey = (sy + 1).min(i32::from(clip.bottom()));
                    let inner_left = (bx0 + 1).max(i32::from(clip.x));
                    let inner_right = (bx1 - 1).min(i32::from(clip.right()));
                    sx = sx.max(inner_left);
                    ex = ex.min(inner_right);
                    if sx >= ex && inner_right > inner_left {
                        sx = inner_right - 1;
                        ex = inner_right;
                    }
                }
            }
        }
        if sx >= ex || sy >= ey {
            return;
        }
        let glyph = if vertical { '┃' } else { '━' };

        for cy in sy..ey {
            let uy = cy as u16;
            for cx in sx..ex {
                let ux = cx as u16;
                let existing_bg = self.grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
                let bg_rgba = self.grid.cell_bg_rgba(ux, uy);
                let fg_rgba = blend_over(effective, bg_rgba);
                self.grid.set_char(
                    ux,
                    uy,
                    glyph,
                    TermColor::from_rgba(fg_rgba),
                    existing_bg,
                    CellAttrs::NONE,
                );
            }
        }
    }

    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba) {
        let world = self.world_rect(rect, 0.0, 0.0);
        let clip = self.active_clip();
        paint_backdrop_cells(
            self.grid,
            self.metrics,
            self.effective_opacity,
            clip,
            world,
            color,
        );
    }
}
