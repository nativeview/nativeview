//! Zero-allocation cell-grid [`ReplaySink`] implementation over [`CompositorScene`].
//!
//! Translates every core [`LocalPaintOp`], clip scope, opacity layer, affine translation,
//! scrollbar thumb, and modal backdrop into terminal cells inside a [`CellGrid`], sharing
//! [`crate::text::for_each_cell_line`] with [`crate::text::CellTextMeasurer`].

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_compositor::{CompositorScene, LocalPaintOp, ReplaySink, SceneParagraph};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;
use nativeview_tables::tables::TextAlign;
use nativeview_tables::transform::affine_concat;
use unicode_segmentation::UnicodeSegmentation;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, TermColor};
use crate::table_system::{TuiPainter, TuiTableRegistry};
use crate::text::{for_each_cell_line, grapheme_width, WrapOptions};
use crate::units::{CellMetrics, CellRect};

use super::border::{stroke_box_border_compact, BorderGlyphs};
use super::helpers::{
    align_offset, attrs_from_run, find_run_for_byte, first_fill_color, is_run_focused,
};

const STACK_CAP: usize = 64;

/// Cell-grid [`ReplaySink`] painting a retained [`CompositorScene`] into a [`CellGrid`] with zero
/// heap allocations.
pub struct CellReplaySink<'a> {
    grid: &'a mut CellGrid,
    metrics: CellMetrics,
    mode_2027: bool,
    opacity_stack: [f32; STACK_CAP],
    opacity_len: usize,
    effective_opacity: f32,
    transform_stack: [[f32; 6]; STACK_CAP],
    transform_len: usize,
    cur_transform: [f32; 6],
    clip_stack: [CellRect; STACK_CAP],
    clip_len: usize,
    last_caret: Option<(u16, u16)>,
    /// Most recently painted non-outline 4-sided box border `(world_rect, (x0, y0, x1, y1))`,
    /// used so inner overflow clips and overlay scrollbars stay cleanly inside the 1-cell border.
    last_border: Option<(LayoutRect, (i32, i32, i32, i32))>,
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
            effective_opacity: 1.0,
            transform_stack: [[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]; STACK_CAP],
            transform_len: 0,
            cur_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip_stack,
            clip_len: 1,
            last_caret: None,
            last_border: None,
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
        let (x0, y0, x1, y1) = self.metrics.snap_rect_signed(rect);
        let glyphs = BorderGlyphs::for_style(radius, stroke_width, is_outline);
        let attrs = if is_outline {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };
        let is_hairline = !is_outline && rect.height < self.metrics.cell_height * 0.5;
        let content_row =
            ((rect.y + rect.height * 0.5) / self.metrics.cell_height - 0.5).round() as i32;
        stroke_box_border_compact(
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
        );
        if !is_outline && x1 - x0 >= 3 && y1 - y0 >= 3 {
            self.last_border = Some((rect, (x0, y0, x1, y1)));
        }
    }

    /// Snaps a clip rect, insetting by 1 cell on any edge where it coincides with a recently
    /// painted 4-sided box border so scrolled/clipped children never overwrite the border frame.
    fn snap_clip_rect(&self, world: LayoutRect) -> CellRect {
        let mut snapped = self.metrics.snap_rect(world);
        if let Some((b_world, (bx0, by0, bx1, by1))) = self.last_border {
            let tol = 2.0;
            let same_box = (world.x - b_world.x).abs() <= tol
                || (world.y - b_world.y).abs() <= tol
                || ((world.x + world.width) - (b_world.x + b_world.width)).abs() <= tol
                || ((world.y + world.height) - (b_world.y + b_world.height)).abs() <= tol;
            let inside = world.x >= b_world.x - tol
                && world.y >= b_world.y - tol
                && world.x + world.width <= b_world.x + b_world.width + tol
                && world.y + world.height <= b_world.y + b_world.height + tol;
            if same_box && inside {
                let ix0 = (bx0 + 1).max(0) as u16;
                let iy0 = (by0 + 1).max(0) as u16;
                let ix1 = (bx1 - 1).max(0) as u16;
                let iy1 = (by1 - 1).max(0) as u16;
                let inner = CellRect::new(ix0, iy0, ix1.saturating_sub(ix0), iy1.saturating_sub(iy0));
                snapped = snapped.intersect(inner);
            }
        }
        snapped
    }

    fn paint_plain_text(
        &mut self,
        text: &str,
        world: LayoutRect,
        font_weight: u16,
        text_align: TextAlign,
        color: ColorRgba,
    ) {
        if text.is_empty() {
            return;
        }
        let effective = apply_opacity(color, self.effective_opacity);
        if effective.a == 0 {
            return;
        }
        let clip = self.active_clip();
        if clip.is_empty() {
            return;
        }

        let (x0, y0, x1, y1) = self.metrics.snap_rect_signed(world);
        let box_cols = (x1 - x0).max(0) as usize;
        let max_cols = if box_cols > 0 { Some(box_cols) } else { None };
        let attrs = if font_weight >= 600 {
            CellAttrs::BOLD
        } else {
            CellAttrs::NONE
        };

        let opts = WrapOptions {
            max_cols,
            max_lines: 0,
            wrap: true,
            break_all: false,
            break_word: true,
            mode_2027: self.mode_2027,
        };

        let mut row_idx = 0i32;
        for_each_cell_line(text, opts, |line| {
            let cy = y0 + row_idx;
            row_idx += 1;
            if cy < i32::from(clip.y) || cy >= i32::from(clip.bottom()) || cy >= y1 {
                return;
            }
            let align_shift = align_offset(text_align, box_cols, line.cols) as i32;
            let mut cx = x0 + align_shift;
            let uy = cy as u16;

            for g in line.text.graphemes(true) {
                let w = grapheme_width(g, self.mode_2027);
                if w == 0 {
                    continue;
                }
                if cx >= i32::from(clip.x) && cx < i32::from(clip.right()) {
                    let ux = cx as u16;
                    let existing_bg = self.grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
                    let bg_rgba = self.grid.cell_bg_rgba(ux, uy);
                    let fg_rgba = blend_over(effective, bg_rgba);
                    self.grid.set_grapheme(
                        ux,
                        uy,
                        g,
                        w,
                        TermColor::from_rgba(fg_rgba),
                        existing_bg,
                        attrs,
                        0,
                    );
                }
                cx += i32::from(w);
            }
        });
    }

    fn paint_paragraph(&mut self, para: &SceneParagraph, world: LayoutRect) {
        if para.text.is_empty() {
            return;
        }
        let clip = self.active_clip();
        if clip.is_empty() {
            return;
        }
        let (x0, y0, x1, y1) = self.metrics.snap_rect_signed(world);
        let box_cols = (x1 - x0).max(0) as usize;
        let max_cols = if box_cols > 0 { Some(box_cols) } else { None };
        let view = para.as_view();
        let opts = WrapOptions::from_paragraph(&view, max_cols, self.mode_2027);
        let text_align = TextAlign::from_word(u32::from(para.span.text_align));

        let mut row_idx = 0i32;
        for_each_cell_line(&para.text, opts, |line| {
            let cy = y0 + row_idx;
            row_idx += 1;
            if cy < i32::from(clip.y) || cy >= i32::from(clip.bottom()) || cy >= y1 {
                return;
            }
            let align_shift = align_offset(text_align, box_cols, line.cols) as i32;
            let mut cx = x0 + align_shift;
            let uy = cy as u16;

            for (gi, g) in line.text.grapheme_indices(true) {
                let w = grapheme_width(g, self.mode_2027);
                if w == 0 {
                    continue;
                }
                let byte = line.byte_start + gi;
                if cx >= i32::from(clip.x) && cx < i32::from(clip.right()) {
                    let (run_idx, run) = find_run_for_byte(&para.runs, byte);
                    let ux = cx as u16;
                    let existing_bg = self.grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
                    let bg_rgba = self.grid.cell_bg_rgba(ux, uy);

                    let (fg_color, bg_color, mut attrs) = if let Some(r) = run {
                        let r_bg = ColorRgba::from_u32(r.background);
                        let eff_bg = apply_opacity(r_bg, self.effective_opacity);
                        let (cell_bg_term, cell_bg_rgba) = if eff_bg.a > 0 {
                            let blended_bg = blend_over(eff_bg, bg_rgba);
                            (TermColor::from_rgba(blended_bg), blended_bg)
                        } else {
                            (existing_bg, bg_rgba)
                        };
                        let r_fg = apply_opacity(ColorRgba::from_u32(r.color), self.effective_opacity);
                        let fg_blended = blend_over(r_fg, cell_bg_rgba);
                        (
                            TermColor::from_rgba(fg_blended),
                            cell_bg_term,
                            attrs_from_run(r),
                        )
                    } else {
                        (TermColor::Reset, existing_bg, CellAttrs::NONE)
                    };

                    if let Some(ri) = run_idx
                        && is_run_focused(para, ri)
                    {
                        attrs = attrs.union(CellAttrs::REVERSE);
                    }

                    self.grid
                        .set_grapheme(ux, uy, g, w, fg_color, bg_color, attrs, 0);
                }
                cx += i32::from(w);
            }
        });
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
        }
        self.effective_opacity *= clamped;
    }

    fn pop_opacity(&mut self) {
        if self.opacity_len > 0 {
            self.opacity_len -= 1;
            self.effective_opacity = self.opacity_stack[self.opacity_len];
        }
    }

    fn push_transform(&mut self, matrix: [f32; 6]) {
        if self.transform_len < STACK_CAP {
            self.transform_stack[self.transform_len] = self.cur_transform;
            self.transform_len += 1;
        }
        self.cur_transform = affine_concat(&self.cur_transform, &matrix);
    }

    fn pop_transform(&mut self) {
        if self.transform_len > 0 {
            self.transform_len -= 1;
            self.cur_transform = self.transform_stack[self.transform_len];
        }
    }

    fn push_clip(&mut self, rect: LayoutRect, _radius: f32) {
        let world = self.world_rect(rect, 0.0, 0.0);
        let snapped = self.snap_clip_rect(world);
        let next = self.active_clip().intersect(snapped);
        if self.clip_len < STACK_CAP {
            self.clip_stack[self.clip_len] = next;
            self.clip_len += 1;
        }
    }

    fn pop_clip(&mut self) {
        if self.clip_len > 1 {
            self.clip_len -= 1;
        }
    }

    fn paint_local_op(
        &mut self,
        scene: &CompositorScene,
        op: LocalPaintOp,
        wx: f32,
        wy: f32,
        _width: f32,
        _height: f32,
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
                // Outset focus rings emitted by `compositor::emit::push_outline_op` have negative
                // local_rect x/y (outset outside the node's border box).
                let is_outline = local_rect.x < -0.5 || local_rect.y < -0.5;
                let world = self.world_rect(local_rect, wx, wy);
                self.stroke_world_rect(world, radius, stroke_w, color, is_outline);
            }
            LocalPaintOp::StrokeShape {
                local_rect,
                width: stroke_w,
                inset_px,
                color,
                ..
            } => {
                let is_outline = inset_px < 0.0;
                let world = self.world_rect(local_rect, wx, wy);
                self.stroke_world_rect(world, 0.0, stroke_w, color, is_outline);
            }
            LocalPaintOp::FillSnappedRect {
                local_rect, color, ..
            } => {
                let world = self.world_rect(local_rect, wx, wy);
                let snapped = self.metrics.snap_rect(world);
                let clip = self.active_clip();
                if clip.contains(snapped.x, snapped.y) {
                    self.last_caret = Some((snapped.x, snapped.y));
                    if let Some(cell) = self.grid.get_mut(snapped.x, snapped.y) {
                        cell.attrs = cell.attrs.union(CellAttrs::REVERSE);
                        if color.a > 0 {
                            cell.fg = TermColor::from_rgba(color);
                        }
                    }
                }
            }
            LocalPaintOp::PushLocalClip { local_rect, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                let snapped = self.snap_clip_rect(world);
                let next = self.active_clip().intersect(snapped);
                if self.clip_len < STACK_CAP {
                    self.clip_stack[self.clip_len] = next;
                    self.clip_len += 1;
                }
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
                self.paint_plain_text(text, world, font_weight, text_align, color);
            }
            LocalPaintOp::DrawParagraph {
                local_rect,
                para_slot,
                ..
            } => {
                if let Some(para) = scene.arenas().paragraphs.get(para_slot as usize) {
                    let world = self.world_rect(local_rect, wx, wy);
                    self.paint_paragraph(para, world);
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
        let (x0, y0, x1, y1) = self.metrics.snap_rect_signed(rect);
        let eff_x1 = if x1 <= x0 { x0 + 1 } else { x1 };
        let eff_y1 = if y1 <= y0 { y0 + 1 } else { y1 };
        let vertical = rect.height >= rect.width;
        let mut sx = x0.max(i32::from(clip.x));
        let mut ex = eff_x1.min(i32::from(clip.right()));
        let mut sy = y0.max(i32::from(clip.y));
        let mut ey = eff_y1.min(i32::from(clip.bottom()));
        if let Some((_, (bx0, by0, bx1, by1))) = self.last_border {
            if vertical && bx1 - bx0 >= 4 && sx == bx1 - 1 {
                sx = (bx1 - 2).max(i32::from(clip.x));
                ex = (sx + 1).min(i32::from(clip.right()));
                sy = sy.max(by0 + 1);
                ey = ey.min(by1 - 1);
            } else if !vertical && by1 - by0 >= 4 && sy == by1 - 1 {
                sy = (by1 - 2).max(i32::from(clip.y));
                ey = (sy + 1).min(i32::from(clip.bottom()));
                sx = sx.max(bx0 + 1);
                ex = ex.min(bx1 - 1);
            }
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
        let effective = apply_opacity(color, self.effective_opacity);
        if effective.a == 0 {
            return;
        }
        let clip = self.active_clip();
        if clip.is_empty() {
            return;
        }
        let (x0, y0, x1, y1) = self.metrics.snap_rect_signed(rect);
        let sx = x0.max(i32::from(clip.x));
        let ex = x1.min(i32::from(clip.right()));
        let sy = y0.max(i32::from(clip.y));
        let ey = y1.min(i32::from(clip.bottom()));

        for cy in sy..ey {
            let uy = cy as u16;
            for cx in sx..ex {
                let ux = cx as u16;
                let bg_rgba = self.grid.cell_bg_rgba(ux, uy);
                let blended = blend_over(effective, bg_rgba);
                if let Some(cell) = self.grid.get_mut(ux, uy) {
                    cell.bg = TermColor::from_rgba(blended);
                    cell.attrs = cell.attrs.union(CellAttrs::DIM);
                }
            }
        }
    }
}


