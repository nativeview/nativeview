//! Accessible [`Slider`]: like a native `<input type=range>` the whole track is the focusable
//! `role="slider"` control (a press anywhere on it focuses it on every host; the thumb is purely
//! visual), driven by capture-owner `TARGET_LOCAL_NORM` drags, the APG keyboard map, and AccessKit
//! `onsetnumericvalue`. It exposes no text-entry row to assistive tech
//! (`[INV:slider-no-text-input]`): its form value is a hidden input pruned from the a11y tree.

use dioxus_core::EventHandler;
use dioxus_core_macro::Props;
use nativeview_dioxus::prelude::*;
use nativeview_tables::LayoutDirection;

use crate::components::control_chrome::{
    control_desc_style, control_label_style, control_value_style, join_describedby, slider_fill_style,
    slider_rail_style, slider_thumb_style, slider_track_style, use_is_rtl, SliderMetrics,
};
use crate::components::form_view::{apply_restored_draft, use_form_value, HiddenInput};
use crate::components::interactive::use_instance_id;
use crate::components::layout::ScaledRow;
use crate::components::slider_state::{parse_slider_key, SliderKeyStep, SliderRange};
use crate::components::tooltip::{merge_aria_describedby, use_tooltip_trigger, TooltipTriggerContext};
use crate::focus::Orientation;
use crate::theme::use_theme;

/// Accessible single-value slider (`role="slider"` on the capturing track,
/// `Arrow*`/`PageUp`/`PageDown`/`Home`/`End`, `onsetnumericvalue`, native `<form>` value).
#[component]
pub fn Slider(
    value: f64,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    #[props(default = 10)] page_steps: i32,
    #[props(default)] on_change: Option<EventHandler<f64>>,
    #[props(default)] label: Option<String>,
    #[props(default)] value_text: Option<String>,
    #[props(default)] show_value: bool,
    #[props(default)] helper_text: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] name: Option<String>,
    #[props(default = Orientation::Horizontal)] orientation: Orientation,
    #[props(default)] direction: Option<LayoutDirection>,
    #[props(default)] disabled: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] accessibility_label: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nv_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();
    let is_vertical = orientation == Orientation::Vertical;
    let is_rtl = use_is_rtl(direction);
    // Bottom-up vertical tracks and RTL horizontal tracks both run against the pointer axis.
    let invert_axis = is_vertical || is_rtl;
    let range = SliderRange::new(min, max, step);

    let base_id = use_instance_id(
        "nv-slider",
        id.as_deref()
            .filter(|s| !s.is_empty())
            .or(test_id.as_deref()),
    );
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));
    let desc_id = if error.is_some() {
        Some(format!("{base_id}-error"))
    } else if helper_text.is_some() {
        Some(format!("{base_id}-helper"))
    } else {
        None
    };

    let current = range.quantize(value);
    let formatted = range.format(current);
    let draft = use_form_value(name.as_deref(), &formatted, false);
    apply_restored_draft(
        draft.and_then(|d| d.trim().parse::<f64>().ok()).map(|v| range.quantize(v)),
        on_change,
    );

    let pct = range.percent(current);
    let m = SliderMetrics::new(&theme);
    let focus_border = theme.border.focus;
    let track_style = slider_track_style(&theme, m, is_vertical, disabled, tip_ctx)
        .on_focus_visible_with(|p| p.border(2.0, focus_border));
    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .width_pct(100.0)
        .min_width_px(0.0)
        .merge_opt(nv_style.as_ref());

    let merged_desc = merge_aria_describedby(join_describedby(aria_describedby, desc_id.clone()), tip_ctx);
    let a11y_label = accessibility_label.or_else(|| label.clone());
    let track_id = id.unwrap_or_else(|| format!("{base_id}-track"));
    let shown_value = value_text.clone().unwrap_or_else(|| formatted.clone());
    let emit = move |next: f64| {
        if let Some(handler) = on_change
            && next != current
        {
            handler.call(next);
        }
    };
    let apply_norm = move |ev: PointerEvent| {
        let data = ev.data();
        let norm = if is_vertical { data.norm_y } else { data.norm_x };
        if let Some(n) = norm {
            emit(range.value_from_norm(n, invert_axis));
        }
    };

    rsx! {
        view {
            test_id: "{base_id}",
            nv_style: wrap_style,
            if label.is_some() || show_value {
                ScaledRow {
                    if let Some(ref lbl) = label {
                        text {
                            id: label_id.clone(),
                            test_id: label_id.clone(),
                            nv_style: control_label_style(&theme, disabled),
                            "{lbl}"
                        }
                    }
                    if show_value {
                        text {
                            test_id: format!("{base_id}-value"),
                            nv_style: control_value_style(&theme, disabled),
                            "{shown_value}"
                        }
                    }
                }
            }
            pressable {
                id: "{track_id}",
                test_id: format!("{base_id}-track"),
                accessibility_role: "slider",
                accessibility_label: a11y_label,
                aria_labelledby: label_id,
                aria_describedby: merged_desc,
                aria_orientation: if is_vertical { "vertical" } else { "horizontal" },
                aria_valuemin: range.min(),
                aria_valuemax: range.max(),
                aria_valuenow: current,
                aria_valuetext: value_text,
                disabled: disabled,
                tab_index: if disabled { -1 } else { 0 },
                nv_style: track_style,
                onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                onpointerdown: move |ev: PointerEvent| {
                    if !disabled && ev.data().button == 0 {
                        apply_norm(ev);
                    }
                },
                onpointermove: move |ev: PointerEvent| {
                    if !disabled && ev.data().captured {
                        apply_norm(ev);
                    }
                },
                onsetnumericvalue: move |ev: CustomEvent| {
                    if !disabled && let Some(v) = ev.data().as_f64() {
                        emit(range.quantize(v));
                    }
                },
                onkeydown: move |ev: KeyEvent| {
                    let data = ev.data();
                    if disabled || data.is_composing || data.meta || data.ctrl || data.alt {
                        return;
                    }
                    if let Some(action) = parse_slider_key(data.key.as_str(), is_vertical, is_rtl, page_steps) {
                        ev.stop_propagation();
                        emit(match action {
                            SliderKeyStep::Steps(d) => range.step_by(current, d),
                            SliderKeyStep::ToMin => range.min(),
                            SliderKeyStep::ToMax => range.max(),
                        });
                    }
                },
                view {
                    nv_style: slider_rail_style(&theme, m, is_vertical),
                    view { nv_style: slider_fill_style(&theme, 0.0, pct, is_vertical, is_rtl) }
                }
                view {
                    test_id: format!("{base_id}-thumb"),
                    nv_style: slider_thumb_style(&theme, m, pct, is_vertical, is_rtl, disabled, tip_ctx),
                }
            }
            if let Some(field) = name {
                HiddenInput { name: field, value: formatted }
            }
            if let Some(ref err_msg) = error {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    accessibility_role: "alert",
                    aria_live: "assertive",
                    nv_style: control_desc_style(&theme, true),
                    "{err_msg}"
                }
            } else if let Some(ref help_msg) = helper_text {
                text {
                    id: desc_id.clone(),
                    test_id: desc_id.clone(),
                    nv_style: control_desc_style(&theme, false),
                    "{help_msg}"
                }
            }
        }
    }
}
