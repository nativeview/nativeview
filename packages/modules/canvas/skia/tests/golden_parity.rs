//! Canonical 96x96 cross-host visual parity golden (`tests/goldens/parity_96x96.png`,
//! `assert_golden!`, blessed via `NV_UPDATE_GOLDENS=1`): exercises all 8 `DrawList` opcodes plus
//! 1-point polyline dots, translucent compositing, and clip restore through both `SkiaBackend`
//! (`CanvasSkiaSystem` picture cache) and direct `SkiaCanvasPainter`, matching the identical
//! 12-op, 68-word (`272`-byte) wire fixture verified on Apple CoreGraphics
//! (`macos_canvas_parity_test`) and Flutter Canvas
//! (`packages/modules/canvas/flutter/test/table_painter_test.dart`).

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaBackend,
};
use nativeview_canvas::{Canvas, CanvasPainter, DrawList};
use nativeview_canvas_skia::{CanvasSkiaSystem, SkiaCanvasPainter};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{
    GoldenDiffConfig, RgbaImage, assert_golden, diff_rgba, from_rgba8_strided,
};
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Rgba, ValidatedWords};
use nativeview_tables::tables::Layout;
use skia_safe::Color;

const W: u32 = 96;
const H: u32 = 96;

/// Canonical 12-op, 68-word (`272`-byte) `DrawList` shared across Skia, Apple CG, and Flutter.
fn paint_canonical_parity_fixture(p: &mut impl CanvasPainter) {
    p.clear(ColorRgba::rgb(10, 20, 30));
    p.fill_rect(4.0, 4.0, 24.0, 24.0, ColorRgba::rgb(220, 38, 38));
    p.fill_rounded_rect(34.0, 4.0, 24.0, 24.0, 6.0, ColorRgba::rgb(16, 185, 129));
    p.fill_circle(76.0, 16.0, 10.0, ColorRgba::rgb(37, 99, 235));
    p.fill_rect(4.0, 30.0, 24.0, 8.0, ColorRgba::rgba(255, 255, 255, 128));
    p.stroke_line(4.0, 42.0, 92.0, 42.0, 4.0, ColorRgba::rgb(245, 158, 11));
    p.stroke_polyline(
        &[(6.0, 62.0), (48.0, 52.0), (90.0, 62.0)],
        4.0,
        ColorRgba::rgb(236, 72, 153),
    );
    p.stroke_polyline(&[(84.0, 80.0)], 6.0, ColorRgba::rgb(251, 146, 60));
    p.clip_rect(10.0, 70.0, 30.0, 20.0);
    p.fill_rect(0.0, 70.0, 70.0, 20.0, ColorRgba::rgb(255, 255, 255));
    p.restore_clip();
    p.fill_rect(52.0, 74.0, 16.0, 12.0, ColorRgba::rgb(56, 189, 248));
}

fn render_via_skia_backend(draw_list: &DrawList) -> RgbaImage {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(W as f32))
            .height(Length::points(H as f32));
        let canvas_node = tx.create();
        tx.set_children(NodeId::ROOT, &[canvas_node]);
        tx.edit::<Layout>(canvas_node)
            .width(Length::points(W as f32))
            .height(Length::points(H as f32));
        tx.edit::<Canvas>(canvas_node)
            .draw_list(Some(draw_list))
            .generation(1);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: W as f32,
            height: H as f32,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit canvas scene");

    let mut surface = CpuSkiaSurface::new(W, H).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::TRANSPARENT, Some((&store, registry)))
        .expect("render canvas scene");
    let mut buf = PixelBuffer::new_transparent_rgba(W, H);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    let rgba = buf.to_rgba8();
    from_rgba8_strided(W, H, (W as usize) * 4, &rgba).expect("tight RGBA")
}

fn render_direct_wire(words: &[u32]) -> RgbaImage {
    let vw = ValidatedWords::<DrawList>::try_new(words).expect("valid wire DrawList");
    let mut surface = CpuSkiaSurface::new(W, H).expect("cpu surface");
    surface.canvas().clear(Color::TRANSPARENT);
    {
        let target = PluginCanvas::new(surface.canvas(), W as f32, H as f32, Rgba::WHITE);
        let (mut painter, _) = SkiaCanvasPainter::new(&target);
        DrawList::view(vw).replay(&mut painter);
    }
    let mut buf = PixelBuffer::new_transparent_rgba(W, H);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    RgbaImage::from_rgba(W, H, buf.to_rgba8()).expect("tight RGBA")
}

#[test]
fn canonical_96x96_canvas_parity_matches_golden_and_direct_wire_replay() {
    let dl = DrawList::record(paint_canonical_parity_fixture);
    assert_eq!(dl.len(), 12);

    let mut words = Vec::new();
    assert!(dl.write_words(&mut words));
    assert_eq!(words.len(), 68, "canonical parity fixture must stay 68 words (272 bytes)");

    let via_scene = render_via_skia_backend(&dl);
    let via_direct = render_direct_wire(&words);

    let strict = diff_rgba(
        via_scene.view(),
        via_direct.view(),
        &GoldenDiffConfig::strict(),
        None,
    )
    .expect("strict diff");
    assert!(
        strict.passed,
        "CanvasSkiaSystem picture cache and direct wire replay must be bit-exact: {strict:?}"
    );

    // Canonical probe matrix shared identically with Apple CoreGraphics & Flutter Canvas tests.
    assert_eq!(via_scene.pixel(2, 2), Some([10, 20, 30, 255]));
    assert_eq!(via_scene.pixel(16, 16), Some([220, 38, 38, 255]));
    assert_eq!(via_scene.pixel(46, 16), Some([16, 185, 129, 255]));
    assert_eq!(via_scene.pixel(34, 4), Some([10, 20, 30, 255]));
    assert_eq!(via_scene.pixel(76, 16), Some([37, 99, 235, 255]));
    let blended = via_scene.pixel(16, 34).expect("translucent blend");
    assert!(
        (i16::from(blended[0]) - 133).abs() <= 2
            && (i16::from(blended[1]) - 138).abs() <= 2
            && (i16::from(blended[2]) - 143).abs() <= 2
            && blended[3] == 255,
        "unexpected translucent blend pixel: {blended:?}"
    );
    assert_eq!(via_scene.pixel(48, 42), Some([245, 158, 11, 255]));
    let poly_apex = via_scene.pixel(48, 52).expect("polyline apex");
    assert!(poly_apex[0] > 200 && poly_apex[2] > 120 && poly_apex[3] == 255);
    assert_eq!(via_scene.pixel(84, 80), Some([251, 146, 60, 255]));
    assert_eq!(via_scene.pixel(25, 80), Some([255, 255, 255, 255]));
    assert_eq!(via_scene.pixel(50, 80), Some([10, 20, 30, 255]));
    assert_eq!(via_scene.pixel(60, 80), Some([56, 189, 248, 255]));

    assert_golden!(
        "parity_96x96",
        via_scene.view(),
        GoldenDiffConfig::cross_os_perceptual()
    );
}
