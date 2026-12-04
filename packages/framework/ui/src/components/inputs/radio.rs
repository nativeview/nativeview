//! Accessible data-driven [`RadioGroup`]: WAI-ARIA `radiogroup` / `radio` roles, roving
//! `tabIndex`, wrapping arrow navigation that skips disabled options (RTL-aware), a native radio
//! form field (omitted while nothing is selected, draft restored through `on_change`), and
//! [`TooltipTriggerContext`] integration.
//!
//! Options are passed as data (`Vec<ListOption>`, shared with `Select` / `Combobox`) rather than
//! compound `RadioItem` children: a component cannot observe its children's tree order (Dioxus
//! keyed moves re-run children in pre-move order), so any render-order roster goes stale on
//! reorder. With data the navigation order is exactly the rendered order by construction.

use dioxus_core::EventHandler;
use dioxus_core_macro::Props;
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_dioxus::prelude::*;
use nativeview_tables::LayoutDirection;

use crate::components::control_chrome::{control_desc_style, control_label_style, use_is_rtl};
use crate::components::form_view::{use_choice_form_value, HiddenInput};
use crate::components::interactive::{use_instance_id, with_pressable_states};
use crate::components::listbox::{
    first_enabled_index, last_enabled_index, step_enabled_index, ListOption,
};
use crate::components::roles::radio_colors;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Next selected index for a radio-group navigation `key` from `current` (wrapping, skipping
/// disabled; `ArrowLeft` / `ArrowRight` mirrored under RTL). `None` for non-navigation keys.
pub fn radio_nav_index(
    options: &[ListOption],
    current: Option<usize>,
    key: &str,
    is_rtl: bool,
) -> Option<usize> {
    let len = options.len();
    let disabled = |i: usize| options[i].disabled;
    let forward = match key {
        "ArrowDown" => true,
        "ArrowUp" => false,
        "ArrowRight" => !is_rtl,
        "ArrowLeft" => is_rtl,
        "Home" => return first_enabled_index(len, disabled),
        "End" => return last_enabled_index(len, disabled),
        _ => return None,
    };
    step_enabled_index(len, current, forward, true, disabled)
}

/// Index owning the roving tab stop: the checked enabled option, else the first enabled one.
pub fn radio_tab_stop(options: &[ListOption], selected: Option<&str>) -> Option<usize> {
    selected
        .and_then(|sel| options.iter().position(|o| !o.disabled && o.value == sel))
        .or_else(|| first_enabled_index(options.len(), |i| options[i].disabled))
}

/// Accessible WAI-ARIA `radiogroup`. Each option renders as `{base_id}-{value}` (test id and
/// DOM id) so labels, tests and `aria-activedescendant`-style references stay stable.
#[component]
pub fn RadioGroup(
    options: Vec<ListOption>,
    #[props(default)] value: Option<String>,
    #[props(default)] on_change: Option<EventHandler<String>>,
    #[props(default)] label: Option<String>,
    #[props(default)] helper_text: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default = Orientation::Vertical)] orientation: Orientation,
    #[props(default)] direction: Option<LayoutDirection>,
    #[props(default)] disabled: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let is_rtl = use_is_rtl(direction);
    use_choice_form_value(name.as_deref(), value.as_deref(), &options, on_change);
    let base_id = use_instance_id(
        "nv-radiogroup",
        id.as_deref().filter(|s| !s.is_empty()).or(test_id.as_deref()),
    );
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));
    let desc_id = match (&error, &helper_text) {
        (Some(_), _) => Some(format!("{base_id}-error")),
        (None, Some(_)) => Some(format!("{base_id}-helper")),
        (None, None) => None,
    };

    let items_style = match orientation {
        Orientation::Horizontal => TypedStyle::new()
            .flex_row()
            .flex_wrap(FlexWrap::Wrap)
            .align_items(FlexAlign::Center)
            .gap(theme.spacing.md),
        Orientation::Vertical => TypedStyle::new().flex_col().gap(theme.spacing.xs),
    }
    .min_width_px(0.0);
    let aria_orientation = match orientation {
        Orientation::Horizontal => "horizontal",
        Orientation::Vertical => "vertical",
    };
    let has_error = error.is_some();
    let selected_idx = value
        .as_deref()
        .and_then(|sel| options.iter().position(|o| o.value == sel));
    let tab_stop = radio_tab_stop(&options, value.as_deref());

    // One handler for the whole group: navigation always resolves against `options` order.
    let nav_options = options.clone();
    let on_nav = move |(from, key): (usize, String)| {
        if disabled {
            return;
        }
        if let Some(next) = radio_nav_index(&nav_options, Some(from), &key, is_rtl)
            && let Some(handler) = on_change
        {
            handler.call(nav_options[next].value.clone());
        }
    };
    let on_select = move |v: String| {
        if !disabled && let Some(handler) = on_change {
            handler.call(v);
        }
    };

    rsx! {
        view {
            nv_style: TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .min_width_px(0.0)
                .merge_opt(nv_style.as_ref()),
            if let Some(ref lbl) = label {
                text {
                    id: label_id.clone(),
                    test_id: label_id.clone(),
                    nv_style: control_label_style(&theme, disabled),
                    "{lbl}"
                }
            }
            if let (Some(field_name), Some(selected)) = (name, value.clone()) {
                HiddenInput { name: field_name, value: selected }
            }
            view {
                id: id.unwrap_or_else(|| base_id.clone()),
                test_id: test_id.unwrap_or_else(|| base_id.clone()),
                accessibility_role: "radiogroup",
                accessibility_label: accessibility_label.or(label),
                aria_orientation: "{aria_orientation}",
                aria_labelledby: label_id,
                aria_describedby: desc_id.clone(),
                aria_disabled: if disabled { Some("true") } else { None },
                aria_invalid: if has_error { Some("true") } else { None },
                nv_style: items_style,
                for (i, opt) in options.iter().enumerate() {
                    RadioOption {
                        key: "{opt.value}",
                        item_id: format!("{base_id}-{}", opt.value),
                        index: i,
                        option: opt.clone(),
                        checked: selected_idx == Some(i),
                        tab_stop: tab_stop == Some(i),
                        disabled: disabled || opt.disabled,
                        aria_describedby: aria_describedby.clone(),
                        on_select: on_select,
                        on_nav: on_nav.clone(),
                    }
                }
            }
            if let Some(msg) = error.as_ref().or(helper_text.as_ref()) {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    accessibility_role: if has_error { Some("alert") } else { None },
                    aria_live: if has_error { Some("assertive") } else { None },
                    nv_style: control_desc_style(&theme, has_error),
                    "{msg}"
                }
            }
        }
    }
}

#[component]
fn RadioOption(
    item_id: String,
    index: usize,
    option: ListOption,
    checked: bool,
    tab_stop: bool,
    disabled: bool,
    aria_describedby: Option<String>,
    on_select: EventHandler<String>,
    on_nav: EventHandler<(usize, String)>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();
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
        ),
        disabled,
        tip_ctx,
    );

    let (ring, dot) = radio_colors(&theme, checked);
    let ring_dim = theme.scaled_control_px(20.0);
    let dot_dim = (ring_dim * 0.45).round().max(8.0);
    let circle = |bg, border_width, border_color, dim| {
        TypedStyle::new()
            .min_width_px(dim)
            .min_height_px(dim)
            .flex_shrink(0.0)
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .surface(TypedSurfaceStyle {
                background: bg,
                border_width,
                border_color,
                border_radius: theme.radius.full,
                opacity: 1.0,
                box_shadow: None,
            })
    };
    let ring_style = circle(ring.bg, ring.border_width, ring.border, ring_dim);
    let dot_style = circle(dot, 0.0, ColorRgba::TRANSPARENT, dot_dim);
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

    let press_val = option.value.clone();
    let key_val = option.value.clone();

    rsx! {
        pressable {
            id: "{item_id}",
            test_id: "{item_id}",
            accessibility_role: "radio",
            accessibility_label: "{option.label}",
            aria_checked: if checked { "true" } else { "false" },
            aria_describedby: merge_aria_describedby(aria_describedby, tip_ctx),
            disabled: disabled,
            tab_index: if tab_stop && !disabled { 0 } else { -1 },
            nv_style: row_style,
            onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
            onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
            onpress: move |_| {
                if !disabled {
                    on_select.call(press_val.clone());
                }
            },
            onkeydown: move |ev: KeyEvent| {
                let data = ev.data();
                if disabled || data.is_composing || data.meta || data.ctrl || data.alt {
                    return;
                }
                match data.key.as_str() {
                    " " | "Space" => {
                        ev.stop_propagation();
                        on_select.call(key_val.clone());
                    }
                    k @ ("ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home" | "End") => {
                        ev.stop_propagation();
                        on_nav.call((index, k.to_owned()));
                    }
                    _ => {}
                }
            },
            view {
                nv_style: ring_style,
                if checked {
                    view { nv_style: dot_style }
                }
            }
            text { nv_style: lbl_style, "{option.label}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> Vec<ListOption> {
        vec![
            ListOption::new("a", "A").disabled(true),
            ListOption::new("b", "B"),
            ListOption::new("c", "C"),
        ]
    }

    #[test]
    fn navigation_wraps_skips_disabled_and_mirrors_rtl() {
        let o = opts();
        assert_eq!(radio_nav_index(&o, Some(1), "ArrowDown", false), Some(2));
        assert_eq!(radio_nav_index(&o, Some(2), "ArrowDown", false), Some(1));
        assert_eq!(radio_nav_index(&o, Some(1), "ArrowUp", false), Some(2));
        assert_eq!(radio_nav_index(&o, Some(1), "ArrowLeft", true), Some(2));
        assert_eq!(radio_nav_index(&o, Some(2), "ArrowRight", true), Some(1));
        assert_eq!(radio_nav_index(&o, Some(2), "Home", false), Some(1));
        assert_eq!(radio_nav_index(&o, Some(1), "End", false), Some(2));
        assert_eq!(radio_nav_index(&o, None, "ArrowDown", false), Some(1));
        assert_eq!(radio_nav_index(&o, Some(1), "Enter", false), None);
        assert_eq!(radio_nav_index(&[], None, "Home", false), None);
        let all_off = vec![ListOption::new("x", "X").disabled(true)];
        assert_eq!(radio_nav_index(&all_off, Some(0), "ArrowDown", false), None);
    }

    #[test]
    fn tab_stop_prefers_checked_enabled_else_first_enabled() {
        let o = opts();
        assert_eq!(radio_tab_stop(&o, None), Some(1));
        assert_eq!(radio_tab_stop(&o, Some("c")), Some(2));
        assert_eq!(radio_tab_stop(&o, Some("a")), Some(1), "disabled selection never owns it");
        assert_eq!(radio_tab_stop(&o, Some("zzz")), Some(1));
    }
}
