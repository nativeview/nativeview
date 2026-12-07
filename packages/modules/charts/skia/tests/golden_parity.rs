//! Canonical `160x96` cross-host chart visual parity goldens (`tests/goldens/{stacked_bar,area,heatmap}_160x96.png`,
//! blessed via `NV_UPDATE_GOLDENS=1`): exercises `ChartSkiaSystem` through `SkiaBackend` picture
//! cache and validates both exact pixel probes and blessed PNG references (`<= 16 KiB` each).

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_charts::parity::{
    PARITY_HEIGHT, PARITY_WIDTH, canonical_area_spec, canonical_heatmap_spec,
    canonical_parity_palette, canonical_stacked_bar_spec, verify_canonical_area,
    verify_canonical_heatmap, verify_canonical_stacked_bar,
};
use nativeview_charts::{ChartSpec, ChartValue};
use nativeview_charts_skia::ChartSkiaSystem;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{GoldenDiffConfig, RgbaImage, assert_golden, from_rgba8_strided};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

const W: u32 = PARITY_WIDTH;
const H: u32 = PARITY_HEIGHT;

fn render_chart_via_skia_backend(spec: ChartSpec) -> RgbaImage {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(W as f32))
            .height(Length::points(H as f32));
        let chart = tx.create();
        tx.set_children(NodeId::ROOT, &[chart]);
        tx.edit::<Layout>(chart)
            .width(Length::points(W as f32))
            .height(Length::points(H as f32));
        ChartValue {
            spec: Some(spec),
            palette: Some(canonical_parity_palette()),
            ..Default::default()
        }
        .write(&mut tx, chart);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ChartSkiaSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: W as f32,
            height: H as f32,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit chart scene");

    let mut surface = CpuSkiaSurface::new_with_scale(W, H, 1.0).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(
            scene,
            1.0,
            ColorRgba::TRANSPARENT,
            Some((&store, registry)),
        )
        .expect("render chart scene");
    let mut buf = PixelBuffer::new_transparent_rgba(W, H);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    let rgba = buf.to_rgba8();
    from_rgba8_strided(W, H, (W as usize) * 4, &rgba).expect("tight RGBA")
}

#[test]
fn canonical_160x96_stacked_bar_matches_probes_and_golden() {
    let img = render_chart_via_skia_backend(canonical_stacked_bar_spec());
    verify_canonical_stacked_bar(img.as_bytes(), 2).expect("Skia StackedBar probes");
    assert_golden!("stacked_bar_160x96", img.view(), GoldenDiffConfig::default());
}

#[test]
fn canonical_160x96_area_matches_probes_and_golden() {
    let img = render_chart_via_skia_backend(canonical_area_spec());
    verify_canonical_area(img.as_bytes(), 2).expect("Skia Area probes");
    assert_golden!("area_160x96", img.view(), GoldenDiffConfig::default());
}

#[test]
fn canonical_160x96_heatmap_matches_probes_and_golden() {
    let img = render_chart_via_skia_backend(canonical_heatmap_spec());
    verify_canonical_heatmap(img.as_bytes(), 2).expect("Skia Heatmap probes");
    assert_golden!("heatmap_160x96", img.view(), GoldenDiffConfig::default());
}
