//! Ergonomic [`ChartSpec`] data model and builders (`nv.res.chart_spec`).

use crate::axes::{AxisFormat, AxisScale};
use crate::desc::{
    AXIS_Y, CHART_FLAG_HAS_Y_MAX, CHART_FLAG_HAS_Y_MIN, CHART_FLAG_HORIZONTAL,
    CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_GRID, CHART_FLAG_SHOW_LEGEND, ChartKind,
};
use crate::palette::ChartColorSlot;
use crate::treemap::TreemapWeighting;

/// One data point inside a [`ChartSeries`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChartPoint {
    /// Horizontal coordinate or category index.
    pub x: f32,
    /// Vertical metric value.
    pub y: f32,
    /// Optional per-point tooltip or annotation label.
    pub label: String,
}

impl ChartPoint {
    /// Creates a data point at `(x, y)` with an empty label.
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y, label: String::new() }
    }

    /// Attaches a display/tooltip label to this point.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

/// One named data series for Bar / StackedBar / Line / Area / Sparkline charts.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSeries {
    /// Display name shown in legends and tooltips.
    pub name: String,
    /// Semantic [`ChartColorSlot`] assigned to this series.
    pub color_slot: ChartColorSlot,
    /// Whether to fill the translucent area beneath a line series.
    pub area_fill: bool,
    /// Whether to stroke the line with dashes.
    pub dashed: bool,
    /// Ordered data points belonging to this series.
    pub points: Vec<ChartPoint>,
}

impl ChartSeries {
    /// Creates an empty named series with the given color slot.
    pub fn new(name: impl Into<String>, color_slot: ChartColorSlot) -> Self {
        Self {
            name: name.into(),
            color_slot,
            area_fill: false,
            dashed: false,
            points: Vec::new(),
        }
    }

    /// Creates a series from sequential Y values (assigning `x = 0, 1, 2, ...`).
    pub fn from_ys(
        name: impl Into<String>,
        color_slot: ChartColorSlot,
        ys: impl IntoIterator<Item = f32>,
    ) -> Self {
        let points = ys
            .into_iter()
            .enumerate()
            .map(|(i, y)| ChartPoint::new(i as f32, y))
            .collect();
        Self {
            name: name.into(),
            color_slot,
            area_fill: false,
            dashed: false,
            points,
        }
    }

    /// Replaces the series data points.
    pub fn points(mut self, points: Vec<ChartPoint>) -> Self {
        self.points = points;
        self
    }

    /// Enables or disables translucent area fill under the series curve.
    pub fn area_fill(mut self, enabled: bool) -> Self {
        self.area_fill = enabled;
        self
    }

    /// Enables or disables dashed line styling.
    pub fn dashed(mut self, enabled: bool) -> Self {
        self.dashed = enabled;
        self
    }
}

/// Budget / threshold reference line along the X or Y axis.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartReferenceLine {
    /// Target axis (`AXIS_X` or `AXIS_Y`).
    pub axis: u32,
    /// Numeric coordinate where the reference line is drawn.
    pub value: f32,
    /// Semantic color slot for the line and label.
    pub color_slot: ChartColorSlot,
    /// Whether the reference line is dashed.
    pub dashed: bool,
    /// Optional annotation label drawn beside the line.
    pub label: String,
}

impl ChartReferenceLine {
    /// Creates a dashed horizontal Y-axis threshold line at `value`.
    pub fn y_threshold(value: f32, label: impl Into<String>) -> Self {
        Self {
            axis: AXIS_Y,
            value,
            color_slot: ChartColorSlot::Threshold,
            dashed: true,
            label: label.into(),
        }
    }

    /// Overrides the semantic color slot used for this reference line.
    pub fn color_slot(mut self, slot: ChartColorSlot) -> Self {
        self.color_slot = slot;
        self
    }
}

/// One leaf tile inside a [`ChartTreemapGroup`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChartTreemapItem {
    /// Primary tile title.
    pub label: String,
    /// Optional secondary detail line (e.g. formatted size or percentage).
    pub detail: String,
    /// Non-negative raw weight determining tile area.
    pub weight: f32,
    /// Semantic color slot for the tile fill.
    pub color_slot: ChartColorSlot,
    /// Whether to draw a diagonal hatch overlay on this tile.
    pub hatched: bool,
}

impl ChartTreemapItem {
    /// Creates a treemap tile with `label`, `weight`, and `color_slot`.
    pub fn new(label: impl Into<String>, weight: f32, color_slot: ChartColorSlot) -> Self {
        Self {
            label: label.into(),
            detail: String::new(),
            weight,
            color_slot,
            hatched: false,
        }
    }

    /// Sets the secondary detail caption shown on sufficiently large tiles.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Enables or disables diagonal hatching on this tile.
    pub fn hatched(mut self, hatched: bool) -> Self {
        self.hatched = hatched;
        self
    }
}

/// One top-level hierarchical group inside a squarified treemap.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartTreemapGroup {
    /// Group header label.
    pub label: String,
    /// Semantic color slot for the group frame and header pill.
    pub color_slot: ChartColorSlot,
    /// Leaf tiles laid out inside this group.
    pub items: Vec<ChartTreemapItem>,
}

impl ChartTreemapGroup {
    /// Creates an empty treemap group with `label` and `color_slot`.
    pub fn new(label: impl Into<String>, color_slot: ChartColorSlot) -> Self {
        Self {
            label: label.into(),
            color_slot,
            items: Vec::new(),
        }
    }

    /// Sets the leaf tiles contained in this group.
    pub fn items(mut self, items: Vec<ChartTreemapItem>) -> Self {
        self.items = items;
        self
    }
}

/// One cell in a 2D heatmap / matrix chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartHeatmapCell {
    /// 0-based row index.
    pub row: u32,
    /// 0-based column index.
    pub col: u32,
    /// Numeric cell intensity or metric value.
    pub value: f32,
    /// Semantic color slot used to shade the cell.
    pub color_slot: ChartColorSlot,
    /// Optional short label rendered inside the cell.
    pub label: String,
}

impl ChartHeatmapCell {
    /// Creates a heatmap cell at `(row, col)` with `value` and `color_slot`.
    pub fn new(row: u32, col: u32, value: f32, color_slot: ChartColorSlot) -> Self {
        Self {
            row,
            col,
            value,
            color_slot,
            label: String::new(),
        }
    }

    /// Sets the short text displayed inside this cell.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

/// Complete declarative chart specification stored as a [`nativeview_store::FlatResource`] (`nv.res.chart_spec`).
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpec {
    /// Visualization type (bar, stacked bar, line, area, sparkline, treemap, heatmap).
    pub kind: ChartKind,
    /// Whether bar charts render horizontally instead of vertically.
    pub horizontal: bool,
    /// Whether to draw plot gridlines.
    pub show_grid: bool,
    /// Whether to draw axes and tick labels.
    pub show_axes: bool,
    /// Whether to render a series legend above the plot.
    pub show_legend: bool,
    /// Numeric scale of the value axis (`Linear` or `Log10`).
    pub y_scale: AxisScale,
    /// Unit formatter for value-axis tick labels.
    pub y_format: AxisFormat,
    /// Area weighting strategy used by `ChartKind::Treemap`.
    pub weighting: TreemapWeighting,
    /// Optional explicit lower bound for the value axis.
    pub y_min: Option<f32>,
    /// Optional explicit upper bound for the value axis.
    pub y_max: Option<f32>,
    /// Optional X-axis title string.
    pub x_title: String,
    /// Optional Y-axis title string.
    pub y_title: String,
    /// Ordered X-axis category labels.
    pub x_labels: Vec<String>,
    /// Ordered Y-axis category labels (used by heatmaps).
    pub y_labels: Vec<String>,
    /// Plotted series for Cartesian and sparkline charts.
    pub series: Vec<ChartSeries>,
    /// Optional reference / threshold marker lines.
    pub reference_lines: Vec<ChartReferenceLine>,
    /// Hierarchical groups for `ChartKind::Treemap`.
    pub treemap_groups: Vec<ChartTreemapGroup>,
    /// Matrix cells for `ChartKind::Heatmap`.
    pub heatmap_cells: Vec<ChartHeatmapCell>,
}

impl Default for ChartSpec {
    fn default() -> Self {
        Self::new(ChartKind::Bar)
    }
}

impl ChartSpec {
    /// Creates an empty specification for `kind` with sensible axis/grid defaults.
    pub fn new(kind: ChartKind) -> Self {
        let is_cartesian = kind.is_cartesian();
        Self {
            kind,
            horizontal: false,
            show_grid: is_cartesian,
            show_axes: is_cartesian,
            show_legend: false,
            y_scale: AxisScale::Linear,
            y_format: AxisFormat::Auto,
            weighting: TreemapWeighting::Sqrt,
            y_min: None,
            y_max: None,
            x_title: String::new(),
            y_title: String::new(),
            x_labels: Vec::new(),
            y_labels: Vec::new(),
            series: Vec::new(),
            reference_lines: Vec::new(),
            treemap_groups: Vec::new(),
            heatmap_cells: Vec::new(),
        }
    }

    /// Creates a grouped bar chart specification.
    pub fn bar() -> Self { Self::new(ChartKind::Bar) }
    /// Creates a stacked bar chart specification.
    pub fn stacked_bar() -> Self { Self::new(ChartKind::StackedBar) }
    /// Creates a line chart specification.
    pub fn line() -> Self { Self::new(ChartKind::Line) }
    /// Creates a filled area chart specification.
    pub fn area() -> Self { Self::new(ChartKind::Area) }
    /// Creates a minimal sparkline chart specification.
    pub fn sparkline() -> Self { Self::new(ChartKind::Sparkline) }
    /// Creates a 2-level squarified treemap specification.
    pub fn treemap() -> Self { Self::new(ChartKind::Treemap) }
    /// Creates a 2D heatmap specification.
    pub fn heatmap() -> Self { Self::new(ChartKind::Heatmap) }

    /// Sets horizontal bar orientation.
    pub fn horizontal(mut self, v: bool) -> Self { self.horizontal = v; self }
    /// Toggles plot gridlines.
    pub fn show_grid(mut self, v: bool) -> Self { self.show_grid = v; self }
    /// Toggles axis lines and tick labels.
    pub fn show_axes(mut self, v: bool) -> Self { self.show_axes = v; self }
    /// Toggles the series legend.
    pub fn show_legend(mut self, v: bool) -> Self { self.show_legend = v; self }
    /// Sets the value-axis numeric scale (`Linear` or `Log10`).
    pub fn y_scale(mut self, s: AxisScale) -> Self { self.y_scale = s; self }
    /// Sets the value-axis unit formatter.
    pub fn y_format(mut self, f: AxisFormat) -> Self { self.y_format = f; self }
    /// Sets the treemap tile area weighting strategy.
    pub fn weighting(mut self, w: TreemapWeighting) -> Self { self.weighting = w; self }
    /// Sets explicit optional `[min, max]` bounds for the value axis.
    pub fn y_bounds(mut self, min: Option<f32>, max: Option<f32>) -> Self {
        self.y_min = min;
        self.y_max = max;
        self
    }
    /// Sets the X-axis title string.
    pub fn x_title(mut self, title: impl Into<String>) -> Self { self.x_title = title.into(); self }
    /// Sets the Y-axis title string.
    pub fn y_title(mut self, title: impl Into<String>) -> Self { self.y_title = title.into(); self }
    /// Sets the ordered X-axis category labels.
    pub fn x_labels<S: Into<String>>(mut self, labels: impl IntoIterator<Item = S>) -> Self {
        self.x_labels = labels.into_iter().map(Into::into).collect();
        self
    }
    /// Sets the ordered Y-axis category labels.
    pub fn y_labels<S: Into<String>>(mut self, labels: impl IntoIterator<Item = S>) -> Self {
        self.y_labels = labels.into_iter().map(Into::into).collect();
        self
    }
    /// Appends a [`ChartSeries`] to the specification.
    pub fn series(mut self, s: ChartSeries) -> Self { self.series.push(s); self }
    /// Appends a [`ChartReferenceLine`] to the specification.
    pub fn reference_line(mut self, r: ChartReferenceLine) -> Self {
        self.reference_lines.push(r);
        self
    }
    /// Appends a [`ChartTreemapGroup`] to the specification.
    pub fn treemap_group(mut self, g: ChartTreemapGroup) -> Self {
        self.treemap_groups.push(g);
        self
    }
    /// Appends a [`ChartHeatmapCell`] to the specification.
    pub fn heatmap_cell(mut self, c: ChartHeatmapCell) -> Self {
        self.heatmap_cells.push(c);
        self
    }

    pub(crate) fn header_flags(&self) -> u32 {
        let mut f = 0u32;
        if self.horizontal { f |= CHART_FLAG_HORIZONTAL; }
        if self.show_grid { f |= CHART_FLAG_SHOW_GRID; }
        if self.show_axes { f |= CHART_FLAG_SHOW_AXES; }
        if self.show_legend { f |= CHART_FLAG_SHOW_LEGEND; }
        if self.y_min.is_some() { f |= CHART_FLAG_HAS_Y_MIN; }
        if self.y_max.is_some() { f |= CHART_FLAG_HAS_Y_MAX; }
        f
    }
}
