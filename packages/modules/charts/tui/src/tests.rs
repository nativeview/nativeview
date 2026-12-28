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
    assert!(
        !text.contains("Sales"),
        "Chart::title is a11y/tooltip metadata (parity with Skia/Web) and must not duplicate visually: {text}"
    );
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
    let text = render_text(&backend);
    assert!(text.contains("Col00") || text.contains("行00"), "heatmap axes should render: {text}");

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

#[test]
fn chart_title_is_not_duplicated_and_cartesian_pad_y_centers_top_and_bottom_gridlines() {
    use crate::render::{render_chart_surface, ChartRenderParams};

    let spec = ChartSpec::area()
        .show_legend(true)
        .x_labels(["Nov 25", "Dec 1", "Dec 18"])
        .series(ChartSeries::from_ys("L2+ Core %", ChartColorSlot::Series0, [20.0, 60.0, 100.0]));
    let (store, changes, _) = build_chart_scene(
        48,
        10,
        &spec,
        Some(&ChartPalette::DEFAULT_DARK),
        "Duplicate Title Sentinel",
        None,
    );
    let mut backend = TuiBackend::new(48, 10);
    crate::register_on_with_cache(&mut backend, Arc::new(ChartsTuiCache::new(8, 1024 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    let text = render_text(&backend);
    assert!(
        !text.contains("Duplicate Title Sentinel"),
        "Chart::title is a11y metadata only and must not duplicate card headings:\n{text}"
    );
    assert!(text.contains("L2+ Core %"), "legend should render on row 0:\n{text}");

    // Verify Retina pixel mode (38px cell height) centers top/bottom gridlines on the vertical
    // midpoint of row 0 / last row (no stroke clipped at pixel row y = 0).
    let palette = ChartPalette::DEFAULT_DARK;
    let retina = render_chart_surface(ChartRenderParams {
        spec: &spec,
        palette: &palette,
        selected: None,
        hovered: None,
        cols: 48,
        rows: 10,
        rec_px_w: 48 * 18,
        rec_px_h: 10 * 38,
        allow_inner_text: false,
        mode_2027: true,
    })
    .expect("retina surface");
    let bg_px = [palette.bg.r(), palette.bg.g(), palette.bg.b(), palette.bg.a()];
    let top_row_is_bg = (0..retina.px_w as usize).all(|x| {
        let i = x * 4;
        retina.rgba[i..i + 4] == bg_px
    });
    assert!(top_row_is_bg, "Retina pad_y must leave top margin above 100% gridline so strokes never clip at y=0");
    let mid_row_y = (retina.px_h / u32::from(retina.plot_rect.height)) / 2;
    let mid_row_has_ink = (0..retina.px_w as usize).any(|x| {
        let i = (mid_row_y as usize * retina.px_w as usize + x) * 4;
        retina.rgba[i..i + 4] != bg_px
    });
    assert!(mid_row_has_ink, "top gridline should center around mid_row_y={mid_row_y}");

    // Verify half-block mode (2 sub-pixels per row) uses pad_y = 1.0 (half a cell row, NOT 2.0)
    // so bottom baseline lands inside the last plot row rather than leaving it empty.
    let half = render_chart_surface(ChartRenderParams {
        spec: &spec,
        palette: &palette,
        selected: None,
        hovered: None,
        cols: 48,
        rows: 10,
        rec_px_w: 48,
        rec_px_h: 20,
        allow_inner_text: true,
        mode_2027: true,
    })
    .expect("half-block surface");
    let last_cell_top_subpixel = (half.px_h - 2) as usize;
    let has_bottom_ink = (0..half.px_w as usize).any(|x| {
        let i = (last_cell_top_subpixel * half.px_w as usize + x) * 4;
        half.rgba[i..i + 4] != bg_px
    });
    assert!(has_bottom_ink, "half-block bottom baseline must draw inside last plot row");

    // Horizontal bar charts map categories directly onto rows and must NOT apply vertical pad_y
    // (vertical axis spans pixel row 0..px_h cleanly without half-cell top/bottom gaps).
    let hbar = ChartSpec::bar()
        .horizontal(true)
        .x_labels(["Alpha", "Beta"])
        .series(ChartSeries::from_ys("Latency", ChartColorSlot::Series0, [10.0, 20.0]));
    let hsurf = render_chart_surface(ChartRenderParams {
        spec: &hbar,
        palette: &palette,
        selected: None,
        hovered: None,
        cols: 40,
        rows: 6,
        rec_px_w: 40 * 18,
        rec_px_h: 6 * 38,
        allow_inner_text: false,
        mode_2027: true,
    })
    .expect("horizontal bar surface");
    let top_row_has_axis = (0..hsurf.px_w as usize).any(|x| {
        let i = x * 4;
        hsurf.rgba[i..i + 4] != bg_px
    });
    assert!(
        top_row_has_axis,
        "horizontal bar vertical axis must start at y=0 (no spurious pad_y offset)"
    );

    // Composed chart with Area series, smooth spline, selection, and hover crosshair renders
    // distinct pixels when selected/hovered change.
    let comp = ChartSpec::composed()
        .show_crosshair(true)
        .y2_format(nativeview_charts::AxisFormat::Percent)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys("Bars", ChartColorSlot::Series0, [20.0, 40.0, 35.0, 50.0]).as_bar())
        .series(
            ChartSeries::from_ys("Trend", ChartColorSlot::Series1, [10.0, 30.0, 25.0, 45.0])
                .as_area()
                .y_axis(nativeview_charts::ChartYAxis::Right)
                .smooth(true),
        );
    let base = render_chart_surface(ChartRenderParams {
        spec: &comp,
        palette: &palette,
        selected: None,
        hovered: None,
        cols: 48,
        rows: 12,
        rec_px_w: 48 * 8,
        rec_px_h: 12 * 16,
        allow_inner_text: false,
        mode_2027: true,
    })
    .expect("base composed");
    assert!(
        base.labels.iter().any(|l| l.x >= base.plot_rect.x + base.plot_rect.width && l.text.ends_with('%')),
        "composed Y2 chart must stamp secondary right-margin tick labels"
    );
    let sel_hov = render_chart_surface(ChartRenderParams {
        spec: &comp,
        palette: &palette,
        selected: Some(ChartSelection::new(0, 1)),
        hovered: Some(ChartSelection::new(1, 2)),
        cols: 48,
        rows: 12,
        rec_px_w: 48 * 8,
        rec_px_h: 12 * 16,
        allow_inner_text: false,
        mode_2027: true,
    })
    .expect("sel+hov composed");
    assert_ne!(base.rgba, sel_hov.rgba, "TUI selection/hover must visibly highlight composed chart");

    // Single-slice 100% donut renders cleanly with slice legend stamps when show_legend is true.
    let donut = ChartSpec::donut()
        .show_legend(true)
        .pie_slice("Full", 100.0, ChartColorSlot::Series0);
    let dsurf = render_chart_surface(ChartRenderParams {
        spec: &donut,
        palette: &palette,
        selected: None,
        hovered: None,
        cols: 40,
        rows: 12,
        rec_px_w: 40 * 8,
        rec_px_h: 12 * 16,
        allow_inner_text: true,
        mode_2027: true,
    })
    .expect("donut surface");
    assert!(
        dsurf.labels.iter().any(|l| l.y == 0 && l.text.contains("Full")),
        "donut with show_legend must stamp slice legend on row 0"
    );
}
