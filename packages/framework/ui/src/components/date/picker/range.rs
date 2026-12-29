//! [`DateRangePicker`]: anchor, hover preview, and normalized two-date selection over the shared
//! calendar grid.
use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_i18n::{CalendarDate, DateStyle, LocaleId, NameWidth};
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, LocalSignal, Memo, StoredValue};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    component, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

use crate::components::date_picker_calendar::{
    dp_label_view, dp_pos, render_calendar_dialog, resolve_dp, CalendarCallbacks, CalendarLabels,
    DEFAULT_FALLBACK_DATE,
};
use crate::components::date_picker_state::{
    DateConstraints, DateRange, DateRangeAction, DateRangePickerState, DateSegmentOrder,
    DisabledDatePredicate,
};
use crate::parts::FieldText;
use crate::components::interactive::{use_instance_id, InteractionProps};
use crate::positioning::{PositionOptions, Rect, Size, Viewport};
use crate::recipes::{merge_slot_and_class, DatePickerSlots};

/// Accessible locale-aware date-range picker with anchor/hover/normalized-range selection,
/// localized 6×7 calendar grid (`role="dialog"`, `role="grid"`, `role="gridcell"`,
/// `aria-selected`, `aria-disabled`), and top-layer anchored positioning.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DateRangePicker(
    #[prop(default)] value: OptProp<DateRange>,
    #[prop(default)] locale: Prop<LocaleId>,
    #[prop(default)] today: OptProp<CalendarDate>,
    #[prop(default)] min_date: OptProp<CalendarDate>,
    #[prop(default)] max_date: OptProp<CalendarDate>,
    #[prop(optional, strip_option)] disabled_dates: Option<DisabledDatePredicate>,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default = DateStyle::Medium)] date_style: Prop<DateStyle>,
    #[prop(default = NameWidth::Abbreviated)] weekday_width: Prop<NameWidth>,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<Option<DateRange>>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: DatePickerSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let locale_copy = locale.into_copy();
    let today_copy = today.into_copy();
    let min_copy = min_date.into_copy();
    let max_copy = max_date.into_copy();
    let open_copy = open.into_copy();
    let disabled_copy = disabled.into_copy();
    let label_copy = label.into_copy();
    let date_style_copy = date_style.into_copy();
    let weekday_width_copy = weekday_width.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let DatePickerSlots {
        root: slot_root,
        label: slot_label,
        trigger: slot_trigger,
        value: slot_value,
        ..
    } = slots;

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-date-range-picker", tid_init.as_deref());
    let field = FieldText::new(&base_id, label_copy, CopyProp::from_static(None));
    let trigger_id = format!("{base_id}-trigger");
    let dialog_id = format!("{base_id}-dialog");
    let value_tid = format!("{base_id}-value");

    let init_val = untrack(|| value_copy.get());
    let last_value_prop = StoredValue::new(init_val);
    let state = LocalSignal::new(untrack(|| {
        let constraints = DateConstraints {
            min_date: min_copy.get(),
            max_date: max_copy.get(),
            disabled_predicate: disabled_dates,
        };
        let init_today = today_copy.get();
        let anchor_date = init_val
            .map(|r| r.normalized().start)
            .or(init_today)
            .unwrap_or(DEFAULT_FALLBACK_DATE);
        DateRangePickerState::new(locale_copy.get(), anchor_date)
            .with_today(init_today)
            .with_constraints(constraints)
            .with_selected(init_val)
            .with_open(open_copy.get().unwrap_or(default_open))
    }));

    create_effect(move || {
        let loc = locale_copy.get();
        let val = value_copy.get();
        let ctrl_open = open_copy.get();
        let cur_today = today_copy.get();
        let cur_min = min_copy.get();
        let cur_max = max_copy.get();
        state.with_mut(|s| {
            if s.locale() != &loc {
                s.set_locale(loc);
            }
            if s.today() != cur_today {
                s.set_today(cur_today);
            }
            s.sync_constraints(cur_min, cur_max);
            if last_value_prop.get() != val {
                last_value_prop.set(val);
                s.set_selected(val);
            }
            if let Some(co) = ctrl_open {
                if co && !s.is_open() {
                    s.open();
                } else if !co && s.is_open() {
                    s.close();
                }
            }
        });
    });

    let cbs = CalendarCallbacks {
        on_prev: Callback::new(move |()| state.with_mut(|s| s.prev_month())),
        on_next: Callback::new(move |()| state.with_mut(|s| s.next_month())),
        on_select: Callback::new(move |d: CalendarDate| {
            if let DateRangeAction::Selected(range) = state.with_mut(|s| s.select_date(d)) {
                if let Some(h) = on_change {
                    let _ = h.try_call(Some(range));
                }
                if let Some(h) = on_open_change {
                    let _ = h.try_call(false);
                }
            }
        }),
        on_grid_key: Some(Rc::new(move |cx| {
            let ev = cx.event();
            let key = ev.key().to_owned();
            let shift = ev.shift();
            let act = state.with_mut(|s| s.handle_grid_key(&key, shift));
            if act != DateRangeAction::None {
                cx.stop_propagation();
            }
            match act {
                DateRangeAction::Selected(range) => {
                    if let Some(h) = on_change {
                        let _ = h.try_call(Some(range));
                    }
                    if let Some(h) = on_open_change {
                        let _ = h.try_call(false);
                    }
                }
                DateRangeAction::Closed => {
                    if let Some(h) = on_open_change {
                        let _ = h.try_call(false);
                    }
                }
                _ => {}
            }
        })),
        on_hover_date: Some(Callback::new(move |d: CalendarDate| {
            let should_update =
                state.with_untracked(|s| s.anchor().is_some() && s.hovered() != Some(d));
            if should_update {
                state.with_mut(|s| {
                    let _ = s.hover_date(Some(d));
                });
            }
        })),
        on_leave_grid: Some(Callback::new(move |()| {
            if state.with_untracked(|s| s.hovered().is_some()) {
                state.with_mut(|s| {
                    let _ = s.hover_date(None);
                });
            }
        })),
        on_close: Callback::new(move |()| {
            if state.with_mut(|s| s.close()) == DateRangeAction::Closed
                && let Some(h) = on_open_change
            {
                let _ = h.try_call(false);
            }
        }),
    };

    let label_view = dp_label_view(&field, disabled_copy, slot_label);

    let grid_memo = Memo::new(move || state.with(|s| s.grid()));
    let base_id_dialog = base_id.clone();

    let dialog_view = Show::new(
        move || state.with(|s| s.is_open()),
        move || {
            let b_id = base_id_dialog.clone();
            let cbs = cbs.clone();
            let pos_fn = move || dp_pos(anchor_rect, overlay_size, viewport, position_options);
            render_calendar_dialog(
                b_id,
                grid_memo,
                weekday_width_copy,
                pos_fn,
                disabled_copy,
                CalendarLabels::default(),
                cbs,
            )
        },
    );

    Node::new()
        .test_id(base_id)
        .data_slot("date-range-picker")
        .with(with)
        .class(move || {
            merge_slot_and_class(
                resolve_dp(state.with(|s| s.is_open()), disabled_copy.get()).root,
                slot_root.clone(),
                class_copy.get(),
            )
        })
        .style(move || TypedStyle::new().merge_opt(nv_style_copy.get().as_ref()))
        .child(label_view)
        .child(
            Node::new()
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .data_slot("date-range-picker-trigger")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .expanded(move || {
                            Some(if state.with(|s| s.is_open()) {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        })
                        .controls(dialog_id)
                        .labelled_by(field.labelled_by()),
                )
                .with(
                    InteractionProps::new()
                        .disabled(disabled_copy)
                        .focusable(true)
                        .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
                )
                .class(move || {
                    resolve_dp(state.with(|s| s.is_open()), disabled_copy.get())
                        .trigger
                        .merge(slot_trigger.clone())
                })
                .on_press(move |_| {
                    if !untrack(|| disabled_copy.get()) {
                        let act = state.with_mut(|s| s.toggle());
                        if let Some(h) = on_open_change {
                            let _ = h.try_call(matches!(act, DateRangeAction::Opened));
                        }
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    if matches!(cx.event().key(), "Enter" | " " | "Space") {
                        cx.stop_propagation();
                        let act = state.with_mut(|s| s.toggle());
                        if let Some(h) = on_open_change {
                            let _ = h.try_call(matches!(act, DateRangeAction::Opened));
                        }
                    }
                })
                .child(
                    Text(move || {
                        let ds = date_style_copy.get();
                        state.with(|s| {
                            s.formatted_selected(ds).unwrap_or_else(|| {
                                let ph = DateSegmentOrder::placeholder_for(s.locale());
                                format!("{ph} – {ph}")
                            })
                        })
                    })
                    .test_id(value_tid)
                    .data_slot("date-range-picker-value")
                    .class(move || {
                        resolve_dp(state.with(|s| s.is_open()), disabled_copy.get())
                            .value
                            .merge(slot_value.clone())
                    }),
                ),
        )
        .child(dialog_view)
}
