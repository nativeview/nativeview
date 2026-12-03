//! Semantic color slots and 14-color resolved [`ChartPalette`] (`FlatResource`).
//!
//! Native backends (Skia, Apple, Android) and standalone SVG paint the resolved `Rgba` values
//! directly; the Web leaf emits them as `--nve-chart-*` CSS custom properties in `resolve_style`
//! so static 4-polarity SSR diffing swaps dark/light/high-contrast palettes without mutating SVG.

use core::fmt::Write as _;

use nve_abi::Key64;
use nve_store::{FlatResource, Rgba, ValidatedWords};

/// Semantic color slot referenced by chart series, treemap tiles, heatmap cells, and axes.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nve_abi::ReprEnum)]
#[repr_enum(fallback = Series0)]
pub enum ChartColorSlot {
    #[default]
    Series0 = 0,
    Series1 = 1,
    Series2 = 2,
    Series3 = 3,
    Series4 = 4,
    Series5 = 5,
    Bg = 6,
    Surface = 7,
    Grid = 8,
    Axis = 9,
    Text = 10,
    TextMuted = 11,
    Focus = 12,
    Threshold = 13,
}

impl ChartColorSlot {
    /// Returns the categorical series slot for `index` (wrapping modulo 6).
    #[inline]
    pub const fn series(index: usize) -> Self {
        Self::from_u8((index % 6) as u8)
    }

    /// CSS custom property name (`--nve-chart-*`) emitted by `nve-charts-web`.
    #[inline]
    pub const fn css_var_name(self) -> &'static str {
        match self {
            Self::Series0 => "--nve-chart-s0",
            Self::Series1 => "--nve-chart-s1",
            Self::Series2 => "--nve-chart-s2",
            Self::Series3 => "--nve-chart-s3",
            Self::Series4 => "--nve-chart-s4",
            Self::Series5 => "--nve-chart-s5",
            Self::Bg => "--nve-chart-bg",
            Self::Surface => "--nve-chart-surface",
            Self::Grid => "--nve-chart-grid",
            Self::Axis => "--nve-chart-axis",
            Self::Text => "--nve-chart-text",
            Self::TextMuted => "--nve-chart-muted",
            Self::Focus => "--nve-chart-focus",
            Self::Threshold => "--nve-chart-threshold",
        }
    }

    /// CSS `var(--nve-chart-*)` expression referenced inside Web SVG elements.
    #[inline]
    pub const fn css_var(self) -> &'static str {
        match self {
            Self::Series0 => "var(--nve-chart-s0)",
            Self::Series1 => "var(--nve-chart-s1)",
            Self::Series2 => "var(--nve-chart-s2)",
            Self::Series3 => "var(--nve-chart-s3)",
            Self::Series4 => "var(--nve-chart-s4)",
            Self::Series5 => "var(--nve-chart-s5)",
            Self::Bg => "var(--nve-chart-bg)",
            Self::Surface => "var(--nve-chart-surface)",
            Self::Grid => "var(--nve-chart-grid)",
            Self::Axis => "var(--nve-chart-axis)",
            Self::Text => "var(--nve-chart-text)",
            Self::TextMuted => "var(--nve-chart-muted)",
            Self::Focus => "var(--nve-chart-focus)",
            Self::Threshold => "var(--nve-chart-threshold)",
        }
    }
}

/// Number of packed `u32` RGBA words in a serialized [`ChartPalette`].
pub const CHART_PALETTE_WORDS: usize = 14;

/// Resolved 14-slot chart color palette stored as a compact 56-byte `FlatResource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChartPalette {
    pub bg: Rgba,
    pub surface: Rgba,
    pub grid: Rgba,
    pub axis: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub focus: Rgba,
    pub threshold: Rgba,
    pub series: [Rgba; 6],
}

impl Default for ChartPalette {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT_DARK
    }
}

impl ChartPalette {
    /// Default dark palette (graphite Precision Instrument surfaces + high-contrast series).
    pub const DEFAULT_DARK: Self = Self {
        bg: Rgba::rgb(0x09, 0x09, 0x0b),
        surface: Rgba::rgb(0x18, 0x18, 0x1b),
        grid: Rgba::new(0xfa, 0xfa, 0xfa, 0x24),
        axis: Rgba::rgb(0x52, 0x52, 0x5b),
        text: Rgba::rgb(0xf4, 0xf4, 0xf5),
        text_muted: Rgba::rgb(0xa1, 0xa1, 0xaa),
        focus: Rgba::rgb(0x38, 0xbd, 0xf8),
        threshold: Rgba::rgb(0xf5, 0x9e, 0x0b),
        series: [
            Rgba::rgb(0x38, 0xbd, 0xf8), // sky / cyan
            Rgba::rgb(0x34, 0xd3, 0x99), // emerald
            Rgba::rgb(0xfb, 0xbf, 0x24), // amber
            Rgba::rgb(0xa7, 0x8b, 0xfa), // violet
            Rgba::rgb(0xfb, 0x71, 0x85), // rose
            Rgba::rgb(0x94, 0xa3, 0xb8), // slate
        ],
    };

    /// Default light palette (crisp white surfaces + AA-verified series strokes).
    pub const DEFAULT_LIGHT: Self = Self {
        bg: Rgba::rgb(0xff, 0xff, 0xff),
        surface: Rgba::rgb(0xf4, 0xf4, 0xf5),
        grid: Rgba::new(0x18, 0x18, 0x1b, 0x1e),
        axis: Rgba::rgb(0x71, 0x71, 0x7a),
        text: Rgba::rgb(0x18, 0x18, 0x1b),
        text_muted: Rgba::rgb(0x52, 0x52, 0x5b),
        focus: Rgba::rgb(0x02, 0x84, 0xc7),
        threshold: Rgba::rgb(0xb4, 0x53, 0x09),
        series: [
            Rgba::rgb(0x02, 0x84, 0xc7), // sky / blue
            Rgba::rgb(0x05, 0x96, 0x69), // emerald
            Rgba::rgb(0xb4, 0x53, 0x09), // amber
            Rgba::rgb(0x7c, 0x3a, 0xed), // violet
            Rgba::rgb(0xe1, 0x1d, 0x48), // rose
            Rgba::rgb(0x47, 0x55, 0x69), // slate
        ],
    };

    /// Resolves `slot` to its concrete [`Rgba`].
    #[inline]
    pub const fn color(&self, slot: ChartColorSlot) -> Rgba {
        match slot {
            ChartColorSlot::Series0 => self.series[0],
            ChartColorSlot::Series1 => self.series[1],
            ChartColorSlot::Series2 => self.series[2],
            ChartColorSlot::Series3 => self.series[3],
            ChartColorSlot::Series4 => self.series[4],
            ChartColorSlot::Series5 => self.series[5],
            ChartColorSlot::Bg => self.bg,
            ChartColorSlot::Surface => self.surface,
            ChartColorSlot::Grid => self.grid,
            ChartColorSlot::Axis => self.axis,
            ChartColorSlot::Text => self.text,
            ChartColorSlot::TextMuted => self.text_muted,
            ChartColorSlot::Focus => self.focus,
            ChartColorSlot::Threshold => self.threshold,
        }
    }

    /// All 14 `(slot, color)` pairs in canonical wire order.
    #[inline]
    pub const fn all_slots(&self) -> [(ChartColorSlot, Rgba); CHART_PALETTE_WORDS] {
        [
            (ChartColorSlot::Bg, self.bg),
            (ChartColorSlot::Surface, self.surface),
            (ChartColorSlot::Grid, self.grid),
            (ChartColorSlot::Axis, self.axis),
            (ChartColorSlot::Text, self.text),
            (ChartColorSlot::TextMuted, self.text_muted),
            (ChartColorSlot::Focus, self.focus),
            (ChartColorSlot::Threshold, self.threshold),
            (ChartColorSlot::Series0, self.series[0]),
            (ChartColorSlot::Series1, self.series[1]),
            (ChartColorSlot::Series2, self.series[2]),
            (ChartColorSlot::Series3, self.series[3]),
            (ChartColorSlot::Series4, self.series[4]),
            (ChartColorSlot::Series5, self.series[5]),
        ]
    }

    /// Formats `c` as a compact CSS/SVG color string (`#rrggbb` when opaque, `rgba(r,g,b,a)` otherwise).
    pub fn write_svg_color(c: Rgba, out: &mut String) {
        if c.a() == 255 {
            let _ = write!(out, "#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
        } else {
            let alpha = f32::from(c.a()) / 255.0;
            let _ = write!(out, "rgba({},{},{},{alpha:.3})", c.r(), c.g(), c.b());
        }
    }
}

impl FlatResource for ChartPalette {
    const KIND: Key64 = Key64::of("nve.res.chart_palette");
    type View<'a> = ChartPalette;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.reserve(CHART_PALETTE_WORDS);
        for (_, c) in self.all_slots() {
            out.push(c.0);
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        words.len() == CHART_PALETTE_WORDS
    }

    fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
        let w = words.as_slice();
        Self {
            bg: Rgba(w[0]),
            surface: Rgba(w[1]),
            grid: Rgba(w[2]),
            axis: Rgba(w[3]),
            text: Rgba(w[4]),
            text_muted: Rgba(w[5]),
            focus: Rgba(w[6]),
            threshold: Rgba(w[7]),
            series: [
                Rgba(w[8]),
                Rgba(w[9]),
                Rgba(w[10]),
                Rgba(w[11]),
                Rgba(w[12]),
                Rgba(w[13]),
            ],
        }
    }
}
