//! Accessible [`Slider`] control using capture-owner normalized pointer coordinates
//! (`EventFlags::TARGET_LOCAL_NORM`), `f64` step quantization, `role="slider"` +
//! `aria-valuemin/max/now/valuetext/orientation`, AccessKit `onsetnumericvalue` (`CustomEvent`,
//! **0 `TextInput` rows** `[INV:slider-no-text-input]`), `ScaledRow` headers, and
//! [`TooltipTriggerContext`] integration.

use dioxus_core::EventHandler;
use dioxus_core_macro::Props;
use nve_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nve_dioxus::prelude::*;
use nve_dioxus::traits::{use_trait, Locale};
use nve_tables::LayoutDirection;

use crate::components::form_view::use_sync_form_field;
use crate::components::interactive::{use_instance_id, with_pressable_states};
use crate::components::layout::ScaledRow;
use crate::components::roles::{error_text, slider_colors};
use crate::components::slider_state::{parse_slider_key, SliderKeyStep, SliderMath};
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Theme};

#[inline]
fn extract_axis_norm(data: &PointerEventData, is_vertical: bool) -> Option<f32> {
    if is_vertical {
        data.norm_y
    } else {
        data.norm_x
    }
}

pub(crate) fn resolve_is_rtl(direction: Option<LayoutDirection>, ambient_rtl: bool) -> bool {
    match direction {
        Some(LayoutDirection::Rtl) => true,
        Some(LayoutDirection::Ltr) => false,
        None => ambient_rtl,
    }
}

pub(crate) fn control_label_style(theme: &Theme, disabled: bool) -> TypedStyle {
    TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.ui.size,
            font_weight: 600,
            text_align: TextAlign::Left,
            opacity: if disabled { 0.6 } else { 1.0 },
        })
}

pub(crate) fn control_value_style(theme: &Theme, disabled: bool) -> TypedStyle {
    TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.secondary,
            font_size: theme.typography.ui.size,
            font_weight: 500,
            text_align: TextAlign::Right,
            opacity: if disabled { 0.6 } else { 1.0 },
        })
}

pub(crate) fn control_desc_style(theme: &Theme, has_error: bool) -> TypedStyle {
    TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.caption.line_height)
        .text_style(TypedTextStyle {
            color: if has_error {
                error_text(theme)
            } else {
                theme.text.tertiary
            },
            font_size: theme.typography.caption.size,
            font_weight: if has_error { 500 } else { 400 },
            text_align: TextAlign::Left,
            opacity: 1.0,
        })
}

/// Accessible single-value range slider (`role="slider"`, `PointerCaptureMode::OnPrimaryDown`,
/// capture-owner `TARGET_LOCAL_NORM`, `Arrow*`/`PageUp`/`PageDown`/`Home`/`End`,
/// `onsetnumericvalue`, and zero `TextInput` rows).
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
    #[props(default)] nve_style: Option<TypedStyle>,
) -> Element {
    let theme = use_theme();
    let tip_ctx = use_tooltip_trigger();
    let ambient_rtl = use_trait::<Locale>().is_rtl();
    let is_vertical = orientation == Orientation::Vertical;
    let is_rtl = resolve_is_rtl(direction, ambient_rtl);
    let invert_axis = is_vertical || is_rtl;

    let base_id = use_instance_id(
        "nve-slider",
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

    let current = SliderMath::quantize_value(value, min, max, step);
    let formatted = SliderMath::format_value(current, step);
    let _synced = use_sync_form_field(name.as_deref(), &formatted);

    let pct = SliderMath::percent_of(current, min, max);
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

    let mut track_style = if is_vertical {
        TypedStyle::new()
            .min_width_px(hit_dim)
            .min_height_px(180.0)
            .position_relative()
            .justify_content(FlexJustify::Center)
            .align_items(FlexAlign::Center)
            .cursor(if disabled {
                CursorKind::NotAllowed
            } else {
                CursorKind::Pointer
            })
            .opacity(if disabled { 0.5 } else { 1.0 })
    } else {
        TypedStyle::new()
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
            .opacity(if disabled { 0.5 } else { 1.0 })
    };
    if !disabled {
        track_style = track_style.capture_on_primary_down();
    }
    track_style = apply_tooltip_disabled_pointer_events(track_style, disabled, tip_ctx);

    let rail_style = if is_vertical {
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left(Dimension::Percent(50.0))
            .translate(-rail_thick * 0.5, 0.0)
            .min_width_px(rail_thick)
            .pointer_events_none()
            .surface(TypedSurfaceStyle {
                background: track_c.bg,
                border_width: track_c.border_width,
                border_color: track_c.border,
                border_radius: theme.radius.full,
                opacity: 1.0,
                box_shadow: None,
            })
    } else {
        TypedStyle::new()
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
            })
    };

    let fill_surface = TypedSurfaceStyle {
        background: fill_color,
        border_width: 0.0,
        border_color: ColorRgba::TRANSPARENT,
        border_radius: theme.radius.full,
        opacity: 1.0,
        box_shadow: None,
    };
    let fill_style = if is_vertical {
        TypedStyle::new()
            .position_absolute()
            .inset_left_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .height_pct(pct)
            .pointer_events_none()
            .surface(fill_surface)
    } else if is_rtl {
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_right_px(0.0)
            .width_pct(pct)
            .pointer_events_none()
            .surface(fill_surface)
    } else {
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .width_pct(pct)
            .pointer_events_none()
            .surface(fill_surface)
    };

    let thumb_base = if is_vertical {
        TypedStyle::new()
            .position_absolute()
            .inset_left(Dimension::Percent(50.0))
            .inset_bottom(Dimension::Percent(pct))
            .translate(-half_thumb, half_thumb)
    } else if is_rtl {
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
    let thumb_style = apply_tooltip_disabled_pointer_events(
        with_pressable_states(
            thumb_base
                .min_width_px(thumb_dim)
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
    );

    let label_style = control_label_style(&theme, disabled);
    let val_style = control_value_style(&theme, disabled);
    let desc_style = control_desc_style(&theme, error.is_some());

    let aria_orientation = if is_vertical { "vertical" } else { "horizontal" };
    let own_desc = match (aria_describedby, desc_id.clone()) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (Some(a), None) => Some(a),
        (None, b) => b,
    };
    let merged_desc = merge_aria_describedby(own_desc, tip_ctx);
    let a11y_label = accessibility_label.or_else(|| label.clone());
    let thumb_tid = format!("{base_id}-thumb");
    let track_tid = format!("{base_id}-track");
    let val_text_display = value_text.clone().unwrap_or_else(|| formatted.clone());

    let apply_norm = move |ev: PointerEvent| {
        if disabled {
            return;
        }
        let data = ev.data();
        if let Some(norm) = extract_axis_norm(&data, is_vertical) {
            let next = SliderMath::value_from_norm(norm, min, max, step, invert_axis);
            if let Some(handler) = on_change {
                handler.call(next);
            }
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
                            "{val_text_display}"
                        }
                    }
                }
            }
            view {
                id: "{track_tid}",
                test_id: "{track_tid}",
                nve_style: track_style,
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
                view {
                    nve_style: rail_style,
                    view { nve_style: fill_style }
                }
                pressable {
                    id: id.unwrap_or_else(|| thumb_tid.clone()),
                    test_id: "{thumb_tid}",
                    accessibility_role: "slider",
                    accessibility_label: a11y_label,
                    aria_labelledby: label_id,
                    aria_describedby: merged_desc,
                    aria_orientation: "{aria_orientation}",
                    aria_valuemin: min,
                    aria_valuemax: max,
                    aria_valuenow: current,
                    aria_valuetext: value_text,
                    disabled: disabled,
                    tab_index: if disabled { -1 } else { 0 },
                    nve_style: thumb_style,
                    onfocus: move |_| TooltipTriggerContext::notify_focus(tip_ctx, disabled),
                    onblur: move |_| TooltipTriggerContext::notify_blur(tip_ctx),
                    onsetnumericvalue: move |ev: CustomEvent| {
                        if !disabled && let Some(v) = ev.data().as_f64() {
                            let next = SliderMath::quantize_value(v, min, max, step);
                            if let Some(handler) = on_change {
                                handler.call(next);
                            }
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
                        if let Some(action) =
                            parse_slider_key(data.key.as_str(), is_vertical, is_rtl, page_steps)
                        {
                            ev.stop_propagation();
                            let next = match action {
                                SliderKeyStep::Steps(d) => {
                                    SliderMath::step_value(current, d, min, max, step)
                                }
                                SliderKeyStep::ToMin => SliderMath::quantize_value(min, min, max, step),
                                SliderKeyStep::ToMax => SliderMath::quantize_value(max, min, max, step),
                            };
                            if let Some(handler) = on_change {
                                handler.call(next);
                            }
                        }
                    },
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
