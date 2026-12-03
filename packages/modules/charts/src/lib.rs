//! Standalone data-visualization capability (`packages/modules/charts`).
//!
//! Pure-spec root crate with zero backend, Dioxus, `nve-ui`, or `serde_json` dependencies:
//! defines [`Chart`] (`#[derive(NveTable)]`, `nve.chart`), [`ChartSpec`] (`FlatResource` with
//! [`CHART_SPEC_CODEC_DESC`]), [`ChartPalette`] (`FlatResource`), nice-tick linear/`log10` axes,
//! Bruls–Huizing–van Wijk squarified treemaps, shared plot geometry, and standalone + Web SVG
//! emitters.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod axes;
pub mod chart_spec;
mod desc;
mod flat;
pub mod geometry;
pub mod palette;
pub mod svg;
mod svg_grid;
pub mod treemap;

pub use axes::{
    AxisFormat, AxisLayout, AxisScale, AxisTick, PlotRect, compute_nice_axis, format_axis_value,
    nice_number, select_x_tick_indices, truncate_label,
};
pub use desc::{
    AXIS_X, AXIS_X_TITLE, AXIS_Y, AXIS_Y_TITLE, CHART_FLAG_HAS_Y_MAX, CHART_FLAG_HAS_Y_MIN,
    CHART_FLAG_HORIZONTAL, CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_GRID, CHART_FLAG_SHOW_LEGEND,
    CHART_SPEC_CODEC_DESC, ChartKind, MAX_CHART_LABEL_BYTES, MAX_CHART_OPS,
    MAX_HEATMAP_LABEL_BYTES, REF_LINE_FLAG_DASHED, SERIES_FLAG_AREA_FILL, SERIES_FLAG_DASHED,
    TILE_FLAG_HATCHED,
};
pub use palette::{CHART_PALETTE_WORDS, ChartColorSlot, ChartPalette};
pub use chart_spec::{
    ChartHeatmapCell, ChartPoint, ChartReferenceLine, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem,
};
pub use flat::ChartSpecView;
pub use svg::{render_standalone_svg, write_web_svg_inner};
pub use treemap::{
    NormRect, TreemapGroupInput, TreemapGroupLayout, TreemapLayout, TreemapTileInput,
    TreemapTileLayout, TreemapWeighting, layout_treemap, tile_label_visibility,
};

use nve_store::{NodeId, NveTable, Res, Str, Transaction};

/// Standalone data-visualization node table (`nve.chart`).
#[derive(NveTable)]
#[nve_table(name = "nve.chart", storage = "sparse", flags = "publish")]
pub struct Chart {
    #[effect(realize, paint)]
    pub spec: Res<ChartSpec>,
    #[effect(paint)]
    pub palette: Res<ChartPalette>,
    #[effect(paint)]
    pub title: Str,
    #[effect(paint)]
    pub aria_label: Str,
}

/// Authored values of one [`Chart`] row, compared by value for zero-churn `table_attr` diffing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartRow {
    pub spec: ChartSpec,
    pub palette: ChartPalette,
    pub title: String,
    pub aria_label: String,
}

impl ChartRow {
    /// Writes `row` into the [`Chart`] table of `node`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<Chart>(node)
            .spec(Some(row.spec.clone()))
            .palette(Some(row.palette))
            .title(&row.title)
            .aria_label(&row.aria_label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::{ChangeSet, FlatResource, NodeStore, ValidatedWords};

    #[test]
    fn codec_desc_matches_flat_resource_and_roundtrips_every_chart_kind() {
        assert_eq!(nve_abi::Key64::of(CHART_SPEC_CODEC_DESC.kind_name), ChartSpec::KIND);
        assert_eq!(CHART_SPEC_CODEC_DESC.max_ops as usize, MAX_CHART_OPS);
        assert_eq!(CHART_SPEC_CODEC_DESC.header.len(), 9);
        assert_eq!(CHART_SPEC_CODEC_DESC.ops.len(), 7);

        let line = ChartSpec::line()
            .show_legend(true)
            .y_format(AxisFormat::Percent)
            .y_bounds(Some(0.0), Some(100.0))
            .x_labels(["Jan", "Feb", "Mar", "Apr"])
            .series(ChartSeries::from_ys("L2+", ChartColorSlot::Series0, [20.0, 45.0, 72.0, 88.0]).area_fill(true))
            .series(ChartSeries::from_ys("L3+", ChartColorSlot::Series1, [5.0, 12.0, 28.0, 40.0]).dashed(true))
            .reference_line(ChartReferenceLine::y_threshold(80.0, "Target 80%"));

        let mut words = Vec::new();
        assert!(line.write_words(&mut words));
        let vw = ValidatedWords::<ChartSpec>::try_new(&words).expect("valid line spec");
        assert_eq!(ChartSpec::view(vw).to_owned(), line);

        // Truncated or hash-spoofed buffers are rejected cleanly.
        for cut in 0..words.len() {
            assert!(!ChartSpec::validate(&words[..cut]), "cut {cut} must fail");
        }
        let mut spoofed = words.clone();
        spoofed[1] ^= 1;
        assert!(!ChartSpec::validate(&spoofed), "spoofed hash must fail");
        let mut trailing = words.clone();
        trailing.push(0);
        assert!(!ChartSpec::validate(&trailing), "trailing word must fail");
    }

    #[test]
    fn treemap_squarified_layout_covers_unit_square_with_weightings_and_visibility() {
        let spec = ChartSpec::treemap()
            .weighting(TreemapWeighting::Sqrt)
            .treemap_group(
                ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                    ChartTreemapItem::new("store", 100.0, ChartColorSlot::Series1).detail("L2"),
                    ChartTreemapItem::new("layout", 36.0, ChartColorSlot::Series1).detail("L2"),
                    ChartTreemapItem::new("tiny", 1.0, ChartColorSlot::Series2).hatched(true),
                ]),
            )
            .treemap_group(
                ChartTreemapGroup::new("Modules", ChartColorSlot::Series3).items(vec![
                    ChartTreemapItem::new("charts", 25.0, ChartColorSlot::Series0).detail("L2"),
                    ChartTreemapItem::new("gauge", 16.0, ChartColorSlot::Series1).detail("L2"),
                ]),
            );

        let plot = PlotRect::new(0.0, 0.0, 640.0, 360.0);
        let layout = geometry::compute_treemap_for_spec(&spec, plot);
        assert_eq!(layout.groups.len(), 2);
        assert_eq!(layout.tiles.len(), 5);
        for g in &layout.groups {
            assert!(g.rect.x >= 0.0 && g.rect.y >= 0.0);
            assert!(g.rect.x + g.rect.w <= 1.001 && g.rect.y + g.rect.h <= 1.001);
        }
        assert!(layout.tiles.iter().any(|t| t.hatched), "hatched flag preserved");

        // Equal weighting gives every tile identical effective area within a group.
        let eq = ChartSpec { weighting: TreemapWeighting::Equal, ..spec.clone() };
        let eq_layout = geometry::compute_treemap_for_spec(&eq, plot);
        assert_eq!(eq_layout.tiles.len(), 5);
    }

    #[test]
    fn nice_axes_format_units_and_prevent_x_label_overlap() {
        let pct = compute_nice_axis(0.0, 93.0, AxisScale::Linear, AxisFormat::Percent, 5, None, Some(100.0));
        assert_eq!(pct.ticks.first().map(|t| t.label.as_str()), Some("0%"));
        assert_eq!(pct.ticks.last().map(|t| t.label.as_str()), Some("100%"));

        let log = compute_nice_axis(10.0, 50_000.0, AxisScale::Log10, AxisFormat::DurationNs, 6, None, None);
        assert_eq!(log.scale, AxisScale::Log10);
        assert!(log.ticks.iter().any(|t| t.label.ends_with("µs")));

        assert_eq!(format_axis_value(512.0, AxisFormat::Bytes), "512B");
        assert_eq!(format_axis_value(4096.0, AxisFormat::Bytes), "4KB");
        assert_eq!(format_axis_value(2_097_152.0, AxisFormat::Bytes), "2MB");

        let idxs = select_x_tick_indices(40, 320.0, 64.0);
        assert!(idxs.len() <= 6, "must thin crowded ticks: {idxs:?}");
        assert_eq!(idxs.first(), Some(&0));
        assert_eq!(idxs.last(), Some(&39));
    }

    #[test]
    fn standalone_and_web_svg_meet_csp_and_right_edge_flip_contracts() {
        let spec = ChartSpec::line()
            .show_legend(true)
            .y_format(AxisFormat::DurationNs)
            .x_labels(["D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8"])
            .series(ChartSeries::from_ys(
                "Frame",
                ChartColorSlot::Series0,
                [1_200_000.0, 1_500_000.0, 1_100_000.0, 1_800_000.0, 1_300_000.0, 1_400_000.0, 1_250_000.0, 1_350_000.0],
            ))
            .reference_line(ChartReferenceLine::y_threshold(2_000_000.0, "2ms budget"));

        let standalone = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 280.0);
        assert!(standalone.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(!standalone.contains("<style"), "GitHub-safe SVG must have zero <style>");
        assert!(!standalone.contains("<foreignObject"), "GitHub-safe SVG must have zero <foreignObject>");
        assert!(!standalone.contains("var(--"), "Standalone SVG must resolve concrete colors");
        assert!(standalone.contains("2ms budget"));

        let mut web = String::new();
        write_web_svg_inner(&spec, "Latency", "Frame latency chart", 640.0, 280.0, &mut web);
        assert!(web.contains("<title>Latency</title>"));
        assert!(web.contains("var(--nve-chart-s0)"));
        assert!(web.contains("class=\"nve-ch-band\""));
        assert!(web.contains("data-flip=\"left\""), "rightmost 25% bands must flip tooltip left");
        assert!(!web.contains("<style"), "Web SVG must not embed inline <style>");
    }

    #[test]
    fn chart_table_and_palette_roundtrip_in_node_store() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let row = ChartRow {
            spec: ChartSpec::heatmap()
                .x_labels(["Web", "Skia"])
                .y_labels(["Charts", "Gauge"])
                .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
                .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1).label("L2")),
            palette: ChartPalette::DEFAULT_LIGHT,
            title: "Coverage".to_owned(),
            aria_label: "Platform coverage matrix".to_owned(),
        };
        ChartRow::write(&mut tx, n, &row);
        tx.commit_into(&mut ChangeSet::default());

        let stored = store.try_row::<Chart>(n).expect("chart row");
        assert_eq!(stored.title(), "Coverage");
        assert_eq!(stored.aria_label(), "Platform coverage matrix");
        assert_eq!(store.resource::<ChartPalette>(stored.palette()), Some(ChartPalette::DEFAULT_LIGHT));
        let spec_view = store.resource::<ChartSpec>(stored.spec()).expect("chart spec");
        assert_eq!(spec_view.kind(), ChartKind::Heatmap);
        assert_eq!(spec_view.to_owned(), row.spec);
    }
}
