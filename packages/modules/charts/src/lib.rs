//! Declarative, data-oriented chart primitives and dual-mode SVG emitters for **Native View Engine**.
//!
//! `nativeview-charts` provides the platform-agnostic [`Chart`] (`nv.chart`) sparse `NodeStore`
//! table, [`ChartSpec`] flat binary resource (`nv.res.chart_spec`), 14-slot [`ChartPalette`]
//! (`nv.res.chart_palette`), Wilkinson/Heckbert nice-tick linear & `log10` axes, Bruls–Huizing–van
//! Wijk 2-level squarified treemaps, deterministic hit-testing, and pure-Rust standalone + Web SVG
//! emitters with zero backend or `serde_json` dependencies.
//!
//! Most applications access charts via the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`features = ["ui"]`), or depend on `nativeview-charts` directly for server-side
//! SVG rendering, custom native renderers, or headless analytics.
//!
//! ![Declarative Charts Visualization](https://nativeview.org/assets/docs/module-charts.svg)
//!
//! ## Quick Start
//!
//! Build a declarative [`ChartSpec`] and render a pure, GitHub-safe standalone SVG document with
//! [`render_standalone_svg`]:
//!
//! ```rust
//! use nativeview_charts::{
//!     render_standalone_svg, AxisFormat, ChartColorSlot, ChartPalette, ChartReferenceLine,
//!     ChartSeries, ChartSpec,
//! };
//!
//! let spec = ChartSpec::bar()
//!     .show_grid(true)
//!     .show_axes(true)
//!     .show_legend(true)
//!     .y_format(AxisFormat::Number)
//!     .x_labels(["Q1", "Q2", "Q3", "Q4"])
//!     .series(ChartSeries::from_ys("Revenue", ChartColorSlot::Series0, [42.0, 58.0, 71.0, 84.0]))
//!     .series(ChartSeries::from_ys("Target", ChartColorSlot::Series1, [40.0, 55.0, 65.0, 80.0]))
//!     .reference_line(ChartReferenceLine::y_threshold(75.0, "Goal"));
//!
//! let svg = render_standalone_svg(&spec, &ChartPalette::DEFAULT_DARK, 640.0, 320.0);
//! assert!(svg.starts_with("<svg "));
//! assert!(svg.ends_with("</svg>"));
//! assert!(svg.contains("Revenue"));
//! ```
//!
//! ## Modules & Key Types
//!
//! - [`Chart`] / [`ChartValue`] / [`ChartEvent`] / [`ChartSelection`] — Sparse `nv.chart` node table and interactive selection events.
//! - [`model`] — Declarative [`ChartSpec`], [`ChartSeries`], [`ChartPoint`], [`ChartReferenceLine`], [`ChartTreemapGroup`], [`ChartHeatmapCell`].
//! - [`palette`] — 14-slot [`ChartPalette`] (`DEFAULT_DARK`, `DEFAULT_LIGHT`) and [`ChartColorSlot`].
//! - [`axes`] — Nice-tick linear/`log10` [`compute_nice_axis`], [`AxisFormat`], and [`PlotRect`].
//! - [`treemap`] — 2-level nested squarified [`layout_treemap`] and [`TreemapWeighting`].
//! - [`geometry`] — Shared deterministic bar/line/heatmap/treemap layout and [`hit_test_chart`].
//! - [`svg`] — Standalone [`render_standalone_svg`] and CSP-safe interactive [`write_web_svg_inner`].
//! - [`parity`] — Canonical `160x96` cross-host visual parity fixtures and pixel verifiers.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod axes;
pub mod model;
mod desc;
mod flat;
pub mod geometry;
pub mod palette;
pub mod parity;
pub mod svg;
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
