//! Canonical `nativeview-codec` schema descriptor ([`CHART_SPEC_CODEC_DESC`]) for flat
//! `nv.res.chart_spec` streams: `nativeview-cli codegen abi` renders it into zero-allocation C++20,
//! Swift 6, Java 11, Dart 3, and TypeScript decoders automatically.

use nativeview_codec::{FlatOpDesc, FlatOpFieldDesc, FlatOpFieldType, FlatOpStreamDesc, FloatConstraint};

/// Maximum number of flat operations in one [`crate::ChartSpec`] stream.
pub const MAX_CHART_OPS: usize = 65_536;
/// Maximum number of series in one [`crate::ChartSpec`].
pub const MAX_CHART_SERIES: usize = 256;
/// Maximum number of treemap groups in one [`crate::ChartSpec`].
pub const MAX_TREEMAP_GROUPS: usize = 256;
/// Maximum number of axis category labels per axis in one [`crate::ChartSpec`].
pub const MAX_AXIS_LABELS: usize = 4096;
/// Exclusive upper bound on heatmap cell row and column indices.
pub const MAX_HEATMAP_DIM: u32 = 1024;
/// Maximum UTF-8 byte length of general chart labels (`AxisLabel`, `SeriesMeta`, `DataPoint`,
/// `ReferenceLine`, `TreemapGroup`, `TreemapTile`).
pub const MAX_CHART_LABEL_BYTES: u32 = 256;
/// Maximum UTF-8 byte length of compact heatmap cell labels.
pub const MAX_HEATMAP_LABEL_BYTES: u32 = 128;
/// Maximum inner-radius fraction for Donut charts (`0.0..=0.95`).
pub const MAX_PIE_INNER_RADIUS: f32 = 0.95;
/// Maximum slice padding angle in degrees for Pie/Donut charts (`0.0..=45.0`).
pub const MAX_PIE_PADDING_ANGLE: f32 = 45.0;

pub(crate) const OP_AXIS_LABEL: u32 = 1;
pub(crate) const OP_SERIES_META: u32 = 2;
pub(crate) const OP_DATA_POINT: u32 = 3;
pub(crate) const OP_REFERENCE_LINE: u32 = 4;
pub(crate) const OP_TREEMAP_GROUP: u32 = 5;
pub(crate) const OP_TREEMAP_TILE: u32 = 6;
pub(crate) const OP_HEATMAP_CELL: u32 = 7;
pub(crate) const OP_SECONDARY_AXIS: u32 = 8;
pub(crate) const OP_PIE_CONFIG: u32 = 9;
pub(crate) const OP_POINT_COLOR: u32 = 10;

/// Target X-axis category labels / reference lines.
pub const AXIS_X: u32 = 0;
/// Target primary (left) Y-axis category labels / reference lines.
pub const AXIS_Y: u32 = 1;
/// Target X-axis title string.
pub const AXIS_X_TITLE: u32 = 2;
/// Target primary (left) Y-axis title string.
pub const AXIS_Y_TITLE: u32 = 3;
/// Target secondary (right) Y-axis reference lines.
pub const AXIS_Y2: u32 = 4;
/// Target secondary (right) Y-axis title string.
pub const AXIS_Y2_TITLE: u32 = 5;
/// Target Donut center metric primary text.
pub const AXIS_CENTER_METRIC: u32 = 6;
/// Target Donut center metric subtitle label.
pub const AXIS_CENTER_LABEL: u32 = 7;

/// `ChartSpec` header flag: render bar charts horizontally.
pub const CHART_FLAG_HORIZONTAL: u32 = 1 << 0;
/// `ChartSpec` header flag: draw background plot gridlines.
pub const CHART_FLAG_SHOW_GRID: u32 = 1 << 1;
/// `ChartSpec` header flag: draw axis lines and tick labels.
pub const CHART_FLAG_SHOW_AXES: u32 = 1 << 2;
/// `ChartSpec` header flag: draw series color legend.
pub const CHART_FLAG_SHOW_LEGEND: u32 = 1 << 3;
/// `ChartSpec` header flag: explicit primary `y_min` domain lower bound is set.
pub const CHART_FLAG_HAS_Y_MIN: u32 = 1 << 4;
/// `ChartSpec` header flag: explicit primary `y_max` domain upper bound is set.
pub const CHART_FLAG_HAS_Y_MAX: u32 = 1 << 5;
/// `ChartSpec` header flag: draw value labels at bar ends.
pub const CHART_FLAG_SHOW_BAR_LABELS: u32 = 1 << 6;
/// `ChartSpec` header flag: explicit secondary `y2_min` domain lower bound is set.
pub const CHART_FLAG_HAS_Y2_MIN: u32 = 1 << 7;
/// `ChartSpec` header flag: explicit secondary `y2_max` domain upper bound is set.
pub const CHART_FLAG_HAS_Y2_MAX: u32 = 1 << 8;
/// `ChartSpec` header flag: show hover/focus crosshair indicator.
pub const CHART_FLAG_SHOW_CROSSHAIR: u32 = 1 << 9;
pub(crate) const ALL_CHART_FLAGS: u32 = CHART_FLAG_HORIZONTAL
    | CHART_FLAG_SHOW_GRID
    | CHART_FLAG_SHOW_AXES
    | CHART_FLAG_SHOW_LEGEND
    | CHART_FLAG_HAS_Y_MIN
    | CHART_FLAG_HAS_Y_MAX
    | CHART_FLAG_SHOW_BAR_LABELS
    | CHART_FLAG_HAS_Y2_MIN
    | CHART_FLAG_HAS_Y2_MAX
    | CHART_FLAG_SHOW_CROSSHAIR;

/// `SeriesMeta.flags` bit: fill area beneath the series line.
pub const SERIES_FLAG_AREA_FILL: u32 = 1 << 0;
/// `SeriesMeta.flags` bit: stroke the series line with dashes.
pub const SERIES_FLAG_DASHED: u32 = 1 << 1;
/// `SeriesMeta.flags` bit: interpolate line/area points with a monotone cubic spline.
pub const SERIES_FLAG_SMOOTH: u32 = 1 << 2;
/// `SeriesMeta.flags` bit: plot this series against the secondary (right) Y-axis.
pub const SERIES_FLAG_SECONDARY_AXIS: u32 = 1 << 3;
/// Bit shift of the 3-bit [`ChartSeriesKind`] discriminant inside `SeriesMeta.flags`.
pub const SERIES_FLAG_KIND_SHIFT: u32 = 4;
/// Bitmask of the 3-bit [`ChartSeriesKind`] discriminant inside `SeriesMeta.flags`.
pub const SERIES_FLAG_KIND_MASK: u32 = 0x7 << SERIES_FLAG_KIND_SHIFT;
pub(crate) const ALL_SERIES_FLAGS: u32 = SERIES_FLAG_AREA_FILL
    | SERIES_FLAG_DASHED
    | SERIES_FLAG_SMOOTH
    | SERIES_FLAG_SECONDARY_AXIS
    | SERIES_FLAG_KIND_MASK;

/// `ReferenceLine.flags` bit: draw the reference line with dashes.
pub const REF_LINE_FLAG_DASHED: u32 = 1 << 0;
pub(crate) const ALL_REF_LINE_FLAGS: u32 = REF_LINE_FLAG_DASHED;

/// `TreemapTile.flags` bit: overlay diagonal hatch pattern on the tile.
pub const TILE_FLAG_HATCHED: u32 = 1 << 0;
pub(crate) const ALL_TILE_FLAGS: u32 = TILE_FLAG_HATCHED;

pub use crate::spec::{ChartKind, ChartSeriesKind, ChartYAxis};

impl ChartKind {
    /// Stable kebab-case identifier used in DOM data attributes.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bar => "bar",
            Self::StackedBar => "stacked-bar",
            Self::Line => "line",
            Self::Area => "area",
            Self::Sparkline => "sparkline",
            Self::Treemap => "treemap",
            Self::Heatmap => "heatmap",
            Self::Pie => "pie",
            Self::Donut => "donut",
            Self::Composed => "composed",
        }
    }

    /// Whether this chart kind uses Cartesian axes, grids, and series legends.
    #[inline]
    pub const fn is_cartesian(self) -> bool {
        matches!(
            self,
            Self::Bar | Self::StackedBar | Self::Line | Self::Area | Self::Composed
        )
    }

    /// Default logical SVG `viewBox` `(width, height)` when no explicit layout box is supplied.
    #[inline]
    pub const fn default_viewbox(self) -> (f32, f32) {
        match self {
            Self::Sparkline => (120.0, 28.0),
            Self::Treemap => (640.0, 360.0),
            Self::Heatmap => (640.0, 240.0),
            Self::Pie | Self::Donut => (280.0, 280.0),
            Self::Bar | Self::StackedBar | Self::Line | Self::Area | Self::Composed => (640.0, 280.0),
        }
    }

    /// Whether this chart kind uses polar slice geometry (`Pie` or `Donut`).
    #[inline]
    pub const fn is_polar(self) -> bool {
        matches!(self, Self::Pie | Self::Donut)
    }
}

/// Canonical `nativeview-codec` descriptor for `nv.res.chart_spec`.
///
/// Header words after `op_count`:
/// `[content_hash_lo, content_hash_hi, kind, flags, y_scale, y_format, weighting, y_min, y_max]`.
pub const CHART_SPEC_CODEC_DESC: FlatOpStreamDesc = FlatOpStreamDesc {
    name: "ChartSpec",
    kind_name: "nv.res.chart_spec",
    max_ops_const_name: "MAX_CHART_OPS",
    max_ops: MAX_CHART_OPS as u32,
    header: &[
        FlatOpFieldDesc { name: "content_hash_lo", ty: FlatOpFieldType::U32 },
        FlatOpFieldDesc { name: "content_hash_hi", ty: FlatOpFieldType::U32 },
        FlatOpFieldDesc { name: "kind", ty: FlatOpFieldType::U32 },
        FlatOpFieldDesc { name: "flags", ty: FlatOpFieldType::U32 },
        FlatOpFieldDesc { name: "y_scale", ty: FlatOpFieldType::U32 },
        FlatOpFieldDesc { name: "y_format", ty: FlatOpFieldType::U32 },
        FlatOpFieldDesc { name: "weighting", ty: FlatOpFieldType::U32 },
        FlatOpFieldDesc { name: "y_min", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
        FlatOpFieldDesc { name: "y_max", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
    ],
    scope: None,
    ops: &[
        FlatOpDesc {
            name: "AxisLabel",
            opcode: OP_AXIS_LABEL,
            fields: &[
                FlatOpFieldDesc { name: "axis", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "idx", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc {
                    name: "label",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_CHART_LABEL_BYTES },
                },
            ],
        },
        FlatOpDesc {
            name: "SeriesMeta",
            opcode: OP_SERIES_META,
            fields: &[
                FlatOpFieldDesc { name: "series_idx", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "color_slot", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "flags", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc {
                    name: "name",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_CHART_LABEL_BYTES },
                },
            ],
        },
        FlatOpDesc {
            name: "DataPoint",
            opcode: OP_DATA_POINT,
            fields: &[
                FlatOpFieldDesc { name: "series_idx", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "x", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
                FlatOpFieldDesc { name: "y", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
                FlatOpFieldDesc {
                    name: "label",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_CHART_LABEL_BYTES },
                },
            ],
        },
        FlatOpDesc {
            name: "ReferenceLine",
            opcode: OP_REFERENCE_LINE,
            fields: &[
                FlatOpFieldDesc { name: "axis", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "value", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
                FlatOpFieldDesc { name: "color_slot", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "flags", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc {
                    name: "label",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_CHART_LABEL_BYTES },
                },
            ],
        },
        FlatOpDesc {
            name: "TreemapGroup",
            opcode: OP_TREEMAP_GROUP,
            fields: &[
                FlatOpFieldDesc { name: "group_idx", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "color_slot", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "flags", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc {
                    name: "label",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_CHART_LABEL_BYTES },
                },
            ],
        },
        FlatOpDesc {
            name: "TreemapTile",
            opcode: OP_TREEMAP_TILE,
            fields: &[
                FlatOpFieldDesc { name: "group_idx", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc {
                    name: "weight",
                    ty: FlatOpFieldType::F32(FloatConstraint::NonNegative),
                },
                FlatOpFieldDesc { name: "color_slot", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "flags", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc {
                    name: "label",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_CHART_LABEL_BYTES },
                },
                FlatOpFieldDesc {
                    name: "detail",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_CHART_LABEL_BYTES },
                },
            ],
        },
        FlatOpDesc {
            name: "HeatmapCell",
            opcode: OP_HEATMAP_CELL,
            fields: &[
                FlatOpFieldDesc { name: "row", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "col", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "value", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
                FlatOpFieldDesc { name: "color_slot", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "flags", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc {
                    name: "label",
                    ty: FlatOpFieldType::StrSlice { max_bytes: MAX_HEATMAP_LABEL_BYTES },
                },
            ],
        },
        FlatOpDesc {
            name: "SecondaryAxis",
            opcode: OP_SECONDARY_AXIS,
            fields: &[
                FlatOpFieldDesc { name: "y2_scale", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "y2_format", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "y2_min", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
                FlatOpFieldDesc { name: "y2_max", ty: FlatOpFieldType::F32(FloatConstraint::Finite) },
            ],
        },
        FlatOpDesc {
            name: "PieConfig",
            opcode: OP_PIE_CONFIG,
            fields: &[
                FlatOpFieldDesc {
                    name: "inner_radius_ratio",
                    ty: FlatOpFieldType::F32(FloatConstraint::NonNegative),
                },
                FlatOpFieldDesc {
                    name: "padding_angle",
                    ty: FlatOpFieldType::F32(FloatConstraint::NonNegative),
                },
            ],
        },
        FlatOpDesc {
            name: "PointColor",
            opcode: OP_POINT_COLOR,
            fields: &[
                FlatOpFieldDesc { name: "series_idx", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "point_idx", ty: FlatOpFieldType::U32 },
                FlatOpFieldDesc { name: "color_slot", ty: FlatOpFieldType::U32 },
            ],
        },
    ],
};
