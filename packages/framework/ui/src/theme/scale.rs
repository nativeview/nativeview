//! Compile-time 12-step Radix-role scale generator driven by OKLCH lightness profiles.
//!
//! Step roles follow Radix Colors: 1–2 backgrounds, 3–5 component fills (rest / hover / active),
//! 6–8 borders (subtle / default / strong), 9–10 solid fills, 11–12 text (low / high contrast).
//! One neutral hue plus per-[`Accent`] hue/chroma feed the same per-mode profile, so every
//! preset (Light / Dark / High-Contrast × brand) derives from one base scale.

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel};

use super::lch::{best_foreground, Oklch, MAX_CHROMA};
use super::platform_look::NeutralTint;

/// One of the four supported appearance modes.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Polarity {
    /// Standard-contrast light mode.
    Light,
    /// Standard-contrast dark mode.
    Dark,
    /// High-contrast light mode.
    HighContrastLight,
    /// High-contrast dark mode.
    HighContrastDark,
}

impl Polarity {
    /// All four polarities in index order.
    pub const ALL: [Self; 4] = [
        Self::Light,
        Self::Dark,
        Self::HighContrastLight,
        Self::HighContrastDark,
    ];

    /// Dense index into per-polarity tables (the order of [`Self::ALL`]).
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Combines a [`ColorScheme`] and [`ContrastLevel`] into a [`Polarity`].
    pub const fn new(scheme: ColorScheme, contrast: ContrastLevel) -> Self {
        match (scheme, contrast) {
            (ColorScheme::Light, ContrastLevel::Standard) => Self::Light,
            (ColorScheme::Dark, ContrastLevel::Standard) => Self::Dark,
            (ColorScheme::Light, ContrastLevel::High) => Self::HighContrastLight,
            (ColorScheme::Dark, ContrastLevel::High) => Self::HighContrastDark,
        }
    }

    /// Returns the underlying light or dark [`ColorScheme`].
    pub const fn scheme(self) -> ColorScheme {
        [ColorScheme::Light, ColorScheme::Dark, ColorScheme::Light, ColorScheme::Dark][self as usize]
    }

    /// Returns the underlying [`ContrastLevel`].
    pub const fn contrast(self) -> ContrastLevel {
        [ContrastLevel::Standard, ContrastLevel::Standard, ContrastLevel::High, ContrastLevel::High]
            [self as usize]
    }

    /// Returns `true` for dark and high-contrast dark modes.
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::HighContrastDark)
    }

    /// Returns `true` for high-contrast light and dark modes.
    pub const fn is_high_contrast(self) -> bool {
        matches!(self, Self::HighContrastLight | Self::HighContrastDark)
    }

    pub(crate) const fn profile(self) -> &'static ModeProfile {
        match self {
            Self::Light => &LIGHT,
            Self::Dark => &DARK,
            Self::HighContrastLight => &HC_LIGHT,
            Self::HighContrastDark => &HC_DARK,
        }
    }
}

/// A brand / status hue: OKLCH hue + peak chroma + lightness of its solid (step 9) fill.
///
/// `solid_l` must sit outside the `0.54..0.75` band where neither white nor near-black text
/// reaches both WCAG AA (4.5:1) and APCA Lc 55 for every hue/chroma; [`Accent::new`] snaps it
/// out of that band and sanitizes non-finite or out-of-range inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Accent {
    /// OKLCH hue angle in degrees (`0.0..360.0`).
    pub hue: f32,
    /// Peak OKLCH chroma (`0.0..=MAX_CHROMA`).
    pub chroma: f32,
    /// Solid fill (step 9) OKLCH lightness, snapped out of the low-contrast mid-band.
    pub solid_l: f32,
}

impl Accent {
    /// Default NativeView cobalt brand accent.
    pub const COBALT: Self = Self::new(266.0, 0.22, 0.53);
    /// Blue accent preset.
    pub const BLUE: Self = Self::new(259.0, 0.21, 0.53);
    /// Indigo accent preset.
    pub const INDIGO: Self = Self::new(277.0, 0.2, 0.51);
    /// Cyan accent preset (Studio default).
    pub const CYAN: Self = Self::new(225.0, 0.14, 0.75);
    /// Violet accent preset.
    pub const VIOLET: Self = Self::new(293.0, 0.17, 0.76);
    /// Green success accent preset.
    pub const GREEN: Self = Self::new(152.0, 0.17, 0.75);
    /// Amber warning accent preset.
    pub const AMBER: Self = Self::new(75.0, 0.16, 0.8);
    /// Red danger accent preset.
    pub const RED: Self = Self::new(25.0, 0.2, 0.53);
    /// Emerald accent preset.
    pub const EMERALD: Self = Self::new(163.0, 0.15, 0.75);
    /// Rose accent preset.
    pub const ROSE: Self = Self::new(12.0, 0.22, 0.53);

    /// Constructs a contrast-safe [`Accent`], sanitizing non-finite values and snapping `solid_l`
    /// out of the low-contrast `0.54..0.75` band.
    pub const fn new(hue: f32, chroma: f32, solid_l: f32) -> Self {
        let solid_l = if solid_l.is_nan() || solid_l < 0.0 {
            0.0
        } else if solid_l > 1.0 {
            1.0
        } else {
            solid_l
        };
        let solid_l = if solid_l > 0.54 && solid_l < 0.645 {
            0.53
        } else if solid_l >= 0.645 && solid_l < 0.75 {
            0.75
        } else {
            solid_l
        };
        let chroma = if chroma >= 0.0 { chroma.min(MAX_CHROMA) } else { 0.0 };
        let hue = if hue.is_finite() { hue % 360.0 } else { 0.0 };
        // A tiny negative hue rounds `hue + 360` up to exactly `360.0_f32`.
        let hue = if hue < 0.0 { hue + 360.0 } else { hue };
        let hue = if hue >= 360.0 { 0.0 } else { hue };
        Self { hue, chroma, solid_l }
    }

    /// Derives an accent from an arbitrary sRGB brand color (e.g. `ThemeContext::accent_rgba`).
    pub const fn from_srgb(color: ColorRgba) -> Self {
        let lch = Oklch::from_srgb(color);
        Self::new(lch.h, lch.c, lch.l)
    }

    /// The accent's (contrast-snapped) solid seed in sRGB, e.g. for `ThemeContext::accent_rgba`.
    pub const fn srgb(self) -> ColorRgba {
        Oklch::new(self.solid_l, self.chroma, self.hue).to_srgb()
    }

    /// Contrasting ink (white or the near-black `on_solid` ink) over [`Self::srgb`].
    pub const fn on_srgb(self) -> ColorRgba {
        best_foreground(self.srgb(), ColorRgba::WHITE, ON_SOLID_INK)
    }
}

/// Per-mode lightness profile shared by every hue.
pub(crate) struct ModeProfile {
    /// Neutral 12-step lightness.
    pub neutral_l: [f32; 12],
    /// Neutral chroma per step (graphite with a faint cool tint).
    pub neutral_c: [f32; 12],
    /// Tertiary text lightness (between neutral steps 11 and 12 in contrast).
    pub tertiary_l: f32,
    /// Tone roles: `(lightness, chroma factor)` for subtle fill, border, text, and focus ring.
    pub tone_subtle: (f32, f32),
    pub tone_border: (f32, f32),
    pub tone_text: (f32, f32),
    pub tone_focus: (f32, f32),
    /// Solid lightness override (high-contrast modes force maximum-contrast solids).
    pub solid_l: Option<f32>,
    /// Syntax token `(lightness, chroma)`.
    pub syntax: (f32, f32),
}

pub(crate) const NEUTRAL_HUE: f32 = 286.0;

/// Near-black graphite ink for light solids (dark neutral step 1, `#09090b`).
const ON_SOLID_INK: ColorRgba = Oklch::new(0.141, 0.005, NEUTRAL_HUE).to_srgb();

const LIGHT: ModeProfile = ModeProfile {
    neutral_l: [0.975, 0.962, 0.945, 0.928, 0.91, 0.89, 0.85, 0.62, 0.552, 0.51, 0.43, 0.21],
    neutral_c: [0.002, 0.003, 0.004, 0.004, 0.005, 0.005, 0.006, 0.012, 0.014, 0.014, 0.016, 0.006],
    tertiary_l: 0.52,
    tone_subtle: (0.955, 0.16),
    tone_border: (0.6, 0.7),
    tone_text: (0.47, 0.85),
    tone_focus: (0.55, 1.0),
    solid_l: None,
    syntax: (0.5, 0.15),
};

const DARK: ModeProfile = ModeProfile {
    neutral_l: [0.141, 0.17, 0.21, 0.235, 0.262, 0.29, 0.34, 0.53, 0.552, 0.6, 0.845, 0.97],
    neutral_c: [0.005, 0.005, 0.006, 0.006, 0.007, 0.008, 0.009, 0.014, 0.014, 0.014, 0.01, 0.003],
    tertiary_l: 0.745,
    tone_subtle: (0.25, 0.3),
    tone_border: (0.58, 0.6),
    tone_text: (0.81, 0.7),
    tone_focus: (0.74, 1.0),
    solid_l: None,
    syntax: (0.8, 0.13),
};

const HC_LIGHT: ModeProfile = ModeProfile {
    neutral_l: [1.0, 0.955, 0.93, 0.9, 0.87, 0.6, 0.45, 0.3, 0.4, 0.33, 0.25, 0.0],
    neutral_c: [0.0, 0.002, 0.003, 0.004, 0.005, 0.008, 0.01, 0.01, 0.012, 0.012, 0.01, 0.0],
    tertiary_l: 0.36,
    tone_subtle: (0.93, 0.22),
    tone_border: (0.42, 0.8),
    tone_text: (0.36, 0.9),
    tone_focus: (0.4, 1.0),
    solid_l: Some(0.42),
    syntax: (0.38, 0.16),
};

const HC_DARK: ModeProfile = ModeProfile {
    neutral_l: [0.0, 0.13, 0.17, 0.2, 0.23, 0.6, 0.76, 0.88, 0.8, 0.86, 0.93, 1.0],
    neutral_c: [0.0, 0.003, 0.004, 0.005, 0.006, 0.008, 0.008, 0.006, 0.01, 0.01, 0.004, 0.0],
    tertiary_l: 0.86,
    tone_subtle: (0.22, 0.38),
    tone_border: (0.8, 0.7),
    tone_text: (0.88, 0.6),
    tone_focus: (0.85, 0.8),
    solid_l: Some(0.84),
    syntax: (0.88, 0.12),
};

/// A generated 12-step scale (`steps[0]` is Radix step 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    /// Twelve Radix-ordered sRGB colors (`steps[0]` is step 1, `steps[11]` is step 12).
    pub steps: [ColorRgba; 12],
}

impl Scale {
    /// Radix step `N` (`1..=12`, checked at compile time).
    pub const fn step<const N: usize>(&self) -> ColorRgba {
        const { assert!(N >= 1 && N <= 12, "Radix scale steps are 1..=12") };
        self.steps[N - 1]
    }

    /// The neutral graphite scale for `polarity`.
    pub const fn neutral(polarity: Polarity) -> Self {
        Self::neutral_tinted(polarity, NeutralTint::DEFAULT)
    }

    /// The neutral scale for `polarity` re-tinted by `tint` (same lightness steps, so the same
    /// contrast ladder).
    pub(crate) const fn neutral_tinted(polarity: Polarity, tint: NeutralTint) -> Self {
        let p = polarity.profile();
        let mut steps = [ColorRgba::TRANSPARENT; 12];
        let mut i = 0;
        while i < 12 {
            steps[i] = Oklch::new(p.neutral_l[i], tint.chroma(p.neutral_c[i]), tint.hue).to_srgb();
            i += 1;
        }
        Self { steps }
    }
}

const fn solid_lightness(polarity: Polarity, accent: Accent) -> f32 {
    match polarity.profile().solid_l {
        Some(l) => l,
        None => accent.solid_l,
    }
}

/// Semantic roles derived from one hue: solid fill, its foreground, tinted background, border,
/// and readable tone text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tone {
    /// High-impact solid fill (buttons, active indicators).
    pub solid: ColorRgba,
    /// Contrasting foreground ink painted over [`Self::solid`].
    pub on_solid: ColorRgba,
    /// Soft tinted surface background (badges, callouts).
    pub subtle: ColorRgba,
    /// Tone-matched border color.
    pub border: ColorRgba,
    /// High-contrast tone text on standard surfaces.
    pub text: ColorRgba,
}

impl Tone {
    /// Placeholder for a tone that is derived later (never painted).
    pub(crate) const UNSET: Self = Self {
        solid: ColorRgba::TRANSPARENT,
        on_solid: ColorRgba::TRANSPARENT,
        subtle: ColorRgba::TRANSPARENT,
        border: ColorRgba::TRANSPARENT,
        text: ColorRgba::TRANSPARENT,
    };

    /// Derives all five tone roles for `accent` in `polarity`.
    pub const fn derive(polarity: Polarity, accent: Accent) -> Self {
        let p = polarity.profile();
        const fn at(role: (f32, f32), accent: Accent) -> ColorRgba {
            Oklch::new(role.0, accent.chroma * role.1, accent.hue).to_srgb()
        }
        let solid = Oklch::new(solid_lightness(polarity, accent), accent.chroma, accent.hue).to_srgb();
        Self {
            solid,
            on_solid: best_foreground(solid, ColorRgba::WHITE, ON_SOLID_INK),
            subtle: at(p.tone_subtle, accent),
            border: at(p.tone_border, accent),
            text: at(p.tone_text, accent),
        }
    }

    /// Focus-ring color for this hue (WCAG 2.4.11 ≥ 3:1 against every surface).
    pub const fn focus(polarity: Polarity, accent: Accent) -> ColorRgba {
        let role = polarity.profile().tone_focus;
        Oklch::new(role.0, accent.chroma * role.1, accent.hue).to_srgb()
    }
}
