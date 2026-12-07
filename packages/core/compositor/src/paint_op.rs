//! Flat paint operations (`PaintOp`) and materialized `DisplayList` shared across software
//! rasterization, Skia GPU rendering, and oracle verification.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_store::Rgba;
use nativeview_tables::paint::BackgroundFill;

use nativeview_tables::tables::TextAlign;

use crate::paragraph_arena::SceneParagraph;

#[derive(Debug, Clone, PartialEq)]
pub enum PaintOp {
    SaveOpacity(f32),
    Restore,
    PushClip {
        rect: LayoutRect,
        radius: f32,
    },
    PopClip,
    PushTransform {
        matrix: [f32; 6],
    },
    PopTransform,
    DrawShadow {
        rect: LayoutRect,
        radius: f32,
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        spread_radius: f32,
        color: ColorRgba,
        border_width: f32,
        inset: bool,
    },
    FillRoundedRect {
        rect: LayoutRect,
        radius: f32,
        color: ColorRgba,
    },
    FillRoundedRectGradient {
        rect: LayoutRect,
        radius: f32,
        gradient: BackgroundFill,
    },
    StrokeRoundedRect {
        rect: LayoutRect,
        radius: f32,
        width: f32,
        color: ColorRgba,
    },
    DrawText {
        rect: LayoutRect,
        text: String,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        color: ColorRgba,
    },
    DrawParagraph {
        rect: LayoutRect,
        paragraph: Arc<SceneParagraph>,
    },
    PluginBeforeBorders {
        node_id: NodeId,
        rect: LayoutRect,
        radius: f32,
        inherited_text_color: Rgba,
        plugin_epoch: u64,
        is_rtl: bool,
    },
    Plugin {
        node_id: NodeId,
        rect: LayoutRect,
        radius: f32,
        inherited_text_color: Rgba,
        plugin_epoch: u64,
        is_rtl: bool,
    },
}

#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    pub ops: Vec<PaintOp>,
}
