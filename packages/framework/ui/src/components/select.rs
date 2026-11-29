//! Accessible single-select [`Select`] component (`role="combobox"`, `aria-haspopup="listbox"`,
//! `aria-expanded`, `aria-controls`, `aria-activedescendant`, `OverlayLayer::Popover` listbox,
//! `tab_index: -1` options preventing focus theft, Unicode [`crate::typeahead::TypeaheadBuffer`],
//! draft-safe [`FormHiddenField`], and [`TooltipTriggerContext`] integration).

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nve_abi::{FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;

use crate::components::form_view::FormHiddenField;
use crate::components::interactive::{use_instance_id, with_pressable_states};
use crate::components::listbox::{
    listbox_option_style, listbox_option_text_style, listbox_popover_style, listbox_popover_table,
    ListOption,
};
use crate::components::roles::{error_text, select_colors};
use crate::components::select_state::{SelectAction, SelectState};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

#[cfg(target_arch = "wasm32")]
fn now_ms() -> u64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0, |p| p.now() as u64)
}

#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Accessible single-select dropdown (`role="combobox"`, `aria-haspopup="listbox"`,
/// `OverlayLayer::Popover` listbox with `tab_index: -1` options and Unicode typeahead).
#[component]
pub fn Select(
    options: Vec<ListOption>,
    #[props(default)] value: Option<String>,
    #[props(default)] on_change: Option<EventHandler<String>>,
    #[props(default)] label: Option<String>,
    #[props(default = String::from("Select an option"))] placeholder: String,
    #[props(default)] helper_text: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default)] disabled: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();

    let mut last_value_prop = use_hook(|| CopyValue::new(value.clone()));
    let mut state = use_signal(|| SelectState::new(options.clone(), value.clone()));
    {
        let mut s = state.write_unchecked();
        if s.options() != options.as_slice() {
            s.set_options(options.clone());
        }
        if *last_value_prop.peek() != value {
            last_value_prop.set(value.clone());
            s.set_selected(value.clone());
        }
    }

    let base_id = use_instance_id(
        "nve-select",
        id.as_deref()
            .filter(|s| !s.is_empty())
            .or(test_id.as_deref()),
    );
    let trigger_id = id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("{base_id}-trigger"), str::to_owned);
    let listbox_id = format!("{base_id}-listbox");
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));
    let desc_id = if error.is_some() {
        Some(format!("{base_id}-error"))
    } else if helper_text.is_some() {
        Some(format!("{base_id}-helper"))
    } else {
        None
    };

    let (is_open, selected_val, selected_label, active_desc, active_val) = {
        let s = state.read();
        (
            s.is_open(),
            s.selected().map(str::to_owned),
            s.selected_option().map(|o| o.label.clone()),
            s.active_option_id(&base_id),
            s.highlighted_option().map(|o| o.value.clone()),
        )
    };

    let has_error = error.is_some();
    let sc = select_colors(&theme, is_open, has_error);
    let trigger_bg = if disabled {
        theme.surface.subtle
    } else {
        sc.bg
    };

    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .width_pct(100.0)
        .min_width_px(0.0)
        .merge_opt(nve_style.as_ref());

    let trigger_style = apply_tooltip_disabled_pointer_events(
        with_pressable_states(
            TypedStyle::new()
                .flex_row()
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(38.0))
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center)
                .gap(theme.spacing.sm)
                .padding_xy(theme.spacing.md, theme.spacing.sm)
                .surface(TypedSurfaceStyle {
                    background: trigger_bg,
                    border_width: sc.border_width,
                    border_color: sc.border,
                    border_radius: theme.radius.md,
                    opacity: if disabled { 0.55 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            trigger_bg,
            disabled,
        ),
        disabled,
        tip_ctx,
    );

    let trigger_text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: if selected_label.is_some() {
                sc.fg
            } else {
                theme.text.tertiary
            },
            font_size: theme.typography.body.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });

    let chevron_style = TypedStyle::new()
        .flex_shrink(0.0)
        .line_height_ratio(1.0)
        .text_style(TypedTextStyle {
            color: theme.text.secondary,
            font_size: theme.typography.ui.size,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 1.0,
        });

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

    let listbox_style = listbox_popover_style(&theme);
    let listbox_table =
        listbox_popover_table(trigger_id.clone(), is_open, Some(trigger_id.clone()));

    let rendered_options: Vec<Element> = options
        .iter()
        .map(|opt| {
            let is_hl = active_val.as_deref() == Some(opt.value.as_str()) && !opt.disabled;
            let is_sel = selected_val.as_deref() == Some(opt.value.as_str());
            let opt_tid = format!("{base_id}-option-{}", opt.value);
            let opt_val = opt.value.clone();
            let opt_label = opt.label.clone();
            let opt_disabled = opt.disabled;
            let opt_style = listbox_option_style(&theme, is_hl, opt_disabled);
            let opt_text_style = listbox_option_text_style(&theme, is_sel, is_hl);
            let aria_sel = if is_sel { "true" } else { "false" };

            rsx! {
                pressable {
                    key: "{opt_val}",
                    id: "{opt_tid}",
                    test_id: "{opt_tid}",
                    accessibility_role: "option",
                    aria_selected: "{aria_sel}",
                    disabled: opt_disabled,
                    tab_index: -1,
                    nve_style: opt_style,
                    onpress: move |_| {
                        if !disabled && !opt_disabled {
                            let act = state.write().select_value(&opt_val);
                            if let SelectAction::Selected(v) = act
                                && let Some(handler) = on_change
                            {
                                handler.call(v);
                            }
                        }
                    },
                    text {
                        nve_style: opt_text_style,
                        "{opt_label}"
                    }
                    if is_sel {
                        text {
                            nve_style: chevron_style.clone(),
                            "\u{2713}"
                        }
                    }
                }
            }
        })
        .collect();

    let display_text = selected_label.unwrap_or(placeholder);
    let aria_expanded = if is_open { "true" } else { "false" };
    let chevron = if is_open { "\u{25B4}" } else { "\u{25BE}" };
    let own_desc = match (aria_describedby, desc_id.clone()) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (Some(a), None) => Some(a),
        (None, b) => b,
    };
    let merged_desc = merge_aria_describedby(own_desc, tip_ctx);
    let a11y_label = accessibility_label.or_else(|| label.clone());
    let hidden_val = selected_val.unwrap_or_default();

    rsx! {
        view {
            test_id: "{base_id}",
            nve_style: wrap_style,
            if let Some(ref lbl) = label {
                text {
                    id: label_id.clone(),
                    test_id: label_id.clone(),
                    nve_style: label_style,
                    "{lbl}"
                }
            }
            if let Some(field_name) = name {
                FormHiddenField { name: field_name, value: hidden_val }
            }
            pressable {
                id: "{trigger_id}",
                test_id: "{trigger_id}",
                accessibility_role: "combobox",
                accessibility_label: a11y_label,
                aria_haspopup: "listbox",
                aria_expanded: "{aria_expanded}",
                aria_controls: "{listbox_id}",
                aria_activedescendant: active_desc,
                aria_labelledby: label_id,
                aria_describedby: merged_desc,
                aria_invalid: if has_error { Some("true") } else { None },
                disabled: disabled,
                tab_index: if disabled { -1 } else { 0 },
                nve_style: trigger_style,
                onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                onpress: move |_| {
                    if !disabled {
                        let _ = state.write().toggle();
                    }
                },
                onkeydown: move |ev: KeyEvent| {
                    if disabled {
                        return;
                    }
                    let data = ev.data();
                    if data.is_composing || data.meta || data.ctrl {
                        return;
                    }
                    let act = state
                        .write()
                        .handle_key(data.key.as_str(), data.alt, now_ms());
                    // Tab commits (APG) but must keep its default focus move.
                    if act != SelectAction::None && data.key != "Tab" {
                        ev.stop_propagation();
                    }
                    if let SelectAction::Selected(v) = act
                        && let Some(handler) = on_change
                    {
                        handler.call(v);
                    }
                },
                text {
                    test_id: format!("{base_id}-value"),
                    nve_style: trigger_text_style,
                    "{display_text}"
                }
                text {
                    nve_style: chevron_style,
                    "{chevron}"
                }
            }
            if is_open {
                view {
                    id: "{listbox_id}",
                    test_id: "{listbox_id}",
                    nve_table: listbox_table,
                    accessibility_role: "listbox",
                    tab_index: -1,
                    nve_style: listbox_style,
                    onclose: move |_: CustomEvent| {
                        let _ = state.write().close();
                    },
                    {rendered_options.into_iter()}
                }
            }
            if let Some(ref err_msg) = error {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    accessibility_role: "alert",
                    aria_live: "assertive",
                    nve_style: desc_style,
                    "{err_msg}"
                }
            } else if let Some(ref help_msg) = helper_text {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    nve_style: desc_style,
                    "{help_msg}"
                }
            }
        }
    }
}
