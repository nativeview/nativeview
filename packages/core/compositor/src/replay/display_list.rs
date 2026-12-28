//! Flat [`DisplayList`] materialization sink over [`super::CompositorScene`].

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BlendMode, CornerCurve, FadingEdgeExtents, MaskImage};

use super::{replay_scene_into, snap_world_rect, translate_rect, ReplaySink};
use crate::chunks::LocalPaintOp;
use crate::hooks::PluginPaintPhase;
use crate::{CompositorScene, DisplayList, PaintOp};

struct DisplayListSink<'a> {
    ops: &'a mut Vec<PaintOp>,
    scale: f32,
    depth_markers: Vec<usize>,
}

impl ReplaySink for DisplayListSink<'_> {
    fn push_opacity(&mut self, alpha: f32) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::SaveOpacity(alpha));
    }

    fn pop_opacity(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::Restore);
            }
        }
    }

    fn push_blend_mode(&mut self, mode: BlendMode) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushBlendMode(mode));
    }

    fn pop_blend_mode(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopBlendMode);
            }
        }
    }

    fn push_mask_layer(&mut self, rect: LayoutRect, mask: &MaskImage) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushMaskImage { rect, mask: mask.clone() });
    }

    fn pop_mask_layer(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopMaskImage);
            }
        }
    }

    fn push_transform(&mut self, matrix: [f32; 6]) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushTransform { matrix });
    }

    fn push_transform_3d(&mut self, matrix: [f32; 16]) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushTransform3D { matrix });
    }

    fn pop_transform(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopTransform);
            }
        }
    }

    fn push_clip(&mut self, rect: LayoutRect, radius: f32) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushClip { rect, radius });
    }

    fn push_clip_curved(&mut self, rect: LayoutRect, radius: f32, curve: CornerCurve) {
        self.depth_markers.push(self.ops.len());
        if curve == CornerCurve::Continuous && radius > 0.0 {
            self.ops.push(PaintOp::PushContinuousClip { rect, radius });
        } else {
            self.ops.push(PaintOp::PushClip { rect, radius });
        }
    }

    fn pop_clip(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopClip);
            }
        }
    }

    fn push_clip_path(&mut self, rect: LayoutRect, shape: &BoxShape) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushClipPath { rect, shape: shape.clone() });
    }

    fn pop_clip_path(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopClipPath);
            }
        }
    }

    fn push_border_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, border_width: f32) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushBorderShapeClip {
            rect,
            shape: shape.clone(),
            border_width,
        });
    }

    fn pop_border_shape_clip(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopBorderShapeClip);
            }
        }
    }

    fn push_filter(&mut self, stages: &FilterStages) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushFilter(*stages));
    }

    fn pop_filter(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopFilter);
            }
        }
    }

    fn paint_backdrop_filter(
        &mut self,
        rect: LayoutRect,
        radius: f32,
        curve: CornerCurve,
        shape: Option<&BoxShape>,
        stages: &FilterStages,
    ) {
        if stages.is_empty() {
            return;
        }
        self.ops.push(PaintOp::PaintBackdropFilter {
            rect,
            radius,
            curve,
            shape: shape.cloned(),
            stages: *stages,
        });
    }

    fn push_fading_edge(&mut self, rect: LayoutRect, edges: FadingEdgeExtents) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushFadingEdge { rect, edges });
    }

    fn pop_fading_edge(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopFadingEdge);
            }
        }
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
        match op {
            LocalPaintOp::DrawShadow {
                radius,
                offset_x,
                offset_y,
                blur_radius,
                spread_radius,
                color,
                border_width,
                inset,
                corner_curve,
            } => self.ops.push(PaintOp::DrawShadow {
                rect: LayoutRect {
                    x: wx,
                    y: wy,
                    width,
                    height,
                },
                radius,
                offset_x,
                offset_y,
                blur_radius,
                spread_radius,
                color,
                border_width,
                inset,
                corner_curve,
            }),
            LocalPaintOp::FillRoundedRect {
                local_rect,
                radius,
                color,
                corner_curve,
            } => {
                let rect = translate_rect(local_rect, wx, wy);
                if corner_curve == CornerCurve::Continuous && radius > 0.0 {
                    self.ops.push(PaintOp::FillContinuousRoundedRect {
                        rect,
                        radius,
                        color,
                        corner_curve,
                    });
                } else {
                    self.ops.push(PaintOp::FillRoundedRect { rect, radius, color });
                }
            }
            LocalPaintOp::FillSnappedRect {
                local_rect,
                min_local_x,
                max_local_x,
                color,
            } => {
                self.ops.push(PaintOp::FillRoundedRect {
                    rect: snap_world_rect(
                        local_rect,
                        min_local_x,
                        max_local_x,
                        wx,
                        wy,
                        self.scale,
                    ),
                    radius: 0.0,
                    color,
                });
            }
            LocalPaintOp::FillRoundedRectGradient {
                local_rect,
                radius,
                gradient_idx,
                corner_curve,
            } => {
                if let Some(gradient) = scene.arenas.gradient(gradient_idx) {
                    self.ops.push(PaintOp::FillRoundedRectGradient {
                        rect: translate_rect(local_rect, wx, wy),
                        radius,
                        gradient: gradient.clone(),
                        corner_curve,
                    });
                }
            }
            LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: stroke_w,
                color,
                corner_curve,
                border_style,
            } => {
                let rect = translate_rect(local_rect, wx, wy);
                if corner_curve == CornerCurve::Continuous && radius > 0.0 {
                    self.ops.push(PaintOp::StrokeContinuousRoundedRect {
                        rect,
                        radius,
                        width: stroke_w,
                        color,
                        border_style,
                    });
                } else {
                    self.ops.push(PaintOp::StrokeRoundedRect {
                        rect,
                        radius,
                        width: stroke_w,
                        color,
                        border_style,
                    });
                }
            }
            LocalPaintOp::FillShape { local_rect, shape_idx, color } => {
                if let Some(shape) = scene.arenas.shape(shape_idx) {
                    self.ops.push(PaintOp::FillShape {
                        rect: translate_rect(local_rect, wx, wy),
                        shape: shape.clone(),
                        color,
                    });
                }
            }
            LocalPaintOp::FillShapeGradient { local_rect, shape_idx, gradient_idx } => {
                if let (Some(shape), Some(gradient)) = (
                    scene.arenas.shape(shape_idx),
                    scene.arenas.gradient(gradient_idx),
                ) {
                    self.ops.push(PaintOp::FillShapeGradient {
                        rect: translate_rect(local_rect, wx, wy),
                        shape: shape.clone(),
                        gradient: gradient.clone(),
                    });
                }
            }
            LocalPaintOp::StrokeShape {
                local_rect,
                shape_idx,
                width: stroke_w,
                inset_px,
                color,
                border_style,
            } => {
                if let Some(shape) = scene.arenas.shape(shape_idx) {
                    self.ops.push(PaintOp::StrokeShape {
                        rect: translate_rect(local_rect, wx, wy),
                        shape: shape.clone(),
                        width: stroke_w,
                        inset_px,
                        color,
                        border_style,
                    });
                }
            }
            LocalPaintOp::StrokeBoxBorders {
                local_rect,
                radius,
                borders_idx,
                shape_idx,
                corner_curve,
            } => {
                if let Some(borders) = scene.arenas.box_borders(borders_idx) {
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas.shape(shape_idx).cloned())
                        .flatten();
                    self.ops.push(PaintOp::StrokeBoxBorders {
                        rect: translate_rect(local_rect, wx, wy),
                        radius,
                        borders: *borders,
                        shape,
                        corner_curve,
                    });
                }
            }
            LocalPaintOp::DrawFocusRing {
                local_rect,
                radius,
                borders_idx,
                shape_idx,
                corner_curve,
            } => {
                if let Some(borders) = scene.arenas.box_borders(borders_idx)
                    && let Some(ring) = borders.ring
                {
                    let shape = (shape_idx != u32::MAX)
                        .then(|| scene.arenas.shape(shape_idx).cloned())
                        .flatten();
                    self.ops.push(PaintOp::DrawFocusRing {
                        rect: translate_rect(local_rect, wx, wy),
                        radius,
                        ring,
                        shape,
                        corner_curve,
                    });
                }
            }
            LocalPaintOp::DrawShapeShadow {
                shape_idx,
                offset_x,
                offset_y,
                blur_radius,
                spread_radius,
                color,
                border_width,
                inset,
            } => {
                if let Some(shape) = scene.arenas.shape(shape_idx) {
                    self.ops.push(PaintOp::DrawShapeShadow {
                        rect: LayoutRect { x: wx, y: wy, width, height },
                        shape: shape.clone(),
                        offset_x,
                        offset_y,
                        blur_radius,
                        spread_radius,
                        color,
                        border_width,
                        inset,
                    });
                }
            }
            LocalPaintOp::PushLocalClip { local_rect, radius, corner_curve } => {
                let rect = translate_rect(local_rect, wx, wy);
                if corner_curve == CornerCurve::Continuous && radius > 0.0 {
                    self.ops.push(PaintOp::PushContinuousClip { rect, radius });
                } else {
                    self.ops.push(PaintOp::PushClip { rect, radius });
                }
            }
            LocalPaintOp::PopLocalClip => {
                self.ops.push(PaintOp::PopClip);
            }
            LocalPaintOp::DrawText {
                local_rect,
                str_off,
                str_len,
                font_size,
                font_weight,
                text_align,
                color,
            } => self.ops.push(PaintOp::DrawText {
                rect: translate_rect(local_rect, wx, wy),
                text: scene.arenas.str_slice(str_off, str_len).to_owned(),
                font_size,
                font_weight,
                text_align,
                color,
            }),
            LocalPaintOp::DrawParagraph {
                local_rect,
                para_slot,
                ..
            } => {
                if let Some(paragraph) = scene.arenas.paragraph(para_slot) {
                    self.ops.push(PaintOp::DrawParagraph {
                        rect: translate_rect(local_rect, wx, wy),
                        paragraph: std::sync::Arc::new(paragraph.clone()),
                    });
                }
            }
            LocalPaintOp::Plugin {
                node_id,
                local_rect,
                radius,
                inherited_text_color,
                plugin_epoch,
                phase,
                is_rtl,
                is_dark_color_scheme,
            } => match phase {
                PluginPaintPhase::BeforeBackground => self.ops.push(PaintOp::PluginBeforeBackground {
                    node_id,
                    rect: translate_rect(local_rect, wx, wy),
                    radius,
                    inherited_text_color,
                    plugin_epoch,
                    is_rtl,
                    is_dark_color_scheme,
                }),
                PluginPaintPhase::BeforeBorders => self.ops.push(PaintOp::PluginBeforeBorders {
                    node_id,
                    rect: translate_rect(local_rect, wx, wy),
                    radius,
                    inherited_text_color,
                    plugin_epoch,
                    is_rtl,
                    is_dark_color_scheme,
                }),
                PluginPaintPhase::Foreground => self.ops.push(PaintOp::Plugin {
                    node_id,
                    rect: translate_rect(local_rect, wx, wy),
                    radius,
                    inherited_text_color,
                    plugin_epoch,
                    is_rtl,
                    is_dark_color_scheme,
                }),
            },
        }
    }

    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba) {
        self.ops.push(PaintOp::FillRoundedRect {
            rect,
            radius,
            color,
        });
    }

    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba) {
        self.ops.push(PaintOp::FillRoundedRect {
            rect,
            radius: 0.0,
            color,
        });
    }
}

/// Flattens a retained [`CompositorScene`] into a [`DisplayList`] (used for inspection & tests).
pub fn materialize_scene_display_list(
    scene: &CompositorScene,
    scale_factor: f32,
    out: &mut DisplayList,
) {
    out.ops.clear();
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let mut sink = DisplayListSink {
        ops: &mut out.ops,
        scale,
        depth_markers: Vec::with_capacity(16),
    };
    replay_scene_into(scene, &mut sink);
}
