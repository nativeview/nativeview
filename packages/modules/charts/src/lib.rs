//! Standalone data-visualization capability (`packages/modules/charts`).
//!
//! Pure-spec root crate with zero backend, Dioxus, `nativeview-ui`, or `serde_json` dependencies:
//! defines [`Chart`] (`#[derive(NvTable)]`, `nv.chart`), [`ChartSpec`] (`FlatResource` with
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
mod svg_bands;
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
pub use geometry::hit_test_chart;
pub use svg::{WebSvgOptions, render_standalone_svg, write_web_svg_inner, write_web_svg_inner_with_options};
pub use treemap::{
    NormRect, TreemapGroupInput, TreemapGroupLayout, TreemapLayout, TreemapTileInput,
    TreemapTileLayout, TreemapWeighting, layout_treemap, tile_label_visibility,
    treemap_pill_vertical,
};

use nativeview_abi::{
    EventBatchBuf, EventEnum, EventFlags, NvAbi, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NodeId, NvTable, Res, Str, Transaction};

/// Events emitted by the [`Chart`] table (`nv.chart`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvChartEvent", c_prefix = "NV_CHART_EVENT_")]
pub enum ChartEvent {
    /// User selected/activated a chart item (e.g. a treemap tile or heatmap cell).
    /// Inline words carry `[group_idx, item_idx, 0, 0, 0, 0]`.
    Select = 0,
}

/// Identifies one selectable chart element: `(group_idx, item_idx)` for treemaps or
/// `(row, col)` for heatmaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChartSelection {
    pub group_idx: u16,
    pub item_idx: u16,
}

impl ChartSelection {
    #[inline]
    pub const fn new(group_idx: u16, item_idx: u16) -> Self {
        Self { group_idx, item_idx }
    }
}

/// Standalone data-visualization node table (`nv.chart`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.chart",
    storage = "sparse",
    flags = "publish",
    priority = 105,
    events = ChartEvent
)]
pub struct Chart {
    #[effect(realize, paint)]
    pub spec: Res<ChartSpec>,
    #[effect(paint)]
    pub palette: Res<ChartPalette>,
    #[effect(paint)]
    pub title: Str,
    #[effect(paint)]
    pub aria_label: Str,
    #[effect(paint)]
    pub selected_group: Option<u16>,
    #[effect(paint)]
    pub selected_item: Option<u16>,
}

/// Returns the active [`ChartSelection`] stored on a [`Chart`] row when both group and item
/// indices are present.
#[inline]
pub fn chart_selection_of(row: ChartRef<'_>) -> Option<ChartSelection> {
    Some(ChartSelection::new(row.selected_group()?, row.selected_item()?))
}

/// Decodes a [`ChartSelection`] from the 6 inline payload words of a [`ChartEvent::Select`]
/// record, returning `None` if either index exceeds `u16::MAX`.
#[inline]
pub const fn decode_chart_selection(words: &[u32; 6]) -> Option<ChartSelection> {
    if words[0] <= u16::MAX as u32 && words[1] <= u16::MAX as u32 {
        Some(ChartSelection {
            group_idx: words[0] as u16,
            item_idx: words[1] as u16,
        })
    } else {
        None
    }
}

/// Decodes a [`ValidatedEvent`] as a [`ChartSelection`] when it is a [`ChartEvent::Select`] on
/// [`Chart::KEY`].
#[inline]
pub fn chart_select_event(ev: &ValidatedEvent<'_>) -> Option<ChartSelection> {
    if ev.as_event::<ChartEvent>(Chart::KEY) == Some(ChartEvent::Select) {
        decode_chart_selection(&ev.payload())
    } else {
        None
    }
}

/// Extension helpers for emitting [`ChartEvent`] records into an [`EventBatchBuf`].
pub trait ChartEventBufExt {
    fn push_chart_select(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        selection: ChartSelection,
    );
}

impl ChartEventBufExt for EventBatchBuf {
    #[inline]
    fn push_chart_select(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        selection: ChartSelection,
    ) {
        self.push_event(
            Chart::KEY,
            surface,
            node,
            timestamp,
            ChartEvent::Select,
            EventFlags::EMPTY,
            [u32::from(selection.group_idx), u32::from(selection.item_idx), 0, 0, 0, 0],
            &[],
        );
    }
}

/// Authored values of one [`Chart`] row, compared by value for zero-churn `table_attr` diffing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartRow {
    pub spec: ChartSpec,
    pub palette: ChartPalette,
    pub title: String,
    pub aria_label: String,
    pub selected: Option<ChartSelection>,
}

impl ChartRow {
    /// Writes `row` into the [`Chart`] table of `node`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<Chart>(node)
            .spec(Some(row.spec.clone()))
            .palette(Some(row.palette))
            .title(&row.title)
            .aria_label(&row.aria_label)
            .selected_group(row.selected.map(|s| s.group_idx))
            .selected_item(row.selected.map(|s| s.item_idx));
    }
}

#[cfg(test)]
mod tests;
