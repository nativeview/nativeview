//! Deterministic declarative [`ChartSpec`] builders for all 7 `ChartKind` visualizations,
//! supporting `Linear` / `Log10` Y-axis scaling and live deterministic dataset perturbation.

use nativeview_charts::{
    AxisFormat, ChartColorSlot, ChartHeatmapCell, ChartKind, ChartReferenceLine, ChartSeries,
    ChartSpec, ChartTreemapGroup, ChartTreemapItem,
};

use crate::state::ChartParams;

/// Logical width of the showcase chart viewport.
pub const CHART_WIDTH: f32 = 718.0;
/// Logical height of the showcase chart viewport.
pub const CHART_HEIGHT: f32 = 280.0;

/// Live metadata extracted from a [`ChartSpec`] for header telemetry badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecMetrics {
    pub point_count: usize,
}

impl SpecMetrics {
    #[must_use]
    pub fn of(spec: &ChartSpec) -> Self {
        let series_points: usize = spec.series.iter().map(|s| s.points.len()).sum();
        let treemap_tiles: usize = spec.treemap_groups.iter().map(|g| g.items.len()).sum();
        let heatmap_cells = spec.heatmap_cells.len();
        Self {
            point_count: series_points + treemap_tiles + heatmap_cells,
        }
    }
}

/// Deterministic strictly-positive multiplier for dataset perturbation revision `rev`.
#[inline]
fn perturb(base: f32, rev: u32, salt: usize) -> f32 {
    if rev == 0 {
        return base;
    }
    let phase = ((rev as usize).wrapping_mul(5).wrapping_add(salt.wrapping_mul(3))) % 7;
    let factor = match phase {
        0 => 0.62,
        1 => 1.38,
        2 => 0.78,
        3 => 1.55,
        4 => 0.85,
        5 => 1.24,
        _ => 0.70,
    };
    (base * factor).max(4.0).round()
}

fn perturb_series(values: &[f32], rev: u32, offset: usize) -> Vec<f32> {
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| perturb(v, rev, offset + i))
        .collect()
}

/// Builds the active [`ChartSpec`] for `params`.
#[must_use]
pub fn build_showcase_spec(params: &ChartParams) -> ChartSpec {
    let rev = params.revision;
    match params.kind {
        ChartKind::Line => {
            let primary = perturb_series(&[12.0, 48.0, 155.0, 460.0, 1020.0, 1880.0], rev, 0);
            let secondary = perturb_series(&[8.0, 26.0, 88.0, 240.0, 620.0, 1240.0], rev, 11);
            ChartSpec::line()
                .show_grid(true)
                .show_axes(true)
                .show_legend(true)
                .y_scale(params.y_scale)
                .y_format(AxisFormat::Number)
                .x_title("Load Tier")
                .y_title("Req/s")
                .x_labels(["T1", "T2", "T3", "T4", "T5", "T6"])
                .series(ChartSeries::from_ys("Edge", ChartColorSlot::Series0, primary))
                .series(
                    ChartSeries::from_ys("Origin", ChartColorSlot::Series1, secondary).dashed(true),
                )
                .reference_line(ChartReferenceLine::y_threshold(500.0, "SLA"))
        }
        ChartKind::Area => {
            let inbound = perturb_series(&[18.0, 64.0, 190.0, 520.0, 940.0, 1480.0], rev, 3);
            let cached = perturb_series(&[10.0, 36.0, 110.0, 290.0, 540.0, 880.0], rev, 17);
            ChartSpec::area()
                .show_grid(true)
                .show_axes(true)
                .show_legend(true)
                .y_scale(params.y_scale)
                .y_format(AxisFormat::Auto)
                .x_title("Window")
                .y_title("Ops")
                .x_labels(["00h", "04h", "08h", "12h", "16h", "20h"])
                .series(
                    ChartSeries::from_ys("Total", ChartColorSlot::Series0, inbound).area_fill(true),
                )
                .series(
                    ChartSeries::from_ys("Cached", ChartColorSlot::Series3, cached).area_fill(true),
                )
                .reference_line(ChartReferenceLine::y_threshold(600.0, "Target"))
        }
        ChartKind::Bar => {
            let desktop = perturb_series(&[24.0, 120.0, 380.0, 890.0, 1340.0], rev, 5);
            let web = perturb_series(&[16.0, 84.0, 260.0, 640.0, 1020.0], rev, 19);
            ChartSpec::bar()
                .show_grid(true)
                .show_axes(true)
                .show_legend(true)
                .y_scale(params.y_scale)
                .y_format(AxisFormat::Number)
                .x_title("Region")
                .y_title("Sessions")
                .x_labels(["US-E", "US-W", "EU-C", "AP-N", "SA-E"])
                .series(ChartSeries::from_ys("Skia", ChartColorSlot::Series0, desktop))
                .series(ChartSeries::from_ys("Web", ChartColorSlot::Series2, web))
                .reference_line(ChartReferenceLine::y_threshold(700.0, "Cap"))
        }
        ChartKind::StackedBar => {
            let layout = perturb_series(&[18.0, 42.0, 95.0, 210.0, 440.0], rev, 7);
            let paint = perturb_series(&[28.0, 68.0, 140.0, 320.0, 520.0], rev, 23);
            let sync = perturb_series(&[14.0, 32.0, 74.0, 150.0, 260.0], rev, 31);
            ChartSpec::stacked_bar()
                .show_grid(true)
                .show_axes(true)
                .show_legend(true)
                .y_scale(params.y_scale)
                .y_format(AxisFormat::Number)
                .x_title("Batch")
                .y_title("Units")
                .x_labels(["B1", "B2", "B3", "B4", "B5"])
                .series(ChartSeries::from_ys("Layout", ChartColorSlot::Series0, layout))
                .series(ChartSeries::from_ys("Paint", ChartColorSlot::Series1, paint))
                .series(ChartSeries::from_ys("Commit", ChartColorSlot::Series4, sync))
                .reference_line(ChartReferenceLine::y_threshold(500.0, "Budget"))
        }
        ChartKind::Sparkline => {
            let samples = perturb_series(
                &[
                    42.0, 48.0, 45.0, 56.0, 61.0, 58.0, 72.0, 69.0, 84.0, 79.0, 92.0, 88.0, 96.0,
                    91.0, 108.0, 114.0,
                ],
                rev,
                9,
            );
            ChartSpec::sparkline()
                .series(ChartSeries::from_ys("FPS", ChartColorSlot::Series1, samples).area_fill(true))
        }
        ChartKind::Treemap => {
            let tile = |name: &str, base: f32, salt: usize, slot: ChartColorSlot| {
                let w = perturb(base, rev, salt);
                ChartTreemapItem::new(name, w, slot).detail(format!("{w:.0} KB"))
            };
            ChartSpec::treemap()
                .treemap_group(
                    ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                        tile("store", 120.0, 1, ChartColorSlot::Series0),
                        tile("layout", 92.0, 2, ChartColorSlot::Series1),
                        tile("abi", 58.0, 3, ChartColorSlot::Series5).hatched(true),
                    ]),
                )
                .treemap_group(
                    ChartTreemapGroup::new("Backends", ChartColorSlot::Series2).items(vec![
                        tile("skia", 145.0, 4, ChartColorSlot::Series2),
                        tile("web", 84.0, 5, ChartColorSlot::Series3),
                    ]),
                )
                .treemap_group(
                    ChartTreemapGroup::new("Modules", ChartColorSlot::Series4).items(vec![
                        tile("charts", 76.0, 6, ChartColorSlot::Series4),
                        tile("gauge", 38.0, 7, ChartColorSlot::Series1),
                    ]),
                )
        }
        ChartKind::Heatmap => {
            let rows = ["Line", "Bar", "Tree", "Heat"];
            let cols = ["Skia", "Web", "Apple", "Qt", "GTK"];
            let base_vals = [
                [12.0, 18.0, 14.0, 22.0, 26.0],
                [16.0, 15.0, 19.0, 28.0, 31.0],
                [34.0, 29.0, 38.0, 44.0, 48.0],
                [21.0, 24.0, 27.0, 36.0, 41.0],
            ];
            let mut spec = ChartSpec::heatmap()
                .x_title("Host")
                .y_title("Kind")
                .x_labels(cols)
                .y_labels(rows);
            for (r, row_vals) in base_vals.iter().enumerate() {
                for (c, &base) in row_vals.iter().enumerate() {
                    let val = perturb(base, rev, r * 5 + c);
                    let slot = if val < 20.0 {
                        ChartColorSlot::Series1
                    } else if val < 32.0 {
                        ChartColorSlot::Series0
                    } else if val < 44.0 {
                        ChartColorSlot::Series2
                    } else {
                        ChartColorSlot::Series4
                    };
                    spec = spec.heatmap_cell(
                        ChartHeatmapCell::new(r as u32, c as u32, val, slot)
                            .label(format!("{val:.0}ms")),
                    );
                }
            }
            spec
        }
        ChartKind::Pie | ChartKind::Donut => {
            let mut spec = if params.kind == ChartKind::Donut {
                ChartSpec::donut()
                    .padding_angle(2.0)
                    .center_metric("$128k", "Total MRR")
            } else {
                ChartSpec::pie()
            };
            spec = spec
                .show_legend(true)
                .pie_slice("Pro", perturb(42.0, rev, 1), ChartColorSlot::Series0)
                .pie_slice("Team", perturb(26.0, rev, 2), ChartColorSlot::Series1)
                .pie_slice("Enterprise", perturb(16.0, rev, 3), ChartColorSlot::Series2)
                .pie_slice("Starter", perturb(10.0, rev, 4), ChartColorSlot::Series3)
                .pie_slice("Custom", perturb(6.0, rev, 5), ChartColorSlot::Series4);
            spec
        }
        ChartKind::Composed => ChartSpec::composed()
            .show_grid(true)
            .show_axes(true)
            .show_legend(true)
            .show_bar_labels(true)
            .y_scale(params.y_scale)
            .y_format(AxisFormat::Number)
            .y2_format(AxisFormat::Percent)
            .x_labels(["Q1", "Q2", "Q3", "Q4"])
            .series(
                ChartSeries::from_ys(
                    "Orders",
                    ChartColorSlot::Series0,
                    [
                        perturb(120.0, rev, 1),
                        perturb(185.0, rev, 2),
                        perturb(210.0, rev, 3),
                        perturb(260.0, rev, 4),
                    ],
                )
                .as_bar(),
            )
            .series(
                ChartSeries::from_ys(
                    "Conv %",
                    ChartColorSlot::Series1,
                    [
                        perturb(18.0, rev, 5),
                        perturb(24.0, rev, 6),
                        perturb(29.0, rev, 7),
                        perturb(34.0, rev, 8),
                    ],
                )
                .as_line()
                .smooth(true)
                .secondary_axis(true),
            ),
    }
}
