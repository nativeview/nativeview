//! Declarative Hybrid FFI specification for headless `nativeview-charts`.
//!
//! Stateless standalone and Web SVG chart rendering, 2-level squarified treemap layout,
//! deterministic hit-testing, and nice-tick axis computation shared across Rust, C++20, Swift 6,
//! Kotlin, Dart, and TypeScript via a single Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "charts")]
pub mod ffi {
    /// Supported chart visualization kinds.
    #[nv_hybrid_enum]
    pub enum ChartKind {
        /// Grouped vertical or horizontal bar chart.
        Bar = 0,
        /// Stacked vertical or horizontal bar chart.
        StackedBar = 1,
        /// Multi-series polyline chart.
        Line = 2,
        /// Multi-series filled area chart.
        Area = 3,
        /// Compact inline trendline without axes or chrome.
        Sparkline = 4,
        /// Two-level nested squarified treemap.
        Treemap = 5,
        /// Two-dimensional matrix or heatmap grid.
        Heatmap = 6,
        /// Polar pie chart.
        Pie = 7,
        /// Polar donut chart.
        Donut = 8,
        /// Composed mixed bar and line chart with optional dual Y-axes.
        Composed = 9,
    }

    /// Numeric coordinate scale for a value axis.
    #[nv_hybrid_enum]
    pub enum AxisScale {
        /// Standard linear coordinate mapping.
        Linear = 0,
        /// Base-10 logarithmic coordinate mapping for strictly positive values.
        Log10 = 1,
    }

    /// Unit formatting strategy for axis tick labels.
    #[nv_hybrid_enum]
    pub enum AxisFormat {
        /// Compact automatic formatting with k/M suffixes when large.
        Auto = 0,
        /// Plain numeric decimal formatting.
        Number = 1,
        /// Percentage suffix (`%`).
        Percent = 2,
        /// Nanosecond duration formatting (`ns`, `µs`, `ms`, `s`).
        DurationNs = 3,
        /// Binary byte size formatting (`B`, `KB`, `MB`, `GB`).
        Bytes = 4,
    }

    /// Area weighting strategy for treemap tiles.
    #[nv_hybrid_enum]
    pub enum TreemapWeighting {
        /// Area directly proportional to raw tile weight.
        Raw = 0,
        /// Square-root balanced weighting keeping small tiles legible beside large outliers.
        Sqrt = 1,
        /// Equal area assigned to every positive-weight tile.
        Equal = 2,
    }

    /// Semantic color slot referenced by series, treemap tiles, heatmap cells, and axes.
    #[nv_hybrid_enum]
    pub enum ChartColorSlot {
        /// Categorical series color slot 0.
        Series0 = 0,
        /// Categorical series color slot 1.
        Series1 = 1,
        /// Categorical series color slot 2.
        Series2 = 2,
        /// Categorical series color slot 3.
        Series3 = 3,
        /// Categorical series color slot 4.
        Series4 = 4,
        /// Categorical series color slot 5.
        Series5 = 5,
        /// Chart outer canvas background color.
        Bg = 6,
        /// Elevated plot or tooltip card surface color.
        Surface = 7,
        /// Translucent background gridline color.
        Grid = 8,
        /// Axis baseline and tick mark stroke color.
        Axis = 9,
        /// Primary chart text and title color.
        Text = 10,
        /// Muted tick label and secondary caption color.
        TextMuted = 11,
        /// Keyboard focus ring and active selection outline color.
        Focus = 12,
        /// Reference or threshold marker line color.
        Threshold = 13,
    }

    /// Built-in standalone SVG color theme preset.
    #[nv_hybrid_enum]
    pub enum ChartTheme {
        /// Default dark palette with high-contrast series strokes.
        Dark = 0,
        /// Default light palette on crisp white surfaces.
        Light = 1,
    }

    /// Target axis for a chart reference or threshold line.
    #[nv_hybrid_enum]
    pub enum ChartAxis {
        /// Horizontal X axis.
        X = 0,
        /// Primary left vertical Y value axis.
        Y = 1,
        /// Secondary right vertical Y2 value axis.
        Y2 = 2,
    }

    /// Per-series geometry override for [`ChartKind::Composed`].
    #[nv_hybrid_enum]
    pub enum ChartSeriesKind {
        /// Inherit geometry from the enclosing `ChartSpec::kind`.
        Inherit = 0,
        /// Grouped bar geometry.
        Bar = 1,
        /// Stacked bar geometry.
        StackedBar = 2,
        /// Polyline geometry.
        Line = 3,
        /// Filled area geometry.
        Area = 4,
    }

    /// Target Y-axis side for a series in dual-axis charts.
    #[nv_hybrid_enum]
    pub enum ChartYAxis {
        /// Primary left value axis.
        Left = 0,
        /// Secondary right value axis.
        Right = 1,
    }

    /// Resolved 14-slot chart color palette with packed `0xRRGGBBAA` colors.
    #[nv_hybrid_struct]
    pub struct ChartPalette {
        /// Outer chart canvas background color.
        pub bg: u32,
        /// Elevated card or tooltip surface color.
        pub surface: u32,
        /// Plot gridline color.
        pub grid: u32,
        /// Axis line and tick stroke color.
        pub axis: u32,
        /// Primary label and title text color.
        pub text: u32,
        /// Secondary muted tick label text color.
        pub text_muted: u32,
        /// Focus and active selection highlight color.
        pub focus: u32,
        /// Reference threshold line color.
        pub threshold: u32,
        /// Categorical series slot 0 color.
        pub series0: u32,
        /// Categorical series slot 1 color.
        pub series1: u32,
        /// Categorical series slot 2 color.
        pub series2: u32,
        /// Categorical series slot 3 color.
        pub series3: u32,
        /// Categorical series slot 4 color.
        pub series4: u32,
        /// Categorical series slot 5 color.
        pub series5: u32,
    }

    /// Single data point inside a Cartesian, sparkline, or polar chart series.
    #[nv_hybrid_struct]
    pub struct ChartPoint {
        /// Horizontal coordinate or category index.
        pub x: f32,
        /// Vertical metric value.
        pub y: f32,
        /// Optional per-point tooltip or annotation label.
        pub label: String,
        /// Optional per-point/per-slice color slot override.
        pub color_slot: Option<ChartColorSlot>,
    }

    /// Named data series for bar, stacked bar, line, area, sparkline, polar, and composed charts.
    #[nv_hybrid_struct]
    pub struct ChartSeries {
        /// Display name shown in legends and tooltips.
        pub name: String,
        /// Semantic color slot assigned to this series.
        pub color_slot: ChartColorSlot,
        /// Whether to fill the translucent area beneath a line series.
        pub area_fill: bool,
        /// Whether to stroke the line with dashes.
        pub dashed: bool,
        /// Per-series geometry override (`Inherit` uses `ChartSpec::kind`).
        pub kind: ChartSeriesKind,
        /// Target Y-axis side (`Left` or `Right`).
        pub y_axis: ChartYAxis,
        /// Whether to interpolate with overshoot-free monotone cubic curves.
        pub smooth: bool,
        /// Ordered data points belonging to this series.
        pub points: Vec<ChartPoint>,
    }

    /// Threshold or budget reference line drawn along an axis.
    #[nv_hybrid_struct]
    pub struct ChartReferenceLine {
        /// Target axis (`X` or `Y`).
        pub axis: ChartAxis,
        /// Numeric coordinate where the reference line is drawn.
        pub value: f32,
        /// Semantic color slot for the line and annotation label.
        pub color_slot: ChartColorSlot,
        /// Whether the reference line is dashed.
        pub dashed: bool,
        /// Optional annotation label drawn beside the line.
        pub label: String,
    }

    /// Single leaf tile inside a treemap group.
    #[nv_hybrid_struct]
    pub struct ChartTreemapItem {
        /// Primary tile title.
        pub label: String,
        /// Optional secondary detail caption.
        pub detail: String,
        /// Non-negative raw weight determining tile area.
        pub weight: f32,
        /// Semantic color slot for the tile fill.
        pub color_slot: ChartColorSlot,
        /// Whether to draw a diagonal hatch overlay on this tile.
        pub hatched: bool,
    }

    /// Top-level hierarchical group inside a squarified treemap.
    #[nv_hybrid_struct]
    pub struct ChartTreemapGroup {
        /// Group header label.
        pub label: String,
        /// Semantic color slot for the group frame and header pill.
        pub color_slot: ChartColorSlot,
        /// Leaf tiles laid out inside this group.
        pub items: Vec<ChartTreemapItem>,
    }

    /// Single cell in a 2D heatmap or matrix chart.
    #[nv_hybrid_struct]
    pub struct ChartHeatmapCell {
        /// Zero-based row index.
        pub row: u32,
        /// Zero-based column index.
        pub col: u32,
        /// Numeric cell intensity or metric value.
        pub value: f32,
        /// Semantic color slot used to shade the cell.
        pub color_slot: ChartColorSlot,
        /// Optional short label rendered inside the cell.
        pub label: String,
    }

    /// Complete declarative chart specification for SVG export and hit-testing.
    #[nv_hybrid_struct]
    pub struct ChartSpec {
        /// Visualization type (bar, stacked bar, line, area, sparkline, treemap, or heatmap).
        pub kind: ChartKind,
        /// Whether bar charts render horizontally instead of vertically.
        pub horizontal: bool,
        /// Whether to draw plot gridlines.
        pub show_grid: bool,
        /// Whether to draw axes and tick labels.
        pub show_axes: bool,
        /// Whether to render a series legend above the plot.
        pub show_legend: bool,
        /// Whether to draw formatted value labels at bar ends.
        pub show_bar_labels: bool,
        /// Whether to draw a hover/focus crosshair guideline.
        pub show_crosshair: bool,
        /// Numeric scale of the primary value axis.
        pub y_scale: AxisScale,
        /// Unit formatter for primary value-axis tick labels.
        pub y_format: AxisFormat,
        /// Numeric scale of the secondary right value axis.
        pub y2_scale: AxisScale,
        /// Unit formatter for secondary right value-axis tick labels.
        pub y2_format: AxisFormat,
        /// Area weighting strategy used when `kind` is `Treemap`.
        pub weighting: TreemapWeighting,
        /// Optional explicit lower bound for the primary value axis.
        pub y_min: Option<f32>,
        /// Optional explicit upper bound for the primary value axis.
        pub y_max: Option<f32>,
        /// Optional explicit lower bound for the secondary right value axis.
        pub y2_min: Option<f32>,
        /// Optional explicit upper bound for the secondary right value axis.
        pub y2_max: Option<f32>,
        /// Inner cutout radius fraction for `Pie` / `Donut` (`0.0..=0.95`).
        pub inner_radius_ratio: f32,
        /// Angular gap between adjacent slices in degrees (`0.0..=45.0`).
        pub padding_angle: f32,
        /// Center metric value text for `Donut` charts.
        pub center_metric: String,
        /// Center subtitle label text for `Donut` charts.
        pub center_label: String,
        /// Optional X-axis title string.
        pub x_title: String,
        /// Optional Y-axis title string.
        pub y_title: String,
        /// Optional secondary right Y2-axis title string.
        pub y2_title: String,
        /// Ordered X-axis category labels.
        pub x_labels: Vec<String>,
        /// Ordered Y-axis category labels (used by heatmaps).
        pub y_labels: Vec<String>,
        /// Plotted series for Cartesian and sparkline charts.
        pub series: Vec<ChartSeries>,
        /// Optional reference or threshold marker lines.
        pub reference_lines: Vec<ChartReferenceLine>,
        /// Hierarchical groups for treemap charts.
        pub treemap_groups: Vec<ChartTreemapGroup>,
        /// Matrix cells for heatmap charts.
        pub heatmap_cells: Vec<ChartHeatmapCell>,
    }

    /// Identifies one selectable chart element: group and item for treemaps, or row and column for heatmaps.
    #[nv_hybrid_struct]
    pub struct ChartSelection {
        /// Group index for treemaps or row index for heatmaps.
        pub group_idx: u32,
        /// Item index within the group for treemaps or column index for heatmaps.
        pub item_idx: u32,
    }

    /// Interactive Web SVG rendering options for selection highlight and ARIA button semantics.
    #[nv_hybrid_struct]
    pub struct WebSvgOptions {
        /// Emit button role and pressed state on selectable tiles and cells.
        pub interactive: bool,
        /// Optional currently selected tile or cell.
        pub selected: Option<ChartSelection>,
    }

    /// Normalized `[0..1] x [0..1]` rectangle.
    #[nv_hybrid_struct]
    pub struct NormRect {
        /// Normalized left origin in `[0.0, 1.0]`.
        pub x: f32,
        /// Normalized top origin in `[0.0, 1.0]`.
        pub y: f32,
        /// Normalized width in `[0.0, 1.0]`.
        pub w: f32,
        /// Normalized height in `[0.0, 1.0]`.
        pub h: f32,
    }

    /// Group input for standalone 2-level squarified treemap layout.
    #[nv_hybrid_struct]
    pub struct TreemapGroupInput {
        /// Zero-based group index referenced by leaf tiles.
        pub group_idx: u32,
        /// Semantic color slot for the group container and header.
        pub color_slot: ChartColorSlot,
        /// Display header label for this group.
        pub label: String,
    }

    /// Leaf tile input for standalone 2-level squarified treemap layout.
    #[nv_hybrid_struct]
    pub struct TreemapTileInput {
        /// Owning group index.
        pub group_idx: u32,
        /// Zero-based item index within the owning group.
        pub item_idx: u32,
        /// Non-negative raw area weight.
        pub weight: f32,
        /// Semantic color slot for the tile fill.
        pub color_slot: ChartColorSlot,
        /// Whether the tile renders with diagonal hatching.
        pub hatched: bool,
        /// Primary tile label.
        pub label: String,
        /// Optional secondary detail caption.
        pub detail: String,
    }

    /// Computed normalized layout for one treemap group container.
    #[nv_hybrid_struct]
    pub struct TreemapGroupLayout {
        /// Source group index.
        pub group_idx: u32,
        /// Outer normalized bounds of the group.
        pub rect: NormRect,
        /// Normalized bounds of the group header band.
        pub header_rect: NormRect,
        /// Normalized bounds containing the group child tiles.
        pub content_rect: NormRect,
        /// Semantic color slot for the group.
        pub color_slot: ChartColorSlot,
        /// Whether the group header band is large enough to render legibly.
        pub show_header: bool,
        /// Inclusive start index into the laid-out tile list.
        pub tile_start: u32,
        /// Exclusive end index into the laid-out tile list.
        pub tile_end: u32,
    }

    /// Computed normalized layout for one treemap leaf tile.
    #[nv_hybrid_struct]
    pub struct TreemapTileLayout {
        /// Source group index.
        pub group_idx: u32,
        /// Source item index within its group.
        pub item_idx: u32,
        /// Normalized tile bounds within `[0..1] x [0..1]`.
        pub rect: NormRect,
        /// Semantic color slot for the tile.
        pub color_slot: ChartColorSlot,
        /// Whether diagonal hatching is enabled.
        pub hatched: bool,
        /// Whether the tile is large enough to show its primary label.
        pub show_label: bool,
        /// Whether the tile is large enough to show its secondary detail caption.
        pub show_detail: bool,
    }

    /// Complete 2-level nested squarified treemap layout result.
    #[nv_hybrid_struct]
    pub struct TreemapLayout {
        /// Laid-out top-level groups.
        pub groups: Vec<TreemapGroupLayout>,
        /// Laid-out leaf tiles grouped contiguously per group.
        pub tiles: Vec<TreemapTileLayout>,
    }

    /// Legibility decision for a treemap tile at a given pixel size.
    #[nv_hybrid_struct]
    pub struct TileLabelVisibility {
        /// Whether the tile can legibly display its primary label.
        pub show_label: bool,
        /// Whether the tile can legibly display its secondary detail caption.
        pub show_detail: bool,
    }

    /// Single positioned tick along a numeric axis.
    #[nv_hybrid_struct]
    pub struct AxisTick {
        /// Numeric value at this tick.
        pub value: f32,
        /// Normalized position along the axis in `[0.0, 1.0]`.
        pub position: f32,
        /// Formatted human-readable tick label.
        pub label: String,
    }

    /// Resolved numeric axis domain and formatted nice ticks.
    #[nv_hybrid_struct]
    pub struct AxisLayout {
        /// Resolved lower domain bound.
        pub min: f32,
        /// Resolved upper domain bound.
        pub max: f32,
        /// Scale used to map data values into `[0.0, 1.0]`.
        pub scale: AxisScale,
        /// Ordered ticks spanning `[min, max]`.
        pub ticks: Vec<AxisTick>,
    }

    /// Stateless headless chart SVG rendering, treemap layout, hit-testing, and nice-tick axis service.
    #[nv_hybrid_module(
        name = "Charts",
        binding = "direct",
        impl = "rust",
        stateless = true
    )]
    pub trait ChartsSpec {
        /// Returns the built-in 14-slot color palette for `theme`.
        fn default_palette(theme: ChartTheme) -> ChartPalette;

        /// Determines whether a treemap tile of pixel size `(px_w, px_h)` can legibly display its title and detail caption.
        fn tile_label_visibility(px_w: f32, px_h: f32, has_detail: bool) -> TileLabelVisibility;

        /// Renders a self-contained standalone SVG document with resolved colors from `palette`.
        fn render_standalone_svg(
            spec: ChartSpec,
            palette: ChartPalette,
            width: f32,
            height: f32,
        ) -> String;

        /// Renders a self-contained standalone SVG document using a built-in dark or light `theme`.
        fn render_standalone_svg_themed(
            spec: ChartSpec,
            theme: ChartTheme,
            width: f32,
            height: f32,
        ) -> String;

        /// Renders a CSP-safe Web SVG referencing `--nv-chart-*` CSS custom properties with optional interactivity and selection state.
        fn render_web_svg(
            spec: ChartSpec,
            title: String,
            aria_label: String,
            width: f32,
            height: f32,
            options: WebSvgOptions,
        ) -> String;

        /// Computes a deterministic 2-level nested squarified treemap layout normalized to `[0..1] x [0..1]`.
        fn layout_treemap(
            groups: Vec<TreemapGroupInput>,
            items: Vec<TreemapTileInput>,
            weighting: TreemapWeighting,
            ref_width: f32,
            ref_height: f32,
        ) -> TreemapLayout;

        /// Hit-tests a treemap or heatmap chart at chart-local pixel coordinates `(x, y)` inside `(width, height)`.
        /// Returns empty when no selectable tile or cell lies at `(x, y)`.
        fn hit_test_chart(
            spec: ChartSpec,
            width: f32,
            height: f32,
            x: f32,
            y: f32,
        ) -> Option<ChartSelection>;

        /// Computes Wilkinson/Heckbert nice ticks for linear or base-10 logarithmic axes.
        fn compute_nice_axis(
            data_min: f32,
            data_max: f32,
            scale: AxisScale,
            format: AxisFormat,
            max_ticks: u32,
            forced_min: Option<f32>,
            forced_max: Option<f32>,
        ) -> AxisLayout;

        /// Formats a numeric value using the requested axis unit formatter.
        fn format_axis_value(value: f64, format: AxisFormat) -> String;

        /// Selects non-overlapping X-axis category indices for `count` labels inside `available_width` pixels.
        fn select_x_tick_indices(
            count: u32,
            available_width: f32,
            min_slot_px: f32,
        ) -> Vec<u32>;
    }
}

pub use ffi::*;
