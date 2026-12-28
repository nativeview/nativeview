//! Pure theme → component color pairings. Every `(bg, fg)` a component paints comes from here so
//! `tests/theme_contrast.rs` can check each variant in every polarity, brand, and accent.
//!
//! Rule: a [`Tone`]'s `solid` is only a fill or a non-text indicator; text on it is `on_solid`,
//! and tone-colored text on a surface is `text`.

use nativeview_abi::ColorRgba;

use crate::components::actions::BadgeVariant;
#[cfg(feature = "button")]
use crate::components::actions::ButtonVariant;
#[cfg(feature = "overlays")]
use crate::components::toast::ToastVariant;
use crate::theme::{Theme, Tone, wcag_contrast, with_alpha};

/// Resolved paint of one control state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlColors {
    /// Control background fill color.
    pub bg: ColorRgba,
    /// Primary foreground ink color (label or glyph).
    pub fg: ColorRgba,
    /// Border stroke thickness in logical pixels.
    pub border_width: f32,
    /// Border stroke color.
    pub border: ColorRgba,
    /// Layout-neutral focus outline thickness in logical pixels.
    pub outline_width: f32,
    /// Focus outline stroke color.
    pub outline_color: ColorRgba,
    /// Gap between the control edge and its focus outline in logical pixels.
    pub outline_offset: f32,
}

impl ControlColors {
    const BASE: Self = Self {
        bg: ColorRgba::TRANSPARENT,
        fg: ColorRgba::TRANSPARENT,
        border_width: 0.0,
        border: ColorRgba::TRANSPARENT,
        outline_width: 0.0,
        outline_color: ColorRgba::TRANSPARENT,
        outline_offset: 0.0,
    };

    /// Filled tone: `solid` background with its paired `on_solid` ink. Where the fill alone falls
    /// below the non-text bar on any surface (e.g. light accents in Light mode), it gets the
    /// tone's `border` as its boundary.
    pub const fn solid(theme: &Theme, tone: Tone) -> Self {
        let s = theme.surface;
        let min = theme.non_text_min();
        let stands_out = wcag_contrast(tone.solid, s.canvas) >= min
            && wcag_contrast(tone.solid, s.base) >= min
            && wcag_contrast(tone.solid, s.raised) >= min
            && wcag_contrast(tone.solid, s.overlay) >= min;
        let border = if stands_out { tone.solid } else { tone.border };
        Self {
            bg: tone.solid,
            fg: tone.on_solid,
            border_width: 1.0,
            border,
            ..Self::BASE
        }
    }

    /// Filled state indicator (checked box, on switch, selected day): `solid` fill with its
    /// `on_solid` ink, outlined in the tone's `text` so the state clears the non-text bar against
    /// any surface even where `solid` alone does not.
    pub const fn indicator(tone: Tone) -> Self {
        Self {
            bg: tone.solid,
            fg: tone.on_solid,
            border_width: 1.0,
            border: tone.text,
            ..Self::BASE
        }
    }

    /// Applies a layout-neutral focus outline without changing `border_width`
    /// (`[INV:ui-focus-ring-outline]`).
    const fn focused(self, theme: &Theme) -> Self {
        Self {
            outline_width: 2.0,
            outline_color: theme.border.focus,
            outline_offset: 2.0,
            ..self
        }
    }
}

/// [`crate::Button`] / [`crate::IconButton`] paint.
#[cfg(feature = "button")]
pub const fn button_colors(
    theme: &Theme,
    variant: ButtonVariant,
    focused: bool,
    disabled: bool,
) -> ControlColors {
    let hc = theme.is_high_contrast();
    let filled_width = if hc { 2.0 } else { 1.0 };
    let base = match variant {
        ButtonVariant::Primary => ControlColors {
            border_width: filled_width,
            ..ControlColors::solid(theme, theme.status.accent)
        },
        ButtonVariant::Destructive => ControlColors {
            border_width: filled_width,
            ..ControlColors::solid(theme, theme.status.danger)
        },
        ButtonVariant::Secondary => ControlColors {
            bg: theme.surface.subtle,
            fg: theme.text.primary,
            border_width: 1.0,
            border: theme.border.default,
            ..ControlColors::BASE
        },
        ButtonVariant::Ghost => ControlColors {
            bg: ColorRgba::TRANSPARENT,
            fg: theme.text.primary,
            border_width: 1.0,
            border: ColorRgba::TRANSPARENT,
            ..ControlColors::BASE
        },
        ButtonVariant::Outline => ControlColors {
            bg: theme.surface.base,
            fg: theme.text.primary,
            border_width: if hc { 2.0 } else { 1.0 },
            border: theme.border.default,
            ..ControlColors::BASE
        },
        ButtonVariant::Glass => ControlColors {
            bg: ColorRgba::TRANSPARENT,
            fg: theme.text.primary,
            border_width: if hc { 2.0 } else { 1.0 },
            border: theme.border.subtle,
            ..ControlColors::BASE
        },
    };
    if focused && !disabled {
        base.focused(theme)
    } else {
        base
    }
}

/// [`crate::Badge`] paint.
pub const fn badge_colors(theme: &Theme, variant: BadgeVariant) -> ControlColors {
    match variant {
        BadgeVariant::Neutral | BadgeVariant::Hairline => ControlColors {
            bg: theme.surface.subtle,
            fg: theme.text.secondary,
            border_width: 1.0,
            border: theme.border.default,
            ..ControlColors::BASE
        },
        BadgeVariant::Accent => ControlColors::solid(theme, theme.status.accent),
        BadgeVariant::Success => ControlColors::solid(theme, theme.status.success),
        BadgeVariant::Warning => ControlColors::solid(theme, theme.status.warning),
        BadgeVariant::Danger => ControlColors::solid(theme, theme.status.danger),
        BadgeVariant::Glass => ControlColors {
            bg: with_alpha(
                theme.surface.overlay,
                if theme.is_high_contrast() {
                    255
                } else if theme.is_dark() {
                    166
                } else {
                    196
                },
            ),
            fg: theme.text.primary,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border: if theme.is_high_contrast() {
                theme.border.default
            } else {
                theme.border.subtle
            },
            ..ControlColors::BASE
        },
    }
}

/// Whisper-quiet hairline [`crate::Badge`] paint (`subtle = true`): ultra-subtle surface tint,
/// hairline border, and readable semantic ink text.
pub const fn badge_subtle_colors(theme: &Theme, variant: BadgeVariant) -> ControlColors {
    match variant {
        BadgeVariant::Neutral | BadgeVariant::Hairline => ControlColors {
            bg: theme.surface.subtle,
            fg: theme.text.secondary,
            border_width: 1.0,
            border: theme.border.default,
            ..ControlColors::BASE
        },
        BadgeVariant::Accent => ControlColors {
            bg: theme.status.accent.subtle,
            fg: theme.status.accent.text,
            border_width: 1.0,
            border: theme.border.default,
            ..ControlColors::BASE
        },
        BadgeVariant::Success => ControlColors {
            bg: theme.status.success.subtle,
            fg: theme.status.success.text,
            border_width: 1.0,
            border: theme.border.default,
            ..ControlColors::BASE
        },
        BadgeVariant::Warning => ControlColors {
            bg: theme.status.warning.subtle,
            fg: theme.status.warning.text,
            border_width: 1.0,
            border: theme.border.default,
            ..ControlColors::BASE
        },
        BadgeVariant::Danger => ControlColors {
            bg: theme.status.danger.subtle,
            fg: theme.status.danger.text,
            border_width: 1.0,
            border: theme.border.default,
            ..ControlColors::BASE
        },
        BadgeVariant::Glass => ControlColors {
            bg: with_alpha(
                theme.surface.overlay,
                if theme.is_high_contrast() {
                    255
                } else if theme.is_dark() {
                    115
                } else {
                    140
                },
            ),
            fg: theme.text.primary,
            border_width: 1.0,
            border: if theme.is_high_contrast() {
                theme.border.default
            } else {
                theme.border.subtle
            },
            ..ControlColors::BASE
        },
    }
}

/// `TabTrigger` paint (selected tabs sit on `surface.base`).
pub const fn tab_colors(theme: &Theme, selected: bool, focused: bool) -> ControlColors {
    let base = if selected {
        ControlColors {
            bg: theme.surface.base,
            fg: theme.status.accent.text,
            border_width: 1.0,
            border: accent_indicator(theme),
            ..ControlColors::BASE
        }
    } else {
        ControlColors {
            bg: ColorRgba::TRANSPARENT,
            fg: if focused {
                theme.text.primary
            } else {
                theme.text.secondary
            },
            // Same width as the selected tab: selection never shifts layout, and Forced Colors
            // paints this reserved transparent border with `ButtonBorder`.
            border_width: 1.0,
            border: ColorRgba::TRANSPARENT,
            ..ControlColors::BASE
        }
    };
    if focused { base.focused(theme) } else { base }
}

/// `Checkbox` box paint; `fg` is the check-mark ink.
pub const fn checkbox_colors(theme: &Theme, active: bool, focused: bool) -> ControlColors {
    // One width for checked and unchecked: checking never shifts the label.
    let border_width = if theme.is_high_contrast() { 2.0 } else { 1.0 };
    let base = if active {
        ControlColors {
            border_width,
            ..ControlColors::indicator(theme.status.accent)
        }
    } else {
        ControlColors {
            bg: theme.surface.base,
            fg: theme.text.primary,
            border_width,
            border: theme.border.strong,
            ..ControlColors::BASE
        }
    };
    if focused { base.focused(theme) } else { base }
}

/// `Switch` track paint and thumb color.
pub const fn switch_colors(
    theme: &Theme,
    checked: bool,
    focused: bool,
) -> (ControlColors, ColorRgba) {
    let (track, thumb) = if checked {
        (
            ControlColors::indicator(theme.status.accent),
            theme.status.accent.on_solid,
        )
    } else {
        let off = ControlColors {
            bg: theme.border.strong,
            fg: theme.text.primary,
            border_width: 1.0,
            border: theme.border.strong,
            ..ControlColors::BASE
        };
        (off, theme.surface.base)
    };
    (if focused { track.focused(theme) } else { track }, thumb)
}

/// Calendar day paint: selected / range endpoints are filled indicators, in-range days a subtle
/// band, today a ring.
pub const fn calendar_day_colors(
    theme: &Theme,
    endpoint: bool,
    in_range: bool,
    today: bool,
    focused: bool,
    muted: bool,
) -> ControlColors {
    let base = if endpoint {
        ControlColors::indicator(theme.status.accent)
    } else {
        ControlColors {
            bg: if in_range {
                theme.surface.subtle
            } else {
                ColorRgba::TRANSPARENT
            },
            fg: if muted {
                theme.text.tertiary
            } else {
                theme.text.primary
            },
            border_width: 1.0,
            border: if today {
                accent_indicator(theme)
            } else {
                ColorRgba::TRANSPARENT
            },
            ..ControlColors::BASE
        }
    };
    if focused { base.focused(theme) } else { base }
}

/// [`crate::ToastViewport`] severity tone. The toast's status edge paints the tone's `text`
/// color, which also clears the 3:1 non-text bar on `surface.overlay`.
#[cfg(feature = "overlays")]
pub const fn toast_tone(theme: &Theme, variant: ToastVariant) -> Tone {
    match variant {
        ToastVariant::Info | ToastVariant::Loading => theme.status.info,
        ToastVariant::Success => theme.status.success,
        ToastVariant::Warning => theme.status.warning,
        ToastVariant::Danger => theme.status.danger,
    }
}

/// Non-text accent indicator on a surface (today ring, active rail): the tone's `text` color,
/// since `solid` can fall below 3:1 against light or dark surfaces.
pub const fn accent_indicator(theme: &Theme) -> ColorRgba {
    theme.status.accent.text
}

/// Invalid-field boundary on a surface (non-text, same reasoning as [`accent_indicator`]).
pub const fn error_indicator(theme: &Theme) -> ColorRgba {
    theme.status.danger.text
}

/// Error/validation message text (on any surface).
pub const fn error_text(theme: &Theme) -> ColorRgba {
    theme.status.danger.text
}

/// Selected-option / active-item text inside lists and menus.
pub const fn selected_text(theme: &Theme) -> ColorRgba {
    theme.status.accent.text
}

/// `RadioGroup` option outer ring paint and inner dot color (`ColorRgba::TRANSPARENT` when off).
pub const fn radio_colors(theme: &Theme, selected: bool) -> (ControlColors, ColorRgba) {
    if selected {
        let accent = accent_indicator(theme);
        (
            ControlColors {
                bg: theme.surface.base,
                fg: accent,
                border_width: 2.0,
                border: accent,
                ..ControlColors::BASE
            },
            accent,
        )
    } else {
        (
            ControlColors {
                bg: theme.surface.base,
                fg: theme.text.primary,
                border_width: if theme.is_high_contrast() { 2.0 } else { 1.5 },
                border: theme.border.strong,
                ..ControlColors::BASE
            },
            ColorRgba::TRANSPARENT,
        )
    }
}

/// [`crate::Slider`] / [`crate::RangeSlider`] `(track, thumb, active_fill)` colors.
pub const fn slider_colors(theme: &Theme) -> (ControlColors, ControlColors, ColorRgba) {
    let accent = accent_indicator(theme);
    let track = ControlColors {
        bg: theme.surface.subtle,
        fg: theme.text.primary,
        border_width: 1.0,
        border: theme.border.strong,
        ..ControlColors::BASE
    };
    let thumb = ControlColors {
        bg: theme.surface.base,
        fg: accent,
        border_width: 2.0,
        border: accent,
        ..ControlColors::BASE
    };
    (track, thumb, accent)
}

/// `Select` trigger paint.
pub const fn select_colors(theme: &Theme, open: bool, has_error: bool) -> ControlColors {
    // Error / open change only the color ([INV:ui-state-invariant-border-width]).
    let border_width = if theme.is_high_contrast() { 2.0 } else { 1.0 };
    let border = if has_error {
        error_indicator(theme)
    } else if open {
        theme.border.focus
    } else {
        theme.border.strong
    };
    ControlColors {
        bg: theme.surface.base,
        fg: theme.text.primary,
        border_width,
        border,
        ..ControlColors::BASE
    }
}
