//! Public [`NativeStepper`] primitive emitting a zero-child [`LeafNode`] carrying `nv.stepper`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::num::saturating_f32;
use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{Callback, CopyProp, StoredValue, untrack};
pub use nativeview_stepper::{Stepper as StepperTable, StepperEvent, StepperValue};
use nativeview_stepper::{
    clamp_stepper_value, decode_stepper_value, normalize_stepper_bounds, normalize_stepper_step,
    resolve_stepper_nav_key, step_stepper_value,
};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, Interaction};
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, TextProp, TypedEventModifier,
    View, component, table_value,
};

use crate::components::inputs::form_view::use_form_value;
use crate::components::interactive::InteractionProps;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};
use crate::parts::use_is_rtl;

/// Native OS stepper primitive emitting a child-free [`LeafNode`] carrying `nv.stepper`.
///
/// Web renders `<div class="nv nv-stepper" role="group">` with two `<button>` children (`−`/`+`),
/// Skia paints via `StepperSkiaSystem`, and caller-supplied `nv_style` forwards directly onto the
/// node with zero forced `Visual` rows or unconditional `min_*` floors.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeStepper(
    #[prop(default = 0.0)] value: Prop<f64>,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = false)] wraps: Prop<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<f64>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let tip_target_id =
        crate::components::tooltip::TooltipTriggerContext::resolve_target_id(&id, &test_id);
    let value_copy = value.into_copy();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let wraps_copy = wraps.into_copy();
    let direction_copy = direction.into_copy();
    let disabled_copy = disabled.into_copy();
    let label_copy = label.into_copy();
    let tint_copy = tint.into_copy();
    let focusable_copy = focusable.into_copy();
    let tab_index_copy = tab_index.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let is_rtl = CopyProp::from_derived(move || {
        let explicit_dir = direction_copy
            .get()
            .or_else(|| nv_style_copy.get().and_then(|s| s.direction_value()));
        use_is_rtl(explicit_dir)
    });

    let bounds = CopyProp::from_derived(move || {
        let min_v = min_copy.get();
        let max_v = max_copy.get();
        if !min_v.is_finite() || !max_v.is_finite() {
            (0.0_f32, 0.0_f32)
        } else {
            normalize_stepper_bounds(saturating_f32(min_v), saturating_f32(max_v))
        }
    });
    let current_f32 = CopyProp::from_derived(move || {
        let (lo, hi) = bounds.get();
        clamp_stepper_value(saturating_f32(value_copy.get()), lo, hi)
    });

    let mut mods = ModifierList::new();
    let stepper_row = Prop::Derived(Box::new(move || {
        let (lo, hi) = bounds.get();
        let a11y_label = a11y_copy
            .get()
            .filter(|s| !s.is_empty())
            .or_else(|| label_copy.get());
        StepperValue {
            value: current_f32.get(),
            min: lo,
            max: hi,
            step: normalize_stepper_step(saturating_f32(step_copy.get())),
            wraps: wraps_copy.get(),
            disabled: disabled_copy.get(),
            label: a11y_label.map(Cow::into_owned).unwrap_or_default(),
            tint: tint_copy.get().map(nativeview_store::Rgba::from),
        }
    }));
    mods.push(table_value::<StepperValue, _>(stepper_row));

    if let Some(field_name) = name {
        let submitted = TextProp::Derived(Box::new(move || {
            if disabled_copy.get() {
                Cow::Borrowed("")
            } else {
                Cow::Owned(format!("{}", current_f32.get()))
            }
        }));
        use_form_value(
            Some(field_name.clone()),
            submitted,
            true,
            disabled_copy,
            move |draft| {
                if let Ok(v) = draft.trim().parse::<f64>()
                    && v.is_finite()
                {
                    let (lo, hi) = untrack(|| bounds.get());
                    let clamped = f64::from(clamp_stepper_value(saturating_f32(v), lo, hi));
                    if let Some(cb) = on_change {
                        let _ = cb.try_call(clamped);
                    }
                    if let Some(cb) = on_commit {
                        let _ = cb.try_call(clamped);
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

    let a11y_label = OptTextProp::Derived(Box::new(move || {
        a11y_copy
            .get()
            .filter(|s| !s.is_empty())
            .or_else(|| label_copy.get())
    }));
    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc_copy.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(a11y_label)
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(focusable_copy)
                .tab_index(move || tab_index_copy.get()),
        );

    let needs_style = nv_style_copy.is_reactive()
        || nv_style_copy.get().is_some()
        || direction_copy.is_reactive()
        || direction_copy.get().is_some()
        || untrack(|| is_rtl.get())
        || tip_ctx.is_some();
    if needs_style {
        node = node.style(move || {
            let mut base = nv_style_copy.get().unwrap_or_default();
            if let Some(dir) = direction_copy.get() {
                base = base.direction(dir);
            } else if base.direction_value().is_none() && is_rtl.get() {
                base = base.direction(LayoutDirection::Rtl);
            }
            apply_tooltip_disabled_pointer_events(base, disabled_copy.get(), tip_ctx)
        });
    }

    node = node.with(mods);

    if let Some(tip) = tip_ctx {
        node = node
            .on_blur(move |_| {
                let _ = tip.on_blur.try_call(());
            })
            .when(
                move || !disabled_copy.get(),
                move || {
                    let target = tip_target_id.clone();
                    TypedEventModifier::<Interaction> {
                        event: nativeview_abi::InteractionEvent::Focus,
                        listener: Rc::new(move |_| {
                            let _ = tip.on_focus_target.try_call(target.clone());
                        }),
                    }
                },
            );
    }

    let last_change: StoredValue<Option<f32>> = StoredValue::new(None);
    let emit_change = move |next: f32| {
        let cur = untrack(|| current_f32.get());
        if let Some(cb) = on_change
            && next != cur
        {
            let _ = cb.try_call(f64::from(next));
        }
    };
    let emit_commit = move |next: f32| {
        if let Some(cb) = on_commit {
            let _ = cb.try_call(f64::from(next));
        }
    };

    if on_change.is_some() {
        node = node.when(
            Prop::Derived(Box::new(move || !disabled_copy.get())),
            move || TypedEventModifier::<StepperTable> {
                event: StepperEvent::Change,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let Some(raw) = decode_stepper_value(cx.event().payload()[0]) else {
                        return;
                    };
                    let (lo, hi) = untrack(|| bounds.get());
                    let next = clamp_stepper_value(raw, lo, hi);
                    emit_change(next);
                    last_change.set(Some(next));
                }),
            },
        );
    }

    if on_commit.is_some() || on_change.is_some() {
        node = node.when(
            Prop::Derived(Box::new(move || !disabled_copy.get())),
            move || TypedEventModifier::<StepperTable> {
                event: StepperEvent::Commit,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let Some(raw) = decode_stepper_value(cx.event().payload()[0]) else {
                        return;
                    };
                    let (lo, hi) = untrack(|| bounds.get());
                    let next = clamp_stepper_value(raw, lo, hi);
                    let dup = last_change.get() == Some(next);
                    last_change.set(None);
                    if !dup {
                        emit_change(next);
                    }
                    emit_commit(next);
                }),
            },
        );
    }

    if !nativeview_style::PlatformKind::runtime().is_web()
        && (on_change.is_some() || on_commit.is_some())
    {
        node = node.when(
            Prop::Derived(Box::new(move || !disabled_copy.get())),
            move || {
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
                        let key = ev.key();
                        let mapped_key = match key {
                            "+" | "=" => "ArrowUp",
                            "-" => "ArrowDown",
                            "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home"
                            | "End" => key,
                            _ => return,
                        };
                        cx.prevent_default();
                        cx.stop_propagation();
                        let next = untrack(|| {
                            let (lo, hi) = bounds.get();
                            let cur = current_f32.get();
                            let st = normalize_stepper_step(saturating_f32(step_copy.get()));
                            let wraps = wraps_copy.get();
                            let rtl = is_rtl.get();
                            resolve_stepper_nav_key(mapped_key, cur, lo, hi, st, wraps, rtl)
                        });
                        if let Some(next_val) = next {
                            last_change.set(None);
                            emit_change(next_val);
                            emit_commit(next_val);
                        }
                    }),
                };

                let ptr_mod = TypedEventModifier::<Interaction> {
                    event: InteractionEvent::PointerDown,
                    listener: Rc::new(move |cx| {
                        let ev = cx.event();
                        if untrack(|| disabled_copy.get()) || ev.pointer_button() != 0 {
                            return;
                        }
                        let Some(norm_x) = ev
                            .target_norm_x()
                            .filter(|x| x.is_finite() && (0.0..=1.0).contains(x))
                        else {
                            return;
                        };
                        let rtl = untrack(|| is_rtl.get());
                        let in_left = norm_x < 0.5;
                        let delta = if in_left != rtl { -1 } else { 1 };
                        let next = untrack(|| {
                            let (lo, hi) = bounds.get();
                            let cur = current_f32.get();
                            let st = normalize_stepper_step(saturating_f32(step_copy.get()));
                            let wraps = wraps_copy.get();
                            step_stepper_value(cur, lo, hi, st, wraps, delta)
                        });
                        if let Some(next_val) = next {
                            last_change.set(None);
                            emit_change(next_val);
                            emit_commit(next_val);
                        }
                    }),
                };

                (key_mod, ptr_mod)
            },
        );
    }

    node
}
