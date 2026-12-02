//! Accessible form controls: [`Input`], [`Checkbox`], and [`Switch`].

use dioxus_core::EventHandler;
use dioxus_core_macro::Props;
use nve_abi::{ColorRgba, FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;

use crate::components::form_view::CheckedFormField;
use crate::components::interactive::{use_instance_id, with_input_states, with_pressable_states};
use crate::components::roles::{checkbox_colors, error_indicator, error_text, switch_colors};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Tri-state value for [`Checkbox`], eliminating invalid `(checked: true, indeterminate: true)`
/// combinations and ensuring `Indeterminate` always toggles to `Checked` (`true`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckboxState {
    #[default]
    Unchecked,
    Checked,
    Indeterminate,
}

impl CheckboxState {
    #[inline]
    pub const fn is_checked(self) -> bool {
        matches!(self, Self::Checked)
    }

    #[inline]
    pub const fn is_indeterminate(self) -> bool {
        matches!(self, Self::Indeterminate)
    }

    #[inline]
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::Unchecked => "false",
            Self::Checked => "true",
            Self::Indeterminate => "mixed",
        }
    }

    /// Canonical next boolean state on user toggle: `Indeterminate` and `Unchecked` advance to
    /// `true` (`Checked`); `Checked` advances to `false` (`Unchecked`).
    #[inline]
    pub const fn toggled_bool(self) -> bool {
        !matches!(self, Self::Checked)
    }

    /// Canonical next [`CheckboxState`] on user activation.
    #[inline]
    pub const fn toggled(self) -> Self {
        if self.toggled_bool() {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

impl From<bool> for CheckboxState {
    #[inline]
    fn from(v: bool) -> Self {
        if v {
            Self::Checked
        } else {
            Self::Unchecked
        }
    }
}

/// Accessible text input with optional label, helper/error text (`aria-describedby`),
/// `secure`, `multiline`, `read_only`, `disabled`, and explicit focus/error ring styling.
#[component]
pub fn Input(
    #[props(default)] value: String,
    #[props(default)] name: Option<String>,
    #[props(default)] input_type: Option<String>,
    #[props(default)] required: bool,
    #[props(default)] on_change: Option<EventHandler<String>>,
    #[props(default)] on_submit: Option<EventHandler<String>>,
    #[props(default)] on_blur: Option<EventHandler<()>>,
    #[props(default)] label: Option<String>,
    #[props(default)] placeholder: Option<String>,
    #[props(default)] helper_text: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] secure: bool,
    #[props(default)] multiline: bool,
    #[props(default)] read_only: bool,
    #[props(default)] disabled: bool,
    #[props(default)] autocomplete: Option<AutofillHint>,
    #[props(default)] input_mode: Option<InputMode>,
    #[props(default)] max_length: Option<u16>,
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] accessibility_role: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();

    let base_id = use_instance_id(
        "nve-input",
        id.as_deref()
            .filter(|s| !s.is_empty())
            .or(test_id.as_deref()),
    );
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));
    let described_by = if error.is_some() {
        Some(format!("{base_id}-error"))
    } else if helper_text.is_some() {
        Some(format!("{base_id}-helper"))
    } else {
        None
    };

    let has_error = error.is_some();
    // Error changes only the color: a wider error border would shift the field by the delta.
    let border_width = if theme.is_high_contrast() { 2.0 } else { 1.0 };
    let border_color = if has_error { error_indicator(&theme) } else { theme.border.strong };
    let field_bg = if disabled || read_only {
        theme.surface.subtle
    } else {
        theme.surface.base
    };

    let wrapper_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .width_pct(100.0)
        .min_width_px(0.0)
        .merge_opt(nve_style.as_ref());

    let input_min_h = theme.scaled_control_px(if multiline { 88.0 } else { 38.0 });
    let input_style = apply_tooltip_disabled_pointer_events(
        with_input_states(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(input_min_h)
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .line_height_ratio(theme.typography.body.line_height)
                .surface(TypedSurfaceStyle {
                    background: field_bg,
                    border_width,
                    border_color,
                    border_radius: theme.radius.md,
                    opacity: if disabled { 0.55 } else { 1.0 },
                    box_shadow: None,
                })
                .text_style(TypedTextStyle {
                    color: theme.text.primary,
                    font_size: theme.typography.body.size,
                    font_weight: 400,
                    text_align: TextAlign::Left,
                    opacity: if disabled { 0.55 } else { 1.0 },
                }),
            &theme,
            field_bg,
            has_error,
            disabled,
        ),
        disabled,
        tip_ctx,
    );
    let merged_described_by = merge_aria_describedby(described_by.clone(), tip_ctx);

    let label_style = TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.ui.size,
            font_weight: 600,
            text_align: TextAlign::Left,
            opacity: if disabled { 0.6 } else { 1.0 },
        });

    let desc_style = TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.caption.line_height)
        .text_style(TypedTextStyle {
            color: if has_error {
                error_text(&theme)
            } else {
                theme.text.tertiary
            },
            font_size: theme.typography.caption.size,
            font_weight: if has_error { 500 } else { 400 },
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let tab_index = if disabled { -1 } else { 0 };
    let a11y_label = accessibility_label.or_else(|| label.clone());
    let a11y_role = accessibility_role.unwrap_or_else(|| "textbox".to_string());

    rsx! {
        view {
            nve_style: wrapper_style,
            if let Some(ref lbl) = label {
                text {
                    id: label_id.clone(),
                    test_id: label_id.clone(),
                    nve_style: label_style,
                    "{lbl}"
                }
            }
            textinput {
                id: id,
                test_id: test_id,
                nve_table: super::html_tables::html_form_control_name(name),
                input_type: input_type,
                required: required,
                value: "{value}",
                placeholder: placeholder,
                multiline: multiline,
                secure_text_entry: secure,
                read_only: read_only,
                disabled: disabled,
                autocomplete: autocomplete.map(AutofillHint::whatwg_token),
                input_mode: input_mode.map(InputMode::whatwg_token),
                maxlength: max_length.map(i64::from),
                tab_index: tab_index,
                accessibility_role: "{a11y_role}",
                accessibility_label: a11y_label,
                aria_labelledby: label_id,
                aria_describedby: merged_described_by,
                aria_invalid: if has_error { Some("true") } else { None },
                nve_style: input_style,
                onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                onblur: move |_| {
                    TooltipTriggerContext::notify_blur(tip_ctx);
                    if let Some(handler) = on_blur {
                        handler.call(());
                    }
                },
                onchange: move |ev: TextEvent| {
                    if !disabled && !read_only && let Some(handler) = on_change {
                        handler.call(ev.data().value.clone());
                    }
                },
                onsubmit: move |ev: SubmitEvent| {
                    if !disabled && !read_only && let Some(handler) = on_submit {
                        handler.call(ev.data().value.clone());
                    }
                },
            }
            if let Some(ref err_msg) = error {
                text {
                    id: described_by.clone(),
                    test_id: described_by.clone(),
                    accessibility_role: "alert",
                    aria_live: "assertive",
                    nve_style: desc_style,
                    "{err_msg}"
                }
            } else if let Some(ref help_msg) = helper_text {
                text {
                    id: described_by.clone(),
                    test_id: described_by.clone(),
                    nve_style: desc_style,
                    "{help_msg}"
                }
            }
        }
    }
}

/// Accessible tri-state checkbox (`CheckboxState`, `aria-checked="true"|"false"|"mixed"`,
/// `Space` toggle, draft-safe `FormHiddenField`, and `TooltipTriggerContext` integration).
#[component]
pub fn Checkbox(
    #[props(default, into)] checked: CheckboxState,
    #[props(default)] disabled: bool,
    #[props(default)] label: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default)] value: Option<String>,
    #[props(default)] on_change: Option<EventHandler<bool>>,
    #[props(default)] id: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();

    let aria_checked = checked.as_aria_str();
    let active_fill = !matches!(checked, CheckboxState::Unchecked);

    let row_style = apply_tooltip_disabled_pointer_events(
        with_pressable_states(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(28.0))
                .gap(theme.spacing.sm)
                .padding_xy(theme.spacing.xs, 2.0)
                .surface(TypedSurfaceStyle {
                    background: ColorRgba::TRANSPARENT,
                    border_width: 0.0,
                    border_color: ColorRgba::TRANSPARENT,
                    border_radius: theme.radius.sm,
                    opacity: if disabled { 0.5 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            ColorRgba::TRANSPARENT,
            disabled,
        )
        .merge_opt(nve_style.as_ref()),
        disabled,
        tip_ctx,
    );

    let boxc = checkbox_colors(&theme, active_fill, false);
    let box_dim = theme
        .scaled_control_px(20.0)
        .max(theme.typography.ui.line_height_px().ceil());

    let box_style = TypedStyle::new()
        .min_width_px(box_dim)
        .min_height_px(box_dim)
        .flex_shrink(0.0)
        .justify_content(FlexJustify::Center)
        .align_items(FlexAlign::Center)
        .surface(TypedSurfaceStyle {
            background: boxc.bg,
            border_width: boxc.border_width,
            border_color: boxc.border,
            border_radius: theme.radius.sm,
            opacity: 1.0,
            box_shadow: None,
        });

    let mark_style = TypedStyle::new()
        .line_height_ratio(1.0)
        .text_style(TypedTextStyle {
            color: boxc.fg,
            font_size: theme.typography.ui.size,
            font_weight: 700,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

    let lbl_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.body.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    // Check / minus marks (U+2713, U+2212), not ASCII letters: every host's system UI font covers them.
    let glyph = match checked {
        CheckboxState::Indeterminate => "\u{2212}",
        CheckboxState::Checked => "\u{2713}",
        CheckboxState::Unchecked => "",
    };
    let tab_index = if disabled { -1 } else { 0 };
    let a11y_label = accessibility_label.or_else(|| label.clone());
    let merged_desc = merge_aria_describedby(aria_describedby, tip_ctx);

    rsx! {
        pressable {
            id: id,
            test_id: test_id,
            accessibility_role: "checkbox",
            accessibility_label: a11y_label,
            aria_checked: "{aria_checked}",
            aria_describedby: merged_desc,
            disabled: disabled,
            tab_index: tab_index,
            nve_style: row_style,
            onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
            onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
            onpress: move |_| {
                if !disabled && let Some(handler) = on_change {
                    handler.call(checked.toggled_bool());
                }
            },
            onkeydown: move |ev: KeyEvent| {
                let data = ev.data();
                let key = data.key.as_str();
                if !disabled
                    && !data.is_composing
                    && !data.meta
                    && !data.ctrl
                    && !data.alt
                    && matches!(key, " " | "Space")
                    && let Some(handler) = on_change
                {
                    ev.stop_propagation();
                    handler.call(checked.toggled_bool());
                }
            },
            view {
                nve_style: box_style,
                text {
                    nve_style: mark_style,
                    "{glyph}"
                }
            }
            if let Some(ref lbl) = label {
                text {
                    nve_style: lbl_style,
                    "{lbl}"
                }
            }
            // Like HTML, a mixed checkbox submits as unchecked (indeterminate is presentation).
            if let Some(field_name) = name {
                CheckedFormField { name: field_name, checked: checked.is_checked(), value, on_change }
            }
        }
    }
}

/// Accessible toggle switch (`accessibilityRole="switch"`, `aria-checked`, `Space`/`Enter` toggle)
/// emitting the standalone `nve.toggle` table alongside fallback track/thumb children.
#[component]
pub fn Switch(
    #[props(default)] checked: bool,
    #[props(default)] disabled: bool,
    #[props(default)] label: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default)] on_change: Option<EventHandler<bool>>,
    #[props(default)] action: Option<ToggleAction>,
    #[props(default)] tint: Option<ColorRgba>,
    #[props(default)] id: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();

    let aria_checked = if checked { "true" } else { "false" };

    let row_style = apply_tooltip_disabled_pointer_events(
        with_pressable_states(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(28.0))
                .gap(theme.spacing.sm)
                .padding_xy(theme.spacing.xs, 2.0)
                .surface(TypedSurfaceStyle {
                    background: ColorRgba::TRANSPARENT,
                    border_width: 0.0,
                    border_color: ColorRgba::TRANSPARENT,
                    border_radius: theme.radius.sm,
                    opacity: if disabled { 0.5 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            ColorRgba::TRANSPARENT,
            disabled,
        )
        .merge_opt(nve_style.as_ref()),
        disabled,
        tip_ctx,
    );

    let (track, thumb) = switch_colors(&theme, checked, false);
    let track_w = theme.scaled_control_px(44.0);
    let track_h = theme.scaled_control_px(24.0);
    let track_pad = theme.scaled_control_px(3.0);
    let thumb_dim = (track_h - track_pad * 2.0).max(12.0);

    let track_style = TypedStyle::new()
        .width_px(track_w)
        .min_height_px(track_h)
        .padding(track_pad)
        .flex_shrink(0.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(if checked {
            FlexJustify::FlexEnd
        } else {
            FlexJustify::FlexStart
        })
        .surface(TypedSurfaceStyle {
            background: track.bg,
            border_width: track.border_width,
            border_color: track.border,
            border_radius: theme.radius.full,
            opacity: 1.0,
            box_shadow: None,
        });

    let thumb_style = TypedStyle::new()
        .width_px(thumb_dim)
        .min_height_px(thumb_dim)
        .surface(TypedSurfaceStyle {
            background: thumb,
            border_width: 2.0,
            border_color: thumb,
            border_radius: theme.radius.full,
            opacity: 1.0,
            box_shadow: None,
        });

    let lbl_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.body.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let tab_index = if disabled { -1 } else { 0 };
    let a11y_label = accessibility_label.or_else(|| label.clone());
    let merged_desc = merge_aria_describedby(aria_describedby, tip_ctx);
    let toggle_table = table_attr::<nve_toggle::Toggle, _>(
        nve_toggle::ToggleRow {
            checked,
            disabled,
            label: label.clone().unwrap_or_default(),
            tint: tint.map(nve_store::Rgba::from),
        },
        nve_toggle::ToggleRow::write,
    );
    let action_table = action.as_ref().map(|a| a.table_attr.clone());
    let merged_table = TableAttr::chain_opt(
        TableAttr::chain_opt(Some(toggle_table), action_table),
        nve_table,
    );
    let has_toggle_handler =
        on_change.is_some() || action.as_ref().is_some_and(|a| a.invoke.is_some());

    let switch_children = rsx! {
        view {
            nve_style: track_style,
            view { nve_style: thumb_style }
        }
        if let Some(ref lbl) = label {
            text { nve_style: lbl_style, "{lbl}" }
        }
        // Last, like `Checkbox`: the visual track stays the first child on every host.
        if let Some(field_name) = name {
            CheckedFormField { name: field_name, checked, on_change }
        }
    };

    if !has_toggle_handler {
        return rsx! {
            pressable {
                id: id, test_id: test_id, nve_table: merged_table,
                accessibility_role: "switch", accessibility_label: a11y_label,
                aria_checked: "{aria_checked}", aria_describedby: merged_desc,
                disabled: disabled, tab_index: tab_index, nve_style: row_style,
                onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                {switch_children}
            }
        };
    }

    let action_click = action.clone();
    let action_key = action;

    rsx! {
        pressable {
            id: id, test_id: test_id, nve_table: merged_table,
            accessibility_role: "switch", accessibility_label: a11y_label,
            aria_checked: "{aria_checked}", aria_describedby: merged_desc,
            disabled: disabled, tab_index: tab_index, nve_style: row_style,
            onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
            onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
            onpress: move |_| {
                if !disabled {
                    let next = !checked;
                    if let Some(handler) = on_change {
                        handler.call(next);
                    }
                    if let Some(ref act) = action_click {
                        act.call(next);
                    }
                }
            },
            onkeydown: move |ev: KeyEvent| {
                let data = ev.data();
                let key = data.key.as_str();
                if !disabled
                    && !data.is_composing
                    && !data.meta
                    && !data.ctrl
                    && !data.alt
                    && matches!(key, " " | "Space" | "Enter")
                {
                    ev.stop_propagation();
                    let next = !checked;
                    if let Some(handler) = on_change {
                        handler.call(next);
                    }
                    if let Some(ref act) = action_key {
                        act.call(next);
                    }
                }
            },
            {switch_children}
        }
    }
}
