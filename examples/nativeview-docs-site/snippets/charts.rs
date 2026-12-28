//! Compiled documentation snippets for `packages/modules/charts/docs/*.mdx`.
#![allow(dead_code, non_snake_case)]

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_charts::geometry::{compute_bar_rects, compute_chart_frame, compute_value_axis};
use nativeview_charts::parity::{
    PARITY_HEIGHT, PARITY_WIDTH, canonical_area_spec, canonical_heatmap_spec,
    canonical_parity_palette, canonical_stacked_bar_spec,
};
use nativeview_charts::{
    AxisFormat, AxisScale, CHART_PALETTE_WORDS, ChartColorSlot, ChartEventBufExt,
    ChartHeatmapCell, ChartKind, ChartPalette, ChartReferenceLine, ChartSelection, ChartSeries,
    ChartSpec, ChartTreemapGroup, ChartTreemapItem, ChartValue, TreemapGroupInput,
    TreemapTileInput, TreemapWeighting, WebSvgOptions, chart_select_event, compute_nice_axis,
    format_axis_value, hit_test_chart, layout_treemap, render_standalone_svg,
    select_x_tick_indices, truncate_label, write_web_svg_inner_with_options,
};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_store::{FlatResource, NodeId, Rgba, ValidatedWords};
use nativeview_style::TypedStyle;
use nativeview_ui::prelude::*;
use nativeview_view::{View, component, view};

// region: quickstart
pub fn quickstart_bar_svg() -> String {
    let spec = ChartSpec::bar()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .y_format(AxisFormat::Number)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys(
            "Revenue",
            ChartColorSlot::Series0,
            [42.0, 58.0, 71.0, 84.0],
        ))
        .series(ChartSeries::from_ys(
            "Target",
            ChartColorSlot::Series1,
            [40.0, 55.0, 65.0, 80.0],
        ))
        .reference_line(ChartReferenceLine::y_threshold(75.0, "Goal"));

    let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 320.0);
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
    assert!(svg.contains("Revenue"));
    svg
}
// endregion: quickstart

// region: headless_quickstart
pub fn headless_quickstart() {
    let spec = ChartSpec::bar()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .y_format(AxisFormat::Number)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys(
            "Revenue",
            ChartColorSlot::Series0,
            [42.0, 58.0, 71.0, 84.0],
        ));

    let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 320.0);
    assert!(svg.starts_with("<svg ") && svg.contains("Revenue"));

    let treemap = layout_treemap(
        &[TreemapGroupInput { group_idx: 0, color_slot: ChartColorSlot::Series0, label: "Core" }],
        &[TreemapTileInput {
            group_idx: 0,
            item_idx: 0,
            weight: 60.0,
            color_slot: ChartColorSlot::Series0,
            hatched: false,
            label: "runtime",
            detail: "60 KB",
        }],
        TreemapWeighting::Sqrt,
        640.0,
        360.0,
    );
    assert_eq!(treemap.tiles.len(), 1);
    assert_eq!(format_axis_value(2048.0, AxisFormat::Bytes), "2KB");
}
// endregion: headless_quickstart

// region: standalone_chart_view
#[component]
pub fn RevenueChart() -> impl View {
    let dark_mode = LocalSignal::new(true);
    let quarter_values = LocalSignal::new(vec![42.0_f32, 58.0, 71.0, 84.0]);
    let selected = LocalSignal::new(Some(ChartSelection::new(0, 1)));

    let spec_memo = Memo::new(move || {
        ChartSpec::bar()
            .show_grid(true)
            .show_axes(true)
            .show_legend(true)
            .y_format(AxisFormat::Number)
            .x_labels(["Q1", "Q2", "Q3", "Q4"])
            .series(ChartSeries::from_ys(
                "Revenue",
                ChartColorSlot::Series0,
                quarter_values.get(),
            ))
    });

    view! {
        ChartView(
            test_id: "revenue-chart",
            spec: spec_memo,
            palette: move || if dark_mode.get() { ChartPalette::DEFAULT_DARK } else { ChartPalette::DEFAULT_LIGHT },
            title: "Quarterly Revenue",
            aria_label: "Quarterly revenue bar chart",
            selected: selected.read_only(),
            on_select: move |next: ChartSelection| selected.set(Some(next)),
            nv_style: TypedStyle::new().width_px(640.0).height_px(320.0),
        )
    }
}
// endregion: standalone_chart_view

// region: selection_events
pub fn selection_event_roundtrip() {
    let mut batch = EventBatchBuf::new();
    let clicked = ChartSelection::new(1, 2);
    batch.push_chart_select(SurfaceId::new(1, 0), NodeId::ROOT, TimestampUs(1_000), clicked);

    let validated = batch.as_validated();
    let decoded = validated
        .iter()
        .find_map(|ev| chart_select_event(&ev))
        .expect("selection event present");
    assert_eq!(decoded, clicked);

    let value = ChartValue::default().with_selection(Some(decoded));
    assert_eq!(value.selection(), Some(ChartSelection::new(1, 2)));
}
// endregion: selection_events

// region: web_svg_export
pub fn web_svg_heatmap_export() -> String {
    let spec = ChartSpec::heatmap()
        .x_labels(["Mon", "Tue"])
        .y_labels(["API", "DB"])
        .heatmap_cell(ChartHeatmapCell::new(0, 0, 12.0, ChartColorSlot::Series0).label("12"))
        .heatmap_cell(ChartHeatmapCell::new(0, 1, 28.0, ChartColorSlot::Series1).label("28"))
        .heatmap_cell(ChartHeatmapCell::new(1, 0, 7.0, ChartColorSlot::Series0).label("7"))
        .heatmap_cell(ChartHeatmapCell::new(1, 1, 41.0, ChartColorSlot::Series2).label("41"));

    let mut inner = String::new();
    let opts = WebSvgOptions {
        interactive: true,
        selected: Some(ChartSelection::new(1, 1)),
    };
    write_web_svg_inner_with_options(
        &spec,
        "Error Heatmap",
        "Service errors by day",
        320.0,
        180.0,
        opts,
        &mut inner,
    );
    assert!(inner.contains("var(--nv-chart-"));
    assert!(inner.contains("data-selected=\"true\""));
    assert!(inner.contains("aria-pressed=\"true\""));
    inner
}
// endregion: web_svg_export

// region: cartesian_line
pub fn cartesian_latency_line() -> String {
    let spec = ChartSpec::line()
        .show_legend(true)
        .show_crosshair(true)
        .y_scale(AxisScale::Log10)
        .y_format(AxisFormat::DurationNs)
        .x_title("Time of Day")
        .y_title("Latency")
        .x_labels(["00:00", "06:00", "12:00", "18:00"])
        .series(
            ChartSeries::from_ys(
                "p99",
                ChartColorSlot::Series0,
                [120_000.0, 280_000.0, 840_000.0, 310_000.0],
            )
            .area_fill(true)
            .smooth(true),
        )
        .series(
            ChartSeries::from_ys(
                "p50",
                ChartColorSlot::Series1,
                [45_000.0, 60_000.0, 95_000.0, 52_000.0],
            )
            .dashed(true),
        )
        .reference_line(ChartReferenceLine::y_threshold(1_000_000.0, "1ms SLO"));

    let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 280.0);
    assert!(svg.contains("1ms SLO"));
    svg
}
// endregion: cartesian_line

// region: custom_palette
pub fn custom_ocean_palette() -> ChartPalette {
    let mut ocean = ChartPalette::DEFAULT_DARK;
    ocean.bg = Rgba::rgb(0x0b, 0x13, 0x20);
    ocean.series[0] = Rgba::rgb(0x22, 0xd3, 0xee);
    ocean.threshold = Rgba::rgb(0xf4, 0x3f, 0x5e);

    assert_eq!(ocean.color(ChartColorSlot::Series0), Rgba::rgb(0x22, 0xd3, 0xee));
    assert_eq!(ChartColorSlot::Series0.css_var_name(), "--nv-chart-s0");
    assert_eq!(ChartColorSlot::series(6), ChartColorSlot::Series0);
    ocean
}
// endregion: custom_palette

// region: treemap_example
pub fn treemap_compute_example() -> String {
    let spec = ChartSpec::treemap()
        .weighting(TreemapWeighting::Sqrt)
        .treemap_group(
            ChartTreemapGroup::new("Compute", ChartColorSlot::Series0).items(vec![
                ChartTreemapItem::new("API Nodes", 480.0, ChartColorSlot::Series0)
                    .detail("480 GiB"),
                ChartTreemapItem::new("Workers", 210.0, ChartColorSlot::Series1)
                    .detail("210 GiB")
                    .hatched(true),
            ]),
        )
        .treemap_group(
            ChartTreemapGroup::new("Storage", ChartColorSlot::Series2).items(vec![
                ChartTreemapItem::new("Snapshots", 320.0, ChartColorSlot::Series2)
                    .detail("320 GiB"),
            ]),
        );

    let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 360.0);
    assert!(svg.contains("Compute"));
    assert!(hit_test_chart(&spec, 640.0, 360.0, 120.0, 120.0).is_some());
    svg
}
// endregion: treemap_example

// region: heatmap_example
pub fn heatmap_uptime_example() -> String {
    let spec = ChartSpec::heatmap()
        .x_labels(["US-East", "EU-West"])
        .y_labels(["Auth", "Billing"])
        .heatmap_cell(ChartHeatmapCell::new(0, 0, 99.9, ChartColorSlot::Series1).label("99.9%"))
        .heatmap_cell(ChartHeatmapCell::new(0, 1, 99.4, ChartColorSlot::Series0).label("99.4%"))
        .heatmap_cell(ChartHeatmapCell::new(1, 0, 97.2, ChartColorSlot::Series2).label("97.2%"))
        .heatmap_cell(ChartHeatmapCell::new(1, 1, 94.1, ChartColorSlot::Series4).label("94.1%"));

    let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 480.0, 220.0);
    assert!(svg.contains("US-East") && svg.contains("99.9%"));
    assert!(hit_test_chart(&spec, 480.0, 220.0, 200.0, 100.0).is_some());
    svg
}
// endregion: heatmap_example

// region: axes_helpers
pub fn axes_formatting_example() {
    let axis = compute_nice_axis(0.0, 84.0, AxisScale::Linear, AxisFormat::Percent, 5, None, None);
    assert!(axis.max >= 84.0);
    assert!((axis.map(axis.max) - 1.0).abs() < 1e-6);

    assert_eq!(format_axis_value(2_048.0, AxisFormat::Bytes), "2KB");
    assert_eq!(format_axis_value(1_500_000.0, AxisFormat::DurationNs), "1.5ms");

    let visible_x = select_x_tick_indices(24, 300.0, 60.0);
    assert!(visible_x.len() <= 6);
    assert_eq!(visible_x.first(), Some(&0));
    assert_eq!(visible_x.last(), Some(&23));
    assert_eq!(truncate_label("VeryLongServiceName", 8), "VeryLon…");
}
// endregion: axes_helpers

// region: headless_geometry_test
pub fn headless_geometry_verification() {
    let spec = ChartSpec::bar()
        .x_labels(["A", "B", "C"])
        .series(ChartSeries::from_ys("Count", ChartColorSlot::Series0, [10.0, 25.0, 15.0]));

    let frame = compute_chart_frame(&spec, 480.0, 240.0);
    let axis = compute_value_axis(&spec, 5);
    let bars = compute_bar_rects(&spec, frame.plot, &axis);

    assert_eq!(bars.len(), 3);
    assert!(bars[1].h > bars[0].h && bars[1].h > bars[2].h);
    assert_eq!(
        hit_test_chart(
            &spec,
            480.0,
            240.0,
            bars[1].x + bars[1].w * 0.5,
            bars[1].y + bars[1].h * 0.5,
        ),
        Some(ChartSelection::new(0, 1)),
    );
    assert_eq!(hit_test_chart(&spec, 480.0, 240.0, -10.0, -10.0), None);
}
// endregion: headless_geometry_test

// region: flat_resource_validation
pub fn flat_resource_validation() {
    let spec = ChartSpec::area()
        .show_legend(true)
        .series(ChartSeries::from_ys("CPU", ChartColorSlot::Series0, [20.0, 45.0, 35.0]));

    let mut words = Vec::new();
    assert!(spec.write_words(&mut words));
    assert!(ChartSpec::validate(&words));

    let validated = ValidatedWords::<ChartSpec>::try_new(&words).expect("valid spec words");
    let view = ChartSpec::view(validated);
    assert_eq!(view.kind(), ChartKind::Area);
    assert_ne!(view.content_hash(), 0);
    assert_eq!(view.to_owned().series.len(), 1);

    let mut pal_words = Vec::new();
    assert!(ChartPalette::DEFAULT_DARK.write_words(&mut pal_words));
    assert_eq!(pal_words.len(), CHART_PALETTE_WORDS);
    assert!(ChartPalette::validate(&pal_words));
}
// endregion: flat_resource_validation

// region: parity_fixtures
pub fn parity_fixtures_smoke() {
    let palette = canonical_parity_palette();
    let specs = [
        canonical_stacked_bar_spec(),
        canonical_area_spec(),
        canonical_heatmap_spec(),
    ];
    for spec in &specs {
        let svg = render_standalone_svg(spec, &palette, PARITY_WIDTH as f32, PARITY_HEIGHT as f32);
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
    }
}
// endregion: parity_fixtures
