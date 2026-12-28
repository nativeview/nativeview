use super::*;
use nativeview_abi::SurfaceId;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_charts::{
    AxisFormat, ChartColorSlot, ChartHeatmapCell, ChartPalette, ChartReferenceLine,
    ChartSelection, ChartSeries, ChartSpec, ChartTreemapGroup, ChartTreemapItem, ChartValue,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::Layout;
use skia_safe::Color;

nativeview_test_support::install_counting_allocator!();

fn count_non_bg_pixels(buf: &PixelBuffer, bg: Rgba) -> usize {
    let mut n = 0usize;
    for y in 0..buf.height() {
        for x in 0..buf.width() {
            if let Some((r, g, b)) = buf.get_rgb(x, y)
                && (r.abs_diff(bg.r()) > 6 || g.abs_diff(bg.g()) > 6 || b.abs_diff(bg.b()) > 6)
            {
                n += 1;
            }
        }
    }
    n
}

fn paint_spec_to_buffer(spec: ChartSpec, palette: ChartPalette, w: u32, h: u32) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    ChartValue {
        spec: Some(spec),
        palette: Some(palette),
        title: "Test".to_owned(),
        aria_label: "Test chart".to_owned(),
        ..Default::default()
    }.write(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(w, h, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), w as f32, h as f32, palette.text);
    assert!(ChartSkiaSystem.paint(&store, n, &target));
    let mut buf = PixelBuffer::new(w, h);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

#[test]
fn paints_bar_line_treemap_and_heatmap_with_visible_pixels() {
    let pal = ChartPalette::DEFAULT_DARK;

    let bar_buf = paint_spec_to_buffer(
        ChartSpec::stacked_bar()
            .show_legend(true)
            .y_format(AxisFormat::Percent)
            .x_labels(["Q1", "Q2", "Q3", "Q4"])
            .series(ChartSeries::from_ys("Core", ChartColorSlot::Series0, [30.0, 45.0, 60.0, 75.0]))
            .series(ChartSeries::from_ys("Mods", ChartColorSlot::Series1, [20.0, 25.0, 20.0, 15.0]))
            .reference_line(ChartReferenceLine::y_threshold(80.0, "Goal")),
        pal,
        320,
        180,
    );
    assert!(count_non_bg_pixels(&bar_buf, pal.bg) > 1000, "stacked bar must paint bars + axes");

    let line_buf = paint_spec_to_buffer(
        ChartSpec::area()
            .show_legend(true)
            .x_labels(["D1", "D2", "D3", "D4", "D5"])
            .series(ChartSeries::from_ys("FPS", ChartColorSlot::Series0, [58.0, 60.0, 59.0, 60.0, 60.0]))
            .reference_line(ChartReferenceLine::y_threshold(60.0, "60fps")),
        pal,
        320,
        180,
    );
    assert!(count_non_bg_pixels(&line_buf, pal.bg) > 500, "area chart must paint area + line + axes");

    let tree_buf = paint_spec_to_buffer(
        ChartSpec::treemap().treemap_group(
            ChartTreemapGroup::new("Modules", ChartColorSlot::Series0).items(vec![
                ChartTreemapItem::new("charts", 80.0, ChartColorSlot::Series1).detail("L2"),
                ChartTreemapItem::new("proto", 40.0, ChartColorSlot::Series2)
                    .detail("L1")
                    .hatched(true),
            ]),
        ),
        pal,
        320,
        200,
    );
    assert!(count_non_bg_pixels(&tree_buf, pal.bg) > 2000, "treemap must paint groups, hatched tile & text");

    let heat_buf = paint_spec_to_buffer(
        ChartSpec::heatmap()
            .x_labels(["Web", "Skia"])
            .y_labels(["Charts", "Gauge"])
            .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
            .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1).label("L2"))
            .heatmap_cell(ChartHeatmapCell::new(1, 0, 2.0, ChartColorSlot::Series0).label("L2"))
            .heatmap_cell(ChartHeatmapCell::new(1, 1, 2.0, ChartColorSlot::Series0).label("L2")),
        pal,
        280,
        160,
    );
    assert!(count_non_bg_pixels(&heat_buf, pal.bg) > 1000, "heatmap must paint cells + labels");

    let titled_buf = paint_spec_to_buffer(
        ChartSpec::bar()
            .x_title("Backends")
            .y_title("Latency")
            .x_labels(["Web", "Skia"])
            .series(ChartSeries::from_ys("P95", ChartColorSlot::Series0, [12.0, 8.0])),
        pal,
        320,
        200,
    );
    let untitled_buf = paint_spec_to_buffer(
        ChartSpec::bar()
            .x_labels(["Web", "Skia"])
            .series(ChartSeries::from_ys("P95", ChartColorSlot::Series0, [12.0, 8.0])),
        pal,
        320,
        200,
    );
    // Left strip (x < 24) only receives pixels when rotated `y_title` is painted.
    let left_strip_lit = |buf: &PixelBuffer| -> usize {
        (0..buf.height())
            .flat_map(|y| (0..24).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                buf.get_rgb(x, y).is_some_and(|(r, g, b)| {
                    r.abs_diff(pal.bg.r()) > 6 || g.abs_diff(pal.bg.g()) > 6 || b.abs_diff(pal.bg.b()) > 6
                })
            })
            .count()
    };
    assert!(
        left_strip_lit(&titled_buf) > left_strip_lit(&untitled_buf) + 10,
        "y_title must paint visible pixels in left margin strip"
    );
}

#[test]
fn warm_frame_picture_cache_replay_incurs_zero_heap_allocs() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let chart = tx.create();
    tx.set_children(NodeId::ROOT, &[chart]);
    tx.edit::<Layout>(chart)
        .width(Length::points(320.0))
        .height(Length::points(180.0));
    ChartValue {
        spec: Some(ChartSpec::line()
            .x_labels(["A", "B", "C", "D"])
            .series(ChartSeries::from_ys("Lat", ChartColorSlot::Series0, [10.0, 25.0, 18.0, 32.0]))),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Latency".to_owned(),
        aria_label: "Latency".to_owned(),
        ..Default::default()
    }.write(&mut tx, chart);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    backend.register_table_system(ChartSkiaSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 180.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut surface = CpuSkiaSurface::new_with_scale(320, 180, 1.0).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    // Cold frame records the chart into PluginPictureCache (exercising renderer's CosmicTextEngine).
    surface
        .render_scene_cached_with_plugins(
            scene,
            1.0,
            nativeview_abi::ColorRgba::BLACK,
            Some((&store, registry)),
        )
        .expect("cold render");
    let before_hits = surface.cache_stats().plugin_hits;

    // Warm frame replays cached Picture with strictly 0 heap allocations.
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        surface
            .render_scene_cached_with_plugins(
                scene,
                1.0,
                nativeview_abi::ColorRgba::BLACK,
                Some((&store, registry)),
            )
            .expect("warm render");
    });
    assert_eq!(allocs, 0, "warm chart picture replay must allocate 0 bytes");
    assert!(
        surface.cache_stats().plugin_hits > before_hits,
        "warm frame must hit PluginPictureCache"
    );
}

#[test]
fn selected_treemap_tile_and_heatmap_cell_paint_distinct_focus_pixels() {
    let pal = ChartPalette::DEFAULT_DARK;
    let paint_with_sel = |spec: ChartSpec, sel: Option<ChartSelection>| -> PixelBuffer {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        ChartValue {
            spec: Some(spec),
            palette: Some(pal),
            title: "Sel".to_owned(),
            aria_label: "Sel".to_owned(),
            ..Default::default()
        }
        .with_selection(sel)
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());
        let mut surf = CpuSkiaSurface::new_with_scale(320, 200, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 320.0, 200.0, pal.text);
        assert!(ChartSkiaSystem.paint(&store, n, &target));
        let mut buf = PixelBuffer::new(320, 200);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        buf
    };
    let diff_pixels = |a: &PixelBuffer, b: &PixelBuffer| -> usize {
        (0..a.height())
            .flat_map(|y| (0..a.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| a.get_rgb(x, y) != b.get_rgb(x, y))
            .count()
    };

    let tm = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("abi", 80.0, ChartColorSlot::Series1).detail("L2"),
            ChartTreemapItem::new("store", 40.0, ChartColorSlot::Series2).detail("L1").hatched(true),
        ]),
    );
    let tm_none = paint_with_sel(tm.clone(), None);
    let tm_sel = paint_with_sel(tm, Some(ChartSelection::new(0, 0)));
    assert!(diff_pixels(&tm_none, &tm_sel) > 200, "selected treemap tile must visibly repaint with focus border");

    let hm = ChartSpec::heatmap()
        .x_labels(["Web", "Skia"])
        .y_labels(["Charts", "Gauge"])
        .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
        .heatmap_cell(ChartHeatmapCell::new(1, 1, 1.0, ChartColorSlot::Series2).label("L1"));
    let hm_none = paint_with_sel(hm.clone(), None);
    let hm_sel = paint_with_sel(hm, Some(ChartSelection::new(1, 1)));
    assert!(diff_pixels(&hm_none, &hm_sel) > 100, "selected heatmap cell must visibly repaint with focus border");

    // Pie/Donut with center metric & selection pop-out + Composed dual-axis with smooth curve & crosshair.
    let donut = ChartSpec::donut()
        .padding_angle(2.5)
        .center_metric("$128k", "Total")
        .pie_slice("Pro", 60.0, ChartColorSlot::Series0)
        .pie_slice("Team", 40.0, ChartColorSlot::Series1);
    let dn_none = paint_with_sel(donut.clone(), None);
    let dn_sel = paint_with_sel(donut, Some(ChartSelection::new(0, 0)));
    assert!(diff_pixels(&dn_none, &dn_sel) > 100, "selected donut slice must visibly repaint with pop-out & focus border");

    let composed = ChartSpec::composed()
        .show_bar_labels(true)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys("Orders", ChartColorSlot::Series0, [100.0, 160.0, 210.0, 250.0]).as_bar())
        .series(ChartSeries::from_ys("Conv", ChartColorSlot::Series1, [14.0, 22.0, 27.0, 35.0]).as_line().smooth(true).secondary_axis(true));
    let comp_none = paint_with_sel(composed.clone(), None);
    let comp_bar_sel = paint_with_sel(composed.clone(), Some(ChartSelection::new(0, 2)));
    let comp_line_sel = paint_with_sel(composed, Some(ChartSelection::new(1, 2)));
    assert!(
        count_non_bg_pixels(&comp_bar_sel, pal.bg) > 500,
        "composed dual-axis chart must paint visible pixels"
    );
    assert!(
        diff_pixels(&comp_none, &comp_bar_sel) > 20,
        "controlled selection on Composed bar without hover must visibly repaint"
    );
    assert!(
        diff_pixels(&comp_none, &comp_line_sel) > 20,
        "controlled selection on Composed line point without hover must visibly repaint"
    );

    let line = ChartSpec::line()
        .x_labels(["A", "B", "C", "D"])
        .series(ChartSeries::from_ys("Latency", ChartColorSlot::Series2, [12.0, 18.0, 15.0, 24.0]));
    let line_none = paint_with_sel(line.clone(), None);
    let line_sel = paint_with_sel(line, Some(ChartSelection::new(0, 1)));
    assert!(
        diff_pixels(&line_none, &line_sel) > 20,
        "controlled selection on standalone Line chart without hover must visibly repaint"
    );
}
