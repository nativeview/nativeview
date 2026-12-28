//! Declarative, data-oriented chart primitives and SVG emitters for **Native View Engine**.
//!
//! `nativeview-charts` provides [`ChartSpec`] (bar, stacked bar, line, area, sparkline, 2-level
//! squarified treemap, 2D heatmap, pie, donut, and dual-axis composed charts), 14-slot semantic
//! [`ChartPalette`] themes, linear and `log10` nice-tick axes, monotone cubic curve interpolation,
//! deterministic [`hit_test_chart`] / [`hit_test_chart_detail`] across all chart kinds, a
//! zero-allocation [`LiveChartRing`] streaming path, the [`Chart`] (`nv.chart`) sparse `NodeStore`
//! table, and pure-Rust standalone and Web SVG emitters.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod axes;
pub mod direct;
pub mod geometry;
pub mod live;
pub mod model;
mod desc;
mod flat;
pub mod palette;
pub mod parity;
pub mod runtime_service;
pub mod svg;
pub mod treemap;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

pub use direct::DirectChartsEngine;
pub use runtime_service::{
    charts_runtime_service, register_charts_direct_service, unregister_charts_direct_service,
    wire_to_direct_charts_service, ChartsRuntimeServiceHandle, ChartsRuntimeServiceOps,
};

pub use axes::{
    AxisFormat, AxisLayout, AxisScale, AxisTick, PlotRect, compute_nice_axis, format_axis_value,
    nice_number, select_x_tick_indices, truncate_label,
};
pub use desc::{
    AXIS_CENTER_LABEL, AXIS_CENTER_METRIC, AXIS_X, AXIS_X_TITLE, AXIS_Y, AXIS_Y2, AXIS_Y2_TITLE,
    AXIS_Y_TITLE, CHART_FLAG_HAS_Y2_MAX, CHART_FLAG_HAS_Y2_MIN, CHART_FLAG_HAS_Y_MAX,
    CHART_FLAG_HAS_Y_MIN, CHART_FLAG_HORIZONTAL, CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_BAR_LABELS,
    CHART_FLAG_SHOW_CROSSHAIR, CHART_FLAG_SHOW_GRID, CHART_FLAG_SHOW_LEGEND, CHART_SPEC_CODEC_DESC,
    ChartKind, ChartSeriesKind, ChartYAxis, MAX_AXIS_LABELS, MAX_CHART_LABEL_BYTES, MAX_CHART_OPS,
    MAX_CHART_SERIES, MAX_HEATMAP_DIM, MAX_HEATMAP_LABEL_BYTES, MAX_PIE_INNER_RADIUS,
    MAX_PIE_PADDING_ANGLE, MAX_TREEMAP_GROUPS, REF_LINE_FLAG_DASHED, SERIES_FLAG_AREA_FILL,
    SERIES_FLAG_DASHED, SERIES_FLAG_KIND_MASK, SERIES_FLAG_KIND_SHIFT, SERIES_FLAG_SECONDARY_AXIS,
    SERIES_FLAG_SMOOTH, TILE_FLAG_HATCHED,
};
pub use flat::ChartSpecView;
pub use geometry::{
    BarRect, ChartFrame, ChartHit, ChartHitCache, CubicScratch, CubicSegment, HeatmapCellRect,
    HeatmapLayout, PieLayout, PieSliceArc, compute_monotone_cubic_segments,
    compute_monotone_cubic_with_scratch, compute_pie_layout, compute_secondary_value_axis,
    hit_test_chart, hit_test_chart_cached, hit_test_chart_detail,
};
pub use live::{LiveChartConfig, LiveChartRing};
pub use model::{
    ChartHeatmapCell, ChartPoint, ChartReferenceLine, ChartSeries, ChartSpec, ChartTreemapGroup,
    ChartTreemapItem,
};
pub use palette::{CHART_PALETTE_WORDS, ChartColorSlot, ChartPalette};
pub use svg::{
    WebSvgOptions, render_standalone_svg, write_web_svg_inner, write_web_svg_inner_with_options,
};
pub use treemap::{
    NormRect, TreemapGroupInput, TreemapGroupLayout, TreemapLayout, TreemapTileInput,
    TreemapTileLayout, TreemapWeighting, layout_treemap, tile_label_visibility,
    treemap_pill_vertical,
};

use nativeview_abi::{
    EventBatchBuf, EventEnum, EventFlags, NvAbi, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NodeId, NvTable, Res, Str};

/// Events emitted by the [`Chart`] table (`nv.chart`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvChartEvent", c_prefix = "NV_CHART_EVENT_")]
pub enum ChartEvent {
    /// User selected/activated a chart element (bar, point, slice, treemap tile, or heatmap cell).
    /// Inline words carry `[group_idx, item_idx, 0, 0, 0, 0]`.
    Select = 0,
    /// Pointer hovered a chart element or crosshair column.
    /// Inline words carry `[group_idx, item_idx, anchor_x_bits, anchor_y_bits, value_bits, 0]`.
    Hover = 1,
    /// Pointer left the chart plot area, clearing active hover/crosshair state.
    HoverLeave = 2,
}

/// Identifies one selectable or hoverable chart element: `(series_idx, point_idx)` for Cartesian /
/// Composed / Sparkline charts, `(0, slice_idx)` for Pie / Donut charts, `(group_idx, item_idx)`
/// for treemaps, or `(row, col)` for heatmaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChartSelection {
    /// Series index, group index (treemaps), row index (heatmaps), or `0` (pie/donut).
    pub group_idx: u16,
    /// Point index, slice index, item index (treemaps), or column index (heatmaps).
    pub item_idx: u16,
}

impl ChartSelection {
    /// Creates a selection handle for `(group_idx, item_idx)`.
    #[inline]
    pub const fn new(group_idx: u16, item_idx: u16) -> Self {
        Self { group_idx, item_idx }
    }
}

/// Rich hover/crosshair event payload decoded from [`ChartEvent::Hover`] or [`hit_test_chart_detail`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartHoverEvent {
    /// Hovered chart element `(group_idx, item_idx)`.
    pub selection: ChartSelection,
    /// Chart-local horizontal anchor coordinate in logical pixels.
    pub anchor_x: f32,
    /// Chart-local vertical anchor coordinate in logical pixels.
    pub anchor_y: f32,
    /// Primary numeric data value at the hovered element.
    pub value: f32,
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
    /// Declarative chart specification resource (`nv.res.chart_spec`).
    #[effect(realize, paint)]
    pub spec: Res<ChartSpec>,
    /// 14-slot resolved chart color palette resource (`nv.res.chart_palette`).
    #[effect(paint)]
    pub palette: Res<ChartPalette>,
    /// Visible or tooltip chart title.
    #[effect(paint)]
    pub title: Str,
    /// Accessible description read by screen readers.
    #[effect(paint)]
    pub aria_label: Str,
    /// Currently selected group/series/row index, if any.
    #[effect(paint)]
    pub selected_group: Option<u16>,
    /// Currently selected item/point/slice/column index, if any.
    #[effect(paint)]
    pub selected_item: Option<u16>,
    /// Currently hovered group/series/row index, if any.
    #[effect(paint)]
    pub hovered_group: Option<u16>,
    /// Currently hovered item/point/slice/column index, if any.
    #[effect(paint)]
    pub hovered_item: Option<u16>,
}

/// Returns the active [`ChartSelection`] stored on a [`Chart`] row when both group and item
/// indices are present.
#[inline]
pub fn chart_selection_of(row: ChartRef<'_>) -> Option<ChartSelection> {
    Some(ChartSelection::new(row.selected_group()?, row.selected_item()?))
}

/// Returns the hovered [`ChartSelection`] stored on a [`Chart`] row when both hover indices are set.
#[inline]
pub fn chart_hover_of(row: ChartRef<'_>) -> Option<ChartSelection> {
    Some(ChartSelection::new(row.hovered_group()?, row.hovered_item()?))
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

/// Decodes a [`ChartHoverEvent`] from the 6 inline payload words of a [`ChartEvent::Hover`] record.
#[inline]
pub fn decode_chart_hover(words: &[u32; 6]) -> Option<ChartHoverEvent> {
    let selection = decode_chart_selection(words)?;
    let anchor_x = f32::from_bits(words[2]);
    let anchor_y = f32::from_bits(words[3]);
    let value = f32::from_bits(words[4]);
    if !anchor_x.is_finite() || !anchor_y.is_finite() || !value.is_finite() {
        return None;
    }
    Some(ChartHoverEvent { selection, anchor_x, anchor_y, value })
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

/// Decodes a [`ValidatedEvent`] as a [`ChartHoverEvent`] when it is a [`ChartEvent::Hover`] on
/// [`Chart::KEY`].
#[inline]
pub fn chart_hover_event(ev: &ValidatedEvent<'_>) -> Option<ChartHoverEvent> {
    if ev.as_event::<ChartEvent>(Chart::KEY) == Some(ChartEvent::Hover) {
        decode_chart_hover(&ev.payload())
    } else {
        None
    }
}

/// Extension helpers for emitting [`ChartEvent`] records into an [`EventBatchBuf`].
pub trait ChartEventBufExt {
    /// Appends a [`ChartEvent::Select`] event carrying `selection` to this batch.
    fn push_chart_select(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        selection: ChartSelection,
    );

    /// Appends a [`ChartEvent::Hover`] event carrying `hover` to this batch.
    fn push_chart_hover(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        hover: ChartHoverEvent,
    );

    /// Appends a [`ChartEvent::HoverLeave`] event clearing hover/crosshair state.
    fn push_chart_hover_leave(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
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
            nativeview_abi::TableEventInput {
                table: Chart::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [
                    u32::from(selection.group_idx),
                    u32::from(selection.item_idx),
                    0,
                    0,
                    0,
                    0,
                ],
            },
            ChartEvent::Select,
            &[],
        );
    }

    #[inline]
    fn push_chart_hover(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        hover: ChartHoverEvent,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: Chart::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [
                    u32::from(hover.selection.group_idx),
                    u32::from(hover.selection.item_idx),
                    hover.anchor_x.to_bits(),
                    hover.anchor_y.to_bits(),
                    hover.value.to_bits(),
                    0,
                ],
            },
            ChartEvent::Hover,
            &[],
        );
    }

    #[inline]
    fn push_chart_hover_leave(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: Chart::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            ChartEvent::HoverLeave,
            &[],
        );
    }
}

impl ChartValue {
    /// Sets both `selected_group` / `selected_item` from one optional [`ChartSelection`].
    #[inline]
    pub fn with_selection(mut self, selection: Option<ChartSelection>) -> Self {
        self.selected_group = selection.map(|s| s.group_idx);
        self.selected_item = selection.map(|s| s.item_idx);
        self
    }

    /// The selection when both `selected_group` and `selected_item` are set.
    #[inline]
    pub fn selection(&self) -> Option<ChartSelection> {
        Some(ChartSelection::new(self.selected_group?, self.selected_item?))
    }

    /// Sets both `hovered_group` / `hovered_item` from one optional [`ChartSelection`].
    #[inline]
    pub fn with_hovered(mut self, hovered: Option<ChartSelection>) -> Self {
        self.hovered_group = hovered.map(|s| s.group_idx);
        self.hovered_item = hovered.map(|s| s.item_idx);
        self
    }

    /// The hovered item when both `hovered_group` and `hovered_item` are set.
    #[inline]
    pub fn hovered(&self) -> Option<ChartSelection> {
        Some(ChartSelection::new(self.hovered_group?, self.hovered_item?))
    }
}

#[cfg(test)]
mod tests;
