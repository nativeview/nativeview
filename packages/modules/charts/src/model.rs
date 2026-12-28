//! Ergonomic [`ChartSpec`] data model and builders (`nv.res.chart_spec`).

use crate::axes::{AxisFormat, AxisScale};
use crate::desc::{
    AXIS_Y, AXIS_Y2, CHART_FLAG_HAS_Y2_MAX, CHART_FLAG_HAS_Y2_MIN, CHART_FLAG_HAS_Y_MAX,
    CHART_FLAG_HAS_Y_MIN, CHART_FLAG_HORIZONTAL, CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_BAR_LABELS,
    CHART_FLAG_SHOW_CROSSHAIR, CHART_FLAG_SHOW_GRID, CHART_FLAG_SHOW_LEGEND, ChartKind,
    ChartSeriesKind, ChartYAxis, MAX_PIE_INNER_RADIUS, MAX_PIE_PADDING_ANGLE,
};
use crate::palette::ChartColorSlot;
use crate::treemap::TreemapWeighting;

/// One data point inside a [`ChartSeries`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChartPoint {
    /// Horizontal coordinate or category index.
    pub x: f32,
    /// Vertical metric value (or slice weight in `Pie` / `Donut` charts).
    pub y: f32,
    /// Optional per-point tooltip, slice, or bar-end annotation label.
    pub label: String,
    /// Optional per-point / per-bar / per-slice semantic color override.
    pub color_slot: Option<ChartColorSlot>,
}

impl ChartPoint {
    /// Creates a data point at `(x, y)` with an empty label and inherited series color.
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y, label: String::new(), color_slot: None }
    }

    /// Attaches a display/tooltip label to this point.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Overrides the semantic color slot for this individual bar, point, or pie slice.
    pub fn with_color_slot(mut self, slot: ChartColorSlot) -> Self {
        self.color_slot = Some(slot);
        self
    }
}

/// One named data series for Bar / StackedBar / Line / Area / Sparkline / Composed / Pie / Donut charts.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSeries {
    /// Display name shown in legends and tooltips.
    pub name: String,
    /// Semantic [`ChartColorSlot`] assigned to this series.
    pub color_slot: ChartColorSlot,
    /// Per-series geometry override (especially for [`ChartKind::Composed`]).
    pub kind: ChartSeriesKind,
    /// Target Y-axis (`Left` or `Right` for dual-axis [`ChartKind::Composed`] charts).
    pub y_axis: ChartYAxis,
    /// Whether to fill the translucent area beneath a line series.
    pub area_fill: bool,
    /// Whether to stroke the line with dashes.
    pub dashed: bool,
    /// Whether to interpolate line/area points with a Fritsch–Carlson monotone cubic curve.
    pub smooth: bool,
    /// Ordered data points belonging to this series.
    pub points: Vec<ChartPoint>,
}

impl ChartSeries {
    /// Creates an empty named series with the given color slot.
    pub fn new(name: impl Into<String>, color_slot: ChartColorSlot) -> Self {
        Self {
            name: name.into(),
            color_slot,
            kind: ChartSeriesKind::Inherit,
            y_axis: ChartYAxis::Left,
            area_fill: false,
            dashed: false,
            smooth: false,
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
            kind: ChartSeriesKind::Inherit,
            y_axis: ChartYAxis::Left,
            area_fill: false,
            dashed: false,
            smooth: false,
            points,
        }
    }

    /// Replaces the series data points.
    pub fn points(mut self, points: Vec<ChartPoint>) -> Self {
        self.points = points;
        self
    }

    /// Sets the explicit series geometry kind for [`ChartKind::Composed`] charts.
    pub fn kind(mut self, kind: ChartSeriesKind) -> Self {
        self.kind = kind;
        self
    }

    /// Marks this series as a bar series inside a [`ChartKind::Composed`] chart.
    pub fn as_bar(mut self) -> Self {
        self.kind = ChartSeriesKind::Bar;
        self
    }

    /// Marks this series as a stacked-bar series inside a [`ChartKind::Composed`] chart.
    pub fn as_stacked_bar(mut self) -> Self {
        self.kind = ChartSeriesKind::StackedBar;
        self
    }

    /// Marks this series as a line series inside a [`ChartKind::Composed`] chart.
    pub fn as_line(mut self) -> Self {
        self.kind = ChartSeriesKind::Line;
        self
    }

    /// Marks this series as an area series inside a [`ChartKind::Composed`] chart.
    pub fn as_area(mut self) -> Self {
        self.kind = ChartSeriesKind::Area;
        self.area_fill = true;
        self
    }

    /// Assigns this series to the primary (`Left`) or secondary (`Right`) Y-axis.
    pub fn y_axis(mut self, axis: ChartYAxis) -> Self {
        self.y_axis = axis;
        self
    }

    /// Convenience toggle for assigning this series to the secondary (right) Y-axis.
    pub fn secondary_axis(mut self, enabled: bool) -> Self {
        self.y_axis = if enabled { ChartYAxis::Right } else { ChartYAxis::Left };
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

    /// Enables or disables Fritsch–Carlson monotone cubic curve smoothing.
    pub fn smooth(mut self, enabled: bool) -> Self {
        self.smooth = enabled;
        self
    }

    /// Resolves the effective rendering geometry for this series within a chart of `chart_kind`.
    #[inline]
    pub const fn resolved_kind(&self, chart_kind: ChartKind) -> ChartSeriesKind {
        match self.kind {
            ChartSeriesKind::Inherit => match chart_kind {
                ChartKind::Bar => ChartSeriesKind::Bar,
                ChartKind::StackedBar => ChartSeriesKind::StackedBar,
                ChartKind::Area => ChartSeriesKind::Area,
                ChartKind::Line | ChartKind::Sparkline | ChartKind::Composed => ChartSeriesKind::Line,
                ChartKind::Treemap | ChartKind::Heatmap | ChartKind::Pie | ChartKind::Donut => {
                    ChartSeriesKind::Inherit
                }
            },
            explicit => explicit,
        }
    }

    /// Appends a live streaming sample in-place, shifting elements without re-allocating once the
    /// series has reached `max_points`.
    pub fn push_live_point(&mut self, x: f32, y: f32, max_points: usize) {
        if max_points == 0 {
            self.points.clear();
            return;
        }
        if self.points.len() >= max_points {
            let drop_n = self.points.len() + 1 - max_points;
            let len = self.points.len();
            if drop_n < len {
                self.points.rotate_left(drop_n);
                self.points.truncate(max_points - 1);
            } else {
                self.points.clear();
            }
        }
        self.points.push(ChartPoint::new(x, y));
    }
}

/// Budget / threshold reference line along the X, primary Y, or secondary Y2 axis.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartReferenceLine {
    /// Target axis (`AXIS_X`, `AXIS_Y`, or `AXIS_Y2`).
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
    /// Creates a dashed horizontal primary Y-axis threshold line at `value`.
    pub fn y_threshold(value: f32, label: impl Into<String>) -> Self {
        Self {
            axis: AXIS_Y,
            value,
            color_slot: ChartColorSlot::Threshold,
            dashed: true,
            label: label.into(),
        }
    }

    /// Creates a dashed horizontal secondary (right) Y2-axis threshold line at `value`.
    pub fn y2_threshold(value: f32, label: impl Into<String>) -> Self {
        Self {
            axis: AXIS_Y2,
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
        Self { label: label.into(), color_slot, items: Vec::new() }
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
        Self { row, col, value, color_slot, label: String::new() }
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
    /// Visualization type (bar, stacked bar, line, area, sparkline, treemap, heatmap, pie, donut, composed).
    pub kind: ChartKind,
    /// Whether bar charts render horizontally instead of vertically.
    pub horizontal: bool,
    /// Whether to draw plot gridlines.
    pub show_grid: bool,
    /// Whether to draw axes and tick labels.
    pub show_axes: bool,
    /// Whether to render a series/slice legend above the plot.
    pub show_legend: bool,
    /// Whether to draw formatted value labels at bar ends.
    pub show_bar_labels: bool,
    /// Whether to draw a live hover/focus crosshair guideline.
    pub show_crosshair: bool,
    /// Numeric scale of the primary (left) value axis (`Linear` or `Log10`).
    pub y_scale: AxisScale,
    /// Unit formatter for primary (left) value-axis tick labels.
    pub y_format: AxisFormat,
    /// Numeric scale of the secondary (right) value axis for [`ChartKind::Composed`].
    pub y2_scale: AxisScale,
    /// Unit formatter for secondary (right) value-axis tick labels.
    pub y2_format: AxisFormat,
    /// Area weighting strategy used by `ChartKind::Treemap`.
    pub weighting: TreemapWeighting,
    /// Optional explicit lower bound for the primary value axis.
    pub y_min: Option<f32>,
    /// Optional explicit upper bound for the primary value axis.
    pub y_max: Option<f32>,
    /// Optional explicit lower bound for the secondary value axis.
    pub y2_min: Option<f32>,
    /// Optional explicit upper bound for the secondary value axis.
    pub y2_max: Option<f32>,
    /// Inner radius fraction for `Pie` (`0.0`) / `Donut` (`0.0..=0.95`).
    pub inner_radius_ratio: f32,
    /// Angular gap between adjacent slices in degrees (`0.0..=45.0`) for `Pie` / `Donut`.
    pub padding_angle: f32,
    /// Primary metric value rendered inside a `Donut` center slot (e.g. `"$128k"`).
    pub center_metric: String,
    /// Secondary subtitle label rendered under `center_metric` inside a `Donut`.
    pub center_label: String,
    /// Optional X-axis title string.
    pub x_title: String,
    /// Optional primary (left) Y-axis title string.
    pub y_title: String,
    /// Optional secondary (right) Y-axis title string.
    pub y2_title: String,
    /// Ordered X-axis category labels.
    pub x_labels: Vec<String>,
    /// Ordered Y-axis category labels (used by heatmaps).
    pub y_labels: Vec<String>,
    /// Plotted series for Cartesian, Composed, Sparkline, and Pie/Donut charts.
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
    /// Creates an empty specification for `kind` with sensible axis/grid/donut defaults.
    pub fn new(kind: ChartKind) -> Self {
        let is_cartesian = kind.is_cartesian();
        let is_donut = kind == ChartKind::Donut;
        Self {
            kind,
            horizontal: false,
            show_grid: is_cartesian,
            show_axes: is_cartesian,
            show_legend: false,
            show_bar_labels: false,
            show_crosshair: false,
            y_scale: AxisScale::Linear,
            y_format: AxisFormat::Auto,
            y2_scale: AxisScale::Linear,
            y2_format: AxisFormat::Auto,
            weighting: TreemapWeighting::Sqrt,
            y_min: None,
            y_max: None,
            y2_min: None,
            y2_max: None,
            inner_radius_ratio: if is_donut { 0.58 } else { 0.0 },
            padding_angle: if is_donut { 2.0 } else { 0.0 },
            center_metric: String::new(),
            center_label: String::new(),
            x_title: String::new(),
            y_title: String::new(),
            y2_title: String::new(),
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
    /// Creates a polar pie chart specification.
    pub fn pie() -> Self { Self::new(ChartKind::Pie) }
    /// Creates a polar donut chart specification (`inner_radius_ratio = 0.58`, `padding_angle = 2.0`).
    pub fn donut() -> Self { Self::new(ChartKind::Donut) }
    /// Creates a composed mixed bar + line chart specification supporting dual Y-axes.
    pub fn composed() -> Self { Self::new(ChartKind::Composed) }

    /// Sets horizontal bar orientation.
    pub fn horizontal(mut self, v: bool) -> Self { self.horizontal = v; self }
    /// Toggles plot gridlines.
    pub fn show_grid(mut self, v: bool) -> Self { self.show_grid = v; self }
    /// Toggles axis lines and tick labels.
    pub fn show_axes(mut self, v: bool) -> Self { self.show_axes = v; self }
    /// Toggles the series/slice legend.
    pub fn show_legend(mut self, v: bool) -> Self { self.show_legend = v; self }
    /// Toggles formatted value labels drawn at bar ends.
    pub fn show_bar_labels(mut self, v: bool) -> Self { self.show_bar_labels = v; self }
    /// Toggles hover/focus crosshair lines.
    pub fn show_crosshair(mut self, v: bool) -> Self { self.show_crosshair = v; self }
    /// Sets the primary value-axis numeric scale (`Linear` or `Log10`).
    pub fn y_scale(mut self, s: AxisScale) -> Self { self.y_scale = s; self }
    /// Sets the primary value-axis unit formatter.
    pub fn y_format(mut self, f: AxisFormat) -> Self { self.y_format = f; self }
    /// Sets the secondary (right) value-axis numeric scale (`Linear` or `Log10`).
    pub fn y2_scale(mut self, s: AxisScale) -> Self { self.y2_scale = s; self }
    /// Sets the secondary (right) value-axis unit formatter.
    pub fn y2_format(mut self, f: AxisFormat) -> Self { self.y2_format = f; self }
    /// Sets the treemap tile area weighting strategy.
    pub fn weighting(mut self, w: TreemapWeighting) -> Self { self.weighting = w; self }
    /// Sets explicit optional `[min, max]` bounds for the primary value axis.
    pub fn y_bounds(mut self, min: Option<f32>, max: Option<f32>) -> Self {
        self.y_min = min;
        self.y_max = max;
        self
    }
    /// Sets explicit optional `[min, max]` bounds for the secondary (right) value axis.
    pub fn y2_bounds(mut self, min: Option<f32>, max: Option<f32>) -> Self {
        self.y2_min = min;
        self.y2_max = max;
        self
    }
    /// Sets the Donut inner-radius fraction (clamped to `0.0..=0.95`).
    pub fn inner_radius_ratio(mut self, ratio: f32) -> Self {
        self.inner_radius_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, MAX_PIE_INNER_RADIUS)
        } else {
            0.0
        };
        self
    }
    /// Sets the angular gap in degrees between Pie/Donut slices (clamped to `0.0..=45.0`).
    pub fn padding_angle(mut self, deg: f32) -> Self {
        self.padding_angle = if deg.is_finite() {
            deg.clamp(0.0, MAX_PIE_PADDING_ANGLE)
        } else {
            0.0
        };
        self
    }
    /// Sets the primary metric and optional subtitle rendered in the center of a Donut chart.
    pub fn center_metric(mut self, metric: impl Into<String>, label: impl Into<String>) -> Self {
        self.center_metric = metric.into();
        self.center_label = label.into();
        self
    }
    /// Appends one slice to a `Pie` or `Donut` chart specification.
    pub fn pie_slice(
        mut self,
        label: impl Into<String>,
        value: f32,
        color_slot: ChartColorSlot,
    ) -> Self {
        if self.series.is_empty() {
            self.series.push(ChartSeries::new("", ChartColorSlot::Series0));
        }
        let idx = self.series[0].points.len();
        self.series[0].points.push(
            ChartPoint::new(idx as f32, value)
                .with_label(label)
                .with_color_slot(color_slot),
        );
        self
    }
    /// Sets the X-axis title string.
    pub fn x_title(mut self, title: impl Into<String>) -> Self { self.x_title = title.into(); self }
    /// Sets the primary (left) Y-axis title string.
    pub fn y_title(mut self, title: impl Into<String>) -> Self { self.y_title = title.into(); self }
    /// Sets the secondary (right) Y-axis title string.
    pub fn y2_title(mut self, title: impl Into<String>) -> Self { self.y2_title = title.into(); self }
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

    /// Returns `true` when any series or reference line targets the secondary (right) Y-axis,
    /// or when secondary Y-axis metadata (`y2_title`, `y2_min`, `y2_max`) is configured.
    #[inline]
    pub fn has_secondary_y_axis(&self) -> bool {
        self.series.iter().any(|s| s.y_axis == ChartYAxis::Right)
            || self.reference_lines.iter().any(|r| r.axis == AXIS_Y2)
            || !self.y2_title.is_empty()
            || self.y2_min.is_some()
            || self.y2_max.is_some()
    }

    pub(crate) fn header_flags(&self) -> u32 {
        let mut f = 0u32;
        if self.horizontal { f |= CHART_FLAG_HORIZONTAL; }
        if self.show_grid { f |= CHART_FLAG_SHOW_GRID; }
        if self.show_axes { f |= CHART_FLAG_SHOW_AXES; }
        if self.show_legend { f |= CHART_FLAG_SHOW_LEGEND; }
        if self.y_min.is_some() { f |= CHART_FLAG_HAS_Y_MIN; }
        if self.y_max.is_some() { f |= CHART_FLAG_HAS_Y_MAX; }
        if self.show_bar_labels { f |= CHART_FLAG_SHOW_BAR_LABELS; }
        if self.y2_min.is_some() { f |= CHART_FLAG_HAS_Y2_MIN; }
        if self.y2_max.is_some() { f |= CHART_FLAG_HAS_Y2_MAX; }
        if self.show_crosshair { f |= CHART_FLAG_SHOW_CROSSHAIR; }
        f
    }
}
