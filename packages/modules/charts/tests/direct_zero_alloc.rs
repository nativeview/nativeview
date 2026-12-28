//! Zero-allocation steady-state wire dispatch & round-trip verification for headless `nativeview-charts`.

use nativeview_charts::direct::DirectChartsEngine;
use nativeview_charts::spec::wire::dispatch_charts_wire;
use nativeview_charts::spec::{
    AxisFormat, AxisLayout, AxisScale, ChartAxis, ChartColorSlot, ChartHeatmapCell, ChartKind,
    ChartPalette, ChartPoint, ChartReferenceLine, ChartSelection, ChartSeries, ChartSeriesKind,
    ChartSpec, ChartTheme, ChartTreemapGroup, ChartTreemapItem, ChartYAxis, TileLabelVisibility, TreemapGroupInput,
    TreemapLayout, TreemapTileInput, TreemapWeighting, WebSvgOptions,
    NV_MOD_CHARTS_METHOD_COMPUTE_NICE_AXIS, NV_MOD_CHARTS_METHOD_DEFAULT_PALETTE,
    NV_MOD_CHARTS_METHOD_FORMAT_AXIS_VALUE, NV_MOD_CHARTS_METHOD_HIT_TEST_CHART,
    NV_MOD_CHARTS_METHOD_LAYOUT_TREEMAP, NV_MOD_CHARTS_METHOD_RENDER_STANDALONE_SVG,
    NV_MOD_CHARTS_METHOD_RENDER_STANDALONE_SVG_THEMED, NV_MOD_CHARTS_METHOD_RENDER_WEB_SVG,
    NV_MOD_CHARTS_METHOD_SELECT_X_TICK_INDICES, NV_MOD_CHARTS_METHOD_TILE_LABEL_VISIBILITY,
};
use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, SliceWriter};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn sample_bar_spec() -> ChartSpec {
    ChartSpec {
        kind: ChartKind::Bar,
        horizontal: false,
        show_grid: true,
        show_axes: true,
        show_legend: true,
        show_bar_labels: false,
        show_crosshair: false,
        y_scale: AxisScale::Linear,
        y_format: AxisFormat::Number,
        y2_scale: AxisScale::Linear,
        y2_format: AxisFormat::Auto,
        weighting: TreemapWeighting::Sqrt,
        y_min: None,
        y_max: None,
        y2_min: None,
        y2_max: None,
        inner_radius_ratio: 0.0,
        padding_angle: 0.0,
        center_metric: String::new(),
        center_label: String::new(),
        x_title: "Quarter".to_owned(),
        y_title: "USD".to_owned(),
        y2_title: String::new(),
        x_labels: vec![
            "Q1".to_owned(),
            "Q2".to_owned(),
            "Q3".to_owned(),
            "Q4".to_owned(),
        ],
        y_labels: Vec::new(),
        series: vec![ChartSeries {
            name: "Revenue".to_owned(),
            color_slot: ChartColorSlot::Series0,
            area_fill: false,
            dashed: false,
            kind: ChartSeriesKind::Inherit,
            y_axis: ChartYAxis::Left,
            smooth: false,
            points: vec![
                ChartPoint { x: 0.0, y: 42.0, label: String::new(), color_slot: None },
                ChartPoint { x: 1.0, y: 58.0, label: String::new(), color_slot: None },
                ChartPoint { x: 2.0, y: 71.0, label: String::new(), color_slot: None },
                ChartPoint { x: 3.0, y: 84.0, label: String::new(), color_slot: None },
            ],
        }],
        reference_lines: vec![ChartReferenceLine {
            axis: ChartAxis::Y,
            value: 75.0,
            color_slot: ChartColorSlot::Threshold,
            dashed: true,
            label: "Goal".to_owned(),
        }],
        treemap_groups: Vec::new(),
        heatmap_cells: Vec::new(),
    }
}

fn sample_heatmap_spec() -> ChartSpec {
    ChartSpec {
        kind: ChartKind::Heatmap,
        horizontal: false,
        show_grid: false,
        show_axes: false,
        show_legend: false,
        show_bar_labels: false,
        show_crosshair: false,
        y_scale: AxisScale::Linear,
        y_format: AxisFormat::Auto,
        y2_scale: AxisScale::Linear,
        y2_format: AxisFormat::Auto,
        weighting: TreemapWeighting::Sqrt,
        y_min: None,
        y_max: None,
        y2_min: None,
        y2_max: None,
        inner_radius_ratio: 0.0,
        padding_angle: 0.0,
        center_metric: String::new(),
        center_label: String::new(),
        x_title: String::new(),
        y_title: String::new(),
        y2_title: String::new(),
        x_labels: vec!["Mon".to_owned(), "Tue".to_owned()],
        y_labels: vec!["API".to_owned(), "DB".to_owned()],
        series: Vec::new(),
        reference_lines: Vec::new(),
        treemap_groups: Vec::new(),
        heatmap_cells: vec![
            ChartHeatmapCell { row: 0, col: 0, value: 12.0, color_slot: ChartColorSlot::Series0, label: "12".to_owned() },
            ChartHeatmapCell { row: 0, col: 1, value: 28.0, color_slot: ChartColorSlot::Series1, label: "28".to_owned() },
            ChartHeatmapCell { row: 1, col: 0, value: 7.0, color_slot: ChartColorSlot::Series0, label: "7".to_owned() },
            ChartHeatmapCell { row: 1, col: 1, value: 41.0, color_slot: ChartColorSlot::Series2, label: "41".to_owned() },
        ],
    }
}

#[test]
fn pod_wire_methods_execute_with_zero_heap_allocations() {
    // Positive control: prove CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // 1. default_palette (POD, 0 allocs across 64 calls)
    let mut req_buf = [0u8; 64];
    let pal_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        ChartTheme::Dark.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut got_pal = None;
    let (_, allocs_pal) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_charts_wire::<DirectChartsEngine>(
                NV_MOD_CHARTS_METHOD_DEFAULT_PALETTE,
                &req_buf[..pal_req_len],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    got_pal = Some(ChartPalette::decode(&mut r).unwrap());
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(allocs_pal, 0, "default_palette wire dispatch must allocate 0 bytes");
    let pal = got_pal.unwrap();
    assert_eq!(pal.bg, nativeview_charts::ChartPalette::DEFAULT_DARK.bg.0);
    assert_eq!(pal.series0, nativeview_charts::ChartPalette::DEFAULT_DARK.series[0].0);

    // 2. tile_label_visibility (POD, 0 allocs across 64 calls)
    let vis_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        w.put_f32(80.0).unwrap();
        w.put_f32(48.0).unwrap();
        w.put_bool(true).unwrap();
        w.written().len()
    };
    let mut got_vis = TileLabelVisibility {
        show_label: false,
        show_detail: false,
    };
    let (_, allocs_vis) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_charts_wire::<DirectChartsEngine>(
                NV_MOD_CHARTS_METHOD_TILE_LABEL_VISIBILITY,
                &req_buf[..vis_req_len],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    got_vis = TileLabelVisibility::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(allocs_vis, 0, "tile_label_visibility wire dispatch must allocate 0 bytes");
    assert!(got_vis.show_label && got_vis.show_detail);
}

#[test]
fn wire_dispatch_roundtrips_svg_treemap_hit_test_and_axes() {
    // 1. render_standalone_svg_themed (bar chart)
    let bar = sample_bar_spec();
    let mut req = ByteWriter::new();
    bar.encode(&mut req).unwrap();
    ChartTheme::Dark.encode(&mut req).unwrap();
    req.put_f32(640.0).unwrap();
    req.put_f32(320.0).unwrap();
    let mut svg_dark = String::new();
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_RENDER_STANDALONE_SVG_THEMED,
        req.as_slice(),
        |reply| {
            svg_dark = std::str::from_utf8(reply).unwrap().to_owned();
        },
    )
    .unwrap();
    assert!(svg_dark.starts_with("<svg "));
    assert!(svg_dark.ends_with("</svg>"));
    assert!(svg_dark.contains("Revenue"));
    assert!(svg_dark.contains("Goal"));

    // 2. render_standalone_svg with explicit light palette
    let light = {
        let mut w = ByteWriter::new();
        ChartTheme::Light.encode(&mut w).unwrap();
        let mut out = None;
        dispatch_charts_wire::<DirectChartsEngine>(
            NV_MOD_CHARTS_METHOD_DEFAULT_PALETTE,
            w.as_slice(),
            |reply| {
                let mut r = ByteReader::new(reply);
                out = Some(ChartPalette::decode(&mut r).unwrap());
                r.finish().unwrap();
            },
        )
        .unwrap();
        out.unwrap()
    };
    let mut req2 = ByteWriter::new();
    bar.encode(&mut req2).unwrap();
    light.encode(&mut req2).unwrap();
    req2.put_f32(640.0).unwrap();
    req2.put_f32(320.0).unwrap();
    let mut svg_light = String::new();
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_RENDER_STANDALONE_SVG,
        req2.as_slice(),
        |reply| {
            svg_light = std::str::from_utf8(reply).unwrap().to_owned();
        },
    )
    .unwrap();
    assert!(svg_light.contains("#ffffff"));
    assert_ne!(svg_dark, svg_light);

    // 3. render_web_svg (heatmap with interactive selection)
    let heatmap = sample_heatmap_spec();
    let mut req3 = ByteWriter::new();
    heatmap.encode(&mut req3).unwrap();
    req3.put_str("Error Heatmap").unwrap();
    req3.put_str("Errors by day").unwrap();
    req3.put_f32(320.0).unwrap();
    req3.put_f32(180.0).unwrap();
    WebSvgOptions {
        interactive: true,
        selected: Some(ChartSelection { group_idx: 1, item_idx: 1 }),
    }
    .encode(&mut req3)
    .unwrap();
    let mut web_svg = String::new();
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_RENDER_WEB_SVG,
        req3.as_slice(),
        |reply| {
            web_svg = std::str::from_utf8(reply).unwrap().to_owned();
        },
    )
    .unwrap();
    assert!(web_svg.contains("var(--nv-chart-"));
    assert!(web_svg.contains("data-selected=\"true\""));
    assert!(web_svg.contains("aria-pressed=\"true\""));

    // 4. layout_treemap
    let groups = vec![
        TreemapGroupInput { group_idx: 0, color_slot: ChartColorSlot::Series0, label: "Core".to_owned() },
        TreemapGroupInput { group_idx: 1, color_slot: ChartColorSlot::Series1, label: "Modules".to_owned() },
    ];
    let items = vec![
        TreemapTileInput { group_idx: 0, item_idx: 0, weight: 60.0, color_slot: ChartColorSlot::Series0, hatched: false, label: "runtime".to_owned(), detail: "60 KB".to_owned() },
        TreemapTileInput { group_idx: 0, item_idx: 1, weight: 30.0, color_slot: ChartColorSlot::Series2, hatched: true, label: "codec".to_owned(), detail: "30 KB".to_owned() },
        TreemapTileInput { group_idx: 1, item_idx: 0, weight: 45.0, color_slot: ChartColorSlot::Series1, hatched: false, label: "charts".to_owned(), detail: "45 KB".to_owned() },
    ];
    let mut req4 = ByteWriter::new();
    groups.encode(&mut req4).unwrap();
    items.encode(&mut req4).unwrap();
    TreemapWeighting::Sqrt.encode(&mut req4).unwrap();
    req4.put_f32(640.0).unwrap();
    req4.put_f32(360.0).unwrap();
    let mut layout = TreemapLayout { groups: Vec::new(), tiles: Vec::new() };
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_LAYOUT_TREEMAP,
        req4.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            layout = TreemapLayout::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(layout.groups.len(), 2);
    assert_eq!(layout.tiles.len(), 3);
    assert!(layout.tiles.iter().all(|t| t.rect.w > 0.0 && t.rect.h > 0.0));

    // 5. hit_test_chart (treemap spec hit + outside miss)
    let tm_spec = ChartSpec {
        kind: ChartKind::Treemap,
        horizontal: false,
        show_grid: false,
        show_axes: false,
        show_legend: false,
        show_bar_labels: false,
        show_crosshair: false,
        y_scale: AxisScale::Linear,
        y_format: AxisFormat::Auto,
        y2_scale: AxisScale::Linear,
        y2_format: AxisFormat::Auto,
        weighting: TreemapWeighting::Raw,
        y_min: None,
        y_max: None,
        y2_min: None,
        y2_max: None,
        inner_radius_ratio: 0.0,
        padding_angle: 0.0,
        center_metric: String::new(),
        center_label: String::new(),
        x_title: String::new(),
        y_title: String::new(),
        y2_title: String::new(),
        x_labels: Vec::new(),
        y_labels: Vec::new(),
        series: Vec::new(),
        reference_lines: Vec::new(),
        treemap_groups: vec![ChartTreemapGroup {
            label: "All".to_owned(),
            color_slot: ChartColorSlot::Series0,
            items: vec![ChartTreemapItem {
                label: "Only".to_owned(),
                detail: "100%".to_owned(),
                weight: 100.0,
                color_slot: ChartColorSlot::Series0,
                hatched: false,
            }],
        }],
        heatmap_cells: Vec::new(),
    };
    let mut req5 = ByteWriter::new();
    tm_spec.encode(&mut req5).unwrap();
    req5.put_f32(400.0).unwrap();
    req5.put_f32(300.0).unwrap();
    req5.put_f32(200.0).unwrap();
    req5.put_f32(150.0).unwrap();
    let mut hit = None;
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_HIT_TEST_CHART,
        req5.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            hit = Option::<ChartSelection>::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(hit, Some(ChartSelection { group_idx: 0, item_idx: 0 }));

    // 6. compute_nice_axis + format_axis_value + select_x_tick_indices
    let mut req6 = ByteWriter::new();
    req6.put_f32(0.0).unwrap();
    req6.put_f32(84.0).unwrap();
    AxisScale::Linear.encode(&mut req6).unwrap();
    AxisFormat::Percent.encode(&mut req6).unwrap();
    req6.put_u32(5).unwrap();
    Option::<f32>::None.encode(&mut req6).unwrap();
    Option::<f32>::None.encode(&mut req6).unwrap();
    let mut axis = AxisLayout { min: 0.0, max: 0.0, scale: AxisScale::Linear, ticks: Vec::new() };
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_COMPUTE_NICE_AXIS,
        req6.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            axis = AxisLayout::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert!(axis.max >= 84.0 && axis.ticks.len() >= 2);
    assert!(axis.ticks.last().unwrap().label.ends_with('%'));

    let mut req7 = ByteWriter::new();
    req7.put_f64(2048.0).unwrap();
    AxisFormat::Bytes.encode(&mut req7).unwrap();
    let mut fmt_val = String::new();
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_FORMAT_AXIS_VALUE,
        req7.as_slice(),
        |reply| {
            fmt_val = std::str::from_utf8(reply).unwrap().to_owned();
        },
    )
    .unwrap();
    assert_eq!(fmt_val, "2KB");

    let mut req8 = ByteWriter::new();
    req8.put_u32(10).unwrap();
    req8.put_f32(200.0).unwrap();
    req8.put_f32(60.0).unwrap();
    let mut idxs: Vec<u32> = Vec::new();
    dispatch_charts_wire::<DirectChartsEngine>(
        NV_MOD_CHARTS_METHOD_SELECT_X_TICK_INDICES,
        req8.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            idxs = Vec::<u32>::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(idxs.first().copied(), Some(0));
    assert_eq!(idxs.last().copied(), Some(9));
    assert!(idxs.len() < 10);

    // 7. Malformed wire rejection
    assert!(dispatch_charts_wire::<DirectChartsEngine>(NV_MOD_CHARTS_METHOD_DEFAULT_PALETTE, &[0u8; 1], |_| unreachable!()).is_err());
    assert!(dispatch_charts_wire::<DirectChartsEngine>(9999, &[], |_| unreachable!()).is_err());
}
