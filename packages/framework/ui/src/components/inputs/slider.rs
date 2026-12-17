//! Accessible [`Slider`]: like a native `<input type=range>` the whole track is the focusable
//! `role="slider"` control (a press anywhere on it focuses it on every host; the thumb is purely
//! visual), driven by capture-owner `TARGET_LOCAL_NORM` drags, the APG keyboard map, and AccessKit
//! `setnumericvalue`. It exposes no text-entry row to assistive tech
//! (`[INV:slider-no-text-input]`): its form value is a hidden input pruned from the a11y tree.

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{untrack, Callback, CopyProp};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaOrientation, AriaRole};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    component, AnyView, AriaProps, ModifierFn, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

#[cfg(feature = "slider")]
use crate::components::native_slider::NativeSlider;
use crate::presentation::PresentationPolicy;

use crate::components::control_chrome::{
    join_describedby, slider_fill_style, slider_rail_style, slider_thumb_style, slider_track_style,
    use_is_rtl, SliderMetrics,
};
use crate::components::form_view::use_form_value;
#[cfg(feature = "text-input")]
use crate::components::form_view::HiddenInput;
use crate::components::interactive::{custom_event_f64, use_instance_id, InteractionProps};
use crate::components::layout::ScaledRow;
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::components::slider_state::{parse_slider_key, SliderKeyStep, SliderRange};
use crate::components::tooltip::{
    merge_aria_describedby, use_tooltip_trigger, TooltipTriggerContext,
};
use crate::focus::Orientation;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, SliderRecipe, SliderRecipeProps, SliderSlots,
};
use crate::theme::use_theme;

/// Accessible single-value slider (`role="slider"` on the capturing track,
/// `Arrow*`/`PageUp`/`PageDown`/`Home`/`End`, `setnumericvalue`, native `<form>` value).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Slider(
    value: Prop<f64>,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = 10)] page_steps: Prop<i32>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f64>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] value_text: OptTextProp,
    #[prop(default = false)] show_value: Prop<bool>,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(default = Orientation::Horizontal)] orientation: Prop<Orientation>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SliderSlots,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let value_copy = value.into_copy();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let page_steps_copy = page_steps.into_copy();
    let label_copy = label.into_copy();
    let value_text_copy = value_text.into_copy();
    let show_value_copy = show_value.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let orientation_copy = orientation.into_copy();
    let direction_copy = direction.into_copy();
    let disabled_copy = disabled.into_copy();
    let id_copy = id.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let tid_copy = test_id.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let presentation = presentation.into_copy();

    #[cfg(feature = "slider")]
    let native = {
        let name = name.clone();
        let with = with.clone();
        move || {
            let mut native = NativeSlider::builder()
                .value(value_copy)
                .min(min_copy)
                .max(max_copy)
                .step(step_copy)
                .page_steps(page_steps_copy)
                .orientation(orientation_copy)
                .direction(direction_copy)
                .disabled(disabled_copy)
                .label(label_copy)
                .value_text(value_text_copy)
                .id(id_copy)
                .aria_describedby(aria_desc_copy)
                .accessibility_label(a11y_copy)
                .test_id(tid_copy)
                .nv_style(nv_style_copy)
                .with(with.call());
            if let Some(n) = name.clone() {
                native = native.name(n);
            }
            if let Some(cb) = on_change {
                native = native.on_change(cb);
            }
            native.build()
        }
    };

    let drawn = move || {
        let slots = slots.clone();
        let name = name.clone();
        let with = with.call();
        let tip_ctx = use_tooltip_trigger();
        let recipe_theme = try_use_recipe_theme();
        let SliderSlots {
            root: slot_root,
            label: slot_label,
            value: slot_value,
            track: slot_track,
            rail: slot_rail,
            fill: slot_fill,
            thumb: slot_thumb,
            helper: slot_helper,
            error: slot_error,
        } = slots;

        let resolve_slider = move || {
            let props = SliderRecipeProps {
                vertical: orientation_copy.get() == Orientation::Vertical,
                disabled: disabled_copy.get(),
            };
            match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_slider(&props)),
                None => SliderRecipe.resolve_slots(&props),
            }
        };

        let id_init = untrack(|| id_copy.get()).map(Cow::into_owned);
        let tid_init = untrack(|| tid_copy.get()).map(Cow::into_owned);
        let base_id = use_instance_id(
            "nv-slider",
            id_init
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(tid_init.as_deref()),
        );
        let label_id_str = format!("{base_id}-label");
        let error_id_str = format!("{base_id}-error");
        let helper_id_str = format!("{base_id}-helper");
        let track_id = id_init.unwrap_or_else(|| format!("{base_id}-track"));
        let track_tid = format!("{base_id}-track");
        let thumb_tid = format!("{base_id}-thumb");
        let value_tid = format!("{base_id}-value");

        let range = CopyProp::from_derived(move || {
            SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get())
        });
        let current = CopyProp::from_derived(move || range.get().quantize(value_copy.get()));

        use_form_value(
            name.clone(),
            TextProp::Derived(Box::new(move || Cow::Owned(range.get().format(current.get())))),
            false,
            move |draft| {
                if let Ok(v) = draft.trim().parse::<f64>()
                    && let Some(handler) = on_change
                {
                    let q = untrack(|| range.get().quantize(v));
                    let _ = handler.try_call(q);
                }
            },
        );

        let emit = move |next: f64| {
            if let Some(handler) = on_change
                && next != untrack(|| current.get())
            {
                let _ = handler.try_call(next);
            }
        };

        let apply_norm = move |norm_x: Option<f32>, norm_y: Option<f32>| {
            let is_vertical = untrack(|| orientation_copy.get()) == Orientation::Vertical;
            let is_rtl = untrack(|| use_is_rtl(direction_copy.get()));
            let invert_axis = is_vertical || is_rtl;
            let norm = if is_vertical { norm_y } else { norm_x };
            if let Some(n) = norm {
                let next = untrack(|| range.get().value_from_norm(n, invert_axis));
                emit(next);
            }
        };

        let label_id_header = label_id_str.clone();
        let header_view = Show::new(
            move || label_copy.get().is_some() || show_value_copy.get(),
            move || {
                let lid = label_id_header.clone();
                let vtid = value_tid.clone();
                let sl = slot_label.clone();
                let sv = slot_value.clone();
                ScaledRow::builder()
                    .nv_style(TypedStyle::new().flex_shrink(0.0))
                    .children((
                        Show::new(
                            move || label_copy.get().is_some(),
                            move || {
                                let lid = lid.clone();
                                let sl = sl.clone();
                                Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                                    .debug_id(lid.clone())
                                    .test_id(lid)
                                    .data_slot("slider-label")
                                    .class(move || resolve_slider().label.merge(sl.clone()))
                            },
                        ),
                        Show::new(show_value_copy, move || {
                            let vtid = vtid.clone();
                            let sv = sv.clone();
                            Text(move || {
                                value_text_copy
                                    .get()
                                    .unwrap_or_else(|| Cow::Owned(range.get().format(current.get())))
                            })
                            .test_id(vtid)
                            .data_slot("slider-value")
                            .class(move || resolve_slider().value.merge(sv.clone()))
                        }),
                    ))
                    .build()
            },
        );

        let err_id_aria = error_id_str.clone();
        let help_id_aria = helper_id_str.clone();
        let merged_desc = OptTextProp::Derived(Box::new(move || {
            let desc_id = if error_copy.get().is_some() {
                Some(err_id_aria.clone())
            } else if helper_copy.get().is_some() {
                Some(help_id_aria.clone())
            } else {
                None
            };
            let own = aria_desc_copy.get().map(Cow::into_owned);
            merge_aria_describedby(join_describedby(own, desc_id), tip_ctx).map(Cow::Owned)
        }));

        #[cfg(feature = "text-input")]
        let hidden_field = name.map(|field| {
            HiddenInput::builder()
                .name(field)
                .value(TextProp::Derived(Box::new(move || {
                    Cow::Owned(range.get().format(current.get()))
                })))
                .build()
        });
        #[cfg(not(feature = "text-input"))]
        let hidden_field = {
            let _ = name;
        };

        let desc_view = Show::new(
            move || error_copy.get().is_some(),
            move || {
                let eid = error_id_str.clone();
                let se = slot_error.clone();
                Text(move || error_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(eid.clone())
                    .test_id(eid)
                    .data_slot("slider-error")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Alert)
                            .live(AriaLive::Assertive),
                    )
                    .class(move || resolve_slider().error.merge(se.clone()))
            },
        )
        .fallback(move || {
            let hid = helper_id_str.clone();
            let sh = slot_helper.clone();
            Show::new(
                move || helper_copy.get().is_some(),
                move || {
                    let hid = hid.clone();
                    let sh = sh.clone();
                    Text(move || helper_copy.get().unwrap_or(Cow::Borrowed("")))
                        .debug_id(hid.clone())
                        .test_id(hid)
                        .data_slot("slider-helper")
                        .class(move || resolve_slider().helper.merge(sh.clone()))
                },
            )
        });

        AnyView::new(
            Node::new()
                .test_id(base_id)
            .data_slot("slider")
            .with(with)
            .class(move || {
                merge_slot_and_class(resolve_slider().root, slot_root.clone(), class_copy.get())
            })
            .style(move || TypedStyle::new().merge_opt(nv_style_copy.get().as_ref()))
            .child(header_view)
            .child(
                Node::new()
                    .debug_id(track_id)
                    .test_id(track_tid)
                    .data_slot("slider-track")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Slider)
                            .label(OptTextProp::Derived(Box::new(move || {
                                a11y_copy
                                    .get()
                                    .filter(|s| !s.is_empty())
                                    .or_else(|| label_copy.get())
                            })))
                            .labelled_by(OptTextProp::Derived(Box::new(move || {
                                if a11y_copy.get().is_some_and(|s| !s.is_empty()) {
                                    None
                                } else {
                                    label_copy
                                        .get()
                                        .map(|_| Cow::Owned(label_id_str.clone()))
                                }
                            })))
                            .described_by(merged_desc)
                            .orientation(move || {
                                Some(if orientation_copy.get() == Orientation::Vertical {
                                    AriaOrientation::Vertical
                                } else {
                                    AriaOrientation::Horizontal
                                })
                            })
                            .value_min(move || Some(range.get().min() as f32))
                            .value_max(move || Some(range.get().max() as f32))
                            .value_now(move || Some(current.get() as f32))
                            .value_text(OptTextProp::Derived(Box::new(move || value_text_copy.get()))),
                    )
                    .with(
                        InteractionProps::new()
                            .disabled(disabled_copy)
                            .focusable(true)
                            .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
                    )
                    .class(move || resolve_slider().track.merge(slot_track.clone()))
                    .style(move || {
                        let theme = use_theme();
                        let m = SliderMetrics::new(&theme);
                        let is_vertical = orientation_copy.get() == Orientation::Vertical;
                        let constrained_h =
                            nv_style_copy.get().is_some_and(|s| s.explicit_points_size().1.is_some());
                        slider_track_style(
                            &theme,
                            m,
                            is_vertical,
                            constrained_h,
                            disabled_copy.get(),
                            tip_ctx,
                        )
                    })
                    .on_focus(move |_| {
                        TooltipTriggerContext::notify_focus(tip_ctx, untrack(|| disabled_copy.get()));
                    })
                    .on_blur(move |_| TooltipTriggerContext::notify_blur(tip_ctx))
                    .on_pan(move |pan| {
                        if !untrack(|| disabled_copy.get())
                            && matches!(pan.phase, PanPhase::Start | PanPhase::Move)
                        {
                            apply_norm(pan.norm_x, pan.norm_y);
                        }
                    })
                    .on_custom("setnumericvalue", move |cx| {
                        if !untrack(|| disabled_copy.get())
                            && let Some(v) = custom_event_f64(cx.event())
                        {
                            let q = untrack(|| range.get().quantize(v));
                            emit(q);
                        }
                    })
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        let ev = cx.event();
                        if untrack(|| disabled_copy.get())
                            || ev.is_composing()
                            || ev.meta()
                            || ev.ctrl()
                            || ev.alt()
                        {
                            return;
                        }
                        let is_vertical = untrack(|| orientation_copy.get()) == Orientation::Vertical;
                        let is_rtl = untrack(|| use_is_rtl(direction_copy.get()));
                        let ps = untrack(|| page_steps_copy.get());
                        if let Some(action) = parse_slider_key(ev.key(), is_vertical, is_rtl, ps) {
                            cx.stop_propagation();
                            let next = untrack(|| {
                                let r = range.get();
                                let cur = current.get();
                                match action {
                                    SliderKeyStep::Steps(d) => r.step_by(cur, d),
                                    SliderKeyStep::ToMin => r.min(),
                                    SliderKeyStep::ToMax => r.max(),
                                }
                            });
                            emit(next);
                        }
                    })
                    .child(
                        Node::new()
                            .data_slot("slider-rail")
                            .class(move || resolve_slider().rail.merge(slot_rail.clone()))
                            .style(move || {
                                let theme = use_theme();
                                let m = SliderMetrics::new(&theme);
                                let is_vertical = orientation_copy.get() == Orientation::Vertical;
                                slider_rail_style(&theme, m, is_vertical)
                            })
                            .child(
                                Node::new()
                                    .data_slot("slider-fill")
                                    .class(move || resolve_slider().fill.merge(slot_fill.clone()))
                                    .style(move || {
                                        let theme = use_theme();
                                        let is_vertical =
                                            orientation_copy.get() == Orientation::Vertical;
                                        let is_rtl = use_is_rtl(direction_copy.get());
                                        let pct = range.get().percent(current.get());
                                        slider_fill_style(&theme, 0.0, pct, is_vertical, is_rtl)
                                    }),
                            ),
                    )
                    .child(
                        Node::new()
                            .test_id(thumb_tid)
                            .data_slot("slider-thumb")
                            .class(move || resolve_slider().thumb.merge(slot_thumb.clone()))
                            .style(move || {
                                let theme = use_theme();
                                let m = SliderMetrics::new(&theme);
                                let is_vertical = orientation_copy.get() == Orientation::Vertical;
                                let is_rtl = use_is_rtl(direction_copy.get());
                                let pct = range.get().percent(current.get());
                                slider_thumb_style(
                                    &theme,
                                    m,
                                    pct,
                                    is_vertical,
                                    is_rtl,
                                    disabled_copy.get(),
                                    tip_ctx,
                                )
                            }),
                    ),
            )
            .child(hidden_field)
            .child(desc_view),
        )
    };

    #[cfg(feature = "slider")]
    return AnyView::new(crate::presentation::leaf_presentation::<nativeview_slider::Slider, _, _>(
        presentation,
        native,
        drawn,
    ));
    #[cfg(not(feature = "slider"))]
    {
        let _ = presentation;
        drawn()
    }
}
