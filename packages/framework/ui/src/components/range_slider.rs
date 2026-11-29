//! Accessible dual-thumb [`RangeSlider`] control with stacked-thumb tie-breaking, grabbed-thumb
//! locking in `CopyValue<Option<usize>>`, capture-owner `TARGET_LOCAL_NORM`, AccessKit
//! `onsetnumericvalue`, and zero `TextInput` rows (`[INV:slider-no-text-input]`).

use dioxus_core::{use_hook, EventHandler};
use dioxus_core_macro::Props;
use dioxus_signals::CopyValue;
use nve_abi::{ColorRgba, Dimension, FlexAlign};
use nve_dioxus::prelude::*;
use nve_dioxus::traits::{use_trait, Locale};
use nve_tables::LayoutDirection;

use crate::components::form_view::use_sync_form_field;
use crate::components::interactive::{use_instance_id, with_pressable_states};
use crate::components::layout::ScaledRow;
use crate::components::roles::slider_colors;
use crate::components::slider::{resolve_is_rtl, control_label_style, control_value_style};
use crate::components::slider_state::{parse_slider_key, SliderKeyStep, SliderMath};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Accessible dual-thumb range slider with stacked-thumb tie-breaking (`target > high` -> thumb 1,
/// `target < low` -> thumb 0, deferred lock while still at the exact stacked value so either drag
/// direction resolves without deadlock), grabbed thumb locked in `CopyValue<Option<usize>>`,
/// capture-owner `TARGET_LOCAL_NORM`, `onsetnumericvalue`, and zero `TextInput` rows.
#[component]
pub fn RangeSlider(
    low: f64,
    high: f64,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    #[props(default = 0.0)] min_gap: f64,
    #[props(default = 10)] page_steps: i32,
    #[props(default)] on_change: Option<EventHandler<(f64, f64)>>,
    #[props(default)] label: Option<String>,
    #[props(default = String::from("Minimum"))] low_label: String,
    #[props(default = String::from("Maximum"))] high_label: String,
    #[props(default)] show_value: bool,
    #[props(default)] name: Option<String>,
    #[props(default)] direction: Option<LayoutDirection>,
    #[props(default)] disabled: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] test_id: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();
    let ambient_rtl = use_trait::<Locale>().is_rtl();
    let is_rtl = resolve_is_rtl(direction, ambient_rtl);
    let gap = min_gap.max(0.0);

    let base_id = use_instance_id(
        "nve-range-slider",
        id.as_deref()
            .filter(|s| !s.is_empty())
            .or(test_id.as_deref()),
    );
    let label_id = label.as_ref().map(|_| format!("{base_id}-label"));

    let cur_low = SliderMath::quantize_value(low.min(high), min, max, step);
    let cur_high = SliderMath::quantize_value(high.max(cur_low + gap), min, max, step);
    let cur_low = cur_low.min((cur_high - gap).max(min));
    let fmt_low = SliderMath::format_value(cur_low, step);
    let fmt_high = SliderMath::format_value(cur_high, step);
    let range_text = format!("{fmt_low} – {fmt_high}");
    let _synced = use_sync_form_field(name.as_deref(), &format!("{fmt_low},{fmt_high}"));

    let mut active_thumb = use_hook(|| CopyValue::new(Option::<usize>::None));
    let mut live_bounds = use_hook(|| CopyValue::new((cur_low, cur_high)));
    live_bounds.set((cur_low, cur_high));

    let low_pct = SliderMath::percent_of(cur_low, min, max);
    let high_pct = SliderMath::percent_of(cur_high, min, max);
    let span_pct = (high_pct - low_pct).max(0.0);

    let (track_c, thumb_c, fill_color) = slider_colors(&theme);
    let hit_dim = theme.scaled_control_px(32.0);
    let rail_thick = theme.scaled_control_px(6.0).max(4.0);
    let thumb_dim = theme.scaled_control_px(20.0).max(16.0);
    let half_thumb = thumb_dim * 0.5;

    let wrap_style = TypedStyle::new()
        .flex_col()
        .gap(theme.spacing.xs)
        .width_pct(100.0)
        .min_width_px(0.0)
        .merge_opt(nve_style.as_ref());

    let mut track_style = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .min_height_px(hit_dim)
        .position_relative()
        .flex_row()
        .align_items(FlexAlign::Center)
        .cursor(if disabled {
            CursorKind::NotAllowed
        } else {
            CursorKind::Pointer
        })
        .opacity(if disabled { 0.5 } else { 1.0 });
    if !disabled {
        track_style = track_style.capture_on_primary_down();
    }
    track_style = apply_tooltip_disabled_pointer_events(track_style, disabled, tip_ctx);

    let rail_style = TypedStyle::new()
        .width_pct(100.0)
        .min_height_px(rail_thick)
        .position_relative()
        .pointer_events_none()
        .surface(TypedSurfaceStyle {
            background: track_c.bg,
            border_width: track_c.border_width,
            border_color: track_c.border,
            border_radius: theme.radius.full,
            opacity: 1.0,
            box_shadow: None,
        });

    let fill_surface = TypedSurfaceStyle {
        background: fill_color,
        border_width: 0.0,
        border_color: ColorRgba::TRANSPARENT,
        border_radius: theme.radius.full,
        opacity: 1.0,
        box_shadow: None,
    };
    let fill_style = if is_rtl {
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_right(Dimension::Percent(low_pct))
            .width_pct(span_pct)
            .pointer_events_none()
            .surface(fill_surface)
    } else {
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left(Dimension::Percent(low_pct))
            .width_pct(span_pct)
            .pointer_events_none()
            .surface(fill_surface)
    };

    let make_thumb_style = |pct: f32| {
        let base = if is_rtl {
            TypedStyle::new()
                .position_absolute()
                .inset_top(Dimension::Percent(50.0))
                .inset_right(Dimension::Percent(pct))
                .translate(half_thumb, -half_thumb)
        } else {
            TypedStyle::new()
                .position_absolute()
                .inset_top(Dimension::Percent(50.0))
                .inset_left(Dimension::Percent(pct))
                .translate(-half_thumb, -half_thumb)
        };
        apply_tooltip_disabled_pointer_events(
            with_pressable_states(
                base.min_width_px(thumb_dim)
                    .min_height_px(thumb_dim)
                    .surface(TypedSurfaceStyle {
                        background: thumb_c.bg,
                        border_width: thumb_c.border_width,
                        border_color: thumb_c.border,
                        border_radius: theme.radius.full,
                        opacity: 1.0,
                        box_shadow: theme.elevation.raised,
                    }),
                &theme,
                thumb_c.bg,
                disabled,
            ),
            disabled,
            tip_ctx,
        )
    };

    let label_style = control_label_style(&theme, disabled);
    let val_style = control_value_style(&theme, disabled);
    let merged_desc = merge_aria_describedby(None, tip_ctx);
    let track_tid = format!("{base_id}-track");
    let low_tid = format!("{base_id}-low");
    let high_tid = format!("{base_id}-high");
    let eps = ((max - min).abs() * 1e-6).max(1e-9);

    let apply_thumb_value = move |thumb_idx: usize, raw_target: f64| {
        let (l, h) = *live_bounds.peek();
        let next = if thumb_idx == 0 {
            let bound = (h - gap).max(min);
            let nl = SliderMath::quantize_value(raw_target.min(bound), min, bound, step);
            (nl, h)
        } else {
            let bound = (l + gap).min(max);
            let nh = SliderMath::quantize_value(raw_target.max(bound), bound, max, step);
            (l, nh)
        };
        if let Some(handler) = on_change {
            handler.call(next);
        }
    };

    rsx! {
        view {
            test_id: "{base_id}",
            nve_style: wrap_style,
            if label.is_some() || show_value {
                ScaledRow {
                    if let Some(ref lbl) = label {
                        text {
                            id: label_id.clone(),
                            test_id: label_id.clone(),
                            nve_style: label_style,
                            "{lbl}"
                        }
                    }
                    if show_value {
                        text {
                            test_id: format!("{base_id}-value"),
                            nve_style: val_style,
                            "{range_text}"
                        }
                    }
                }
            }
            view {
                id: "{track_tid}",
                test_id: "{track_tid}",
                nve_style: track_style,
                onpointerdown: move |ev: PointerEvent| {
                    if disabled || ev.data().button != 0 {
                        return;
                    }
                    if let Some(norm) = ev.data().norm_x {
                        let target = SliderMath::value_from_norm(norm, min, max, step, is_rtl);
                        let (l, h) = *live_bounds.peek();
                        let picked = SliderMath::pick_range_thumb(l, h, target, eps);
                        active_thumb.set(picked);
                        if let Some(idx) = picked {
                            apply_thumb_value(idx, target);
                        }
                    }
                },
                onpointermove: move |ev: PointerEvent| {
                    if disabled || !ev.data().captured {
                        return;
                    }
                    if let Some(norm) = ev.data().norm_x {
                        let target = SliderMath::value_from_norm(norm, min, max, step, is_rtl);
                        let (l, h) = *live_bounds.peek();
                        let current_thumb = *active_thumb.peek();
                        let idx = match current_thumb {
                            Some(locked) => locked,
                            None => {
                                let resolved = if target > h + eps {
                                    1
                                } else if target < l - eps {
                                    0
                                } else {
                                    return;
                                };
                                active_thumb.set(Some(resolved));
                                resolved
                            }
                        };
                        apply_thumb_value(idx, target);
                    }
                },
                onpointerup: move |_| {
                    active_thumb.set(None);
                },
                onpointercancel: move |_| {
                    active_thumb.set(None);
                },
                view {
                    nve_style: rail_style,
                    view { nve_style: fill_style }
                }
                pressable {
                    id: "{low_tid}",
                    test_id: "{low_tid}",
                    accessibility_role: "slider",
                    accessibility_label: low_label,
                    aria_labelledby: label_id.clone(),
                    aria_describedby: merged_desc.clone(),
                    aria_orientation: "horizontal",
                    aria_valuemin: min,
                    aria_valuemax: (cur_high - gap).max(min),
                    aria_valuenow: cur_low,
                    disabled: disabled,
                    tab_index: if disabled { -1 } else { 0 },
                    nve_style: make_thumb_style(low_pct),
                    onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                    onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                    onsetnumericvalue: move |ev: CustomEvent| {
                        if !disabled && let Some(v) = ev.data().as_f64() {
                            apply_thumb_value(0, v);
                        }
                    },
                    onkeydown: move |ev: KeyEvent| {
                        if disabled {
                            return;
                        }
                        let data = ev.data();
                        if data.is_composing || data.meta || data.ctrl || data.alt {
                            return;
                        }
                        if let Some(action) = parse_slider_key(data.key.as_str(), false, is_rtl, page_steps) {
                            ev.stop_propagation();
                            let bound = (cur_high - gap).max(min);
                            let next = match action {
                                SliderKeyStep::Steps(d) => SliderMath::step_value(cur_low, d, min, bound, step),
                                SliderKeyStep::ToMin => min,
                                SliderKeyStep::ToMax => bound,
                            };
                            apply_thumb_value(0, next);
                        }
                    },
                }
                pressable {
                    id: "{high_tid}",
                    test_id: "{high_tid}",
                    accessibility_role: "slider",
                    accessibility_label: high_label,
                    aria_labelledby: label_id,
                    aria_describedby: merged_desc,
                    aria_orientation: "horizontal",
                    aria_valuemin: (cur_low + gap).min(max),
                    aria_valuemax: max,
                    aria_valuenow: cur_high,
                    disabled: disabled,
                    tab_index: if disabled { -1 } else { 0 },
                    nve_style: make_thumb_style(high_pct),
                    onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                    onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                    onsetnumericvalue: move |ev: CustomEvent| {
                        if !disabled && let Some(v) = ev.data().as_f64() {
                            apply_thumb_value(1, v);
                        }
                    },
                    onkeydown: move |ev: KeyEvent| {
                        if disabled {
                            return;
                        }
                        let data = ev.data();
                        if data.is_composing || data.meta || data.ctrl || data.alt {
                            return;
                        }
                        if let Some(action) = parse_slider_key(data.key.as_str(), false, is_rtl, page_steps) {
                            ev.stop_propagation();
                            let bound = (cur_low + gap).min(max);
                            let next = match action {
                                SliderKeyStep::Steps(d) => SliderMath::step_value(cur_high, d, bound, max, step),
                                SliderKeyStep::ToMin => bound,
                                SliderKeyStep::ToMax => max,
                            };
                            apply_thumb_value(1, next);
                        }
                    },
                }
            }
        }
    }
}
