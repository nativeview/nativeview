#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Skia [`nativeview_backend_skia::PaintLayer`] leaf for the Native View Engine visual layout inspector.

pub mod build;
pub mod paint;
pub mod state;

pub use nativeview_inspector::{
    CompactEdges, InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot, LayoutWarningFlags,
    NodeHeat, DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};
pub use paint::paint_inspector_overlays;
pub use state::{
    layout_label_pill, measure_bitmap_pill_text, InspectorLabel, InspectorOverlayList,
    InspectorRect, InspectorState, LabelPillLayout, SkiaInspector, LABEL_PILL_PAD_X,
    LABEL_PILL_PAD_Y,
};
