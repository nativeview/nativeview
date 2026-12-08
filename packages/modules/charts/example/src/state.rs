//! Reactive chart presets, palette presets, and parameter snapshot for the charts showcase.

use nativeview_charts::{AxisScale, ChartKind, ChartPalette};
use nativeview_store::Rgba;

/// Supported chart kinds selectable in the showcase toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartPreset {
    Line,
    Area,
    Bar,
    StackedBar,
    Sparkline,
    Treemap,
    Heatmap,
}

impl ChartPreset {
    pub const ALL: [Self; 7] = [
        Self::Line,
        Self::Area,
        Self::Bar,
        Self::StackedBar,
        Self::Sparkline,
        Self::Treemap,
        Self::Heatmap,
    ];

    #[must_use]
    pub const fn kind(self) -> ChartKind {
        match self {
            Self::Line => ChartKind::Line,
            Self::Area => ChartKind::Area,
            Self::Bar => ChartKind::Bar,
            Self::StackedBar => ChartKind::StackedBar,
            Self::Sparkline => ChartKind::Sparkline,
            Self::Treemap => ChartKind::Treemap,
            Self::Heatmap => ChartKind::Heatmap,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Area => "Area",
            Self::Bar => "Bar",
            Self::StackedBar => "StackedBar",
            Self::Sparkline => "Sparkline",
            Self::Treemap => "Treemap",
            Self::Heatmap => "Heatmap",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Line => "kind-btn-line",
            Self::Area => "kind-btn-area",
            Self::Bar => "kind-btn-bar",
            Self::StackedBar => "kind-btn-stacked-bar",
            Self::Sparkline => "kind-btn-sparkline",
            Self::Treemap => "kind-btn-treemap",
            Self::Heatmap => "kind-btn-heatmap",
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Line => "Request Throughput (Linear / Log10)",
            Self::Area => "Cumulative Traffic Volume",
            Self::Bar => "Regional Throughput Comparison",
            Self::StackedBar => "Service Latency Breakdown",
            Self::Sparkline => "Frame Pacing Trend",
            Self::Treemap => "Workspace Module Footprint",
            Self::Heatmap => "Host Latency Matrix",
        }
    }

    /// Whether toggling `AxisScale::Linear` / `AxisScale::Log10` affects this chart kind.
    #[must_use]
    pub const fn supports_y_scale(self) -> bool {
        self.kind().is_cartesian()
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

/// Complete immutable snapshot of interactive charts showcase controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartParams {
    pub preset: ChartPreset,
    pub y_scale: AxisScale,
    pub palette: PalettePreset,
    pub revision: u32,
}

impl Default for ChartParams {
    fn default() -> Self {
        Self {
            preset: ChartPreset::Line,
            y_scale: AxisScale::Linear,
            palette: PalettePreset::Dark,
            revision: 0,
        }
    }
}
