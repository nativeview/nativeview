use std::sync::Arc;

use nativeview_backend_tui::{CellMetrics, CellTextMeasurer, RasterProtocol, TuiBackend};
use nativeview_charts::{
    AxisFormat, AxisScale, Chart, ChartColorSlot, ChartHeatmapCell, ChartPalette,
    ChartReferenceLine, ChartSelection, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem,
};
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

use crate::{ChartsTuiCache, ChartsTuiMeasureHook};

fn build_chart_scene(
    cols: u16,
    rows: u16,
    spec: &ChartSpec,
    palette: Option<&ChartPalette>,
    title: &str,
    selected: Option<ChartSelection>,
) -> (NodeStore, ChangeSet, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        let mut row = tx.edit::<Chart>(node).spec(Some(spec)).title(title);
        if let Some(p) = palette {
            row = row.palette(Some(p));
        }
        if let Some(sel) = selected {
            let _ = row
                .selected_group(Some(sel.group_idx))
                .selected_item(Some(sel.item_idx));
        }
        tx.commit_into(&mut changes);
    }
    (store, changes, node)
}

fn render_text(backend: &TuiBackend) -> String {
    let g = backend.grid();
    let mut out = String::new();
    for y in 0..g.height() {
        for x in 0..g.width() {
            out.push_str(g.glyph_str(x, y));
        }
        out.push('\n');
    }
    out
}

#[test]
fn paints_bar_and_stacked_bar_with_axes_legend_and_reference_line() {
    let spec = ChartSpec::bar()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .y_format(AxisFormat::Number)
        .x_title("Quarter")
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys("Rev", ChartColorSlot::Series0, [40.0, 65.0, 52.0, 88.0]))
        .series(ChartSeries::from_ys("Goal", ChartColorSlot::Series1, [35.0, 55.0, 60.0, 80.0]))
        .reference_line(ChartReferenceLine::y_threshold(70.0, "Target"));

    let (store, changes, _) = build_chart_scene(48, 14, &spec, Some(&ChartPalette::DEFAULT_DARK), "Sales", None);
    let cache = Arc::new(ChartsTuiCache::new(16, 2 * 1024 * 1024));
    let mut backend = TuiBackend::new(48, 14);
    crate::register_on_with_cache(&mut backend, Arc::clone(&cache));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let text = render_text(&backend);
    assert!(text.contains("Sales"), "title should render: {text}");
    assert!(text.contains("Rev"), "legend should render: {text}");
    assert!(text.contains("Quarter"), "x axis title should render: {text}");
    assert!(text.contains('▀'), "plot area should contain half-block raster cells: {text}");

    // Second paint hits cache.
    backend.paint_with_store(&store);
    let (hits, misses) = cache.stats();
    assert!(hits >= 1 && misses == 1, "expected cache hit, got hits={hits} misses={misses}");
}

#[test]
fn paints_horizontal_stacked_bar_line_area_and_sparkline() {
    let hbar = ChartSpec::stacked_bar()
        .horizontal(true)
        .show_axes(true)
        .x_labels(["Alpha", "Beta"])
        .series(ChartSeries::from_ys("A", ChartColorSlot::Series0, [30.0, 50.0]))
        .series(ChartSeries::from_ys("B", ChartColorSlot::Series2, [20.0, 40.0]));

    let line = ChartSpec::line()
        .show_axes(true)
        .y_scale(AxisScale::Log10)
        .x_labels(["T0", "T1", "T2", "T3"])
        .series(
            ChartSeries::from_ys("Latency", ChartColorSlot::Series3, [1.0, 10.0, 100.0, 50.0])
                .dashed(true),
        );

    let area = ChartSpec::area()
        .show_axes(true)
        .series(ChartSeries::from_ys("Load", ChartColorSlot::Series1, [10.0, 45.0, 30.0, 80.0]));

    let spark = ChartSpec::sparkline()
        .series(ChartSeries::from_ys("", ChartColorSlot::Series0, [4.0, 7.0, 3.0, 9.0, 6.0]));

    for (spec, cols, rows) in [(hbar, 36, 10), (line, 36, 10), (area, 36, 10), (spark, 12, 2)] {
        let (store, changes, _) = build_chart_scene(cols, rows, &spec, None, "", None);
        let mut backend = TuiBackend::new(cols, rows);
        crate::register_on_with_cache(&mut backend, Arc::new(ChartsTuiCache::new(8, 1024 * 1024)));
        backend.commit(&store, &changes).expect("commit");
        backend.paint_with_store(&store);
        let text = render_text(&backend);
        assert!(text.contains('▀'), "expected rasterized cells for {:?}", spec.kind);
    }
}

#[test]
fn paints_treemap_and_heatmap_with_selection_and_kitty_protocol() {
    let treemap = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("Engine", 60.0, ChartColorSlot::Series0).detail("60 KB"),
            ChartTreemapItem::new("Layout", 40.0, ChartColorSlot::Series1)
                .detail("40 KB")
                .hatched(true),
        ]),
    );

    let heatmap = ChartSpec::heatmap()
        .x_labels(["Mon", "Tue"])
        .y_labels(["AM", "PM"])
        .heatmap_cell(ChartHeatmapCell::new(0, 0, 0.2, ChartColorSlot::Series0).label("12"))
        .heatmap_cell(ChartHeatmapCell::new(0, 1, 0.8, ChartColorSlot::Series2).label("84"))
        .heatmap_cell(ChartHeatmapCell::new(1, 0, 0.5, ChartColorSlot::Series1).label("45"))
        .heatmap_cell(ChartHeatmapCell::new(1, 1, 0.9, ChartColorSlot::Series4).label("91"));

    let (store, changes, _) = build_chart_scene(
        40,
        12,
        &treemap,
        Some(&ChartPalette::DEFAULT_LIGHT),
        "Bundle",
        Some(ChartSelection::new(0, 1)),
    );
    let mut backend = TuiBackend::new(40, 12);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    crate::register_on_with_cache(&mut backend, Arc::new(ChartsTuiCache::new(8, 1024 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let esc = String::from_utf8_lossy(&ansi);
    assert!(esc.contains("\x1b_G"), "expected Kitty graphics upload escape");

    let (hm_store, hm_changes, _) = build_chart_scene(
        32,
        10,
        &heatmap,
        Some(&ChartPalette::DEFAULT_DARK),
        "",
        Some(ChartSelection::new(1, 1)),
    );
    let mut hm_backend = TuiBackend::new(32, 10);
    crate::register_on_with_cache(&mut hm_backend, Arc::new(ChartsTuiCache::new(8, 1024 * 1024)));
    hm_backend.commit(&hm_store, &hm_changes).expect("commit");
    hm_backend.paint_with_store(&hm_store);
    let hm_text = render_text(&hm_backend);
    assert!(hm_text.contains("AM") && hm_text.contains("Mon"), "heatmap axes missing: {hm_text}");
}

#[test]
fn narrow_bounds_and_dynamic_measure_hook_respect_live_cell_metrics() {
    let spec = ChartSpec::bar().series(ChartSeries::from_ys("S", ChartColorSlot::Series0, [1.0, 2.0]));
    let (store, changes, node) = build_chart_scene(2, 1, &spec, None, "Tiny", None);
    let mut backend = TuiBackend::new(2, 1);
    crate::register_on_with_cache(&mut backend, Arc::new(ChartsTuiCache::new(4, 256 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    assert!(render_text(&backend).contains('▀'));

    // Measure hook must dynamically read updated CellMetrics from ctx.text_measurer.
    let hook = ChartsTuiMeasureHook::new(CellMetrics::new(8.0, 16.0));
    let custom_metrics = CellMetrics::new(10.0, 20.0);
    let measurer = CellTextMeasurer::new(custom_metrics, true);
    let resolved = ResolvedTextStyle::default();
    let ctx = LeafMeasureContext {
        store: &store,
        node,
        known_dimensions: Size { width: None, height: None },
        available_space: Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        },
        text_measurer: &measurer,
        resolved_text: &resolved,
        aspect_ratio: None,
    };
    let size = hook.measure(&ctx).expect("chart measure");
    assert_eq!(size.width, 40.0 * 10.0);
    assert_eq!(size.height, 12.0 * 20.0);
}

#[test]
fn narrow_x_axis_labels_never_panic_and_kitty_treemap_preserves_placeholders() {
    // Regression for P0 #3: cols=8..=10 with 8+ char labels previously panicked in f32::clamp.
    let spec = ChartSpec::bar()
        .show_axes(true)
        .x_labels(["QuarterOne", "QuarterTwo", "QuarterThree"])
        .series(ChartSeries::from_ys("S", ChartColorSlot::Series0, [10.0, 40.0, 25.0]));
    for cols in 4u16..=12 {
        let (store, changes, _) = build_chart_scene(cols, 8, &spec, None, "", None);
        let mut backend = TuiBackend::new(cols, 8);
        crate::register_on_with_cache(&mut backend, Arc::new(ChartsTuiCache::new(4, 256 * 1024)));
        backend.commit(&store, &changes).expect("commit");
        backend.paint_with_store(&store);
    }

    // Regression for P1 #9: Kitty treemap must not overwrite U+10EEEE placeholders with plain text.
    let treemap = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("EngineModule", 60.0, ChartColorSlot::Series0),
            ChartTreemapItem::new("LayoutEngine", 40.0, ChartColorSlot::Series1),
        ]),
    );
    let (store, changes, _) = build_chart_scene(
        40,
        12,
        &treemap,
        Some(&ChartPalette::DEFAULT_DARK),
        "Bundle",
        None,
    );
    let mut backend = TuiBackend::new(40, 12);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    crate::register_on_with_cache(&mut backend, Arc::new(ChartsTuiCache::new(8, 1024 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    let text = render_text(&backend);
    assert!(
        !text.contains("EngineModule") && !text.contains("LayoutEngine"),
        "Kitty treemap must not punch inner-text holes over U+10EEEE placeholders: {text}"
    );
    assert!(
        text.contains('\u{10EEEE}'),
        "Kitty treemap plot area should contain U+10EEEE placeholders"
    );
}

#[test]
fn cjk_labels_and_dense_heatmap_and_bordered_chart_keyed_slot_reuse() {
    use nativeview_tables::tables::Visual;

    // Dense 12x12 heatmap inside 24x8 terminal must thin X labels and deduplicate Y rows cleanly.
    let mut hm = ChartSpec::heatmap()
        .x_labels((0..12).map(|i| format!("Col{i:02}")).collect::<Vec<_>>())
        .y_labels((0..12).map(|i| format!("行{i:02}")).collect::<Vec<_>>());
    for r in 0..12u32 {
        for c in 0..12u32 {
            hm = hm.heatmap_cell(
                ChartHeatmapCell::new(r, c, 0.5, ChartColorSlot::Series0).label("9"),
            );
        }
    }
    let (store, changes, _) = build_chart_scene(24, 8, &hm, Some(&ChartPalette::DEFAULT_LIGHT), "統計", None);
    let mut backend = TuiBackend::new(24, 8);
    crate::register_on_with_cache(&mut backend, Arc::new(ChartsTuiCache::new(8, 1024 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    assert!(render_text(&backend).contains("統計"));

    // Bordered chart respects content_rect and reuses Kitty stable_key slot across spec updates.
    let spec1 = ChartSpec::bar().series(ChartSeries::from_ys("A", ChartColorSlot::Series0, [1.0, 3.0]));
    let spec2 = ChartSpec::bar().series(ChartSeries::from_ys("A", ChartColorSlot::Series0, [4.0, 2.0]));
    let (mut b_store, mut b_changes, node) = build_chart_scene(24, 8, &spec1, None, "T", None);
    {
        let mut tx = b_store.tx();
        tx.edit::<Visual>(node)
            .border_width(1.0)
            .border_color(nativeview_store::Rgba::rgb(120, 130, 140));
        tx.commit_into(&mut b_changes);
    }
    let mut b_backend = TuiBackend::new(24, 8);
    b_backend.set_raster_protocol(RasterProtocol::KittyDirect);
    crate::register_on_with_cache(&mut b_backend, Arc::new(ChartsTuiCache::new(8, 1024 * 1024)));
    b_backend.commit(&b_store, &b_changes).expect("commit");
    b_backend.paint_with_store(&b_store);
    assert_eq!(b_backend.grid().glyph_str(0, 0), "┌");
    let mut ansi = Vec::new();
    b_backend.flush(None, &mut ansi);
    {
        let mut tx = b_store.tx();
        tx.edit::<Chart>(node).spec(Some(&spec2));
        tx.commit_into(&mut b_changes);
    }
    b_backend.commit(&b_store, &b_changes).expect("commit 2");
    b_backend.paint_with_store(&b_store);
    assert_eq!(b_backend.presenter().cache_len(), 1);
}
