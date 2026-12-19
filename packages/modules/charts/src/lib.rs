//! Declarative, data-oriented chart primitives and SVG emitters for **Native View Engine**.
//!
//! `nativeview-charts` provides [`ChartSpec`] (bar, stacked bar, line, area, sparkline, 2-level
//! squarified treemap, and 2D heatmap), 14-slot semantic [`ChartPalette`] themes, linear and
//! `log10` nice-tick axes, deterministic [`hit_test_chart`] selection, the [`Chart`] (`nv.chart`)
//! sparse `NodeStore` table, and pure-Rust standalone and Web SVG emitters. Most apps consume
//! charts through the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate or depend
//! on `nativeview-charts` directly for server-side SVG export and headless testing.
//!
//! ![Declarative Charts Visualization](https://nativeview.org/assets/docs/module-charts.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_charts::{
//!     render_standalone_svg, AxisFormat, ChartColorSlot, ChartPalette, ChartReferenceLine,
//!     ChartSeries, ChartSpec,
//! };
//!
//! fn main() {
//!     let spec = ChartSpec::bar()
//!         .show_grid(true)
//!         .show_axes(true)
//!         .show_legend(true)
//!         .y_format(AxisFormat::Number)
//!         .x_labels(["Q1", "Q2", "Q3", "Q4"])
//!         .series(ChartSeries::from_ys("Revenue", ChartColorSlot::Series0, [42.0, 58.0, 71.0, 84.0]))
//!         .series(ChartSeries::from_ys("Target", ChartColorSlot::Series1, [40.0, 55.0, 65.0, 80.0]))
//!         .reference_line(ChartReferenceLine::y_threshold(75.0, "Goal"));
//!
//!     let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 320.0);
//!     assert!(svg.starts_with("<svg "));
//!     assert!(svg.ends_with("</svg>"));
//!     assert!(svg.contains("Revenue"));
//! }
//! ```
//!
//! ## Platforms & Guides
//!
//! All seven [`ChartKind`] variants render across Web (inline `<svg>` + CSS custom properties),
//! Desktop Skia, Apple (SwiftUI `NvChartView` + CoreGraphics), Android (`ChartCanvasView` +
//! Jetpack Compose), Windows (Direct2D), Linux (GTK4 Cairo / Qt 6 `QPainter`), Flutter (`Canvas`),
//! and headless pure-Rust SVG. Interactive tile/cell selection is wired on Web, SwiftUI
//! `NvChartView`, and Android `ChartCanvasView`; other leaves are paint-only and can call
//! [`hit_test_chart`] on pointer events.
//!
//! See the [Charts guides](https://nativeview.org/docs/modules/charts) for `view!` app wiring,
//! axis formatting, custom palettes, and cross-host visual parity testing.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod axes;
pub mod direct;
pub mod model;
mod desc;
mod flat;
pub mod geometry;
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
    AXIS_X, AXIS_X_TITLE, AXIS_Y, AXIS_Y_TITLE, CHART_FLAG_HAS_Y_MAX, CHART_FLAG_HAS_Y_MIN,
    CHART_FLAG_HORIZONTAL, CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_GRID, CHART_FLAG_SHOW_LEGEND,
    CHART_SPEC_CODEC_DESC, ChartKind, MAX_AXIS_LABELS, MAX_CHART_LABEL_BYTES, MAX_CHART_OPS,
    MAX_CHART_SERIES, MAX_HEATMAP_DIM, MAX_HEATMAP_LABEL_BYTES, MAX_TREEMAP_GROUPS,
    REF_LINE_FLAG_DASHED, SERIES_FLAG_AREA_FILL, SERIES_FLAG_DASHED, TILE_FLAG_HATCHED,
};
pub use palette::{CHART_PALETTE_WORDS, ChartColorSlot, ChartPalette};
pub use model::{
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
use nativeview_store::{NodeId, NvTable, Res, Str};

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
    /// Group index (for treemaps) or row index (for heatmaps).
    pub group_idx: u16,
    /// Item index within the group (for treemaps) or column index (for heatmaps).
    pub item_idx: u16,
}

impl ChartSelection {
    /// Creates a selection handle for `(group_idx, item_idx)`.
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
    /// Currently selected group/row index, if any.
    #[effect(paint)]
    pub selected_group: Option<u16>,
    /// Currently selected item/column index, if any.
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
    /// Appends a [`ChartEvent::Select`] event carrying `selection` to this batch.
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
        self.push_event(nativeview_abi::TableEventInput { table: Chart::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [u32::from(selection.group_idx), u32::from(selection.item_idx), 0, 0, 0, 0] }, ChartEvent::Select, &[]);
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
}

#[cfg(test)]
mod tests;

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/types-and-styling.mdx")]
    mod types_and_styling {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
