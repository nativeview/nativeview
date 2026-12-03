//! First-class OS adaptive system colors and Light/Dark pairs on [`TypedStyle`].

use nve_abi::ColorRgba;
use nve_tables::tables::{SemanticTone, SystemColor};

use super::merge::{S_BG, S_BORDER_COLOR, S_TEXT_COLOR};
use super::TypedStyle;

/// Color value accepted by [`TypedStyle::bg`], [`TypedStyle::color`], and
/// [`TypedStyle::border_color`].
///
/// - [`AdaptiveColor::Fixed`] writes only the fixed Light RGBA into `Visual`/`Typography` with
///   **0 heap allocations** and **0 `AdaptivePaint` rows** in `NodeStore`.
/// - [`AdaptiveColor::Dynamic`] pairs an explicit Light RGBA with a Dark RGBA (and optional
///   [`SemanticTone`] hint).
/// - [`AdaptiveColor::System`] selects a native OS [`SystemColor`] role with explicit Light/Dark
///   fallbacks for non-adaptive or downlevel renderers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdaptiveColor {
    Fixed(ColorRgba),
    Dynamic {
        light: ColorRgba,
        dark: ColorRgba,
        tone: SemanticTone,
    },
    System {
        role: SystemColor,
        light_fallback: ColorRgba,
        dark_fallback: ColorRgba,
    },
}

impl AdaptiveColor {
    /// Creates a fixed (non-adaptive) color with zero `AdaptivePaint` overhead.
    #[inline]
    pub const fn fixed(color: ColorRgba) -> Self {
        Self::Fixed(color)
    }

    /// Creates a custom Light/Dark color pair with [`SemanticTone::Default`].
    #[inline]
    pub const fn pair(light: ColorRgba, dark: ColorRgba) -> Self {
        Self::Dynamic {
            light,
            dark,
            tone: SemanticTone::Default,
        }
    }

    /// Creates a custom Light/Dark color pair with an explicit [`SemanticTone`] hint.
    #[inline]
    pub const fn pair_with_tone(light: ColorRgba, dark: ColorRgba, tone: SemanticTone) -> Self {
        Self::Dynamic { light, dark, tone }
    }

    /// Creates a native OS [`SystemColor`] with default Light/Dark fallbacks.
    #[inline]
    pub const fn system(role: SystemColor) -> Self {
        let (light_fallback, dark_fallback) = default_system_fallbacks(role);
        Self::System {
            role,
            light_fallback,
            dark_fallback,
        }
    }

    /// Creates a native OS [`SystemColor`] with caller-supplied Light/Dark fallbacks.
    #[inline]
    pub const fn system_with_fallbacks(
        role: SystemColor,
        light_fallback: ColorRgba,
        dark_fallback: ColorRgba,
    ) -> Self {
        Self::System {
            role,
            light_fallback,
            dark_fallback,
        }
    }

    /// Returns the Light/base RGBA written into `Visual` / `Typography`.
    #[inline]
    pub const fn light_rgba(self) -> ColorRgba {
        match self {
            Self::Fixed(c) => c,
            Self::Dynamic { light, .. } => light,
            Self::System { light_fallback, .. } => light_fallback,
        }
    }
}

impl From<ColorRgba> for AdaptiveColor {
    #[inline]
    fn from(color: ColorRgba) -> Self {
        Self::Fixed(color)
    }
}

impl From<SystemColor> for AdaptiveColor {
    #[inline]
    fn from(role: SystemColor) -> Self {
        Self::system(role)
    }
}

/// Default Light/Dark fallback RGBA pair for each [`SystemColor`] role.
#[inline]
const fn default_system_fallbacks(role: SystemColor) -> (ColorRgba, ColorRgba) {
    match role {
        SystemColor::None => (ColorRgba::TRANSPARENT, ColorRgba::TRANSPARENT),
        SystemColor::SurfaceCanvas => (ColorRgba::rgb(248, 250, 252), ColorRgba::rgb(15, 23, 42)),
        SystemColor::SurfaceBase => (ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(24, 24, 27)),
        SystemColor::SurfaceElevated => (ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(39, 39, 42)),
        SystemColor::SurfaceSubtle => (ColorRgba::rgb(241, 245, 249), ColorRgba::rgb(30, 41, 59)),
        SystemColor::LabelPrimary => (ColorRgba::rgb(15, 23, 42), ColorRgba::rgb(248, 250, 252)),
        SystemColor::LabelSecondary => (ColorRgba::rgb(71, 85, 105), ColorRgba::rgb(148, 163, 184)),
        SystemColor::LabelTertiary => (ColorRgba::rgb(100, 116, 139), ColorRgba::rgb(100, 116, 139)),
        SystemColor::BorderSubtle => (ColorRgba::rgb(226, 232, 240), ColorRgba::rgb(51, 65, 85)),
        SystemColor::BorderStrong => (ColorRgba::rgb(148, 163, 184), ColorRgba::rgb(100, 116, 139)),
        SystemColor::Accent => (ColorRgba::rgb(37, 99, 235), ColorRgba::rgb(96, 165, 250)),
        SystemColor::OnAccent => (ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(15, 23, 42)),
        SystemColor::AccentSubtle => (ColorRgba::rgb(219, 234, 254), ColorRgba::rgb(30, 58, 138)),
        SystemColor::Success => (ColorRgba::rgb(22, 163, 74), ColorRgba::rgb(74, 222, 128)),
        SystemColor::Warning => (ColorRgba::rgb(217, 119, 6), ColorRgba::rgb(251, 191, 36)),
        SystemColor::Danger => (ColorRgba::rgb(220, 38, 38), ColorRgba::rgb(248, 113, 113)),
        SystemColor::Info => (ColorRgba::rgb(2, 132, 199), ColorRgba::rgb(56, 189, 248)),
    }
}

/// Heap-boxed adaptive paint specification held sparsely on [`TypedStyle`].
///
/// Allocated only when at least one color channel (`bg`, `color`, `border_color`) carries a
/// [`SystemColor`] role, non-default [`SemanticTone`], or explicit Dark color override.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdaptivePaintSpec {
    pub bg_system: SystemColor,
    pub fg_system: SystemColor,
    pub border_system: SystemColor,
    pub bg_tone: SemanticTone,
    pub fg_tone: SemanticTone,
    pub dark_bg: Option<ColorRgba>,
    pub dark_fg: Option<ColorRgba>,
    pub dark_border: Option<ColorRgba>,
}

impl AdaptivePaintSpec {
    /// Returns `true` when all channels are unset/default (no `AdaptivePaint` row is needed).
    #[inline]
    pub const fn is_empty(&self) -> bool {
        matches!(self.bg_system, SystemColor::None)
            && matches!(self.fg_system, SystemColor::None)
            && matches!(self.border_system, SystemColor::None)
            && matches!(self.bg_tone, SemanticTone::Default)
            && matches!(self.fg_tone, SemanticTone::Default)
            && self.dark_bg.is_none()
            && self.dark_fg.is_none()
            && self.dark_border.is_none()
    }

    #[inline]
    fn clear_bg(&mut self) {
        self.bg_system = SystemColor::None;
        self.bg_tone = SemanticTone::Default;
        self.dark_bg = None;
    }

    #[inline]
    fn clear_fg(&mut self) {
        self.fg_system = SystemColor::None;
        self.fg_tone = SemanticTone::Default;
        self.dark_fg = None;
    }

    #[inline]
    fn clear_border(&mut self) {
        self.border_system = SystemColor::None;
        self.dark_border = None;
    }

    #[inline]
    const fn has_bg(&self) -> bool {
        !matches!(self.bg_system, SystemColor::None)
            || !matches!(self.bg_tone, SemanticTone::Default)
            || self.dark_bg.is_some()
    }

    #[inline]
    const fn has_fg(&self) -> bool {
        !matches!(self.fg_system, SystemColor::None)
            || !matches!(self.fg_tone, SemanticTone::Default)
            || self.dark_fg.is_some()
    }

    #[inline]
    const fn has_border(&self) -> bool {
        !matches!(self.border_system, SystemColor::None) || self.dark_border.is_some()
    }
}

/// Decomposes an [`AdaptiveColor`] into `(light_rgba, optional adaptive channel fields)`.
#[inline]
const fn split_adaptive(color: AdaptiveColor) -> (ColorRgba, Option<(SystemColor, SemanticTone, Option<ColorRgba>)>) {
    match color {
        AdaptiveColor::Fixed(c) => (c, None),
        AdaptiveColor::Dynamic { light, dark, tone } => {
            (light, Some((SystemColor::None, tone, Some(dark))))
        }
        AdaptiveColor::System {
            role,
            light_fallback,
            dark_fallback,
        } => {
            if matches!(role, SystemColor::None) && light_fallback.to_u32() == dark_fallback.to_u32() {
                (light_fallback, None)
            } else {
                (light_fallback, Some((role, SemanticTone::Default, Some(dark_fallback))))
            }
        }
    }
}

impl TypedStyle {
    /// Read-only view of the adaptive paint specification when any channel uses an OS system color
    /// or custom Light/Dark pair.
    #[inline]
    pub fn adaptive_paint(&self) -> Option<&AdaptivePaintSpec> {
        self.adaptive_paint.as_deref()
    }

    #[inline]
    fn adaptive_mut(&mut self) -> &mut AdaptivePaintSpec {
        self.adaptive_paint
            .get_or_insert_with(|| Box::new(AdaptivePaintSpec::default()))
    }

    #[inline]
    fn prune_empty_adaptive(&mut self) {
        if self.adaptive_paint.as_deref().is_some_and(AdaptivePaintSpec::is_empty) {
            self.adaptive_paint = None;
        }
    }

    #[inline]
    pub(super) fn set_bg_adaptive(&mut self, color: AdaptiveColor) {
        let (light, adaptive) = split_adaptive(color);
        self.style.background = light;
        self.style_mask |= S_BG;
        match adaptive {
            Some((sys, tone, dark)) => {
                let ap = self.adaptive_mut();
                ap.bg_system = sys;
                ap.bg_tone = tone;
                ap.dark_bg = dark;
            }
            None => {
                if let Some(ref mut ap) = self.adaptive_paint {
                    ap.clear_bg();
                    self.prune_empty_adaptive();
                }
            }
        }
    }

    #[inline]
    pub(super) fn set_fg_adaptive(&mut self, color: AdaptiveColor) {
        let (light, adaptive) = split_adaptive(color);
        self.style.text_color = light;
        self.style_mask |= S_TEXT_COLOR;
        match adaptive {
            Some((sys, tone, dark)) => {
                let ap = self.adaptive_mut();
                ap.fg_system = sys;
                ap.fg_tone = tone;
                ap.dark_fg = dark;
            }
            None => {
                if let Some(ref mut ap) = self.adaptive_paint {
                    ap.clear_fg();
                    self.prune_empty_adaptive();
                }
            }
        }
    }

    #[inline]
    pub(super) fn set_border_adaptive(&mut self, color: AdaptiveColor) {
        let (light, adaptive) = split_adaptive(color);
        self.style.border_color = light;
        self.style_mask |= S_BORDER_COLOR;
        match adaptive {
            Some((sys, _tone, dark)) => {
                let ap = self.adaptive_mut();
                ap.border_system = sys;
                ap.dark_border = dark;
            }
            None => {
                if let Some(ref mut ap) = self.adaptive_paint {
                    ap.clear_border();
                    self.prune_empty_adaptive();
                }
            }
        }
    }

    /// Merges the adaptive paint channels corresponding to color bits set in `other_sm`.
    ///
    /// Keeps Light RGBA and `AdaptivePaint` strictly in sync: overriding a channel with a fixed
    /// color clears any inherited adaptive entry for that channel, and drops the heap box once
    /// empty.
    #[inline]
    pub(super) fn merge_adaptive_channels(&mut self, other: &TypedStyle, other_sm: u16) {
        if self.adaptive_paint.is_none() && other.adaptive_paint.is_none() {
            return;
        }
        let other_ap = other.adaptive_paint.as_deref();
        if other_sm & S_BG != 0 {
            match other_ap.filter(|ap| ap.has_bg()) {
                Some(src) => {
                    let dst = self.adaptive_mut();
                    dst.bg_system = src.bg_system;
                    dst.bg_tone = src.bg_tone;
                    dst.dark_bg = src.dark_bg;
                }
                None => {
                    if let Some(ref mut dst) = self.adaptive_paint {
                        dst.clear_bg();
                    }
                }
            }
        }
        if other_sm & S_TEXT_COLOR != 0 {
            match other_ap.filter(|ap| ap.has_fg()) {
                Some(src) => {
                    let dst = self.adaptive_mut();
                    dst.fg_system = src.fg_system;
                    dst.fg_tone = src.fg_tone;
                    dst.dark_fg = src.dark_fg;
                }
                None => {
                    if let Some(ref mut dst) = self.adaptive_paint {
                        dst.clear_fg();
                    }
                }
            }
        }
        if other_sm & S_BORDER_COLOR != 0 {
            match other_ap.filter(|ap| ap.has_border()) {
                Some(src) => {
                    let dst = self.adaptive_mut();
                    dst.border_system = src.border_system;
                    dst.dark_border = src.dark_border;
                }
                None => {
                    if let Some(ref mut dst) = self.adaptive_paint {
                        dst.clear_border();
                    }
                }
            }
        }
        self.prune_empty_adaptive();
    }
}
