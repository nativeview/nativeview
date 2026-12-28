//! Polarity-adaptive pastel and jewel icon-tile palettes for `IconTile`.

use nativeview_abi::ColorRgba;

use super::{Theme, with_alpha};

/// Semantic or custom color palette for `IconTile`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IconTileTone {
    /// Derives pastel tint and saturated ink from `theme.status.accent`.
    #[default]
    Accent,
    /// Warm apricot pastel tile with burnt-orange ink (e.g. media / launch channels).
    Orange,
    /// Fresh mint pastel tile with forest-emerald ink (e.g. private / security channels).
    Green,
    /// Soft lavender pastel tile with royal-violet ink (e.g. web / broadcast channels).
    Purple,
    /// Airy sky-blue pastel tile with cobalt ink.
    Blue,
    /// Neutral slate surface tile matching `theme.surface.subtle` and `theme.text.primary`.
    Neutral,
    /// Explicit base tint and icon ink; gradient, hairline border, and inner glow adapt to theme
    /// polarity automatically.
    Custom {
        /// Base pastel (light) or jewel (dark) tile tint color.
        tint: ColorRgba,
        /// Saturated monochrome icon ink color.
        ink: ColorRgba,
    },
}

/// Resolved surface colors for one `IconTile` in a given [`Theme`] polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconTilePalette {
    /// Upper vertical gradient stop.
    pub bg_top: ColorRgba,
    /// Lower vertical gradient stop.
    pub bg_bottom: ColorRgba,
    /// Delicate tinted hairline border color.
    pub border: ColorRgba,
    /// Soft perimeter inset glow color.
    pub inner_glow: ColorRgba,
    /// Crisp top-edge inset specular highlight color.
    pub top_highlight: ColorRgba,
    /// Centered monochrome icon tint.
    pub ink: ColorRgba,
}

#[inline]
fn blend(a: ColorRgba, b: ColorRgba, t: f32) -> ColorRgba {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    ColorRgba::rgba(
        (f32::from(a.r) * inv + f32::from(b.r) * t).round() as u8,
        (f32::from(a.g) * inv + f32::from(b.g) * t).round() as u8,
        (f32::from(a.b) * inv + f32::from(b.b) * t).round() as u8,
        (f32::from(a.a) * inv + f32::from(b.a) * t).round() as u8,
    )
}

impl IconTileTone {
    /// Resolves the light, dark, or high-contrast [`IconTilePalette`] for `theme`.
    #[must_use]
    pub fn palette(self, theme: &Theme) -> IconTilePalette {
        let dark = theme.is_dark();
        let hc = theme.is_high_contrast();
        match self {
            Self::Purple => {
                if dark {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0x2B, 0x20, 0x4E),
                        bg_bottom: ColorRgba::rgb(0x1E, 0x16, 0x38),
                        border: ColorRgba::rgba(0xA7, 0x8B, 0xFA, if hc { 130 } else { 58 }),
                        inner_glow: ColorRgba::rgba(0x8B, 0x5C, 0xF6, 62),
                        top_highlight: ColorRgba::rgba(0xE9, 0xD5, 0xFF, 38),
                        ink: ColorRgba::rgb(0xB4, 0x9B, 0xFF),
                    }
                } else {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0xEE, 0xE8, 0xFF),
                        bg_bottom: ColorRgba::rgb(0xE3, 0xDA, 0xFF),
                        border: ColorRgba::rgba(0x6D, 0x4C, 0xF0, if hc { 118 } else { 42 }),
                        inner_glow: ColorRgba::rgba(0x7C, 0x5C, 0xFA, 44),
                        top_highlight: ColorRgba::rgba(0xFF, 0xFF, 0xFF, 210),
                        ink: ColorRgba::rgb(0x55, 0x35, 0xEE),
                    }
                }
            }
            Self::Orange => {
                if dark {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0x41, 0x23, 0x13),
                        bg_bottom: ColorRgba::rgb(0x2D, 0x17, 0x0C),
                        border: ColorRgba::rgba(0xFB, 0x92, 0x3C, if hc { 130 } else { 58 }),
                        inner_glow: ColorRgba::rgba(0xEA, 0x58, 0x0C, 66),
                        top_highlight: ColorRgba::rgba(0xFF, 0xED, 0xD5, 34),
                        ink: ColorRgba::rgb(0xFB, 0x9B, 0x4E),
                    }
                } else {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0xFF, 0xEB, 0xDA),
                        bg_bottom: ColorRgba::rgb(0xFF, 0xDF, 0xC6),
                        border: ColorRgba::rgba(0xD9, 0x5B, 0x16, if hc { 118 } else { 42 }),
                        inner_glow: ColorRgba::rgba(0xEA, 0x6D, 0x24, 42),
                        top_highlight: ColorRgba::rgba(0xFF, 0xFF, 0xFF, 205),
                        ink: ColorRgba::rgb(0xC6, 0x46, 0x0E),
                    }
                }
            }
            Self::Green => {
                if dark {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0x13, 0x36, 0x23),
                        bg_bottom: ColorRgba::rgb(0x0D, 0x26, 0x18),
                        border: ColorRgba::rgba(0x4A, 0xDE, 0x80, if hc { 130 } else { 58 }),
                        inner_glow: ColorRgba::rgba(0x22, 0xC5, 0x5E, 62),
                        top_highlight: ColorRgba::rgba(0xDC, 0xFC, 0xE7, 34),
                        ink: ColorRgba::rgb(0x52, 0xE0, 0x8B),
                    }
                } else {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0xDB, 0xF8, 0xE7),
                        bg_bottom: ColorRgba::rgb(0xCA, 0xF2, 0xDA),
                        border: ColorRgba::rgba(0x1E, 0x98, 0x4F, if hc { 118 } else { 46 }),
                        inner_glow: ColorRgba::rgba(0x22, 0xB8, 0x5E, 50),
                        top_highlight: ColorRgba::rgba(0xFF, 0xFF, 0xFF, 205),
                        ink: ColorRgba::rgb(0x24, 0x84, 0x4B),
                    }
                }
            }
            Self::Blue => {
                if dark {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0x16, 0x2A, 0x4F),
                        bg_bottom: ColorRgba::rgb(0x0F, 0x1E, 0x3B),
                        border: ColorRgba::rgba(0x60, 0xA5, 0xFA, if hc { 130 } else { 58 }),
                        inner_glow: ColorRgba::rgba(0x3B, 0x82, 0xF6, 62),
                        top_highlight: ColorRgba::rgba(0xDB, 0xEA, 0xFE, 36),
                        ink: ColorRgba::rgb(0x6C, 0xB0, 0xFF),
                    }
                } else {
                    IconTilePalette {
                        bg_top: ColorRgba::rgb(0xE3, 0xF0, 0xFF),
                        bg_bottom: ColorRgba::rgb(0xD3, 0xE6, 0xFF),
                        border: ColorRgba::rgba(0x28, 0x72, 0xF2, if hc { 118 } else { 44 }),
                        inner_glow: ColorRgba::rgba(0x3B, 0x82, 0xF6, 44),
                        top_highlight: ColorRgba::rgba(0xFF, 0xFF, 0xFF, 212),
                        ink: ColorRgba::rgb(0x1B, 0x5E, 0xD6),
                    }
                }
            }
            Self::Accent => {
                let tone = theme.status.accent;
                let bg_top = if dark {
                    blend(tone.subtle, ColorRgba::WHITE, 0.06)
                } else {
                    blend(tone.subtle, ColorRgba::WHITE, 0.22)
                };
                let bg_bottom = if dark {
                    blend(tone.subtle, ColorRgba::rgb(0x09, 0x09, 0x0B), 0.16)
                } else {
                    blend(tone.subtle, tone.solid, 0.08)
                };
                IconTilePalette {
                    bg_top,
                    bg_bottom,
                    border: with_alpha(tone.border, if hc { 136 } else { 54 }),
                    inner_glow: with_alpha(tone.solid, if dark { 58 } else { 42 }),
                    top_highlight: ColorRgba::rgba(0xFF, 0xFF, 0xFF, if dark { 34 } else { 205 }),
                    ink: tone.text,
                }
            }
            Self::Neutral => {
                let bg_top = if dark {
                    blend(theme.surface.subtle, ColorRgba::WHITE, 0.04)
                } else {
                    ColorRgba::rgb(0xF3, 0xF4, 0xF7)
                };
                let bg_bottom = if dark {
                    theme.surface.base
                } else {
                    ColorRgba::rgb(0xE9, 0xEC, 0xF2)
                };
                IconTilePalette {
                    bg_top,
                    bg_bottom,
                    border: theme.border.default,
                    inner_glow: if dark {
                        ColorRgba::rgba(0xFF, 0xFF, 0xFF, 16)
                    } else {
                        ColorRgba::rgba(0x0F, 0x17, 0x2A, 16)
                    },
                    top_highlight: ColorRgba::rgba(0xFF, 0xFF, 0xFF, if dark { 24 } else { 210 }),
                    ink: theme.text.primary,
                }
            }
            Self::Custom { tint, ink } => {
                let bg_top = if dark {
                    blend(tint, ColorRgba::rgb(0x11, 0x13, 0x18), 0.70)
                } else {
                    blend(tint, ColorRgba::WHITE, 0.16)
                };
                let bg_bottom = if dark {
                    blend(tint, ColorRgba::rgb(0x09, 0x0B, 0x0F), 0.80)
                } else {
                    blend(tint, ink, 0.08)
                };
                IconTilePalette {
                    bg_top,
                    bg_bottom,
                    border: with_alpha(ink, if hc { 128 } else { 48 }),
                    inner_glow: with_alpha(ink, if dark { 56 } else { 42 }),
                    top_highlight: ColorRgba::rgba(0xFF, 0xFF, 0xFF, if dark { 34 } else { 205 }),
                    ink,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::wcag_contrast;

    #[test]
    fn all_tones_meet_icon_contrast_across_light_and_dark_polarities() {
        let tones = [
            IconTileTone::Accent,
            IconTileTone::Orange,
            IconTileTone::Green,
            IconTileTone::Purple,
            IconTileTone::Blue,
            IconTileTone::Neutral,
        ];
        for theme in [
            Theme::LIGHT,
            Theme::DARK,
            Theme::HIGH_CONTRAST_LIGHT,
            Theme::HIGH_CONTRAST_DARK,
        ] {
            for tone in tones {
                let pal = tone.palette(&theme);
                let top_ratio = wcag_contrast(pal.ink, pal.bg_top);
                let bot_ratio = wcag_contrast(pal.ink, pal.bg_bottom);
                assert!(
                    top_ratio >= 3.0 && bot_ratio >= 3.0,
                    "{tone:?} in {:?} failed WCAG non-text 3:1 contrast: top={top_ratio:.2}, bot={bot_ratio:.2}",
                    theme.polarity
                );
            }
        }
    }

    #[test]
    fn custom_tone_adapts_gradient_between_light_and_dark() {
        let custom = IconTileTone::Custom {
            tint: ColorRgba::rgb(0xFD, 0xE6, 0x8A),
            ink: ColorRgba::rgb(0xB4, 0x53, 0x09),
        };
        let light = custom.palette(&Theme::LIGHT);
        let dark = custom.palette(&Theme::DARK);
        assert_ne!(light.bg_top, dark.bg_top);
        assert_ne!(light.bg_bottom, dark.bg_bottom);
        assert_eq!(light.ink, dark.ink);
    }
}
