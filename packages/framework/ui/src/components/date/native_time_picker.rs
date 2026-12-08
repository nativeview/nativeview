//! Public [`NativeTimePicker`] primitive emitting a zero-child [`LeafNode`] carrying
//! `nv.time_picker`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::ColorRgba;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::InteractionEvent;
use nativeview_i18n::CalendarTime;
use nativeview_reactive::{Callback, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
pub use nativeview_time_picker::{TimePicker as TimePickerTable, TimePickerEvent, TimePickerValue};
use nativeview_time_picker::{
    TIME_NONE, clamp_time, decode_time_payload, format_iso_time, normalize_step_seconds,
    normalize_time_bounds, pack_time, parse_iso_time, shows_seconds, unpack_time,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_time_picker::step_time_seconds;
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, TextProp, TypedEventModifier,
    View, component, table_value,
};

use crate::components::inputs::form_view::use_form_value;
use crate::components::interactive::InteractionProps;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};

#[inline]
fn calendar_time_to_secs(time: Option<CalendarTime>) -> i32 {
    time.and_then(|t| pack_time(t.hour, t.minute, t.second))
        .unwrap_or(TIME_NONE)
}

#[inline]
fn secs_to_calendar_time(secs: i32) -> Option<CalendarTime> {
    unpack_time(secs).and_then(|(h, m, s)| CalendarTime::new(h, m, s).ok())
}

/// Native OS time picker primitive emitting a child-free [`LeafNode`] carrying `nv.time_picker`.
///
/// Web renders native `<input type="time">` with controlled snapback, Skia paints via
/// `TimePickerSkiaSystem`, and caller-supplied `nv_style` forwards directly onto the node with
/// zero forced `Visual` rows or unconditional `min_*` floors.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeTimePicker(
    #[prop(default)] value: OptProp<CalendarTime>,
    #[prop(default)] min_time: OptProp<CalendarTime>,
    #[prop(default)] max_time: OptProp<CalendarTime>,
    #[prop(default = 60)] step_seconds: Prop<u32>,
    #[prop(default = false)] use_24h: Prop<bool>,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<Option<CalendarTime>>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let value_copy = value.into_copy();
    let min_copy = min_time.into_copy();
    let max_copy = max_time.into_copy();
    let step_copy = step_seconds.into_copy();
    let use_24h_copy = use_24h.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let disabled_copy = disabled.into_copy();
    let tint_copy = tint.into_copy();
    let focusable_copy = focusable.into_copy();
    let tab_index_copy = tab_index.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let tp_row = Prop::Derived(Box::new(move || {
        let (min_s, max_s) = normalize_time_bounds(
            calendar_time_to_secs(min_copy.get()),
            calendar_time_to_secs(max_copy.get()),
        );
        let val_s = calendar_time_to_secs(value_copy.get());
        TimePickerValue {
            value: val_s,
            min: min_s,
            max: max_s,
            step_seconds: normalize_step_seconds(step_copy.get()),
            use_24h: use_24h_copy.get(),
            disabled: disabled_copy.get(),
            placeholder: placeholder_copy.get().map(Cow::into_owned).unwrap_or_default(),
            label: a11y_copy.get().map(Cow::into_owned).unwrap_or_default(),
            tint: tint_copy.get().map(nativeview_store::Rgba::from),
        }
    }));
    mods.push(table_value::<TimePickerValue, _>(tp_row));

    if let Some(field_name) = name {
        let submitted = TextProp::Derived(Box::new(move || {
            if disabled_copy.get() {
                return Cow::Borrowed("");
            }
            let (lo, hi) = normalize_time_bounds(
                calendar_time_to_secs(min_copy.get()),
                calendar_time_to_secs(max_copy.get()),
            );
            let secs = clamp_time(calendar_time_to_secs(value_copy.get()), lo, hi);
            let with_secs = shows_seconds(step_copy.get());
            let mut buf = [0u8; 8];
            format_iso_time(secs, with_secs, &mut buf)
                .map(|s| Cow::Owned(s.to_owned()))
                .unwrap_or(Cow::Borrowed(""))
        }));
        use_form_value(Some(field_name.clone()), submitted, true, move |draft| {
            let trimmed = draft.trim();
            if trimmed.is_empty() {
                if let Some(handler) = on_change {
                    let _ = handler.try_call(None);
                }
            } else if let Some(parsed) = parse_iso_time(trimmed) {
                let (lo, hi) = untrack(|| {
                    normalize_time_bounds(
                        calendar_time_to_secs(min_copy.get()),
                        calendar_time_to_secs(max_copy.get()),
                    )
                });
                let clamped = secs_to_calendar_time(clamp_time(parsed, lo, hi));
                if let Some(handler) = on_change {
                    let _ = handler.try_call(clamped);
                }
            }
        });
        let form_mods = crate::components::html_tables::html_invoker_mod(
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

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc_copy.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(focusable_copy)
                .tab_index(move || tab_index_copy.get()),
        );

    if nv_style_copy.is_reactive() || nv_style_copy.get().is_some() || tip_ctx.is_some() {
        node = node.style(move || {
            let base = nv_style_copy.get().unwrap_or_default();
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
                move || TypedEventModifier::<Interaction> {
                    event: nativeview_abi::InteractionEvent::Focus,
                    listener: Rc::new(move |_| {
                        let _ = tip.on_focus.try_call(());
                    }),
                },
            );
    }

    if let Some(handler) = on_change {
        let active = Prop::Derived(Box::new(move || !disabled_copy.get()));
        node = node.when(active, move || {
            let change_mod = TypedEventModifier::<TimePickerTable> {
                event: TimePickerEvent::Change,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let Some(raw) = decode_time_payload(cx.event().payload()[0]) else {
                        return;
                    };
                    let next = if raw == TIME_NONE {
                        None
                    } else {
                        let (lo, hi) = untrack(|| {
                            normalize_time_bounds(
                                calendar_time_to_secs(min_copy.get()),
                                calendar_time_to_secs(max_copy.get()),
                            )
                        });
                        secs_to_calendar_time(clamp_time(raw, lo, hi))
                    };
                    let _ = handler.try_call(next);
                }),
            };

            #[cfg(not(target_arch = "wasm32"))]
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
                    if !matches!(
                        key,
                        "ArrowUp" | "ArrowDown" | "PageUp" | "PageDown" | "Backspace" | "Delete"
                    ) {
                        return;
                    }
                    cx.stop_propagation();
                    let cur_opt = untrack(|| value_copy.get());
                    if matches!(key, "Backspace" | "Delete") {
                        if cur_opt.is_some() {
                            let _ = handler.try_call(None);
                        }
                        return;
                    }
                    let delta = match key {
                        "ArrowUp" => 1,
                        "ArrowDown" => -1,
                        "PageUp" => 10,
                        "PageDown" => -10,
                        _ => return,
                    };
                    let (lo, hi, step) = untrack(|| {
                        let (lo, hi) = normalize_time_bounds(
                            calendar_time_to_secs(min_copy.get()),
                            calendar_time_to_secs(max_copy.get()),
                        );
                        (lo, hi, normalize_step_seconds(step_copy.get()))
                    });
                    let base = calendar_time_to_secs(cur_opt);
                    if let Some(next_secs) = step_time_seconds(base, lo, hi, step, delta)
                        && let Some(next_time) = secs_to_calendar_time(next_secs)
                        && cur_opt != Some(next_time)
                    {
                        let _ = handler.try_call(Some(next_time));
                    }
                }),
            };

            #[cfg(not(target_arch = "wasm32"))]
            let ptr_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    if untrack(|| disabled_copy.get()) || ev.pointer_button() != 0 {
                        return;
                    }
                    let (cur_opt, lo, hi, step) = untrack(|| {
                        let (lo, hi) = normalize_time_bounds(
                            calendar_time_to_secs(min_copy.get()),
                            calendar_time_to_secs(max_copy.get()),
                        );
                        (
                            value_copy.get(),
                            lo,
                            hi,
                            normalize_step_seconds(step_copy.get()),
                        )
                    });
                    let base = calendar_time_to_secs(cur_opt);
                    if let Some(next_secs) = step_time_seconds(base, lo, hi, step, 1)
                        && let Some(next_time) = secs_to_calendar_time(next_secs)
                        && cur_opt != Some(next_time)
                    {
                        let _ = handler.try_call(Some(next_time));
                    }
                }),
            };

            #[cfg(not(target_arch = "wasm32"))]
            {
                (change_mod, key_mod, ptr_mod)
            }
            #[cfg(target_arch = "wasm32")]
            {
                change_mod
            }
        });
    }

    node
}
