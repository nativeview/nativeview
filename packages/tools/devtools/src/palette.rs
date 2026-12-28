//! Compact DevTools color & typography palette derived from [`nativeview_ui::Theme`].

use nativeview_abi::ColorRgba;
use nativeview_ui::Theme;

/// Semantic palette for the Elements & Styles DevTools chrome, tree tags, and box-model diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevToolsPalette {
    /// True when the active palette is dark.
    pub dark: bool,
    /// Outer DevTools surface background.
    pub bg: ColorRgba,
    /// Secondary chrome / toolbar / card background.
    pub bg_subtle: ColorRgba,
    /// Elevated interactive pill / row hover background.
    pub bg_elevated: ColorRgba,
    /// Selected tree row / active tab background.
    pub bg_selected: ColorRgba,
    /// Hairline border divider.
    pub border: ColorRgba,
    /// Primary text.
    pub text: ColorRgba,
    /// Muted secondary text.
    pub text_muted: ColorRgba,
    /// Accent highlight (selected chip, active picker, primary action).
    pub accent: ColorRgba,
    /// Accent foreground text.
    pub accent_fg: ColorRgba,
    /// Element tag syntax highlight (`<nv.visual>`, `<container>`).
    pub tag: ColorRgba,
    /// `#[component]` badge foreground.
    pub component: ColorRgba,
    /// `#[component]` badge tint background.
    pub component_bg: ColorRgba,
    /// `test_id` / attribute highlight.
    pub attr: ColorRgba,
    /// Warning / layout anomaly accent.
    pub warn: ColorRgba,
    /// Warning badge background.
    pub warn_bg: ColorRgba,
    /// Live override / edited indicator.
    pub edited: ColorRgba,
    /// Live override badge background.
    pub edited_bg: ColorRgba,
    /// Error banner foreground.
    pub error: ColorRgba,
    /// Error banner background.
    pub error_bg: ColorRgba,
    /// Box-model margin ring fill.
    pub box_margin: ColorRgba,
    /// Box-model border ring fill.
    pub box_border: ColorRgba,
    /// Box-model padding ring fill.
    pub box_padding: ColorRgba,
    /// Box-model content core fill.
    pub box_content: ColorRgba,
}

impl DevToolsPalette {
    /// Derives the DevTools palette from a [`Theme`] preset (`Theme::DARK` or `Theme::LIGHT`).
    pub const fn from_theme(theme: &Theme) -> Self {
        let dark = theme.is_dark();
        if dark {
            Self {
                dark: true,
                bg: theme.surface.canvas,
                bg_subtle: theme.surface.subtle,
                bg_elevated: theme.surface.raised,
                bg_selected: ColorRgba::rgba(56, 139, 253, 56),
                border: theme.border.subtle,
                text: theme.text.primary,
                text_muted: theme.text.secondary,
                accent: ColorRgba::rgb(37, 99, 235),
                accent_fg: ColorRgba::WHITE,
                tag: ColorRgba::rgb(125, 211, 252),
                component: ColorRgba::rgb(196, 181, 253),
                component_bg: ColorRgba::rgba(139, 92, 246, 48),
                attr: ColorRgba::rgb(252, 211, 77),
                warn: ColorRgba::rgb(251, 191, 36),
                warn_bg: ColorRgba::rgba(245, 158, 11, 44),
                edited: ColorRgba::rgb(52, 211, 153),
                edited_bg: ColorRgba::rgba(16, 185, 129, 44),
                error: ColorRgba::rgb(248, 113, 113),
                error_bg: ColorRgba::rgba(239, 68, 68, 44),
                box_margin: ColorRgba::rgba(245, 158, 11, 68),
                box_border: ColorRgba::rgba(250, 204, 21, 56),
                box_padding: ColorRgba::rgba(16, 185, 129, 68),
                box_content: ColorRgba::rgba(56, 189, 248, 76),
            }
        } else {
            Self {
                dark: false,
                bg: theme.surface.canvas,
                bg_subtle: theme.surface.subtle,
                bg_elevated: theme.surface.raised,
                bg_selected: ColorRgba::rgba(37, 99, 235, 34),
                border: theme.border.subtle,
                text: theme.text.primary,
                text_muted: theme.text.secondary,
                accent: ColorRgba::rgb(29, 78, 216),
                accent_fg: ColorRgba::WHITE,
                tag: ColorRgba::rgb(3, 105, 161),
                component: ColorRgba::rgb(109, 40, 217),
                component_bg: ColorRgba::rgba(124, 58, 237, 26),
                attr: ColorRgba::rgb(180, 83, 9),
                warn: ColorRgba::rgb(180, 83, 9),
                warn_bg: ColorRgba::rgba(245, 158, 11, 36),
                edited: ColorRgba::rgb(4, 120, 87),
                edited_bg: ColorRgba::rgba(16, 185, 129, 32),
                error: ColorRgba::rgb(185, 28, 28),
                error_bg: ColorRgba::rgba(239, 68, 68, 28),
                box_margin: ColorRgba::rgba(245, 158, 11, 76),
                box_border: ColorRgba::rgba(234, 179, 8, 68),
                box_padding: ColorRgba::rgba(16, 185, 129, 76),
                box_content: ColorRgba::rgba(14, 165, 233, 82),
            }
        }
    }

    /// Projects this chrome palette onto [`nativeview_view::devtools::kit::DtPalette`] for shared
    /// DevTools UI primitives (`dt_chip_padded`, etc.).
    #[inline]
    pub(crate) const fn to_dt_palette(self) -> nativeview_view::devtools::kit::DtPalette {
        nativeview_view::devtools::kit::DtPalette {
            dark: self.dark,
            bg: self.bg,
            bg_subtle: self.bg_subtle,
            bg_elevated: self.bg_elevated,
            bg_selected: self.bg_selected,
            border: self.border,
            text: self.text,
            text_muted: self.text_muted,
            accent: self.accent,
            accent_fg: self.accent_fg,
            success: self.edited,
            success_bg: self.edited_bg,
            warn: self.warn,
            warn_bg: self.warn_bg,
            error: self.error,
            error_bg: self.error_bg,
            tag: self.tag,
        }
    }
}
