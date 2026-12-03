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
    CHART_SPEC_CODEC_DESC, ChartKind, MAX_AXIS_LABELS, MAX_CHART_LABEL_BYTES, MAX_CHART_OPS,
    MAX_CHART_SERIES, MAX_HEATMAP_DIM, MAX_HEATMAP_LABEL_BYTES, MAX_TREEMAP_GROUPS,
    REF_LINE_FLAG_DASHED, SERIES_FLAG_AREA_FILL, SERIES_FLAG_DASHED, TILE_FLAG_HATCHED,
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
    treemap_pill_vertical,
};

use nve_store::{NodeId, NveTable, Res, Str, Transaction};

/// Standalone data-visualization node table (`nve.chart`).
#[derive(NveTable)]
#[nve_table(name = "nve.chart", storage = "sparse", flags = "publish", priority = 105)]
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
mod tests;
