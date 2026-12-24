//! Bespoke Swiss Editorial theme builder ([`super::Skin::Editorial`]) across all four polarities:
//! Warm Alabaster Manuscript (`Light`), Archival Obsidian (`Dark`), and WCAG AAA warm
//! high-contrast pairs (`HighContrastLight`, `HighContrastDark`).

use nativeview_abi::ColorRgba;
#[cfg(feature = "charts")]
use nativeview_charts::ChartPalette;
use nativeview_interop::traits::{TextScale, UiDensity};

use super::lch::with_alpha;
#[cfg(feature = "charts")]
use super::presets::to_rgba;
use super::presets::{syntax_hue, Theme};
use super::scale::{Polarity, Tone};
use super::tokens::{
    Border, Elevation, Motion, Radius, Spacing, StateLayer, Status, Surface, Syntax, Text,
    Typography,
};

/// Generates the bespoke Swiss Editorial theme across all four polarities.
pub(super) const fn build_editorial(polarity: Polarity) -> Theme {
    let dark = polarity.is_dark();
    let hc = polarity.is_high_contrast();
    let (surface, text, border, state, status, scrim) = match polarity {
        Polarity::Light => {
            let ink = ColorRgba::rgb(0x17, 0x16, 0x14);
            let paper = ColorRgba::rgb(0xFF, 0xFE, 0xFB);
            let accent = Tone {
                solid: ink,
                on_solid: paper,
                subtle: ColorRgba::rgb(0xF2, 0xEF, 0xE9),
                border: ColorRgba::rgb(0x7A, 0x74, 0x6A),
                text: ink,
            };
            let success = Tone {
                solid: ColorRgba::rgb(0x1D, 0x5A, 0x46),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xEF, 0xF5, 0xF2),
                border: ColorRgba::rgb(0x36, 0x76, 0x60),
                text: ColorRgba::rgb(0x1D, 0x5A, 0x46),
            };
            let warning = Tone {
                solid: ColorRgba::rgb(0x82, 0x53, 0x11),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xF7, 0xF2, 0xE7),
                border: ColorRgba::rgb(0x94, 0x61, 0x18),
                text: ColorRgba::rgb(0x7A, 0x4C, 0x0E),
            };
            let danger = Tone {
                solid: ColorRgba::rgb(0x8B, 0x26, 0x35),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xF8, 0xEF, 0xF0),
                border: ColorRgba::rgb(0xA8, 0x40, 0x4E),
                text: ColorRgba::rgb(0x8B, 0x26, 0x35),
            };
            let info = Tone {
                solid: ColorRgba::rgb(0x3D, 0x4F, 0x5F),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xEF, 0xF2, 0xF5),
                border: ColorRgba::rgb(0x53, 0x69, 0x7C),
                text: ColorRgba::rgb(0x3D, 0x4F, 0x5F),
            };
            (
                Surface {
                    canvas: ColorRgba::rgb(0xF0, 0xED, 0xE6),
                    base: paper,
                    raised: ColorRgba::WHITE,
                    overlay: ColorRgba::WHITE,
                    sunken: ColorRgba::rgb(0xF6, 0xF4, 0xEE),
                    subtle: ColorRgba::rgb(0xF6, 0xF4, 0xEE),
                },
                Text {
                    primary: ink,
                    secondary: ColorRgba::rgb(0x47, 0x44, 0x3E),
                    tertiary: ColorRgba::rgb(0x63, 0x5E, 0x55),
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0xEA, 0xE6, 0xDD),
                    default: ColorRgba::rgb(0xE2, 0xDD, 0xD3),
                    strong: ColorRgba::rgb(0x8A, 0x84, 0x79),
                    focus: ColorRgba::rgb(0x3B, 0x38, 0x33),
                },
                StateLayer {
                    hover: with_alpha(ink, 0x0B),
                    active: with_alpha(ink, 0x14),
                    selected: with_alpha(ink, 0x1A),
                },
                Status { accent, success, warning, danger, info },
                with_alpha(ink, 0x73),
            )
        }
        Polarity::Dark => {
            let void = ColorRgba::rgb(0x0D, 0x0D, 0x0C);
            let rail = ColorRgba::rgb(0x14, 0x14, 0x12);
            let alabaster = ColorRgba::rgb(0xF4, 0xF2, 0xEC);
            let accent = Tone {
                solid: ColorRgba::rgb(0xE8, 0xE4, 0xDC),
                on_solid: rail,
                subtle: ColorRgba::rgb(0x24, 0x23, 0x1F),
                border: ColorRgba::rgb(0x8F, 0x8B, 0x82),
                text: ColorRgba::rgb(0xE8, 0xE4, 0xDC),
            };
            let success = Tone {
                solid: ColorRgba::rgb(0x68, 0xB8, 0x99),
                on_solid: void,
                subtle: ColorRgba::rgb(0x14, 0x22, 0x1C),
                border: ColorRgba::rgb(0x5A, 0xA5, 0x88),
                text: ColorRgba::rgb(0x86, 0xCE, 0xB2),
            };
            let warning = Tone {
                solid: ColorRgba::rgb(0xD9, 0x9B, 0x38),
                on_solid: void,
                subtle: ColorRgba::rgb(0x24, 0x1E, 0x13),
                border: ColorRgba::rgb(0xB8, 0x86, 0x35),
                text: ColorRgba::rgb(0xE5, 0xB8, 0x69),
            };
            let danger = Tone {
                solid: ColorRgba::rgb(0xEC, 0x9B, 0xA5),
                on_solid: void,
                subtle: ColorRgba::rgb(0x24, 0x15, 0x17),
                border: ColorRgba::rgb(0xC4, 0x6C, 0x76),
                text: ColorRgba::rgb(0xF0, 0xA6, 0xAF),
            };
            let info = Tone {
                solid: ColorRgba::rgb(0x8A, 0xB0, 0xCE),
                on_solid: void,
                subtle: ColorRgba::rgb(0x15, 0x1D, 0x24),
                border: ColorRgba::rgb(0x70, 0x96, 0xB5),
                text: ColorRgba::rgb(0xA5, 0xC7, 0xE3),
            };
            (
                Surface {
                    canvas: void,
                    base: rail,
                    raised: ColorRgba::rgb(0x1A, 0x1A, 0x17),
                    overlay: ColorRgba::rgb(0x21, 0x20, 0x1C),
                    sunken: void,
                    subtle: ColorRgba::rgb(0x1A, 0x1A, 0x17),
                },
                Text {
                    primary: alabaster,
                    secondary: ColorRgba::rgb(0xD2, 0xCD, 0xC2),
                    tertiary: ColorRgba::rgb(0xB8, 0xB3, 0xA8),
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0x27, 0x26, 0x23),
                    default: ColorRgba::rgb(0x33, 0x31, 0x2D),
                    strong: ColorRgba::rgb(0x7A, 0x76, 0x6E),
                    focus: ColorRgba::rgb(0xD9, 0xA0, 0x43),
                },
                StateLayer {
                    hover: with_alpha(alabaster, 0x0E),
                    active: with_alpha(alabaster, 0x17),
                    selected: with_alpha(accent.solid, 0x24),
                },
                Status { accent, success, warning, danger, info },
                ColorRgba::rgba(0, 0, 0, 0xB3),
            )
        }
        Polarity::HighContrastLight => {
            let ink = ColorRgba::BLACK;
            let paper = ColorRgba::WHITE;
            let accent = Tone {
                solid: ink,
                on_solid: paper,
                subtle: ColorRgba::rgb(0xEB, 0xE7, 0xDF),
                border: ColorRgba::rgb(0x45, 0x42, 0x3C),
                text: ink,
            };
            let success = Tone {
                solid: ColorRgba::rgb(0x11, 0x44, 0x33),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xE6, 0xF1, 0xEC),
                border: ColorRgba::rgb(0x19, 0x57, 0x42),
                text: ColorRgba::rgb(0x11, 0x44, 0x33),
            };
            let warning = Tone {
                solid: ColorRgba::rgb(0x5E, 0x3A, 0x08),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xF5, 0xEC, 0xDB),
                border: ColorRgba::rgb(0x6E, 0x45, 0x0B),
                text: ColorRgba::rgb(0x5E, 0x3A, 0x08),
            };
            let danger = Tone {
                solid: ColorRgba::rgb(0x6E, 0x18, 0x24),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xF6, 0xE8, 0xEA),
                border: ColorRgba::rgb(0x7E, 0x1F, 0x2D),
                text: ColorRgba::rgb(0x6E, 0x18, 0x24),
            };
            let info = Tone {
                solid: ColorRgba::rgb(0x26, 0x38, 0x47),
                on_solid: paper,
                subtle: ColorRgba::rgb(0xE8, 0xEE, 0xF3),
                border: ColorRgba::rgb(0x31, 0x47, 0x59),
                text: ColorRgba::rgb(0x26, 0x38, 0x47),
            };
            (
                Surface {
                    canvas: ColorRgba::rgb(0xF7, 0xF5, 0xF0),
                    base: paper,
                    raised: paper,
                    overlay: paper,
                    sunken: ColorRgba::rgb(0xF0, 0xED, 0xE6),
                    subtle: ColorRgba::rgb(0xF0, 0xED, 0xE6),
                },
                Text {
                    primary: ink,
                    secondary: ColorRgba::rgb(0x26, 0x24, 0x21),
                    tertiary: ColorRgba::rgb(0x47, 0x44, 0x3E),
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0x5E, 0x5A, 0x52),
                    default: ColorRgba::rgb(0x47, 0x44, 0x3E),
                    strong: ColorRgba::rgb(0x26, 0x24, 0x21),
                    focus: ColorRgba::rgb(0x1F, 0x1D, 0x1A),
                },
                StateLayer {
                    hover: with_alpha(ink, 0x12),
                    active: with_alpha(ink, 0x20),
                    selected: with_alpha(ink, 0x22),
                },
                Status { accent, success, warning, danger, info },
                with_alpha(ink, 0x73),
            )
        }
        Polarity::HighContrastDark => {
            let void = ColorRgba::BLACK;
            let alabaster = ColorRgba::WHITE;
            let accent = Tone {
                solid: ColorRgba::rgb(0xF4, 0xF2, 0xEC),
                on_solid: void,
                subtle: ColorRgba::rgb(0x24, 0x23, 0x1E),
                border: ColorRgba::rgb(0xC2, 0xBD, 0xB2),
                text: alabaster,
            };
            let success = Tone {
                solid: ColorRgba::rgb(0x88, 0xD8, 0xB8),
                on_solid: void,
                subtle: ColorRgba::rgb(0x10, 0x24, 0x1C),
                border: ColorRgba::rgb(0x7E, 0xCC, 0xAE),
                text: ColorRgba::rgb(0xA4, 0xEA, 0xCF),
            };
            let warning = Tone {
                solid: ColorRgba::rgb(0xF0, 0xBC, 0x5E),
                on_solid: void,
                subtle: ColorRgba::rgb(0x26, 0x1D, 0x0E),
                border: ColorRgba::rgb(0xE6, 0xB2, 0x56),
                text: ColorRgba::rgb(0xFA, 0xD1, 0x82),
            };
            let danger = Tone {
                solid: ColorRgba::rgb(0xFF, 0xB6, 0xBF),
                on_solid: void,
                subtle: ColorRgba::rgb(0x28, 0x11, 0x15),
                border: ColorRgba::rgb(0xEB, 0x94, 0x9F),
                text: ColorRgba::rgb(0xFF, 0xC2, 0xCA),
            };
            let info = Tone {
                solid: ColorRgba::rgb(0xA4, 0xCC, 0xEC),
                on_solid: void,
                subtle: ColorRgba::rgb(0x11, 0x1E, 0x28),
                border: ColorRgba::rgb(0x9A, 0xC2, 0xE2),
                text: ColorRgba::rgb(0xBE, 0xE0, 0xFA),
            };
            (
                Surface {
                    canvas: void,
                    base: ColorRgba::rgb(0x10, 0x10, 0x0E),
                    raised: ColorRgba::rgb(0x17, 0x17, 0x14),
                    overlay: ColorRgba::rgb(0x1E, 0x1D, 0x1A),
                    sunken: void,
                    subtle: ColorRgba::rgb(0x17, 0x17, 0x14),
                },
                Text {
                    primary: alabaster,
                    secondary: ColorRgba::rgb(0xE8, 0xE4, 0xDA),
                    tertiary: ColorRgba::rgb(0xD4, 0xCF, 0xC4),
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0xA6, 0xA1, 0x97),
                    default: ColorRgba::rgb(0xC6, 0xC1, 0xB6),
                    strong: ColorRgba::rgb(0xE4, 0xE0, 0xD6),
                    focus: ColorRgba::rgb(0xF0, 0xBC, 0x5E),
                },
                StateLayer {
                    hover: with_alpha(alabaster, 0x18),
                    active: with_alpha(alabaster, 0x24),
                    selected: with_alpha(accent.solid, 0x26),
                },
                Status { accent, success, warning, danger, info },
                ColorRgba::rgba(0, 0, 0, 0xB3),
            )
        }
    };
    let syntax = Syntax {
        plain: text.primary,
        keyword: syntax_hue(polarity, 302.0),
        type_name: syntax_hue(polarity, 222.0),
        string: syntax_hue(polarity, 145.0),
        comment: text.tertiary,
        number: syntax_hue(polarity, 50.0),
        function: syntax_hue(polarity, 258.0),
        macro_name: syntax_hue(polarity, 350.0),
        attribute: syntax_hue(polarity, 85.0),
        punctuation: text.secondary,
        diff_add: status.success.text,
        diff_del: status.danger.text,
    };
    #[cfg(feature = "charts")]
    let charts = ChartPalette {
        bg: to_rgba(surface.base),
        surface: to_rgba(surface.raised),
        grid: to_rgba(border.default),
        axis: to_rgba(border.strong),
        text: to_rgba(text.primary),
        text_muted: to_rgba(text.secondary),
        focus: to_rgba(border.focus),
        threshold: to_rgba(status.warning.text),
        series: [
            to_rgba(status.info.text),
            to_rgba(status.success.text),
            to_rgba(status.warning.text),
            to_rgba(status.danger.text),
            to_rgba(syntax_hue(polarity, 295.0)),
            to_rgba(syntax_hue(polarity, 258.0)),
        ],
    };
    Theme::from_editorial_parts(
        polarity,
        surface,
        state,
        text,
        border,
        status,
        syntax,
        #[cfg(feature = "charts")]
        charts,
        scrim,
        if hc {
            Elevation::FLAT
        } else if dark {
            Elevation::DARK
        } else {
            Elevation::LIGHT
        },
        Typography::EDITORIAL,
        Spacing::for_density(UiDensity::Comfortable),
        Radius::DEFAULT,
        Motion::DEFAULT,
        UiDensity::Comfortable,
        TextScale::DEFAULT,
    )
}
