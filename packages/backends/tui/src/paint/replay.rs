//! [`ReplaySink`] implementation for [`super::CellReplaySink`].

use nativeview_abi::ColorRgba;
use nativeview_compositor::{CompositorScene, LocalPaintOp, ReplaySink};
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BlendMode, BorderStyle, MaskImage};
use nativeview_tables::transform::affine_concat;

use super::helpers::{
    first_fill_color, paint_backdrop_cells, paint_plugin_op, paint_scrollbar_thumb_cells,
    paint_snapped_caret,
};
use super::sink::{CellReplaySink, STACK_CAP};
use super::text::{paint_paragraph, paint_plain_text_snapped};

impl ReplaySink for CellReplaySink<'_> {
    fn push_opacity(&mut self, alpha: f32) {
        let clamped = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 1.0 };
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

    fn push_blend_mode(&mut self, mode: BlendMode) {
        self.effects.push_blend_mode(mode);
    }

    fn pop_blend_mode(&mut self) {
        self.effects.pop_blend_mode();
    }

    fn push_mask_layer(&mut self, rect: LayoutRect, mask: &MaskImage) {
        let world = self.world_rect(rect, 0.0, 0.0);
        self.effects.push_mask_layer(world, mask);
    }

    fn pop_mask_layer(&mut self) {
        self.effects.pop_mask_layer();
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
                self.stroke_world_rect((world, node_world), radius, stroke_w, color, is_outline, border_style);
            }
            LocalPaintOp::StrokeShape { local_rect, width: stroke_w, inset_px, color, border_style, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                let node_world = self.world_rect(LayoutRect { x: 0.0, y: 0.0, width, height }, wx, wy);
                self.stroke_world_rect((world, node_world), 0.0, stroke_w, color, inset_px.abs() > 0.05, border_style);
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
                    let rw = LayoutRect {
                        x: nw.x - ext,
                        y: nw.y - ext,
                        width: nw.width + 2.0 * ext,
                        height: nw.height + 2.0 * ext,
                    };
                    self.stroke_world_rect((rw, nw), radius, ring.width, ColorRgba::from(ring.color), !ring.inset, BorderStyle::Solid);
                }
            }
            LocalPaintOp::FillSnappedRect { local_rect, color, .. } => {
                let world = self.world_rect(local_rect, wx, wy);
                if let Some((pos, caret_color)) = paint_snapped_caret(
                    self.grid, self.metrics, self.effective_opacity, self.active_clip(), world, color,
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
            LocalPaintOp::PopLocalClip => self.pop_clip(),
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
                node_id, local_rect, inherited_text_color, phase, is_dark_color_scheme, ..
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
