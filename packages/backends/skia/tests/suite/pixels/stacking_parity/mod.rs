//! Comprehensive CSS 2.1 Appendix E stacking order, `display: contents`, containing-block clip/
//! scroll hoisting, live `CompositorFrameHook` SC transitions, `TF_IS_TOP_LAYER` overlay/modal scrim,
//! and Track 2A P1-2 / P2-1 / P2-3 verification suite.
//!
//! Asserts 4-way parity across `HeadlessBackend::hit_test`, `SkiaBackend::hit_test`,
//! `SkiaBackend` Skia CPU raster pixels, and fresh `CompositorScene` display-list materialization.

use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

use nativeview_abi::{ColorRgba, EventBatchBuf, EventSet, InteractionEvent, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{
    CompositorFrameHook, FocusModality, InteractionState, PixelBuffer, SceneDirtyKind, SkiaBackend,
    TargetsOf,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, RowPatch};

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(
    name = "test.stacking_context_marker",
    storage = "sparse",
    flags = "stacking_context"
)]
struct TestScMarker {
    #[effect(paint)]
    pub intensity: f32,
}
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    DebugId, Display, FlexDirection, GridLayout, GridTracks, Interaction, Isolation, Layout,
    Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Responsive, Scroll,
    TextContent, Transform, Typography, Visibility, Visual, core_realization_order,
    register_core_tables,
};
use nativeview_tables::GridTrack;
use nativeview_tables::transform::Transform2D;

const VP: Viewport = Viewport {
    width: 240.0,
    height: 160.0,
    scale_factor: 1.0,
};

fn make_backends() -> (HeadlessBackend, SkiaBackend) {
    register_core_tables();
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, VP);
    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, VP);
    (headless, skia)
}

fn commit_both(
    store: &NodeStore,
    changes: &ChangeSet,
    headless: &mut HeadlessBackend,
    skia: &mut SkiaBackend,
) {
    headless.commit(store, changes).expect("headless commit");
    skia.commit(store, changes).expect("skia commit");
}

fn assert_hit_and_pixel(
    store: &NodeStore,
    headless: &HeadlessBackend,
    skia: &mut SkiaBackend,
    pt: (f32, f32),
    expected_hit: Option<NodeId>,
    expected_rgb: (u8, u8, u8),
    label: &str,
) {
    let (x, y) = pt;
    assert_eq!(
        headless.hit_test(store, x, y),
        expected_hit,
        "{label}: headless hit_test mismatch at ({x}, {y})"
    );
    assert_eq!(
        skia.hit_test(store, x, y),
        expected_hit,
        "{label}: skia hit_test mismatch at ({x}, {y})"
    );
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(
        px.get_rgb(x as u32, y as u32),
        Some(expected_rgb),
        "{label}: skia pixel mismatch at ({x}, {y})"
    );
}


mod containing_block;
mod css21;
mod retained_and_anim;
