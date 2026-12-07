//! Semantic color slots and 14-color resolved [`ChartPalette`] (`FlatResource`).
//!
//! Native backends (Skia, Apple, Android) and standalone SVG paint the resolved `Rgba` values
//! directly; the Web leaf emits them as `--nv-chart-*` CSS custom properties in `resolve_style`
//! so static 4-polarity SSR diffing swaps dark/light/high-contrast palettes without mutating SVG.

use core::fmt::Write as _;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, Rgba, ValidatedWords};

/// Semantic color slot referenced by chart series, treemap tiles, heatmap cells, and axes.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Series0)]
pub enum ChartColorSlot {
    /// Categorical series palette slot 0 (primary sky/blue).
    #[default]
    Series0 = 0,
    /// Categorical series palette slot 1 (emerald).
    Series1 = 1,
    /// Categorical series palette slot 2 (amber).
    Series2 = 2,
    /// Categorical series palette slot 3 (violet).
    Series3 = 3,
    /// Categorical series palette slot 4 (rose).
    Series4 = 4,
    /// Categorical series palette slot 5 (slate).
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
    /// Keyboard focus ring / active selection outline color.
    Focus = 12,
    /// Reference / threshold marker line color.
    Threshold = 13,
}

impl ChartColorSlot {
    /// Returns the categorical series slot for `index` (wrapping modulo 6).
    #[inline]
    pub const fn series(index: usize) -> Self {
        Self::from_u8((index % 6) as u8)
    }

    /// CSS custom property name (`--nv-chart-*`) emitted by `nativeview-charts-web`.
    #[inline]
    pub const fn css_var_name(self) -> &'static str {
        match self {
            Self::Series0 => "--nv-chart-s0",
            Self::Series1 => "--nv-chart-s1",
            Self::Series2 => "--nv-chart-s2",
            Self::Series3 => "--nv-chart-s3",
            Self::Series4 => "--nv-chart-s4",
            Self::Series5 => "--nv-chart-s5",
            Self::Bg => "--nv-chart-bg",
            Self::Surface => "--nv-chart-surface",
            Self::Grid => "--nv-chart-grid",
            Self::Axis => "--nv-chart-axis",
            Self::Text => "--nv-chart-text",
            Self::TextMuted => "--nv-chart-muted",
            Self::Focus => "--nv-chart-focus",
            Self::Threshold => "--nv-chart-threshold",
        }
    }

    /// CSS `var(--nv-chart-*)` expression referenced inside Web SVG elements.
    #[inline]
    pub const fn css_var(self) -> &'static str {
        match self {
            Self::Series0 => "var(--nv-chart-s0)",
            Self::Series1 => "var(--nv-chart-s1)",
            Self::Series2 => "var(--nv-chart-s2)",
            Self::Series3 => "var(--nv-chart-s3)",
            Self::Series4 => "var(--nv-chart-s4)",
            Self::Series5 => "var(--nv-chart-s5)",
            Self::Bg => "var(--nv-chart-bg)",
            Self::Surface => "var(--nv-chart-surface)",
            Self::Grid => "var(--nv-chart-grid)",
            Self::Axis => "var(--nv-chart-axis)",
            Self::Text => "var(--nv-chart-text)",
            Self::TextMuted => "var(--nv-chart-muted)",
            Self::Focus => "var(--nv-chart-focus)",
            Self::Threshold => "var(--nv-chart-threshold)",
        }
    }
}

/// Number of packed `u32` RGBA words in a serialized [`ChartPalette`].
pub const CHART_PALETTE_WORDS: usize = 14;

/// Resolved 14-slot chart color palette stored as a compact 56-byte `FlatResource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChartPalette {
    /// Outer chart canvas background color.
    pub bg: Rgba,
    /// Elevated card / tooltip surface color.
    pub surface: Rgba,
    /// Plot gridline color.
    pub grid: Rgba,
    /// Axis line and tick stroke color.
    pub axis: Rgba,
    /// Primary label and title text color.
    pub text: Rgba,
    /// Secondary/muted tick label text color.
    pub text_muted: Rgba,
    /// Focus / active selection highlight color.
    pub focus: Rgba,
    /// Reference threshold line color.
    pub threshold: Rgba,
    /// Six categorical series colors (`Series0..=Series5`).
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
    const KIND: Key64 = Key64::of("nv.res.chart_palette");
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
