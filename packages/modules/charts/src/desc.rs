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

pub(crate) const OP_AXIS_LABEL: u32 = 1;
pub(crate) const OP_SERIES_META: u32 = 2;
pub(crate) const OP_DATA_POINT: u32 = 3;
pub(crate) const OP_REFERENCE_LINE: u32 = 4;
pub(crate) const OP_TREEMAP_GROUP: u32 = 5;
pub(crate) const OP_TREEMAP_TILE: u32 = 6;
pub(crate) const OP_HEATMAP_CELL: u32 = 7;

/// Target X-axis category labels / reference lines.
pub const AXIS_X: u32 = 0;
/// Target Y-axis category labels / reference lines.
pub const AXIS_Y: u32 = 1;
/// Target X-axis title string.
pub const AXIS_X_TITLE: u32 = 2;
/// Target Y-axis title string.
pub const AXIS_Y_TITLE: u32 = 3;

/// `ChartSpec` header flag: render bar charts horizontally.
pub const CHART_FLAG_HORIZONTAL: u32 = 1 << 0;
/// `ChartSpec` header flag: draw background plot gridlines.
pub const CHART_FLAG_SHOW_GRID: u32 = 1 << 1;
/// `ChartSpec` header flag: draw axis lines and tick labels.
pub const CHART_FLAG_SHOW_AXES: u32 = 1 << 2;
/// `ChartSpec` header flag: draw series color legend.
pub const CHART_FLAG_SHOW_LEGEND: u32 = 1 << 3;
/// `ChartSpec` header flag: explicit `y_min` domain lower bound is set.
pub const CHART_FLAG_HAS_Y_MIN: u32 = 1 << 4;
/// `ChartSpec` header flag: explicit `y_max` domain upper bound is set.
pub const CHART_FLAG_HAS_Y_MAX: u32 = 1 << 5;
pub(crate) const ALL_CHART_FLAGS: u32 = CHART_FLAG_HORIZONTAL
    | CHART_FLAG_SHOW_GRID
    | CHART_FLAG_SHOW_AXES
    | CHART_FLAG_SHOW_LEGEND
    | CHART_FLAG_HAS_Y_MIN
    | CHART_FLAG_HAS_Y_MAX;

/// `SeriesMeta.flags` bit: fill area beneath the series line.
pub const SERIES_FLAG_AREA_FILL: u32 = 1 << 0;
/// `SeriesMeta.flags` bit: stroke the series line with dashes.
pub const SERIES_FLAG_DASHED: u32 = 1 << 1;
pub(crate) const ALL_SERIES_FLAGS: u32 = SERIES_FLAG_AREA_FILL | SERIES_FLAG_DASHED;

/// `ReferenceLine.flags` bit: draw the reference line with dashes.
pub const REF_LINE_FLAG_DASHED: u32 = 1 << 0;
pub(crate) const ALL_REF_LINE_FLAGS: u32 = REF_LINE_FLAG_DASHED;

/// `TreemapTile.flags` bit: overlay diagonal hatch pattern on the tile.
pub const TILE_FLAG_HATCHED: u32 = 1 << 0;
pub(crate) const ALL_TILE_FLAGS: u32 = TILE_FLAG_HATCHED;

/// Supported chart visualization kinds.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Bar)]
pub enum ChartKind {
    /// Grouped vertical or horizontal bar chart.
    #[default]
    Bar = 0,
    /// Stacked vertical or horizontal bar chart.
    StackedBar = 1,
    /// Multi-series polyline chart.
    Line = 2,
    /// Multi-series filled area chart.
    Area = 3,
    /// Compact inline trendline without axes or chrome.
    Sparkline = 4,
    /// 2-level nested squarified treemap.
    Treemap = 5,
    /// 2D matrix / heatmap grid.
    Heatmap = 6,
}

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
        }
    }

    /// Whether this chart kind uses Cartesian axes, grids, and series legends.
    #[inline]
    pub const fn is_cartesian(self) -> bool {
        matches!(self, Self::Bar | Self::StackedBar | Self::Line | Self::Area)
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
    ],
};
