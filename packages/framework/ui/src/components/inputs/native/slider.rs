//! Public [`NativeSlider`] primitive emitting a zero-child [`LeafNode`] carrying `nv.slider`.
//!
//! Works uniformly across native hosts (`SliderEvent::{Change, Commit}`), Web (`<input type="range">`),
//! Skia (`SliderSkiaSystem` + capture-owner `TARGET_LOCAL_NORM` pointer drag), APG keyboard
//! (`Arrow*` / `PageUp` / `PageDown` / `Home` / `End`), and AccessKit `setnumericvalue` with zero
//! text-entry rows (`[INV:slider-no-text-input]`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::num::saturating_f32;
use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, StoredValue, create_effect, untrack};
use nativeview_slider::policy::{slider_default_length, slider_fluid_stretch_limit};
pub use nativeview_slider::{Slider as SliderTable, SliderEvent, SliderStyle, SliderValue};
use nativeview_slider::{decode_slider_value, quantize_slider_ticks, rubber_band_stretch};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, AriaTriState, Interaction, PointerCaptureMode,
};
use nativeview_view::{
    AriaProps, CustomEventModifier, LeafNode, ModifierList, OptProp, OptTextProp, Prop, TextProp,
    TypedEventModifier, View, component, table_value,
};

use crate::components::inputs::form_view::use_form_value;
use crate::components::inputs::slider_fluid::{apply_fluid_stretch_transform, step_by_ticks};
use crate::components::interactive::{InteractionProps, custom_event_f64};
use crate::components::pan::{PanPhase, pan_modifier};
use crate::components::tooltip::{
    TooltipTriggerContext, apply_tooltip_disabled_pointer_events, merge_aria_describedby,
    use_tooltip_trigger,
};
use crate::focus::Orientation;
use crate::parts::use_is_rtl;
use nativeview_primitives::slider::{
    SliderKeyStep, SliderRange, parse_slider_key, slider_invert_axis,
};

/// Native OS slider primitive emitting a child-free [`LeafNode`] carrying `nv.slider`.
///
/// Web renders `<input type="range">` forwarding `input` -> `SliderEvent::Change` and `change` ->
/// `SliderEvent::Commit`, Skia renders via `SliderSkiaSystem` and supports direct pointer drag,
/// and all backends handle APG keyboard navigation and AccessKit `setnumericvalue`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeSlider(
    value: Prop<f64>,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 0.0)] step: Prop<f64>,
    #[prop(default = 10)] page_steps: Prop<i32>,
    #[prop(default = Orientation::Horizontal)] orientation: Prop<Orientation>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] value_text: OptTextProp,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] style: Prop<SliderStyle>,
    #[prop(default)] neutral_value: OptProp<f64>,
    #[prop(default = 0u16)] tick_count: Prop<u16>,
    #[prop(default = false)] snap_to_ticks: Prop<bool>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_stretch: Option<Callback<f64>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let tip_target_id = TooltipTriggerContext::resolve_target_id(&id, &test_id);
    let value_copy = value.into_copy();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let page_steps_copy = page_steps.into_copy();
    let orientation_copy = orientation.into_copy();
    let direction_copy = direction.into_copy();
    let disabled_copy = disabled.into_copy();
    let label_copy = label.into_copy();
    let value_text_copy = value_text.into_copy();
    let tint_copy = tint.into_copy();
    let style_copy = style.into_copy();
    let neutral_copy = neutral_value.into_copy();
    let tick_count_copy = tick_count.into_copy();
    let snap_to_ticks_copy = snap_to_ticks.into_copy();
    let focusable_copy = focusable.into_copy();
    let tab_index_copy = tab_index.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    // Derive RTL during component setup so event closures never query ambient `Locale` outside setup.
    let is_rtl = CopyProp::from_derived(move || use_is_rtl(direction_copy.get()));

    let range = CopyProp::from_derived(move || {
        SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get())
    });
    let quantize_input = move |raw: f64| -> f64 {
        let r = range.get();
        let tc = tick_count_copy.get();
        if snap_to_ticks_copy.get() && tc >= 2 {
            f64::from(quantize_slider_ticks(
                saturating_f32(raw),
                saturating_f32(r.min()),
                saturating_f32(r.max()),
                saturating_f32(r.step().unwrap_or(0.0)),
                tc,
                true,
            ))
        } else {
            r.quantize(raw)
        }
    };
    let current = CopyProp::from_derived(move || quantize_input(value_copy.get()));

    let mut mods = ModifierList::new();
    let slider_row = Prop::Derived(Box::new(move || {
        let r = range.get();
        SliderValue {
            value: saturating_f32(current.get()),
            min: saturating_f32(r.min()),
            max: saturating_f32(r.max()),
            step: saturating_f32(r.step().unwrap_or(0.0)),
            disabled: disabled_copy.get(),
            vertical: orientation_copy.get() == Orientation::Vertical,
            label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
            tint: tint_copy.get().map(nativeview_store::Rgba::from),
            style: style_copy.get(),
            neutral_value: neutral_copy.get().map(saturating_f32),
            tick_count: tick_count_copy.get(),
            snap_to_ticks: snap_to_ticks_copy.get(),
        }
    }));
    mods.push(table_value::<SliderValue, _>(slider_row));

    if let Some(field_name) = name {
        let submitted = TextProp::Derived(Box::new(move || {
            if disabled_copy.get() {
                Cow::Borrowed("")
            } else {
                Cow::Owned(range.get().format(current.get()))
            }
        }));
        use_form_value(
            Some(field_name.clone()),
            submitted,
            false,
            disabled_copy,
            move |draft| {
                if let Ok(v) = draft.trim().parse::<f64>() {
                    let q = untrack(|| quantize_input(v));
                    if let Some(cb) = on_change {
                        let _ = cb.try_call(q);
                    }
                    if let Some(cb) = on_commit {
                        let _ = cb.try_call(q);
                    }
                }
            },
        );
        let form_mods = crate::parts::html_invoker_mod(
            OptTextProp::default(),
            OptTextProp::Static(Some(Cow::Owned(field_name))),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
        );
        mods.extend_list(form_mods);
    }

    mods.extend_list(with);

    let emit_change = move |next: f64| {
        if let Some(cb) = on_change
            && next != untrack(|| current.get())
        {
            let _ = cb.try_call(next);
        }
    };
    let emit_commit = move |next: f64| {
        if let Some(cb) = on_commit {
            let _ = cb.try_call(next);
        }
    };
    let emit_stretch = move |stretch_px: f64| {
        if let Some(cb) = on_stretch {
            let _ = cb.try_call(stretch_px);
        }
    };

    let a11y_label = OptTextProp::Derived(Box::new(move || {
        a11y_copy
            .get()
            .filter(|s| !s.is_empty())
            .or_else(|| label_copy.get())
    }));
    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc_copy.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let has_value_handler = on_change.is_some() || on_commit.is_some() || on_stretch.is_some();

    let is_web = nativeview_style::PlatformKind::runtime().is_web();
    let dragging_sig = LocalSignal::new(false);
    let stretch_sig = LocalSignal::new(0.0f32);
    let inter_props = InteractionProps::new()
        .disabled(disabled_copy)
        .focusable(focusable_copy)
        .tab_index(move || tab_index_copy.get());
    let inter_props = if !is_web && has_value_handler {
        inter_props.capture_mode(move || {
            if disabled_copy.get() {
                PointerCaptureMode::None
            } else {
                PointerCaptureMode::OnPrimaryDown
            }
        })
    } else {
        inter_props
    };

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Slider)
                .label(a11y_label)
                .described_by(merged_desc)
                .orientation(move || {
                    Some(if orientation_copy.get() == Orientation::Vertical {
                        AriaOrientation::Vertical
                    } else {
                        AriaOrientation::Horizontal
                    })
                })
                .pressed(move || (!is_web && dragging_sig.get()).then_some(AriaTriState::True))
                .value_min(move || Some(saturating_f32(range.get().min())))
                .value_max(move || Some(saturating_f32(range.get().max())))
                .value_now(move || Some(saturating_f32(current.get())))
                .value_text(OptTextProp::Derived(Box::new(move || {
                    value_text_copy.get()
                }))),
        )
        .with(inter_props);

    let needs_style = nv_style_copy.is_reactive()
        || nv_style_copy.get().is_some()
        || direction_copy.is_reactive()
        || direction_copy.get().is_some()
        || untrack(|| is_rtl.get())
        || tip_ctx.is_some()
        || (!is_web && (style_copy.is_reactive() || style_copy.get() == SliderStyle::Fluid));
    if needs_style {
        node = node.style(move || {
            let mut base = TypedStyle::new();
            if let Some(dir) = direction_copy.get() {
                base = base.direction(dir);
            } else if is_rtl.get() {
                base = base.direction(LayoutDirection::Rtl);
            }
            if !is_web && style_copy.get() == SliderStyle::Fluid {
                base = apply_fluid_stretch_transform(
                    base,
                    orientation_copy.get() == Orientation::Vertical,
                    is_rtl.get(),
                    stretch_sig.get(),
                );
            }
            let merged = base.merge_opt(nv_style_copy.get().as_ref());
            apply_tooltip_disabled_pointer_events(merged, disabled_copy.get(), tip_ctx)
        });
    }

    node = node.with(mods);

    if tip_ctx.is_some() {
        node = node.on_focus(move |_| {
            TooltipTriggerContext::notify_focus_target(
                tip_ctx,
                untrack(|| disabled_copy.get()),
                tip_target_id.clone(),
            );
        });
    }
    if tip_ctx.is_some() || (!is_web && has_value_handler) {
        node = node.on_blur(move |_| {
            TooltipTriggerContext::notify_blur(tip_ctx);
            if !is_web {
                if untrack(|| dragging_sig.get()) {
                    dragging_sig.set(false);
                }
                if untrack(|| stretch_sig.get()).abs() > 1e-4 {
                    stretch_sig.set(0.0);
                    emit_stretch(0.0);
                }
            }
        });
    }

    if has_value_handler {
        let last_stretch = StoredValue::new(0.0f64);
        create_effect(move || {
            let is_dis = disabled_copy.get();
            let is_fluid = style_copy.get() == SliderStyle::Fluid;
            if is_dis || !is_fluid {
                if untrack(|| dragging_sig.get()) {
                    dragging_sig.set(false);
                }
                if untrack(|| stretch_sig.get()).abs() > 1e-4 {
                    stretch_sig.set(0.0);
                }
                if last_stretch.get().abs() > 1e-4 {
                    last_stretch.set(0.0);
                    emit_stretch(0.0);
                }
            }
        });
        if on_stretch.is_some() {
            node = node.with(TypedEventModifier::<SliderTable> {
                event: SliderEvent::Stretch,
                listener: Rc::new(move |cx| {
                    if let Some(raw) = decode_slider_value(cx.event().payload()[0]) {
                        let v = f64::from(raw);
                        if !untrack(|| disabled_copy.get()) || v == 0.0 {
                            last_stretch.set(v);
                            emit_stretch(v);
                        }
                    }
                }),
            });
        }
        let active = Prop::Derived(Box::new(move || !disabled_copy.get()));
        node = node.when(active, move || {
            let change_mod = TypedEventModifier::<SliderTable> {
                event: SliderEvent::Change,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    if let Some(raw) = decode_slider_value(cx.event().payload()[0]) {
                        let q = untrack(|| quantize_input(f64::from(raw)));
                        emit_change(q);
                    }
                }),
            };
            let commit_mod = TypedEventModifier::<SliderTable> {
                event: SliderEvent::Commit,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    if let Some(raw) = decode_slider_value(cx.event().payload()[0]) {
                        let q = untrack(|| quantize_input(f64::from(raw)));
                        emit_change(q);
                        emit_commit(q);
                    }
                }),
            };
            let a11y_mod = CustomEventModifier {
                name: Cow::Borrowed("setnumericvalue"),
                listener: Rc::new(move |cx| {
                    if !untrack(|| disabled_copy.get())
                        && let Some(v) = custom_event_f64(cx.event())
                    {
                        let q = untrack(|| quantize_input(v));
                        emit_change(q);
                        emit_commit(q);
                    }
                }),
            };
            let key_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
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
                    let rtl = untrack(|| is_rtl.get());
                    let ps = untrack(|| page_steps_copy.get());
                    if let Some(action) = parse_slider_key(ev.key(), is_vertical, rtl, ps) {
                        cx.prevent_default();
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
                        emit_change(next);
                        emit_commit(next);
                    }
                }),
            };

            let mut list = ModifierList::new();
            list.push(change_mod);
            list.push(commit_mod);
            list.push(a11y_mod);
            list.push(key_mod);
            if !is_web {
                let last_drag = StoredValue::new(None::<f64>);
                let value_and_stretch_from_pan =
                    move |norm_x: Option<f32>, norm_y: Option<f32>| -> Option<(f64, f64)> {
                        let orient = untrack(|| orientation_copy.get());
                        let is_vertical = orient == Orientation::Vertical;
                        let rtl = untrack(|| is_rtl.get());
                        let invert_axis = slider_invert_axis(orient, rtl);
                        let norm = if is_vertical { norm_y } else { norm_x }?;
                        let val = untrack(|| {
                            let raw = range.get().value_from_norm(norm, invert_axis);
                            quantize_input(raw)
                        });
                        let stretch = if untrack(|| style_copy.get()) == SliderStyle::Fluid {
                            let signed_norm = if invert_axis { 1.0 - norm } else { norm };
                            let overscroll_norm = if signed_norm < 0.0 {
                                signed_norm
                            } else if signed_norm > 1.0 {
                                signed_norm - 1.0
                            } else {
                                0.0
                            };
                            f64::from(rubber_band_stretch(
                                overscroll_norm * slider_default_length(),
                                slider_fluid_stretch_limit(),
                            ))
                        } else {
                            0.0
                        };
                        Some((val, stretch))
                    };
                list.push(pan_modifier(move |pan| {
                    if untrack(|| disabled_copy.get()) {
                        last_drag.set(None);
                        if untrack(|| dragging_sig.get()) {
                            dragging_sig.set(false);
                        }
                        if untrack(|| stretch_sig.get()).abs() > 1e-4 {
                            stretch_sig.set(0.0);
                        }
                        if last_stretch.get().abs() > 1e-4 {
                            last_stretch.set(0.0);
                            emit_stretch(0.0);
                        }
                        return;
                    }
                    match pan.phase {
                        PanPhase::Start | PanPhase::Move => {
                            if matches!(pan.phase, PanPhase::Start) {
                                dragging_sig.set(true);
                            }
                            if let Some((next, stretch)) =
                                value_and_stretch_from_pan(pan.norm_x, pan.norm_y)
                            {
                                last_drag.set(Some(next));
                                emit_change(next);
                                if (stretch as f32 - untrack(|| stretch_sig.get())).abs() > 1e-4 {
                                    stretch_sig.set(stretch as f32);
                                }
                                if (stretch - last_stretch.get()).abs() > 1e-4 {
                                    last_stretch.set(stretch);
                                    emit_stretch(stretch);
                                }
                            }
                        }
                        PanPhase::End => {
                            let final_val = value_and_stretch_from_pan(pan.norm_x, pan.norm_y)
                                .map(|(v, _)| v)
                                .or_else(|| last_drag.get());
                            last_drag.set(None);
                            if untrack(|| dragging_sig.get()) {
                                dragging_sig.set(false);
                            }
                            if untrack(|| stretch_sig.get()).abs() > 1e-4 {
                                stretch_sig.set(0.0);
                            }
                            if last_stretch.get().abs() > 1e-4 {
                                last_stretch.set(0.0);
                                emit_stretch(0.0);
                            }
                            if let Some(next) = final_val {
                                emit_change(next);
                                emit_commit(next);
                            }
                        }
                        PanPhase::Cancel => {
                            last_drag.set(None);
                            if untrack(|| dragging_sig.get()) {
                                dragging_sig.set(false);
                            }
                            if untrack(|| stretch_sig.get()).abs() > 1e-4 {
                                stretch_sig.set(0.0);
                            }
                            if last_stretch.get().abs() > 1e-4 {
                                last_stretch.set(0.0);
                                emit_stretch(0.0);
                            }
                        }
                    }
                }));
            }
            list
        });
    }

    node
}
