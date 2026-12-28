//! Reactive chart kind helpers, palette presets, and parameter snapshot for the charts showcase.

use nativeview_charts::{AxisScale, ChartKind, ChartPalette};
use nativeview_store::Rgba;

/// Ordered list of all 10 [`ChartKind`] variants shown in the showcase toolbar.
pub const ALL_CHART_KINDS: [ChartKind; 10] = [
    ChartKind::Line,
    ChartKind::Area,
    ChartKind::Bar,
    ChartKind::StackedBar,
    ChartKind::Sparkline,
    ChartKind::Treemap,
    ChartKind::Heatmap,
    ChartKind::Pie,
    ChartKind::Donut,
    ChartKind::Composed,
];

/// Display label for `kind` in the showcase toolbar and header badge.
#[must_use]
pub const fn kind_label(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Line => "Line",
        ChartKind::Area => "Area",
        ChartKind::Bar => "Bar",
        ChartKind::StackedBar => "StackedBar",
        ChartKind::Sparkline => "Sparkline",
        ChartKind::Treemap => "Treemap",
        ChartKind::Heatmap => "Heatmap",
        ChartKind::Pie => "Pie",
        ChartKind::Donut => "Donut",
        ChartKind::Composed => "Composed",
    }
}

/// Stable `test_id` for `kind`'s toolbar button.
#[must_use]
pub const fn kind_test_id(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Line => "kind-btn-line",
        ChartKind::Area => "kind-btn-area",
        ChartKind::Bar => "kind-btn-bar",
        ChartKind::StackedBar => "kind-btn-stacked-bar",
        ChartKind::Sparkline => "kind-btn-sparkline",
        ChartKind::Treemap => "kind-btn-treemap",
        ChartKind::Heatmap => "kind-btn-heatmap",
        ChartKind::Pie => "kind-btn-pie",
        ChartKind::Donut => "kind-btn-donut",
        ChartKind::Composed => "kind-btn-composed",
    }
}

/// Accessible chart title for `kind`.
#[must_use]
pub const fn kind_title(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Line => "Request Throughput (Linear / Log10)",
        ChartKind::Area => "Cumulative Traffic Volume",
        ChartKind::Bar => "Regional Throughput Comparison",
        ChartKind::StackedBar => "Service Latency Breakdown",
        ChartKind::Sparkline => "Frame Pacing Trend",
        ChartKind::Treemap => "Workspace Module Footprint",
        ChartKind::Heatmap => "Host Latency Matrix",
        ChartKind::Pie => "Traffic Distribution",
        ChartKind::Donut => "Plan Revenue Split",
        ChartKind::Composed => "Orders & Conversion Rate",
    }
}

/// Color palette presets selectable in the showcase toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PalettePreset {
    Dark,
    Light,
    Ocean,
}

impl PalettePreset {
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::Ocean];

    /// Deep-navy high-contrast custom palette exercising custom `ChartPalette` slots.
    pub const OCEAN_PALETTE: ChartPalette = ChartPalette {
        bg: Rgba::rgb(0x08, 0x18, 0x2a),
        surface: Rgba::rgb(0x0f, 0x29, 0x42),
        grid: Rgba::new(0x7d, 0xd3, 0xfc, 0x33),
        axis: Rgba::rgb(0x38, 0xbd, 0xf8),
        text: Rgba::rgb(0xe0, 0xf2, 0xfe),
        text_muted: Rgba::rgb(0x7d, 0xd3, 0xfc),
        focus: Rgba::rgb(0xfb, 0xbf, 0x24),
        threshold: Rgba::rgb(0xf4, 0x3f, 0x5e),
        series: [
            Rgba::rgb(0x22, 0xd3, 0xee),
            Rgba::rgb(0xfb, 0x92, 0x3c),
            Rgba::rgb(0xa3, 0xe6, 0x35),
            Rgba::rgb(0xe8, 0x79, 0xf9),
            Rgba::rgb(0xf4, 0x3f, 0x5e),
            Rgba::rgb(0x94, 0xa3, 0xb8),
        ],
    };

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Ocean => "Ocean",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Dark => "palette-btn-dark",
            Self::Light => "palette-btn-light",
            Self::Ocean => "palette-btn-ocean",
        }
    }

    #[must_use]
    pub const fn palette(self) -> ChartPalette {
        match self {
            Self::Dark => ChartPalette::DEFAULT_DARK,
            Self::Light => ChartPalette::DEFAULT_LIGHT,
            Self::Ocean => Self::OCEAN_PALETTE,
        }
    }
}

/// Immutable snapshot of interactive `ChartSpec` controls (`palette` updates separately so
/// palette switches never rebuild `ChartSpec`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartParams {
    pub kind: ChartKind,
    pub y_scale: AxisScale,
    pub revision: u32,
}

impl Default for ChartParams {
    fn default() -> Self {
        Self {
            kind: ChartKind::Line,
            y_scale: AxisScale::Linear,
            revision: 0,
        }
    }
}
