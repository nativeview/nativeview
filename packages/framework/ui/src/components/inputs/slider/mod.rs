//! Accessible [`Slider`]: like a native `<input type=range>` the whole track is the focusable
//! `role="slider"` control (a press anywhere on it focuses it on every host; the thumb is purely
//! visual), driven by capture-owner `TARGET_LOCAL_NORM` drags, the APG keyboard map, and AccessKit
//! `setnumericvalue`. It exposes no text-entry row to assistive tech
//! (`[INV:slider-no-text-input]`): its form value is a hidden input pruned from the a11y tree.

pub mod fluid;
pub mod state;

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, LocalSignal};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaOrientation, AriaRole};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    component, AnyView, AriaProps, ModifierFn, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

#[cfg(feature = "slider")]
use crate::components::native_slider::NativeSlider;
#[cfg(feature = "slider")]
use nativeview_slider::{quantize_slider_ticks, slider_fill_span, slider_neutral_fraction};
use crate::components::inputs::slider::fluid::{
    apply_fluid_rail_style, fluid_stretch_for_norm, slider_neutral_marker_layer,
    slider_ticks_layer, step_by_ticks, wrap_flanking_slots, SliderStyle,
};
use crate::presentation::PresentationPolicy;

use crate::components::control_chrome::{
    slider_fill_style, slider_rail_style, slider_thumb_style, slider_track_style,
    use_is_rtl, SliderMetrics,
};
use crate::components::form_view::use_form_value;
#[cfg(feature = "text-input")]
use crate::components::form_view::HiddenInput;
use crate::components::inputs::field_text::{field_base_id, field_root, FieldText};
use crate::components::interactive::{custom_event_f64, InteractionProps};
use crate::components::layout::ScaledRow;
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::components::inputs::slider::state::{parse_slider_key, SliderKeyStep, SliderRange};
use crate::components::tooltip::{use_tooltip_trigger, TooltipTriggerContext};
use crate::focus::Orientation;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, SliderRecipe, SliderRecipeProps, SliderSlots,
};
use crate::theme::use_theme;

/// Accessible single-value slider (`role="slider"` on the capturing track,
/// `Arrow*`/`PageUp`/`PageDown`/`Home`/`End`, `setnumericvalue`, native `<form>` value).
///
/// `on_change` fires on every live edit; `on_commit` once an interaction finishes (a released
/// drag, a key step, an assistive-technology adjustment), drawn or OS-native alike.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Slider(
    value: Prop<f64>,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = 10)] page_steps: Prop<i32>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_stretch: Option<Callback<f64>>,
    #[prop(default)] style: Prop<SliderStyle>,
    #[prop(default)] neutral_value: OptProp<f64>,
    #[prop(default = 0u16)] tick_count: Prop<u16>,
    #[prop(default = false)] snap_to_ticks: Prop<bool>,
    #[prop(optional, strip_option)] leading: Option<AnyView>,
    #[prop(optional, strip_option)] trailing: Option<AnyView>,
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
    let style_copy = style.into_copy();
    let neutral_copy = neutral_value.into_copy();
    let tick_count_copy = tick_count.into_copy();
    let snap_to_ticks_copy = snap_to_ticks.into_copy();
    let stretch_sig = LocalSignal::new(0.0f32);
    let dragging_sig = LocalSignal::new(false);
    #[cfg(feature = "slider")]
    let has_flanking = leading.is_some() || trailing.is_some();

    let reset_fluid_interaction = move || {
        if untrack(|| dragging_sig.get()) {
            dragging_sig.set(false);
        }
        if untrack(|| stretch_sig.get()).abs() > 1e-4 {
            stretch_sig.set(0.0);
            if let Some(cb) = on_stretch {
                let _ = cb.try_call(0.0);
            }
        }
    };
    create_effect(move || {
        let is_dis = disabled_copy.get();
        let is_fluid = style_copy.get() == SliderStyle::Fluid;
        if is_dis || !is_fluid {
            reset_fluid_interaction();
        }
    });

    let recipe_theme = try_use_recipe_theme();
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
    let range = CopyProp::from_derived(move || {
        SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get())
    });
    let quantize_input = move |raw: f64| -> f64 {
        let r = range.get();
        let tc = tick_count_copy.get();
        #[cfg(feature = "slider")]
        if snap_to_ticks_copy.get() && tc >= 2 {
            return f64::from(quantize_slider_ticks(
                raw as f32,
                r.min() as f32,
                r.max() as f32,
                r.step().unwrap_or(0.0) as f32,
                tc,
                true,
            ));
        }
        #[cfg(not(feature = "slider"))]
        let _ = tc;
        r.quantize(raw)
    };
    let current = CopyProp::from_derived(move || quantize_input(value_copy.get()));
    let field_text = move || {
        FieldText::new(&field_base_id("nv-slider", id_copy, tid_copy), label_copy, a11y_copy)
            .with_messages(helper_copy, error_copy)
    };

    #[cfg(feature = "slider")]
    let native = {
        let name = name.clone();
        let with = with.clone();
        move || {
            let field = field_text();
            let mut mods = with.call();
            mods.push(field.labelled_by_aria());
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
                .style(style_copy)
                .neutral_value(neutral_copy)
                .tick_count(tick_count_copy)
                .snap_to_ticks(snap_to_ticks_copy)
                .id(id_copy)
                .aria_describedby(field.described_by(Some(aria_desc_copy), None))
                .accessibility_label(a11y_copy)
                .test_id(tid_copy)
                // A horizontal slider spans its field, as the drawn track does.
                .nv_style(move || {
                    (orientation_copy.get() == Orientation::Horizontal)
                        .then(|| TypedStyle::new().width_pct(100.0))
                })
                .with(mods);
            if let Some(n) = name.clone() {
                native = native.name(n);
            }
            if let Some(cb) = on_change {
                native = native.on_change(cb);
            }
            if let Some(cb) = on_commit {
                native = native.on_commit(cb);
            }
            if has_flanking || on_stretch.is_some() {
                native = native.on_stretch(Callback::new(move |s: f64| {
                    stretch_sig.set(s as f32);
                    if let Some(cb) = on_stretch {
                        let _ = cb.try_call(s);
                    }
                }));
            }
            native.build()
        }
    };

    let drawn_slots = slots.clone();
    let drawn = move || {
        let SliderSlots { track: slot_track, rail: slot_rail, fill: slot_fill, thumb: slot_thumb, .. } =
            drawn_slots.clone();
        let name = name.clone();
        let tip_ctx = use_tooltip_trigger();
        let field = field_text();
        let base_id = field.base_id().to_owned();
        let track_id = untrack(|| id_copy.get())
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("{base_id}-track"), Cow::into_owned);
        let track_tid = format!("{base_id}-track");
        let thumb_tid = format!("{base_id}-thumb");

        use_form_value(
            name.clone(),
            TextProp::Derived(Box::new(move || Cow::Owned(range.get().format(current.get())))),
            false,
            move |draft| {
                if let Ok(v) = draft.trim().parse::<f64>()
                    && let Some(handler) = on_change
                {
                    let q = untrack(|| quantize_input(v));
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
        // A finished interaction: a released drag, a key step, an assistive-technology set.
        let commit = move |value: f64| {
            if let Some(handler) = on_commit {
                let _ = handler.try_call(value);
            }
        };

        let apply_norm = move |norm_x: Option<f32>, norm_y: Option<f32>| {
            let is_vertical = untrack(|| orientation_copy.get()) == Orientation::Vertical;
            let is_rtl = untrack(|| use_is_rtl(direction_copy.get()));
            let invert_axis = is_vertical || is_rtl;
            let norm = if is_vertical { norm_y } else { norm_x };
            if let Some(n) = norm {
                let next = untrack(|| {
                    let raw = range.get().value_from_norm(n, invert_axis);
                    quantize_input(raw)
                });
                emit(next);
                if untrack(|| style_copy.get()) == SliderStyle::Fluid {
                    let st = fluid_stretch_for_norm(n, invert_axis);
                    if (st - untrack(|| stretch_sig.get())).abs() > 1e-4 {
                        stretch_sig.set(st);
                        if let Some(cb) = on_stretch {
                            let _ = cb.try_call(f64::from(st));
                        }
                    }
                }
            }
        };

        let merged_desc = field.described_by(Some(aria_desc_copy), tip_ctx);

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

        let track = Node::new()
                    .debug_id(track_id)
                    .test_id(track_tid)
                    .data_slot("slider-track")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Slider)
                            .label(field.name())
                            .labelled_by(field.labelled_by())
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
                    .on_blur(move |_| {
                        TooltipTriggerContext::notify_blur(tip_ctx);
                        reset_fluid_interaction();
                    })
                    .on_pan(move |pan| {
                        if untrack(|| disabled_copy.get()) {
                            reset_fluid_interaction();
                            return;
                        }
                        match pan.phase {
                            PanPhase::Start => {
                                dragging_sig.set(true);
                                apply_norm(pan.norm_x, pan.norm_y);
                            }
                            PanPhase::Move => apply_norm(pan.norm_x, pan.norm_y),
                            PanPhase::End | PanPhase::Cancel => {
                                reset_fluid_interaction();
                                commit(untrack(|| current.get()));
                            }
                        }
                    })
                    .on_custom("setnumericvalue", move |cx| {
                        if !untrack(|| disabled_copy.get())
                            && let Some(v) = custom_event_f64(cx.event())
                        {
                            let q = untrack(|| quantize_input(v));
                            emit(q);
                            commit(q);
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
                                let tc = tick_count_copy.get();
                                match action {
                                    SliderKeyStep::Steps(d) => {
                                        if snap_to_ticks_copy.get() && tc >= 2 {
                                            step_by_ticks(cur, r.min(), r.max(), tc, d)
                                        } else {
                                            r.step_by(cur, d)
                                        }
                                    }
                                    SliderKeyStep::ToMin => r.min(),
                                    SliderKeyStep::ToMax => r.max(),
                                }
                            });
                            emit(next);
                            commit(next);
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
                                let mut s = slider_rail_style(&theme, m, is_vertical);
                                if style_copy.get() == SliderStyle::Fluid {
                                    s = apply_fluid_rail_style(
                                        s,
                                        &theme,
                                        is_vertical,
                                        use_is_rtl(direction_copy.get()),
                                        dragging_sig.get(),
                                        stretch_sig.get(),
                                    );
                                }
                                s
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
                                        let r = range.get();
                                        let pct = r.percent(current.get());
                                        #[cfg(feature = "slider")]
                                        let (start_pct, len_pct) = {
                                            let nf = slider_neutral_fraction(
                                                neutral_copy.get().map(|v| v as f32),
                                                r.min() as f32,
                                                r.max() as f32,
                                            );
                                            let (s0, s1) = slider_fill_span(pct / 100.0, nf);
                                            (s0 * 100.0, (s1 - s0) * 100.0)
                                        };
                                        #[cfg(not(feature = "slider"))]
                                        let (start_pct, len_pct) = (0.0, pct);
                                        slider_fill_style(&theme, start_pct, len_pct, is_vertical, is_rtl)
                                    }),
                            )
                            .child(slider_ticks_layer(
                                tick_count_copy,
                                range,
                                current,
                                neutral_copy,
                                orientation_copy,
                                direction_copy,
                            ))
                            .child(slider_neutral_marker_layer(
                                range,
                                neutral_copy,
                                orientation_copy,
                                direction_copy,
                            )),
                    )
                    .child(Show::new(
                        CopyProp::from_derived(move || style_copy.get() != SliderStyle::Fluid),
                        move || {
                            let thumb_tid = thumb_tid.clone();
                            let slot_thumb = slot_thumb.clone();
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
                                })
                        },
                    ));
        AnyView::new((track, hidden_field))
    };

    #[cfg(feature = "slider")]
    let (is_native, control) = (
        crate::presentation::native_leaf_when::<nativeview_slider::Slider>(presentation),
        AnyView::new(crate::presentation::leaf_presentation::<nativeview_slider::Slider, _, _>(
            presentation,
            native,
            drawn,
        )),
    );
    #[cfg(not(feature = "slider"))]
    let (is_native, control) = {
        let _ = presentation;
        (|| false, drawn())
    };

    let field = field_text();
    let SliderSlots { root, label, value, helper, error, .. } = slots;
    let base_id = field.base_id().to_owned();
    let value_tid = format!("{base_id}-value");
    let control = wrap_flanking_slots(
        control,
        leading,
        trailing,
        stretch_sig,
        orientation_copy,
        direction_copy,
    );
    // `drawn`: the root carries the control's base test id and `with` (a native leaf carries them itself).
    AnyView::new(
        field_root(
            "slider",
            move || merge_slot_and_class(resolve_slider().root, root.clone(), class_copy.get()),
            nv_style_copy,
        )
        .test_id(OptTextProp::Derived(Box::new(move || {
            (!is_native()).then(|| Cow::Owned(base_id.clone()))
        })))
        .when(Prop::Derived(Box::new(move || !is_native())), move || with.call())
        .child(slider_header(
            &field,
            show_value_copy,
            move || {
                value_text_copy
                    .get()
                    .unwrap_or_else(|| Cow::Owned(range.get().format_display(current.get())))
            },
            value_tid,
            move || resolve_slider().label.merge(label.clone()),
            move || resolve_slider().value.merge(value.clone()),
        ))
        .child(control)
        .child(field.message_view(
            ["slider-error", "slider-helper"],
            move || resolve_slider().error.merge(error.clone()),
            move || resolve_slider().helper.merge(helper.clone()),
        )),
    )
}

/// The label and, with `show_value`, the current value above a slider. Both are hidden from
/// assistive technology: the slider carries them itself (`aria-label`, `aria-valuetext`).
fn slider_header<T, L, V>(
    field: &FieldText,
    show_value: CopyProp<bool>,
    value_text: T,
    value_tid: String,
    label_class: L,
    value_class: V,
) -> impl View + use<T, L, V>
where
    T: Fn() -> Cow<'static, str> + Clone + 'static,
    L: Fn() -> StyleSpec + Clone + 'static,
    V: Fn() -> StyleSpec + Clone + 'static,
{
    let label = field.label_view("slider-label", label_class, None);
    let value = Show::new(show_value, move || {
        let value_text = value_text.clone();
        Text(move || value_text())
            .test_id(value_tid.clone())
            .data_slot("slider-value")
            .class(value_class.clone())
            .aria(AriaProps::new().hidden(true))
    });
    ScaledRow::builder()
        .nv_style(TypedStyle::new().flex_shrink(0.0))
        .children((label, value))
        .build()
}
