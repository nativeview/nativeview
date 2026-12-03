//! Flat [`DisplayList`] materialization sink over [`super::CompositorScene`].

use nve_abi::ColorRgba;
use nve_engine::LayoutRect;

use super::{replay_scene_into, snap_world_rect, translate_rect, ReplaySink};
use crate::retained::chunks::LocalPaintOp;
use crate::retained::CompositorScene;
use crate::{DisplayList, PaintOp};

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

    fn push_transform(&mut self, matrix: [f32; 6]) {
        self.depth_markers.push(self.ops.len());
        self.ops.push(PaintOp::PushTransform { matrix });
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

    fn pop_clip(&mut self) {
        if let Some(marker) = self.depth_markers.pop() {
            if self.ops.len() == marker + 1 {
                self.ops.pop();
            } else {
                self.ops.push(PaintOp::PopClip);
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
            }),
            LocalPaintOp::FillRoundedRect {
                local_rect,
                radius,
                color,
            } => self.ops.push(PaintOp::FillRoundedRect {
                rect: translate_rect(local_rect, wx, wy),
                radius,
                color,
            }),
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
            } => {
                if let Some(gradient) = scene.arenas.gradient(gradient_idx) {
                    self.ops.push(PaintOp::FillRoundedRectGradient {
                        rect: translate_rect(local_rect, wx, wy),
                        radius,
                        gradient: gradient.clone(),
                    });
                }
            }
            LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                width: stroke_w,
                color,
            } => self.ops.push(PaintOp::StrokeRoundedRect {
                rect: translate_rect(local_rect, wx, wy),
                radius,
                width: stroke_w,
                color,
            }),
            LocalPaintOp::PushLocalClip { local_rect, radius } => {
                self.ops.push(PaintOp::PushClip {
                    rect: translate_rect(local_rect, wx, wy),
                    radius,
                });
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
            LocalPaintOp::DrawImage {
                local_rect,
                radius,
                str_off,
                str_len,
                fit,
                sampling,
                handle_idx,
                resource_id: _,
            } => self.ops.push(PaintOp::DrawImage {
                rect: translate_rect(local_rect, wx, wy),
                radius,
                src: scene.arenas.str_slice(str_off, str_len).to_owned(),
                fit,
                sampling,
                resolved: scene.arenas.image_handle(handle_idx),
            }),
            LocalPaintOp::Plugin {
                node_id,
                local_rect,
                radius,
                inherited_text_color,
                plugin_epoch,
                phase,
            } => match phase {
                crate::table_system::SkiaPaintPhase::BeforeBorders => {
                    self.ops.push(PaintOp::PluginBeforeBorders {
                        node_id,
                        rect: translate_rect(local_rect, wx, wy),
                        radius,
                        inherited_text_color,
                        plugin_epoch,
                    })
                }
                crate::table_system::SkiaPaintPhase::Foreground => self.ops.push(PaintOp::Plugin {
                    node_id,
                    rect: translate_rect(local_rect, wx, wy),
                    radius,
                    inherited_text_color,
                    plugin_epoch,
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
