//! Public [`NativeDatePicker`] primitive emitting a zero-child [`LeafNode`] carrying `nv.date_picker`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_date_picker::{
    DATE_NONE, add_days_packed, add_months_packed, clamp_date, decode_date_payload,
    format_iso_date, normalize_date_bounds, pack_date, parse_iso_date, unpack_date,
};
pub use nativeview_date_picker::{DatePicker as DatePickerTable, DatePickerEvent, DatePickerValue};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::{Callback, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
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
fn calendar_to_packed(date: Option<CalendarDate>) -> i32 {
    date.and_then(|d| pack_date(d.year, d.month, d.day))
        .unwrap_or(DATE_NONE)
}

#[inline]
fn packed_to_calendar(packed: i32) -> Option<CalendarDate> {
    unpack_date(packed).and_then(|(y, m, d)| CalendarDate::new(y, m, d).ok())
}

/// Native OS date picker primitive emitting a child-free [`LeafNode`] carrying `nv.date_picker`.
///
/// Web renders native `<input type="date">` with controlled snapback, Skia paints via
/// `DatePickerSkiaSystem`, and caller-supplied `nv_style` forwards directly onto the node without
/// imposing shadow calendar popover children.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeDatePicker(
    #[prop(default)] value: OptProp<CalendarDate>,
    #[prop(default)] min_date: OptProp<CalendarDate>,
    #[prop(default)] max_date: OptProp<CalendarDate>,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<Option<CalendarDate>>>,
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
    let min_copy = min_date.into_copy();
    let max_copy = max_date.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let disabled_copy = disabled.into_copy();
    let tint_copy = tint.into_copy();
    let focusable_copy = focusable.into_copy();
    let tab_index_copy = tab_index.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let dp_row = Prop::Derived(Box::new(move || {
        let (min_p, max_p) = normalize_date_bounds(
            calendar_to_packed(min_copy.get()),
            calendar_to_packed(max_copy.get()),
        );
        let val_p = calendar_to_packed(value_copy.get());
        DatePickerValue {
            value: val_p,
            min: min_p,
            max: max_p,
            disabled: disabled_copy.get(),
            placeholder: placeholder_copy
                .get()
                .map(Cow::into_owned)
                .unwrap_or_default(),
            label: a11y_copy.get().map(Cow::into_owned).unwrap_or_default(),
            tint: tint_copy.get().map(nativeview_store::Rgba::from),
        }
    }));
    mods.push(table_value::<DatePickerValue, _>(dp_row));

    if let Some(field_name) = name {
        let submitted = TextProp::Derived(Box::new(move || {
            if disabled_copy.get() {
                return Cow::Borrowed("");
            }
            let (lo, hi) = normalize_date_bounds(
                calendar_to_packed(min_copy.get()),
                calendar_to_packed(max_copy.get()),
            );
            let packed = clamp_date(calendar_to_packed(value_copy.get()), lo, hi);
            let mut buf = [0u8; 10];
            format_iso_date(packed, &mut buf)
                .map(|s| Cow::Owned(s.to_owned()))
                .unwrap_or(Cow::Borrowed(""))
        }));
        use_form_value(
            Some(field_name.clone()),
            submitted,
            true,
            disabled_copy,
            move |draft| {
                let trimmed = draft.trim();
                if trimmed.is_empty() {
                    if let Some(handler) = on_change {
                        let _ = handler.try_call(None);
                    }
                } else if let Some(parsed) = parse_iso_date(trimmed) {
                    let (lo, hi) = untrack(|| {
                        normalize_date_bounds(
                            calendar_to_packed(min_copy.get()),
                            calendar_to_packed(max_copy.get()),
                        )
                    });
                    let clamped = packed_to_calendar(clamp_date(parsed, lo, hi));
                    if let Some(handler) = on_change {
                        let _ = handler.try_call(clamped);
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

    if let Some(handler) = on_change {
        let active = Prop::Derived(Box::new(move || !disabled_copy.get()));
        node = node.when(active, move || {
            let change_mod = TypedEventModifier::<DatePickerTable> {
                event: DatePickerEvent::Change,
                listener: Rc::new(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let Some(raw) = decode_date_payload(cx.event().payload()[0]) else {
                        return;
                    };
                    let next = if raw == DATE_NONE {
                        None
                    } else {
                        let (lo, hi) = untrack(|| {
                            normalize_date_bounds(
                                calendar_to_packed(min_copy.get()),
                                calendar_to_packed(max_copy.get()),
                            )
                        });
                        packed_to_calendar(clamp_date(raw, lo, hi))
                    };
                    let _ = handler.try_call(next);
                }),
            };

            let mut list = ModifierList::new();
            list.push(change_mod);
            if !nativeview_style::PlatformKind::runtime().is_web() {
                list.push(TypedEventModifier::<Interaction> {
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
                            "ArrowUp"
                                | "ArrowDown"
                                | "PageUp"
                                | "PageDown"
                                | "Backspace"
                                | "Delete"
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
                        let (lo, hi) = untrack(|| {
                            normalize_date_bounds(
                                calendar_to_packed(min_copy.get()),
                                calendar_to_packed(max_copy.get()),
                            )
                        });
                        let base = calendar_to_packed(cur_opt);
                        let next_packed = if base == DATE_NONE {
                            let seed = if lo != DATE_NONE {
                                lo
                            } else if hi != DATE_NONE {
                                hi
                            } else {
                                20260101
                            };
                            Some(clamp_date(seed, lo, hi))
                        } else {
                            let shifted = match key {
                                "ArrowUp" => add_days_packed(base, 1),
                                "ArrowDown" => add_days_packed(base, -1),
                                "PageUp" => add_months_packed(base, 1),
                                "PageDown" => add_months_packed(base, -1),
                                _ => None,
                            };
                            let boundary_fallback = match key {
                                "ArrowDown" | "PageDown" => {
                                    if lo != DATE_NONE {
                                        lo
                                    } else {
                                        clamp_date(base, lo, hi)
                                    }
                                }
                                "ArrowUp" | "PageUp" => {
                                    if hi != DATE_NONE {
                                        hi
                                    } else {
                                        clamp_date(base, lo, hi)
                                    }
                                }
                                _ => DATE_NONE,
                            };
                            let resolved = shifted
                                .map(|p| clamp_date(p, lo, hi))
                                .unwrap_or(boundary_fallback);
                            (resolved != DATE_NONE).then_some(resolved)
                        };
                        if let Some(p) = next_packed
                            && let Some(next_cal) = packed_to_calendar(p)
                            && cur_opt != Some(next_cal)
                        {
                            let _ = handler.try_call(Some(next_cal));
                        }
                    }),
                });
            }
            list
        });
    }

    node
}
