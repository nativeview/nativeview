//! Comprehensive tests for interactive `nativeview-charts` capabilities:
//! - Pie & Donut layout, single-slice 100% full circle, paddingAngle, center metric, polar hit-test
//! - Composed mixed bars + smooth lines with dual left/right Y-axes
//! - Cartesian `hit_test_chart()` & `hit_test_chart_detail()` across Bar, StackedBar, Line, Area, Sparkline
//! - Fritsch–Carlson monotone cubic curve interpolation (zero overshoot on monotonic & step data)
//! - Per-point / per-bar color overrides and bar-end value labels
//! - `ChartEvent::{Select, Hover, HoverLeave}` wire roundtrip
//! - Degenerate / empty / single-point / negative / NaN edge cases

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_charts::geometry::{
    compute_bar_rects_dual, compute_chart_frame, compute_line_series_dual,
    compute_monotone_cubic_segments, compute_pie_layout, compute_secondary_value_axis,
    compute_value_axis, sample_cubic_polyline,
};
use nativeview_charts::{
    AxisFormat, AxisScale, Chart, ChartColorSlot, ChartEvent, ChartEventBufExt, ChartHoverEvent,
    ChartKind, ChartPalette, ChartPoint, ChartReferenceLine, ChartSelection, ChartSeries,
    ChartSpec, ChartValue, ChartYAxis, WebSvgOptions, chart_hover_event, chart_hover_of,
    decode_chart_hover, hit_test_chart, hit_test_chart_detail, render_standalone_svg,
    write_web_svg_inner_with_options,
};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ValidatedWords};

#[test]
fn pie_and_donut_roundtrip_render_and_polar_hit_test() {
    let donut = ChartSpec::donut()
        .show_legend(true)
        .padding_angle(3.0)
        .inner_radius_ratio(0.55)
        .center_metric("$128k", "Total MRR")
        .pie_slice("Pro", 50.0, ChartColorSlot::Series0)
        .pie_slice("Team", 30.0, ChartColorSlot::Series1)
        .pie_slice("Enterprise", 20.0, ChartColorSlot::Series2);

    // FlatResource encode/validate/decode roundtrip.
    let mut words = Vec::new();
    assert!(donut.write_words(&mut words));
    let vw = ValidatedWords::<ChartSpec>::try_new(&words).expect("valid donut words");
    assert_eq!(ChartSpec::view(vw).to_owned(), donut);

    // Standalone + Web SVG emit center metric & interactive slice attributes.
    let svg = render_standalone_svg(&donut, &ChartPalette::DEFAULT_DARK, 320.0, 320.0);
    assert!(svg.contains("$128k"));
    assert!(svg.contains("Total MRR"));
    assert!(svg.contains("<path "));

    let mut web_svg = String::new();
    write_web_svg_inner_with_options(
        &donut,
        "Revenue",
        "Revenue donut",
        320.0,
        320.0,
        WebSvgOptions { interactive: true, selected: Some(ChartSelection::new(0, 1)) },
        &mut web_svg,
    );
    assert!(web_svg.contains("nv-ch-slice"));
    assert!(web_svg.contains("data-selected=\"true\""));
    assert!(web_svg.contains("aria-pressed=\"true\""));

    // Polar hit-testing: center hole returns None, each slice midpoint hits its exact index.
    let frame = compute_chart_frame(&donut, 320.0, 320.0);
    let layout = compute_pie_layout(&donut, frame.plot);
    assert_eq!(layout.slices.len(), 3);
    assert_eq!(hit_test_chart(&donut, 320.0, 320.0, layout.cx, layout.cy), None);
    for (idx, slice) in layout.slices.iter().enumerate() {
        let (ax, ay) = slice.mid_anchor(layout.cx, layout.cy, layout.inner_radius, layout.outer_radius);
        let hit = hit_test_chart_detail(&donut, 320.0, 320.0, ax, ay).expect("slice hit");
        assert_eq!(hit.selection, ChartSelection::new(0, idx as u16));
        assert_eq!(hit.kind, ChartKind::Donut);
    }

    // Single-slice 100% pie/donut renders without degenerate arc and hits slice 0 everywhere in ring.
    let single = ChartSpec::donut().pie_slice("Only", 42.0, ChartColorSlot::Series3);
    let single_svg = render_standalone_svg(&single, &ChartPalette::DEFAULT_LIGHT, 200.0, 200.0);
    assert!(single_svg.contains("fill-rule=\"evenodd\""));
    let s_frame = compute_chart_frame(&single, 200.0, 200.0);
    let s_layout = compute_pie_layout(&single, s_frame.plot);
    assert!(s_layout.slices[0].is_full_circle);
    let (ax, ay) = s_layout.slices[0].mid_anchor(
        s_layout.cx,
        s_layout.cy,
        s_layout.inner_radius,
        s_layout.outer_radius,
    );
    assert_eq!(hit_test_chart(&single, 200.0, 200.0, ax, ay), Some(ChartSelection::new(0, 0)));
}

#[test]
fn composed_dual_axis_mixed_bars_and_smooth_lines_roundtrip_and_hit_test() {
    let spec = ChartSpec::composed()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .show_bar_labels(true)
        .y_format(AxisFormat::Number)
        .y2_format(AxisFormat::Percent)
        .y_title("Orders")
        .y2_title("Conversion")
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(
            ChartSeries::new("Orders", ChartColorSlot::Series0)
                .as_bar()
                .points(vec![
                    ChartPoint::new(0.0, 120.0),
                    ChartPoint::new(1.0, 180.0).with_color_slot(ChartColorSlot::Series4),
                    ChartPoint::new(2.0, 240.0),
                    ChartPoint::new(3.0, 300.0),
                ]),
        )
        .series(
            ChartSeries::from_ys("Conv %", ChartColorSlot::Series1, [12.0, 24.0, 28.0, 38.0])
                .as_line()
                .smooth(true)
                .secondary_axis(true),
        )
        .reference_line(ChartReferenceLine::y2_threshold(30.0, "Target 30%"));

    assert!(spec.has_secondary_y_axis());

    let mut words = Vec::new();
    assert!(spec.write_words(&mut words));
    let vw = ValidatedWords::<ChartSpec>::try_new(&words).expect("valid composed");
    assert_eq!(ChartSpec::view(vw).to_owned(), spec);

    let frame = compute_chart_frame(&spec, 640.0, 320.0);
    let left_axis = compute_value_axis(&spec, 5);
    let right_axis = compute_secondary_value_axis(&spec, 5);
    assert!(left_axis.max >= 300.0);
    assert!(right_axis.max >= 38.0 && right_axis.max <= 60.0);

    let bars = compute_bar_rects_dual(&spec, frame.plot, &left_axis, &right_axis);
    assert_eq!(bars.len(), 4);
    assert_eq!(bars[1].color_slot, ChartColorSlot::Series4, "per-bar color override preserved");
    assert_eq!(bars[0].y_axis, ChartYAxis::Left);

    let lines = compute_line_series_dual(&spec, frame.plot, &left_axis, &right_axis);
    assert!(lines[0].is_empty(), "bar series has no polyline");
    assert_eq!(lines[1].len(), 4);

    // Hit-test foreground line point directly.
    let (lx, ly) = lines[1][2];
    let line_hit = hit_test_chart_detail(&spec, 640.0, 320.0, lx, ly).expect("line hit");
    assert_eq!(line_hit.selection, ChartSelection::new(1, 2));

    // Hit-test bar bottom (far from line point) hits bar series 0.
    let b0 = bars[0];
    let bar_hit = hit_test_chart_detail(&spec, 640.0, 320.0, b0.x + b0.w * 0.5, b0.y + b0.h - 2.0)
        .expect("bar hit");
    assert_eq!(bar_hit.selection, ChartSelection::new(0, 0));

    // SVG contains smooth cubic curve `C`, right-axis title, target label, and bar-end labels.
    let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 320.0);
    assert!(svg.contains(" C"), "smooth series emits cubic Bezier segments");
    assert!(svg.contains("Conversion"));
    assert!(svg.contains("Target 30%"));
    assert!(svg.contains("300"));
}

#[test]
fn cartesian_hit_testing_covers_bar_stacked_bar_line_area_and_sparkline() {
    // Bar
    let bar = ChartSpec::bar()
        .x_labels(["A", "B", "C"])
        .series(ChartSeries::from_ys("S0", ChartColorSlot::Series0, [20.0, 60.0, 40.0]))
        .series(ChartSeries::from_ys("S1", ChartColorSlot::Series1, [30.0, 50.0, 80.0]));
    let frame = compute_chart_frame(&bar, 480.0, 240.0);
    let axis = compute_value_axis(&bar, 5);
    let rects = compute_bar_rects_dual(&bar, frame.plot, &axis, &axis);
    for r in &rects {
        let hit = hit_test_chart(&bar, 480.0, 240.0, r.x + r.w * 0.5, r.y + r.h * 0.5);
        assert_eq!(hit, Some(ChartSelection::new(r.series_idx as u16, r.point_idx as u16)));
    }

    // StackedBar
    let stacked = ChartSpec::stacked_bar()
        .x_labels(["X", "Y"])
        .series(ChartSeries::from_ys("A", ChartColorSlot::Series0, [40.0, 20.0]))
        .series(ChartSeries::from_ys("B", ChartColorSlot::Series1, [30.0, 50.0]));
    let s_frame = compute_chart_frame(&stacked, 400.0, 200.0);
    let s_axis = compute_value_axis(&stacked, 5);
    let s_rects = compute_bar_rects_dual(&stacked, s_frame.plot, &s_axis, &s_axis);
    for r in &s_rects {
        assert_eq!(
            hit_test_chart(&stacked, 400.0, 200.0, r.x + r.w * 0.5, r.y + r.h * 0.5),
            Some(ChartSelection::new(r.series_idx as u16, r.point_idx as u16))
        );
    }

    // Line, Area, Sparkline
    for kind in [ChartKind::Line, ChartKind::Area, ChartKind::Sparkline] {
        let spec = ChartSpec::new(kind)
            .series(ChartSeries::from_ys("Top", ChartColorSlot::Series0, [80.0, 90.0, 70.0]))
            .series(ChartSeries::from_ys("Bot", ChartColorSlot::Series1, [10.0, 20.0, 15.0]));
        let f = compute_chart_frame(&spec, 300.0, 140.0);
        let a = compute_value_axis(&spec, 5);
        let lines = compute_line_series_dual(&spec, f.plot, &a, &a);
        for (si, pts) in lines.iter().enumerate() {
            for (pi, &(px, py)) in pts.iter().enumerate() {
                let hit = hit_test_chart_detail(&spec, 300.0, 140.0, px, py).expect("point hit");
                assert_eq!(hit.selection, ChartSelection::new(si as u16, pi as u16));
            }
        }
    }
}

#[test]
fn monotone_cubic_preserves_monotonicity_without_overshoot_and_handles_edge_cases() {
    // Empty & single point produce 0 segments cleanly.
    assert!(compute_monotone_cubic_segments(&[]).is_empty());
    assert!(compute_monotone_cubic_segments(&[(10.0, 20.0)]).is_empty());

    // Step function (0, 0, 100, 100) must NEVER overshoot above 100 or undershoot below 0.
    let step = [(0.0, 0.0), (100.0, 0.0), (200.0, 100.0), (300.0, 100.0)];
    let segs = compute_monotone_cubic_segments(&step);
    assert_eq!(segs.len(), 3);
    let sampled = sample_cubic_polyline(&segs, 16);
    for &(_, y) in &sampled {
        assert!((-1e-4..=100.0001).contains(&y), "monotone cubic overshot step bounds: y={y}");
    }
}

#[test]
fn hover_events_and_table_state_roundtrip_and_degenerate_series_stay_safe() {
    let mut batch = EventBatchBuf::new();
    let ev = ChartHoverEvent {
        selection: ChartSelection::new(1, 4),
        anchor_x: 123.5,
        anchor_y: 45.25,
        value: 99.75,
    };
    batch.push_chart_hover(SurfaceId::ROOT, NodeId::new(7, 0), TimestampUs(100), ev);
    batch.push_chart_hover_leave(SurfaceId::ROOT, NodeId::new(7, 0), TimestampUs(200));

    let validated = batch.as_validated();
    let mut iter = validated.iter();
    let first = iter.next().expect("hover event");
    assert_eq!(chart_hover_event(&first), Some(ev));
    assert_eq!(decode_chart_hover(&first.payload()), Some(ev));
    let second = iter.next().expect("hover leave");
    assert_eq!(second.as_event::<ChartEvent>(Chart::KEY), Some(ChartEvent::HoverLeave));

    // ChartValue hover fields roundtrip through NodeStore.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    ChartValue {
        spec: Some(ChartSpec::pie()),
        ..Default::default()
    }
    .with_hovered(Some(ChartSelection::new(0, 2)))
    .write(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());
    let row = store.try_row::<Chart>(n).expect("row");
    assert_eq!(chart_hover_of(row), Some(ChartSelection::new(0, 2)));

    // Degenerate / empty / negative / NaN specs never panic on hit-test or SVG export.
    let empty_pie = ChartSpec::pie();
    assert_eq!(hit_test_chart(&empty_pie, 200.0, 200.0, 100.0, 100.0), None);
    let _ = render_standalone_svg(&empty_pie, &ChartPalette::DEFAULT_DARK, 200.0, 200.0);

    let nan_pie = ChartSpec::donut()
        .pie_slice("Neg", -10.0, ChartColorSlot::Series0)
        .pie_slice("NaN", f32::NAN, ChartColorSlot::Series1)
        .pie_slice("Zero", 0.0, ChartColorSlot::Series2);
    assert_eq!(hit_test_chart(&nan_pie, 200.0, 200.0, 100.0, 100.0), None);
    let _ = render_standalone_svg(&nan_pie, &ChartPalette::DEFAULT_LIGHT, 200.0, 200.0);

    let neg_bar = ChartSpec::bar()
        .show_bar_labels(true)
        .series(ChartSeries::from_ys("Delta", ChartColorSlot::Series4, [-40.0, 0.0, -15.0, 25.0]));
    let svg = render_standalone_svg(&neg_bar, &ChartPalette::DEFAULT_DARK, 320.0, 200.0);
    assert!(svg.contains("-40"));

    // Standalone Log10 stacked bar (`40 + 60 = 100`) reserves a positive baseline below 40 so
    // neither segment collapses to minimum 1px height.
    let log_stack = ChartSpec::stacked_bar()
        .y_scale(AxisScale::Log10)
        .x_labels(["Q1"])
        .series(ChartSeries::from_ys("Base", ChartColorSlot::Series0, [40.0]))
        .series(ChartSeries::from_ys("Top", ChartColorSlot::Series1, [60.0]));
    let ls_frame = compute_chart_frame(&log_stack, 320.0, 220.0);
    let ls_ax = compute_value_axis(&log_stack, 5);
    assert!(ls_ax.min < 40.0 && ls_ax.max >= 100.0, "log stack domain: {ls_ax:?}");
    let ls_bars = compute_bar_rects_dual(&log_stack, ls_frame.plot, &ls_ax, &ls_ax);
    assert_eq!(ls_bars.len(), 2);
    assert!(ls_bars[0].h > 20.0 && ls_bars[1].h > 20.0, "log stack segments must not collapse: {ls_bars:?}");

    // Dual-axis Composed Log10 stacked bars on both Y1 (`10 + 90`) and Y2 (`40 + 60`), plus
    // standalone Line with right-assigned series still mapping onto Y1 domain cleanly.
    let comp_log = ChartSpec::composed()
        .y_scale(AxisScale::Log10)
        .y2_scale(AxisScale::Log10)
        .x_labels(["A"])
        .series(ChartSeries::from_ys("L1", ChartColorSlot::Series0, [10.0]).as_stacked_bar())
        .series(ChartSeries::from_ys("L2", ChartColorSlot::Series1, [90.0]).as_stacked_bar())
        .series(ChartSeries::from_ys("R1", ChartColorSlot::Series2, [40.0]).as_stacked_bar().secondary_axis(true))
        .series(ChartSeries::from_ys("R2", ChartColorSlot::Series3, [60.0]).as_stacked_bar().secondary_axis(true));
    let cl_frame = compute_chart_frame(&comp_log, 360.0, 220.0);
    let cl_y1 = compute_value_axis(&comp_log, 5);
    let cl_y2 = compute_secondary_value_axis(&comp_log, 5);
    assert!(cl_y1.min < 10.0 && cl_y1.max >= 100.0);
    assert!(cl_y2.min < 40.0 && cl_y2.max >= 100.0);
    let cl_bars = compute_bar_rects_dual(&comp_log, cl_frame.plot, &cl_y1, &cl_y2);
    assert_eq!(cl_bars.len(), 4);
    assert!(cl_bars.iter().all(|b| b.h > 20.0), "all dual-axis log-stack bars must have visible height: {cl_bars:?}");

    let standalone_right_line = ChartSpec::line()
        .series(ChartSeries::from_ys("S", ChartColorSlot::Series0, [25.0, 75.0]).secondary_axis(true));
    let sr_ax = compute_value_axis(&standalone_right_line, 5);
    assert!(sr_ax.max >= 75.0, "standalone line must include right-assigned series in Y1 domain: {sr_ax:?}");
}

#[test]
fn web_svg_tooltips_paint_above_series_and_marks_have_accessible_names() {
    use nativeview_charts::{ChartReferenceLine, WebSvgOptions, write_web_svg_inner_with_options};

    let bar = ChartSpec::bar()
        .show_crosshair(true)
        .x_labels(["Q1", "Q2"])
        .series(ChartSeries::from_ys("Revenue", ChartColorSlot::Series0, [40.0, 80.0]))
        .reference_line(ChartReferenceLine::y_threshold(60.0, "Goal"));
    let mut svg = String::new();
    write_web_svg_inner_with_options(
        &bar,
        "Rev",
        "Revenue chart",
        480.0,
        240.0,
        WebSvgOptions { interactive: true, selected: None },
        &mut svg,
    );
    let band_pos = svg.find("class=\"nv-ch-band\"").expect("hit band present");
    let bar_pos = svg.find("class=\"nv-ch-tile\"").expect("bar tile present");
    let ref_pos = svg.find("Goal").expect("reference line present");
    let tip_pos = svg.find("class=\"nv-ch-tip\"").expect("tooltip card present");
    assert!(band_pos < bar_pos, "hit band must stay beneath clickable bars");
    assert!(bar_pos < tip_pos && ref_pos < tip_pos, "tooltip card must paint above bars and ref lines");
    assert!(svg.contains("aria-label=\"Revenue, Q1: 40\""), "{svg}");
    assert!(svg.contains("<title>Revenue, Q1: 40</title>"), "{svg}");

    let line = ChartSpec::line()
        .show_crosshair(true)
        .x_labels(["Mon", "Tue"])
        .series(ChartSeries::from_ys("Latency", ChartColorSlot::Series1, [12.0, 28.0]));
    let mut lsvg = String::new();
    write_web_svg_inner_with_options(
        &line,
        "Lat",
        "Latency chart",
        480.0,
        240.0,
        WebSvgOptions { interactive: true, selected: None },
        &mut lsvg,
    );
    let poly_pos = lsvg.find("<polyline").expect("polyline");
    let ltip_pos = lsvg.find("class=\"nv-ch-tip\"").expect("line tooltip");
    assert!(poly_pos < ltip_pos, "line tooltip must paint above curves");
    assert!(lsvg.contains("aria-label=\"Latency, Mon: 12\""), "{lsvg}");
    assert!(lsvg.contains("<title>Latency, Mon: 12</title>"), "{lsvg}");
}
