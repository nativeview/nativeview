use super::*;
use nativeview_abi::Xxh64Hasher;
use nativeview_store::{ChangeSet, FlatResource, NodeStore, ValidatedWords};

fn sign_words(words: &mut [u32]) {
    let mut h = Xxh64Hasher::new(0);
    for &w in &words[3..] {
        h.update_u32(w);
    }
    let digest = h.digest();
    words[1] = digest as u32;
    words[2] = (digest >> 32) as u32;
}

#[test]
fn codec_desc_matches_flat_resource_and_roundtrips_all_seven_chart_kinds() {
    assert_eq!(nativeview_abi::Key64::of(CHART_SPEC_CODEC_DESC.kind_name), ChartSpec::KIND);
    assert_eq!(CHART_SPEC_CODEC_DESC.max_ops as usize, MAX_CHART_OPS);
    assert_eq!(CHART_SPEC_CODEC_DESC.header.len(), 9);
    assert_eq!(CHART_SPEC_CODEC_DESC.ops.len(), 10);

    let cases = vec![
        (
            "bar",
            ChartSpec::bar()
                .show_legend(true)
                .x_title("Quarter")
                .y_title("Revenue")
                .x_labels(["Q1", "Q2", "Q3"])
                .series(ChartSeries::from_ys("Core", ChartColorSlot::Series0, [10.0, 20.0, 30.0])),
        ),
        (
            "horizontal-bar",
            ChartSpec::bar()
                .horizontal(true)
                .x_title("Latency (ms)")
                .y_title("Host")
                .x_labels(["Web", "Skia"])
                .series(ChartSeries::from_ys("P95", ChartColorSlot::Series1, [1.2, 0.8])),
        ),
        (
            "stacked-bar",
            ChartSpec::stacked_bar()
                .show_legend(true)
                .y_format(AxisFormat::Percent)
                .x_labels(["A", "B"])
                .series(ChartSeries::from_ys("Pass", ChartColorSlot::Series1, [70.0, 85.0]))
                .series(ChartSeries::from_ys("Warn", ChartColorSlot::Series2, [20.0, 10.0])),
        ),
        (
            "line",
            ChartSpec::line()
                .show_legend(true)
                .y_format(AxisFormat::Percent)
                .y_bounds(Some(0.0), Some(100.0))
                .x_title("Month")
                .y_title("Coverage")
                .x_labels(["Jan", "Feb", "Mar", "Apr"])
                .series(ChartSeries::from_ys("L2+", ChartColorSlot::Series0, [20.0, 45.0, 72.0, 88.0]).area_fill(true))
                .series(ChartSeries::from_ys("L3+", ChartColorSlot::Series1, [5.0, 12.0, 28.0, 40.0]).dashed(true))
                .reference_line(ChartReferenceLine::y_threshold(80.0, "Target 80%")),
        ),
        (
            "area",
            ChartSpec::area()
                .x_labels(["T1", "T2", "T3"])
                .series(ChartSeries::from_ys("CPU", ChartColorSlot::Series3, [15.0, 42.0, 29.0])),
        ),
        (
            "sparkline",
            ChartSpec::sparkline()
                .series(ChartSeries::from_ys("", ChartColorSlot::Series0, [1.0, 4.0, 2.0, 5.0])),
        ),
        (
            "treemap",
            ChartSpec::treemap()
                .weighting(TreemapWeighting::Raw)
                .treemap_group(
                    ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                        ChartTreemapItem::new("store", 100.0, ChartColorSlot::Series1).detail("L2"),
                        ChartTreemapItem::new("proto", 25.0, ChartColorSlot::Threshold)
                            .detail("L1")
                            .hatched(true),
                    ]),
                )
                .treemap_group(
                    ChartTreemapGroup::new("Mods", ChartColorSlot::Series4).items(vec![
                        ChartTreemapItem::new("charts", 60.0, ChartColorSlot::Series5).detail("L2"),
                    ]),
                ),
        ),
        (
            "heatmap",
            ChartSpec::heatmap()
                .x_title("Backends")
                .y_title("Modules")
                .x_labels(["Web", "Skia"])
                .y_labels(["Charts", "Gauge"])
                .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
                .heatmap_cell(ChartHeatmapCell::new(1, 1, 3.0, ChartColorSlot::Series0).label("L3")),
        ),
    ];

    for (name, spec) in &cases {
        let mut words = Vec::new();
        assert!(spec.write_words(&mut words), "{name} write_words failed");
        let vw = ValidatedWords::<ChartSpec>::try_new(&words)
            .unwrap_or_else(|| panic!("{name} failed validate"));
        let view = ChartSpec::view(vw);
        assert_eq!(view.content_hash(), spec.content_hash(), "{name} content_hash mismatch");
        assert_eq!(view.to_owned(), *spec, "{name} roundtrip mismatch");

        // Truncated, hash-spoofed, and trailing-word buffers are rejected cleanly.
        for cut in 0..words.len() {
            assert!(!ChartSpec::validate(&words[..cut]), "{name} cut {cut} must fail");
        }
        let mut spoofed = words.clone();
        spoofed[1] ^= 1;
        assert!(!ChartSpec::validate(&spoofed), "{name} spoofed hash must fail");
        let mut trailing = words.clone();
        trailing.push(0);
        assert!(!ChartSpec::validate(&trailing), "{name} trailing word must fail");
    }
}

#[test]
fn write_words_truncates_on_every_failure_and_validate_rejects_out_of_bounds_ops() {
    let prefix = [0xDEAD_BEEFu32, 0xCAFE_BABEu32];

    // 1. NaN data point, oversized series/groups/x_labels, out-of-range heatmap cell, invalid ref axis.
    let bad_specs = [
        ChartSpec::line().series(ChartSeries::from_ys("Bad", ChartColorSlot::Series0, [1.0, f32::NAN])),
        ChartSpec::line().y_bounds(Some(f32::INFINITY), None),
        ChartSpec::heatmap().heatmap_cell(ChartHeatmapCell::new(MAX_HEATMAP_DIM, 0, 1.0, ChartColorSlot::Series0)),
        ChartSpec::heatmap().heatmap_cell(ChartHeatmapCell::new(0, MAX_HEATMAP_DIM, 1.0, ChartColorSlot::Series0)),
        ChartSpec::line().reference_line(ChartReferenceLine {
            axis: 99,
            value: 10.0,
            color_slot: ChartColorSlot::Threshold,
            dashed: true,
            label: "bad".to_owned(),
        }),
        ChartSpec::bar().x_labels((0..=MAX_AXIS_LABELS).map(|i| i.to_string())),
        {
            let mut s = ChartSpec::bar();
            for i in 0..=MAX_CHART_SERIES {
                s.series.push(ChartSeries::new(format!("s{i}"), ChartColorSlot::Series0));
            }
            s
        },
        {
            let mut s = ChartSpec::treemap();
            for i in 0..=MAX_TREEMAP_GROUPS {
                s.treemap_groups.push(ChartTreemapGroup::new(format!("g{i}"), ChartColorSlot::Series0));
            }
            s
        },
    ];
    for (idx, bad) in bad_specs.iter().enumerate() {
        let mut out = prefix.to_vec();
        assert!(!bad.write_words(&mut out), "bad spec #{idx} must fail write_words");
        assert_eq!(out, prefix, "bad spec #{idx} must truncate buffer back to start");
    }

    // 2. Direct signed-buffer validation checks for op-level bounds, color slots, and flags.
    let base_header = [1u32, 0, 0, ChartKind::Line as u32, 0, 0, 0, 0, 0, 0];
    let bad_ops: &[&[u32]] = &[
        // OP_AXIS_LABEL: axis > 7
        &[1, 8, 0, 0],
        // OP_AXIS_LABEL: idx >= 4096
        &[1, AXIS_X, MAX_AXIS_LABELS as u32, 0],
        // OP_SERIES_META: series_idx >= 256
        &[2, MAX_CHART_SERIES as u32, 0, 0, 0],
        // OP_SERIES_META: invalid color_slot
        &[2, 0, ChartColorSlot::COUNT as u32, 0, 0],
        // OP_SERIES_META: invalid flags (outside 0x7f) & reserved kind bits (5..=7)
        &[2, 0, 0, 1 << 7, 0],
        &[2, 0, 0, 5 << 4, 0],
        // OP_DATA_POINT: series_idx >= 256
        &[3, MAX_CHART_SERIES as u32, 0.0f32.to_bits(), 1.0f32.to_bits(), 0],
        // OP_REFERENCE_LINE: axis > 1
        &[4, 2, 1.0f32.to_bits(), 0, 0, 0],
        // OP_REFERENCE_LINE: invalid color_slot
        &[4, AXIS_Y, 1.0f32.to_bits(), ChartColorSlot::COUNT as u32, 0, 0],
        // OP_REFERENCE_LINE: invalid flags
        &[4, AXIS_Y, 1.0f32.to_bits(), 0, 1 << 3, 0],
        // OP_TREEMAP_GROUP: group_idx >= 256
        &[5, MAX_TREEMAP_GROUPS as u32, 0, 0, 0],
        // OP_TREEMAP_GROUP: non-zero reserved flags
        &[5, 0, 0, 1, 0],
        // OP_TREEMAP_TILE: group_idx >= 256
        &[6, MAX_TREEMAP_GROUPS as u32, 1.0f32.to_bits(), 0, 0, 0, 0],
        // OP_TREEMAP_TILE: invalid flags
        &[6, 0, 1.0f32.to_bits(), 0, 1 << 2, 0, 0],
        // OP_HEATMAP_CELL: row >= 1024
        &[7, MAX_HEATMAP_DIM, 0, 1.0f32.to_bits(), 0, 0, 0],
        // OP_HEATMAP_CELL: col >= 1024 (guards wasm32 u32::MAX + 1 overflow)
        &[7, 0, u32::MAX, 1.0f32.to_bits(), 0, 0, 0],
        // OP_HEATMAP_CELL: invalid color_slot
        &[7, 0, 0, 1.0f32.to_bits(), 99, 0, 0],
        // OP_HEATMAP_CELL: non-zero reserved flags
        &[7, 0, 0, 1.0f32.to_bits(), 0, 1, 0],
    ];
    for (idx, op) in bad_ops.iter().enumerate() {
        let mut words = base_header.to_vec();
        words.extend_from_slice(op);
        sign_words(&mut words);
        assert!(!ChartSpec::validate(&words), "signed bad op #{idx} must fail validate");
    }
}

#[test]
fn axes_handle_nan_negative_zero_constant_subunit_log10_inverted_bounds_and_f32_max() {
    // Percent & linear standard case
    let pct = compute_nice_axis(0.0, 93.0, AxisScale::Linear, AxisFormat::Percent, 5, None, Some(100.0));
    assert_eq!(pct.ticks.first().map(|t| t.label.as_str()), Some("0%"));
    assert_eq!(pct.ticks.last().map(|t| t.label.as_str()), Some("100%"));

    // NaN inputs stay finite
    let nan = compute_nice_axis(f32::NAN, f32::NAN, AxisScale::Linear, AxisFormat::Auto, 5, None, None);
    assert!(nan.min.is_finite() && nan.max.is_finite() && nan.max > nan.min);

    // Constant zero and constant positive/negative
    let z = compute_nice_axis(0.0, 0.0, AxisScale::Linear, AxisFormat::Number, 5, None, None);
    assert_eq!(z.min, 0.0);
    assert!(z.max > 0.0);
    let neg = compute_nice_axis(-50.0, -10.0, AxisScale::Linear, AxisFormat::Number, 5, None, None);
    assert!(neg.min <= -50.0 && neg.max >= -10.0);

    // Sub-unit positive log10 range (0.001..0.5 and 1e-12..1e-9)
    let sub = compute_nice_axis(0.001, 0.5, AxisScale::Log10, AxisFormat::Number, 6, None, None);
    assert!((sub.min - 0.001).abs() < 1e-6, "sub-unit log10 min: {}", sub.min);
    assert!((sub.max - 1.0).abs() < 1e-6, "sub-unit log10 max: {}", sub.max);
    assert_eq!(sub.ticks.first().map(|t| t.label.as_str()), Some("0.001"));

    let tiny = compute_nice_axis(1e-12, 1e-9, AxisScale::Log10, AxisFormat::Number, 6, None, None);
    assert!(tiny.min > 0.0 && tiny.min <= 1e-11 && tiny.max >= 1e-9);

    // Inverted forced bounds on BOTH linear and log10
    let inv_log = compute_nice_axis(5.0, 50.0, AxisScale::Log10, AxisFormat::Number, 5, Some(1000.0), Some(10.0));
    assert!((inv_log.min - 10.0).abs() < 1e-3 && (inv_log.max - 1000.0).abs() < 1e-1);
    let inv_lin = compute_nice_axis(5.0, 50.0, AxisScale::Linear, AxisFormat::Number, 5, Some(80.0), Some(20.0));
    assert!((inv_lin.min - 20.0).abs() < 1e-3 && (inv_lin.max - 80.0).abs() < 1e-3);

    // compute_value_axis ignores <= 0.0 points in Log10 mode
    let log_spec = ChartSpec::line()
        .y_scale(AxisScale::Log10)
        .series(ChartSeries::from_ys("Lat", ChartColorSlot::Series0, [-5.0, 0.0, 0.01, 0.5]));
    let log_axis = geometry::compute_value_axis(&log_spec, 5);
    assert!((log_axis.min - 0.01).abs() < 1e-5, "log10 must ignore <=0: {:?}", log_axis);
    assert!((log_axis.max - 1.0).abs() < 1e-5);

    // f32::MAX never overflows to INFINITY or saturates i64 formatting
    let huge_log = compute_nice_axis(1.0, f32::MAX, AxisScale::Log10, AxisFormat::Number, 6, None, None);
    assert!(huge_log.max.is_finite(), "log10 max must stay finite: {}", huge_log.max);
    assert!(huge_log.ticks.iter().all(|t| t.value.is_finite() && !t.label.contains("9223372036854775807")));

    let huge_lin = compute_nice_axis(0.0, f32::MAX, AxisScale::Linear, AxisFormat::Number, 5, None, None);
    assert!(huge_lin.max.is_finite() && huge_lin.ticks.iter().all(|t| t.value.is_finite()));
    let huge_fmt = format_axis_value(1.0e24, AxisFormat::DurationNs);
    assert!(!huge_fmt.contains("9223372036854775807"), "must not saturate i64: {huge_fmt}");

    // Linear > 24 ticks strides cleanly and retains the top tick (never truncates top)
    let strided = compute_nice_axis(0.0, 100.0, AxisScale::Linear, AxisFormat::Number, 12, Some(0.0), Some(100.0));
    assert!(strided.ticks.len() <= 24);
    assert!((strided.ticks.last().unwrap().position - 1.0).abs() < 1e-3);

    // Unit formatting & X-tick thinning
    assert_eq!(format_axis_value(512.0, AxisFormat::Bytes), "512B");
    assert_eq!(format_axis_value(4096.0, AxisFormat::Bytes), "4KB");
    assert_eq!(format_axis_value(2_097_152.0, AxisFormat::Bytes), "2MB");
    let idxs = select_x_tick_indices(40, 320.0, 64.0);
    assert!(idxs.len() <= 6, "must thin crowded ticks: {idxs:?}");
    assert_eq!(idxs.first(), Some(&0));
    assert_eq!(idxs.last(), Some(&39));
}

#[test]
fn treemap_handles_zero_weight_single_item_100_items_raw_weighting_and_pill_height() {
    let plot = PlotRect::new(0.0, 0.0, 640.0, 360.0);

    // Zero-weight items produce empty layout cleanly
    let zero = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("Empty", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("a", 0.0, ChartColorSlot::Series0),
            ChartTreemapItem::new("b", 0.0, ChartColorSlot::Series1),
        ]),
    );
    let zl = geometry::compute_treemap_for_spec(&zero, plot);
    assert!(zl.groups.is_empty() && zl.tiles.is_empty());

    // Single-item treemap fills unit group without outer group inset
    let single = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("Solo", ChartColorSlot::Series0)
            .items(vec![ChartTreemapItem::new("only", 42.0, ChartColorSlot::Series1).detail("100%")]),
    );
    let sl = geometry::compute_treemap_for_spec(&single, plot);
    assert_eq!(sl.groups.len(), 1);
    assert_eq!(sl.groups[0].rect, NormRect::UNIT);
    assert_eq!(sl.tiles.len(), 1);
    assert!(sl.tiles[0].rect.w > 0.9 && sl.tiles[0].rect.h > 0.8);

    // Raw weighting produces strictly larger area ratio than Sqrt for skewed weights
    let skewed = ChartSpec::treemap()
        .weighting(TreemapWeighting::Raw)
        .treemap_group(ChartTreemapGroup::new("Skew", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("big", 100.0, ChartColorSlot::Series0),
            ChartTreemapItem::new("small", 1.0, ChartColorSlot::Series1),
        ]));
    let raw_l = geometry::compute_treemap_for_spec(&skewed, plot);
    let sqrt_l = geometry::compute_treemap_for_spec(&ChartSpec { weighting: TreemapWeighting::Sqrt, ..skewed }, plot);
    let raw_ratio = (raw_l.tiles[0].rect.w * raw_l.tiles[0].rect.h) / (raw_l.tiles[1].rect.w * raw_l.tiles[1].rect.h);
    let sqrt_ratio = (sqrt_l.tiles[0].rect.w * sqrt_l.tiles[0].rect.h) / (sqrt_l.tiles[1].rect.w * sqrt_l.tiles[1].rect.h);
    assert!(raw_ratio > sqrt_ratio * 4.0, "Raw ratio {raw_ratio} must exceed Sqrt {sqrt_ratio}");

    // 100-item treemap: no tile collapses to zero width or height
    let many_items: Vec<_> = (0..100)
        .map(|i| ChartTreemapItem::new(format!("tile-{i}"), (i + 1) as f32, ChartColorSlot::series(i)))
        .collect();
    let hundred = ChartSpec::treemap()
        .weighting(TreemapWeighting::Sqrt)
        .treemap_group(ChartTreemapGroup::new("Many", ChartColorSlot::Series0).items(many_items));
    let hl = geometry::compute_treemap_for_spec(&hundred, plot);
    assert_eq!(hl.tiles.len(), 100);
    for t in &hl.tiles {
        assert!(t.rect.w > 0.0 && t.rect.h > 0.0, "tile collapsed to zero: {t:?}");
    }

    // Header pill height never overlaps content_rect even near the 44px threshold (hh = 15.4px)
    let (pill_y, pill_h) = treemap_pill_vertical(10.0, 15.4);
    assert!(pill_h <= 15.4 - 2.0 + 1e-4, "pill_h {pill_h} exceeded hh - 2.0");
    assert!(pill_y + pill_h <= 10.0 + 15.4 + 1e-4);
}

#[test]
fn svg_escapes_all_strings_scopes_hatch_ids_and_emits_midpoint_and_horizontal_bands() {
    // 1. XML escaping across all cartesian string fields + x_title / y_title rendering
    let line = ChartSpec::line()
        .show_legend(true)
        .show_crosshair(true)
        .x_title("X <A & B>")
        .y_title("Y \"Quote\"")
        .x_labels(["<D1>", "D2&", "D3\"", "D4'"])
        .series(ChartSeries::from_ys("S<0>&", ChartColorSlot::Series0, [10.0, 20.0, 15.0, 30.0]))
        .reference_line(ChartReferenceLine::y_threshold(25.0, "Max <25>"));
    let mut web = String::new();
    write_web_svg_inner(&line, "T<1>", "A&\"2\"", 640.0, 280.0, &mut web);
    assert!(web.contains("<title>T&lt;1&gt;</title>"));
    assert!(web.contains("aria-label=\"A&amp;&quot;2&quot;\""));
    assert!(web.contains("X &lt;A &amp; B&gt;"));
    assert!(web.contains("Y &quot;Quote&quot;"));
    assert!(web.contains("S&lt;0&gt;&amp;"));
    assert!(web.contains("Max &lt;25&gt;"));
    assert!(web.contains("data-flip=\"left\""));
    assert!(!web.contains("<style"));

    // Verify midpoint hover bands partition plot cleanly (zero overlap, zero dead zones)
    let frame = geometry::compute_chart_frame(&line, 640.0, 280.0);
    let band_rects: Vec<(f32, f32)> = web
        .split("<g class=\"nv-ch-band\"")
        .skip(1)
        .map(|chunk| {
            let r = chunk.split("<rect ").nth(1).unwrap();
            let x: f32 = r.split("x=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
            let w: f32 = r.split("width=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
            (x, w)
        })
        .collect();
    assert_eq!(band_rects.len(), 4);
    assert!((band_rects[0].0 - frame.plot.x).abs() < 0.2);
    for pair in band_rects.windows(2) {
        assert!(((pair[0].0 + pair[0].1) - pair[1].0).abs() < 0.25, "gap/overlap: {pair:?}");
    }
    let last = band_rects.last().unwrap();
    assert!(((last.0 + last.1) - frame.plot.right()).abs() < 0.25);

    // 2. Horizontal bar emits <title> + hoverable <g tabindex="0"> rows + axis titles
    let hbar = ChartSpec::bar()
        .horizontal(true)
        .show_crosshair(true)
        .x_title("Throughput")
        .y_title("Target")
        .x_labels(["Web", "Skia"])
        .series(ChartSeries::from_ys("FPS", ChartColorSlot::Series1, [60.0, 120.0]));
    let mut hweb = String::new();
    write_web_svg_inner(&hbar, "Perf", "Perf", 640.0, 220.0, &mut hweb);
    assert!(
        hweb.contains("<g class=\"nv-ch-band\" tabindex=\"0\" data-band-index=\"0\"><title>Web — FPS: 60</title>"),
        "{hweb}"
    );
    assert!(hweb.contains("Throughput") && hweb.contains("Target"));

    // 3. Multi-chart unique hatch IDs + non-series color slot (> 5) + XML escaping in treemap & heatmap
    let tm1 = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("G<1>", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("Tile<A>", 50.0, ChartColorSlot::Threshold)
                .detail("D&1")
                .hatched(true),
        ]),
    );
    let tm2 = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("G<2>", ChartColorSlot::Series1).items(vec![
            ChartTreemapItem::new("Tile<B>", 80.0, ChartColorSlot::Threshold)
                .detail("D&2")
                .hatched(true),
        ]),
    );
    let svg1 = render_standalone_svg(&tm1, &ChartPalette::DEFAULT_DARK, 400.0, 240.0);
    let svg2 = render_standalone_svg(&tm2, &ChartPalette::DEFAULT_DARK, 400.0, 240.0);
    let id1 = format!("nv-ch-{:016x}-h{}", tm1.content_hash(), ChartColorSlot::Threshold as u8);
    let id2 = format!("nv-ch-{:016x}-h{}", tm2.content_hash(), ChartColorSlot::Threshold as u8);
    assert_ne!(id1, id2);
    assert!(svg1.contains(&format!("id=\"{id1}\"")) && svg1.contains(&format!("url(#{id1})")));
    assert!(svg2.contains(&format!("id=\"{id2}\"")) && svg2.contains(&format!("url(#{id2})")));
    assert!(svg1.contains("G&lt;1&gt;") && svg1.contains("Tile&lt;A&gt;") && svg1.contains("D&amp;1"));
    assert!(svg1.contains("<clipPath"), "treemap text must be clipped to tile/pill bounds");

    let hm = ChartSpec::heatmap()
        .x_labels(["<C0>"])
        .y_labels(["<R0>"])
        .heatmap_cell(ChartHeatmapCell::new(0, 0, 1.0, ChartColorSlot::Series0).label("V&<0>"));
    let hsvg = render_standalone_svg(&hm, &ChartPalette::DEFAULT_DARK, 300.0, 180.0);
    assert!(hsvg.contains("&lt;C0&gt;") && hsvg.contains("&lt;R0&gt;") && hsvg.contains("V&amp;&lt;0&gt;"));

    // 4. Log10 skips nonpositive points while preserving original indices in geometry & hit-test.
    let log_line = ChartSpec::line()
        .y_scale(AxisScale::Log10)
        .series(ChartSeries::from_ys("Log", ChartColorSlot::Series0, [-5.0, 0.0, 10.0, 100.0]));
    let log_frame = geometry::compute_chart_frame(&log_line, 320.0, 200.0);
    let log_ax = geometry::compute_value_axis(&log_line, 5);
    let log_pts = geometry::compute_line_series_dual(&log_line, log_frame.plot, &log_ax, &log_ax);
    assert_eq!(log_pts[0].len(), 2, "nonpositive points must be skipped on Log10");
    let hit = hit_test_chart_detail(&log_line, 320.0, 200.0, log_pts[0][0].0, log_pts[0][0].1)
        .expect("positive point on Log10 must hit");
    assert_eq!(hit.selection, ChartSelection::new(0, 2));
    assert!((hit.value - 10.0).abs() < 1e-3);
}

#[test]
fn chart_table_and_palette_roundtrip_in_node_store() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    let row = ChartValue {
        spec: Some(ChartSpec::heatmap()
            .x_labels(["Web", "Skia"])
            .y_labels(["Charts", "Gauge"])
            .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
            .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1).label("L2"))),
        palette: Some(ChartPalette::DEFAULT_LIGHT),
        title: "Coverage".to_owned(),
        aria_label: "Platform coverage matrix".to_owned(),
        selected_group: Some(0),
        selected_item: Some(1),
        ..Default::default()
    };
    row.write(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    let stored = store.try_row::<Chart>(n).expect("chart row");
    assert_eq!(stored.title(), "Coverage");
    assert_eq!(stored.aria_label(), "Platform coverage matrix");
    assert_eq!(chart_selection_of(stored), Some(ChartSelection::new(0, 1)));
    assert_eq!(store.resource::<ChartPalette>(stored.palette()), Some(ChartPalette::DEFAULT_LIGHT));
    let spec_view = store.resource::<ChartSpec>(stored.spec()).expect("chart spec");
    assert_eq!(spec_view.kind(), ChartKind::Heatmap);
    assert_eq!(Some(spec_view.to_owned()), row.spec);
    assert_eq!(row.selection(), Some(ChartSelection::new(0, 1)));
    assert_eq!(ChartValue::default().with_selection(row.selection()), ChartValue { selected_group: Some(0), selected_item: Some(1), ..Default::default() });
    assert_eq!(row.clone().with_selection(None).selection(), None);

    // ChartEvent::Select roundtrip through EventBatchBuf & ValidatedEvents.
    let mut buf = nativeview_abi::EventBatchBuf::new();
    buf.push_chart_select(
        nativeview_abi::SurfaceId::ROOT,
        n,
        nativeview_abi::TimestampUs(42),
        ChartSelection::new(2, 7),
    );
    let view = buf.as_validated();
    assert_eq!(view.len(), 1);
    assert_eq!(chart_select_event(&view.get(0).unwrap()), Some(ChartSelection::new(2, 7)));
}

#[test]
fn interactive_web_svg_and_hit_test_chart_cover_treemap_and_heatmap() {
    let tm = ChartSpec::treemap().treemap_group(
        ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("abi", 80.0, ChartColorSlot::Series0).detail("L2 · 4k LOC"),
            ChartTreemapItem::new("store", 40.0, ChartColorSlot::Series1).detail("L2 · 2k LOC"),
        ]),
    );
    let mut svg = String::new();
    write_web_svg_inner_with_options(
        &tm,
        "Packages",
        "Packages treemap",
        640.0,
        360.0,
        WebSvgOptions {
            interactive: true,
            selected: Some(ChartSelection::new(0, 1)),
        },
        &mut svg,
    );
    let tile0_tag = svg
        .split("<g ")
        .find(|s| s.contains("data-nv-chart-group=\"0\" data-nv-chart-item=\"0\""))
        .and_then(|s| s.split('>').next())
        .expect("tile (0,0) opening tag");
    assert!(tile0_tag.contains("role=\"button\" aria-pressed=\"false\""), "{tile0_tag}");
    let tile1_tag = svg
        .split("<g ")
        .find(|s| s.contains("data-nv-chart-group=\"0\" data-nv-chart-item=\"1\""))
        .and_then(|s| s.split('>').next())
        .expect("tile (0,1) opening tag");
    assert!(tile1_tag.contains("role=\"button\" aria-pressed=\"true\""), "{tile1_tag}");
    assert!(tile1_tag.contains("data-selected=\"true\""), "{tile1_tag}");

    // Hit-test the center of every laid-out treemap tile.
    let frame = crate::geometry::compute_chart_frame(&tm, 640.0, 360.0);
    let layout = crate::geometry::compute_treemap_for_spec(&tm, frame.plot);
    for tile in &layout.tiles {
        let (tx, ty, tw, th) = tile.rect.to_pixels(frame.plot.x, frame.plot.y, frame.plot.w, frame.plot.h);
        let hit = hit_test_chart(&tm, 640.0, 360.0, tx + tw * 0.5, ty + th * 0.5);
        assert_eq!(hit, Some(ChartSelection::new(tile.group_idx as u16, tile.item_idx as u16)));
    }
    assert_eq!(hit_test_chart(&tm, 640.0, 360.0, f32::NAN, 10.0), None);
    assert_eq!(hit_test_chart(&tm, 0.0, 360.0, 10.0, 10.0), None);
    assert_eq!(hit_test_chart(&tm, 640.0, 1.0, 10.0, 10.0), None);
    assert_eq!(hit_test_chart(&tm, f32::NAN, 360.0, 10.0, 10.0), None);

    // Heatmap hit-test and interactive SVG with row/col context in aria-label.
    let hm = ChartSpec::heatmap()
        .x_labels(["Web", "Skia"])
        .y_labels(["Charts", "Gauge"])
        .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
        .heatmap_cell(ChartHeatmapCell::new(1, 1, 1.0, ChartColorSlot::Series2).label("L1"));
    let mut hsvg = String::new();
    write_web_svg_inner_with_options(
        &hm,
        "Matrix",
        "Matrix",
        320.0,
        200.0,
        WebSvgOptions {
            interactive: true,
            selected: Some(ChartSelection::new(0, 0)),
        },
        &mut hsvg,
    );
    assert!(hsvg.contains("aria-label=\"Charts · Web — L2\""), "{hsvg}");
    assert!(hsvg.contains("aria-label=\"Gauge · Skia — L1\""), "{hsvg}");
    let hframe = crate::geometry::compute_chart_frame(&hm, 320.0, 200.0);
    let hlayout = crate::geometry::compute_heatmap_layout(&hm, hframe.plot);
    for cell in &hlayout.cells {
        assert_eq!(
            hit_test_chart(&hm, 320.0, 200.0, cell.x + cell.w * 0.5, cell.y + cell.h * 0.5),
            Some(ChartSelection::new(cell.row as u16, cell.col as u16))
        );
    }
    assert_eq!(hit_test_chart(&hm, 320.0, 200.0, 0.0, 0.0), None);

    // Selection decode bounds and partial/absent/zero row states.
    assert_eq!(decode_chart_selection(&[0, 0, 0, 0, 0, 0]), Some(ChartSelection::new(0, 0)));
    assert_eq!(decode_chart_selection(&[u32::from(u16::MAX) + 1, 0, 0, 0, 0, 0]), None);
    assert_eq!(decode_chart_selection(&[0, u32::from(u16::MAX) + 1, 0, 0, 0, 0]), None);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n0 = tx.create();
    let n_partial = tx.create();
    tx.set_children(NodeId::ROOT, &[n0, n_partial]);
    tx.edit::<Chart>(n0).selected_group(Some(0)).selected_item(Some(0));
    tx.edit::<Chart>(n_partial).selected_group(Some(1)).selected_item(None);
    tx.commit_into(&mut ChangeSet::default());
    assert_eq!(chart_selection_of(store.try_row::<Chart>(n0).unwrap()), Some(ChartSelection::new(0, 0)));
    assert_eq!(chart_selection_of(store.try_row::<Chart>(n_partial).unwrap()), None);
}

#[test]
fn parity_vector_rust_emitted_bytes_and_hash_are_pinned() {
    let spec = ChartSpec::line()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .y_scale(AxisScale::Linear)
        .y_format(AxisFormat::Percent)
        .weighting(TreemapWeighting::Sqrt)
        .y_bounds(Some(0.0), Some(100.0))
        .x_title("Mon")
        .y_title("Pct")
        .x_labels(["Q1", "Q2"])
        .y_labels(["R0"])
        .series(
            ChartSeries::new("L2+", ChartColorSlot::Series0)
                .area_fill(true)
                .dashed(true)
                .points(vec![
                    ChartPoint::new(0.0, 25.5).with_label("A"),
                    ChartPoint::new(1.0, 82.0).with_label("Peak"),
                ]),
        )
        .reference_line(ChartReferenceLine::y_threshold(80.0, "SLO"))
        .treemap_group(
            ChartTreemapGroup::new("Core", ChartColorSlot::Series1).items(vec![
                ChartTreemapItem::new("charts", 49.0, ChartColorSlot::Series2)
                    .detail("L2")
                    .hatched(true),
            ]),
        )
        .heatmap_cell(ChartHeatmapCell::new(0, 1, 3.0, ChartColorSlot::Series3).label("OK"));

    let mut words = Vec::new();
    assert!(spec.write_words(&mut words));
    let vw = ValidatedWords::<ChartSpec>::try_new(&words).expect("valid parity spec");
    let view = ChartSpec::view(vw);
    assert_eq!(view.content_hash(), spec.content_hash());
    assert_eq!(view.to_owned(), spec);

    let mut pal_words = Vec::new();
    assert!(ChartPalette::DEFAULT_LIGHT.write_words(&mut pal_words));
    let pal_vw = ValidatedWords::<ChartPalette>::try_new(&pal_words).expect("valid parity palette");
    assert_eq!(ChartPalette::view(pal_vw), ChartPalette::DEFAULT_LIGHT);

    const EXPECTED_HASH: u64 = 0xfbfa_aff0_5e19_f1f4;
    const EXPECTED_WORDS: [u32; 84] = [
        0x0000_000c, 0x5e19_f1f4, 0xfbfa_aff0, 0x0000_0002, 0x0000_003e, 0x0000_0000, 0x0000_0002,
        0x0000_0001, 0x0000_0000, 0x42c8_0000, 0x0000_0001, 0x0000_0002, 0x0000_0000, 0x0000_0003,
        0x006e_6f4d, 0x0000_0001, 0x0000_0003, 0x0000_0000, 0x0000_0003, 0x0074_6350, 0x0000_0001,
        0x0000_0000, 0x0000_0000, 0x0000_0002, 0x0000_3151, 0x0000_0001, 0x0000_0000, 0x0000_0001,
        0x0000_0002, 0x0000_3251, 0x0000_0001, 0x0000_0001, 0x0000_0000, 0x0000_0002, 0x0000_3052,
        0x0000_0002, 0x0000_0000, 0x0000_0000, 0x0000_0003, 0x0000_0003, 0x002b_324c, 0x0000_0003,
        0x0000_0000, 0x0000_0000, 0x41cc_0000, 0x0000_0001, 0x0000_0041, 0x0000_0003, 0x0000_0000,
        0x3f80_0000, 0x42a4_0000, 0x0000_0004, 0x6b61_6550, 0x0000_0004, 0x0000_0001, 0x42a0_0000,
        0x0000_000d, 0x0000_0001, 0x0000_0003, 0x004f_4c53, 0x0000_0005, 0x0000_0000, 0x0000_0001,
        0x0000_0000, 0x0000_0004, 0x6572_6f43, 0x0000_0006, 0x0000_0000, 0x4244_0000, 0x0000_0002,
        0x0000_0001, 0x0000_0006, 0x7261_6863, 0x0000_7374, 0x0000_0002, 0x0000_324c, 0x0000_0007,
        0x0000_0000, 0x0000_0001, 0x4040_0000, 0x0000_0003, 0x0000_0000, 0x0000_0002, 0x0000_4b4f,
    ];
    const EXPECTED_PAL_WORDS: [u32; 14] = [
        0xffff_ffff, 0xfff5_f4f4, 0x1e1b_1818, 0xff7a_7171, 0xff1b_1818, 0xff5b_5252, 0xffc7_8402,
        0xff09_53b4, 0xffc7_8402, 0xff69_9605, 0xff09_53b4, 0xffed_3a7c, 0xff48_1de1, 0xff69_5547,
    ];
    assert_eq!(view.content_hash(), EXPECTED_HASH);
    assert_eq!(words.as_slice(), &EXPECTED_WORDS);
    assert_eq!(pal_words.as_slice(), &EXPECTED_PAL_WORDS);
}
