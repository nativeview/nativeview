//! Canonical 96x96 cross-host visual parity golden (`tests/goldens/parity_96x96.png`,
//! `assert_golden!`, blessed via `NV_UPDATE_GOLDENS=1`): exercises all 8 `DrawList` opcodes plus
//! 1-point polyline dots, translucent compositing, and clip restore through both `SkiaBackend`
//! (`CanvasSkiaSystem` picture cache) and direct `SkiaCanvasPainter`, using the single-sourced
//! 12-op, 68-word (`272`-byte) fixture in `nativeview_canvas::parity`.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaBackend,
};
use nativeview_canvas::parity::{
    PARITY_96X96_HEIGHT, PARITY_96X96_OP_COUNT, PARITY_96X96_WIDTH, PARITY_96X96_WORD_LEN,
    canonical_parity_96x96_draw_list, verify_canonical_parity_96x96,
};
use nativeview_canvas::{Canvas, DrawList};
use nativeview_canvas_skia::{CanvasSkiaSystem, SkiaCanvasPainter};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{
    GoldenDiffConfig, RgbaImage, assert_golden, diff_rgba, from_rgba8_strided,
};
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Rgba, ValidatedWords};
use nativeview_tables::tables::Layout;
use skia_safe::Color;

const W: u32 = PARITY_96X96_WIDTH;
const H: u32 = PARITY_96X96_HEIGHT;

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
    let dl = canonical_parity_96x96_draw_list();
    assert_eq!(dl.len(), PARITY_96X96_OP_COUNT);

    let mut words = Vec::new();
    assert!(dl.write_words(&mut words));
    assert_eq!(
        words.len(),
        PARITY_96X96_WORD_LEN,
        "canonical parity fixture must stay 68 words (272 bytes)"
    );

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

    verify_canonical_parity_96x96(
        |x, y| via_scene.pixel(x, y).expect("in-bounds parity pixel"),
        0,
    )
    .expect("canonical 96x96 pixel probes must match Skia");

    assert_golden!(
        "parity_96x96",
        via_scene.view(),
        GoldenDiffConfig::cross_os_perceptual()
    );
}
