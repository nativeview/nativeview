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
    pub x: f32,
    pub y: f32,
    pub label: String,
}

impl ChartPoint {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y, label: String::new() }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

/// One named data series for Bar / StackedBar / Line / Area / Sparkline charts.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSeries {
    pub name: String,
    pub color_slot: ChartColorSlot,
    pub area_fill: bool,
    pub dashed: bool,
    pub points: Vec<ChartPoint>,
}

impl ChartSeries {
    pub fn new(name: impl Into<String>, color_slot: ChartColorSlot) -> Self {
        Self {
            name: name.into(),
            color_slot,
            area_fill: false,
            dashed: false,
            points: Vec::new(),
        }
    }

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

    pub fn points(mut self, points: Vec<ChartPoint>) -> Self {
        self.points = points;
        self
    }

    pub fn area_fill(mut self, enabled: bool) -> Self {
        self.area_fill = enabled;
        self
    }

    pub fn dashed(mut self, enabled: bool) -> Self {
        self.dashed = enabled;
        self
    }
}

/// Budget / threshold reference line along the X or Y axis.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartReferenceLine {
    pub axis: u32,
    pub value: f32,
    pub color_slot: ChartColorSlot,
    pub dashed: bool,
    pub label: String,
}

impl ChartReferenceLine {
    pub fn y_threshold(value: f32, label: impl Into<String>) -> Self {
        Self {
            axis: AXIS_Y,
            value,
            color_slot: ChartColorSlot::Threshold,
            dashed: true,
            label: label.into(),
        }
    }

    pub fn color_slot(mut self, slot: ChartColorSlot) -> Self {
        self.color_slot = slot;
        self
    }
}

/// One leaf tile inside a [`ChartTreemapGroup`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChartTreemapItem {
    pub label: String,
    pub detail: String,
    pub weight: f32,
    pub color_slot: ChartColorSlot,
    pub hatched: bool,
}

impl ChartTreemapItem {
    pub fn new(label: impl Into<String>, weight: f32, color_slot: ChartColorSlot) -> Self {
        Self {
            label: label.into(),
            detail: String::new(),
            weight,
            color_slot,
            hatched: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn hatched(mut self, hatched: bool) -> Self {
        self.hatched = hatched;
        self
    }
}

/// One top-level hierarchical group inside a squarified treemap.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartTreemapGroup {
    pub label: String,
    pub color_slot: ChartColorSlot,
    pub items: Vec<ChartTreemapItem>,
}

impl ChartTreemapGroup {
    pub fn new(label: impl Into<String>, color_slot: ChartColorSlot) -> Self {
        Self {
            label: label.into(),
            color_slot,
            items: Vec::new(),
        }
    }

    pub fn items(mut self, items: Vec<ChartTreemapItem>) -> Self {
        self.items = items;
        self
    }
}

/// One cell in a 2D heatmap / matrix chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartHeatmapCell {
    pub row: u32,
    pub col: u32,
    pub value: f32,
    pub color_slot: ChartColorSlot,
    pub label: String,
}

impl ChartHeatmapCell {
    pub fn new(row: u32, col: u32, value: f32, color_slot: ChartColorSlot) -> Self {
        Self {
            row,
            col,
            value,
            color_slot,
            label: String::new(),
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

/// Complete declarative chart specification stored as a [`nativeview_store::FlatResource`] (`nv.res.chart_spec`).
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpec {
    pub kind: ChartKind,
    pub horizontal: bool,
    pub show_grid: bool,
    pub show_axes: bool,
    pub show_legend: bool,
    pub y_scale: AxisScale,
    pub y_format: AxisFormat,
    pub weighting: TreemapWeighting,
    pub y_min: Option<f32>,
    pub y_max: Option<f32>,
    pub x_title: String,
    pub y_title: String,
    pub x_labels: Vec<String>,
    pub y_labels: Vec<String>,
    pub series: Vec<ChartSeries>,
    pub reference_lines: Vec<ChartReferenceLine>,
    pub treemap_groups: Vec<ChartTreemapGroup>,
    pub heatmap_cells: Vec<ChartHeatmapCell>,
}

impl Default for ChartSpec {
    fn default() -> Self {
        Self::new(ChartKind::Bar)
    }
}

impl ChartSpec {
    pub fn new(kind: ChartKind) -> Self {
        let is_spark = kind == ChartKind::Sparkline;
        let is_cartesian = matches!(
            kind,
            ChartKind::Bar | ChartKind::StackedBar | ChartKind::Line | ChartKind::Area
        );
        Self {
            kind,
            horizontal: false,
            show_grid: is_cartesian && !is_spark,
            show_axes: is_cartesian && !is_spark,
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

    pub fn bar() -> Self { Self::new(ChartKind::Bar) }
    pub fn stacked_bar() -> Self { Self::new(ChartKind::StackedBar) }
    pub fn line() -> Self { Self::new(ChartKind::Line) }
    pub fn area() -> Self { Self::new(ChartKind::Area) }
    pub fn sparkline() -> Self { Self::new(ChartKind::Sparkline) }
    pub fn treemap() -> Self { Self::new(ChartKind::Treemap) }
    pub fn heatmap() -> Self { Self::new(ChartKind::Heatmap) }

    pub fn horizontal(mut self, v: bool) -> Self { self.horizontal = v; self }
    pub fn show_grid(mut self, v: bool) -> Self { self.show_grid = v; self }
    pub fn show_axes(mut self, v: bool) -> Self { self.show_axes = v; self }
    pub fn show_legend(mut self, v: bool) -> Self { self.show_legend = v; self }
    pub fn y_scale(mut self, s: AxisScale) -> Self { self.y_scale = s; self }
    pub fn y_format(mut self, f: AxisFormat) -> Self { self.y_format = f; self }
    pub fn weighting(mut self, w: TreemapWeighting) -> Self { self.weighting = w; self }
    pub fn y_bounds(mut self, min: Option<f32>, max: Option<f32>) -> Self {
        self.y_min = min;
        self.y_max = max;
        self
    }
    pub fn x_title(mut self, title: impl Into<String>) -> Self { self.x_title = title.into(); self }
    pub fn y_title(mut self, title: impl Into<String>) -> Self { self.y_title = title.into(); self }
    pub fn x_labels<S: Into<String>>(mut self, labels: impl IntoIterator<Item = S>) -> Self {
        self.x_labels = labels.into_iter().map(Into::into).collect();
        self
    }
    pub fn y_labels<S: Into<String>>(mut self, labels: impl IntoIterator<Item = S>) -> Self {
        self.y_labels = labels.into_iter().map(Into::into).collect();
        self
    }
    pub fn series(mut self, s: ChartSeries) -> Self { self.series.push(s); self }
    pub fn reference_line(mut self, r: ChartReferenceLine) -> Self {
        self.reference_lines.push(r);
        self
    }
    pub fn treemap_group(mut self, g: ChartTreemapGroup) -> Self {
        self.treemap_groups.push(g);
        self
    }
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
