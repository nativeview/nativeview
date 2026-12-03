//! Flat paint operations (`PaintOp`) and materialized `DisplayList` shared across software
//! rasterization, Skia GPU rendering, and oracle verification.

use std::sync::Arc;

use nve_abi::{ColorRgba, NodeId};
use nve_engine::LayoutRect;
use nve_store::Rgba;
use nve_tables::paint::BackgroundFill;
use nve_tables::tables::{ImageFit, ImageSampling};

use crate::image_cache::ImageSlotHandle;
use crate::retained;
use crate::text::TextAlign;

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
        paragraph: Arc<retained::SceneParagraph>,
    },
    DrawImage {
        rect: LayoutRect,
        radius: f32,
        src: String,
        fit: ImageFit,
        sampling: ImageSampling,
        resolved: Option<ImageSlotHandle>,
    },
    PluginBeforeBorders {
        node_id: NodeId,
        rect: LayoutRect,
        radius: f32,
        inherited_text_color: Rgba,
        plugin_epoch: u64,
    },
    Plugin {
        node_id: NodeId,
        rect: LayoutRect,
        radius: f32,
        inherited_text_color: Rgba,
        plugin_epoch: u64,
    },
}

#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    pub ops: Vec<PaintOp>,
}
