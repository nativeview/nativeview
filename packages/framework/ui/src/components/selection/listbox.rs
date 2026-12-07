//! Shared listbox option model, keyboard index stepping, and popover styling reused by
//! [`super::select::Select`] and [`super::combobox::Combobox`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
#[cfg(feature = "overlays")]
use nativeview_tables::tables::OverlayLayer;
use nativeview_tables::tables::{Overflow, OverflowWrap, TextAlign};
#[cfg(feature = "overlays")]
use nativeview_view::ModifierList;

#[cfg(feature = "overlays")]
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::with_pressable_states;
use crate::components::roles::selected_text;
#[cfg(feature = "overlays")]
use crate::positioning::{Placement, PositionOptions};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{Layer, Theme};

/// Selectable option entry shared across [`crate::Select`] and [`crate::Combobox`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListOption {
    /// Machine-readable value submitted or reported on selection.
    pub value: String,
    /// Human-readable option label displayed in the listbox.
    pub label: String,
    /// When `true`, keyboard navigation and selection skip this option.
    pub disabled: bool,
}

impl ListOption {
    /// Creates an enabled option with `value` and display `label`.
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }

    /// Sets whether this option is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// First enabled index in `0..len`.
#[inline]
pub fn first_enabled_index(len: usize, is_disabled: impl Fn(usize) -> bool) -> Option<usize> {
    (0..len).find(|&i| !is_disabled(i))
}

/// Last enabled index in `0..len`.
#[inline]
pub fn last_enabled_index(len: usize, is_disabled: impl Fn(usize) -> bool) -> Option<usize> {
    (0..len).rev().find(|&i| !is_disabled(i))
}

/// Steps from `current` forward or backward skipping disabled indices (optionally wrapping).
pub fn step_enabled_index(
    len: usize,
    current: Option<usize>,
    forward: bool,
    wrap: bool,
    is_disabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(cur) = current.filter(|&i| i < len) else {
        return if forward {
            first_enabled_index(len, is_disabled)
        } else {
            last_enabled_index(len, is_disabled)
        };
    };
    if wrap {
        for step in 1..=len {
            let idx = if forward {
                (cur + step) % len
            } else {
                (cur + len - (step % len)) % len
            };
            if !is_disabled(idx) {
                return Some(idx);
            }
        }
        None
    } else if forward {
        ((cur + 1)..len).find(|&i| !is_disabled(i))
    } else {
        (0..cur).rev().find(|&i| !is_disabled(i))
    }
}

/// Shared anchored `[popover="auto"]` surface style for `Select` and `Combobox` listboxes.
pub fn listbox_popover_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .flex_col()
        .min_width_px(180.0)
        .max_width_pct(100.0)
        .max_height_pct(80.0)
        .overflow_y(Overflow::Auto)
        .overflow_wrap(OverflowWrap::BreakWord)
        .padding(theme.spacing.xs)
        .gap(2.0)
        .z_index(Layer::Popover.z())
        .surface(TypedSurfaceStyle {
            background: theme.surface.overlay,
            border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
            border_color: theme.border.default,
            border_radius: theme.radius.md,
            opacity: 1.0,
            box_shadow: theme.elevation.overlay,
        })
}

/// Shared option row style for `Select` and `Combobox` listboxes.
pub fn listbox_option_style(theme: &Theme, highlighted: bool, disabled: bool) -> TypedStyle {
    let opt_bg = if highlighted {
        theme.surface.subtle
    } else {
        ColorRgba::TRANSPARENT
    };
    with_pressable_states(
        TypedStyle::new()
            .flex_row()
            .flex_shrink(0.0)
            .min_width_px(0.0)
            .min_height_px(theme.scaled_control_px(34.0))
            .justify_content(FlexJustify::SpaceBetween)
            .align_items(FlexAlign::Center)
            .padding_xy(theme.spacing.md, theme.spacing.sm)
            .surface(TypedSurfaceStyle {
                background: opt_bg,
                border_width: 1.0,
                border_color: if highlighted {
                    theme.border.focus
                } else {
                    ColorRgba::TRANSPARENT
                },
                border_radius: theme.radius.sm,
                opacity: if disabled { 0.45 } else { 1.0 },
                box_shadow: None,
            }),
        theme,
        opt_bg,
        disabled,
    )
}

/// Shared option label text style for `Select` and `Combobox` listboxes.
pub fn listbox_option_text_style(
    theme: &Theme,
    selected: bool,
    highlighted: bool,
) -> TypedStyle {
    TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: if selected {
                selected_text(theme)
            } else {
                theme.text.primary
            },
            font_size: theme.typography.ui.size,
            font_weight: if selected || highlighted { 600 } else { 400 },
            text_align: TextAlign::Left,
            opacity: 1.0,
        })
}

/// Builds the anchored `OverlayLayer::Popover` + `popover="auto"` listbox modifier.
#[cfg(feature = "overlays")]
pub fn listbox_popover_mod(anchor_id: String, open: impl Fn() -> bool + 'static) -> ModifierList {
    crate::components::html_tables::html_popover_mod(move || {
        let is_open = open();
        (
            is_open,
            OverlaySpec::anchored(
                OverlayLayer::Popover,
                anchor_id.clone(),
                is_open,
                PositionOptions::new(Placement::BottomStart)
                    .with_offset(4.0)
                    .with_auto_size(true),
            ),
            Vec::new(),
        )
    })
}
