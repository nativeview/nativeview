//! The editor of dates and times: a field to type in, with a calendar below it.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_collection_view::prelude::FieldType;
use nativeview_i18n::{CalendarDate, NameWidth};
use nativeview_query::EntityValue;
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::{IntoTextProp, ModifierList, Node, Show, View};

use super::text::date;
use super::{cancel, cover, input, is_edited};
use crate::components::collection::act::gives_up;
use crate::components::collection::{CellContext, CollectionFrame, Phrase};
use crate::components::date_picker_calendar::{
    CalendarCallbacks, CalendarLabels, DEFAULT_FALLBACK_DATE, dp_pos, render_calendar_dialog,
};
use crate::components::date_picker_state::{DatePickerAction, DatePickerState};
use crate::components::interactive::{InteractionProps, focus_with};

/// The day that is meant by the text in the editor.
fn meant(cell: &CellContext, text: &str) -> Option<CalendarDate> {
    let read = || {
        cell.table.collection().with(|collection| {
            let environment = collection.environment();
            let day = match cell.field.kind.read(text, environment, &())? {
                EntityValue::Int(ms) if cell.field.kind == FieldType::DateTime => environment.day_of(ms),
                EntityValue::Int(day) => day,
                _ => return None,
            };
            date(day)
        })
    };
    untrack(read)
}

/// The text in the editor with another day. A time stays.
fn with_day(cell: &CellContext, day: CalendarDate) -> String {
    let day = EntityValue::Int(day.days_since_unix_epoch());
    let write = |cell: &CellContext| {
        cell.table.collection().with(|collection| FieldType::Date.write(&day, collection.environment(), &()))
    };
    let day = untrack(|| write(cell));
    if cell.field.kind != FieldType::DateTime {
        return day;
    }
    // A time has a colon in it. What stands in front of it is the day, however people wrote it.
    let text = untrack(|| cell.table.editing()).map(|edit| edit.text).unwrap_or_default();
    let time = text.find(':').map(|colon| {
        let digits = text[..colon].bytes().rev().take_while(u8::is_ascii_digit).count();
        &text[colon - digits..]
    });
    format!("{day} {}", time.unwrap_or("00:00"))
}

pub(super) fn editor(frame: CollectionFrame, cell: CellContext, anchor: &str) -> impl View + use<> {
    let id = format!("{anchor}-editor");
    let table = cell.table;
    let text = Memo::new(move || table.editing().map(|edit| edit.text).unwrap_or_default());
    let (today, is_changed) = untrack(|| {
        let today = table.collection().environment(|environment| date(environment.today()));
        (today, table.editing().is_some_and(|edit| edit.is_changed))
    });
    let calendar = LocalSignal::new({
        let selected = untrack(|| text.with(|text| meant(&cell, text)));
        // Who types a date knows it, and needs no calendar in the way.
        DatePickerState::new(frame.words.locale(), selected.or(today).unwrap_or(DEFAULT_FALLBACK_DATE))
            .with_today(today)
            .with_selected(selected)
            .with_open(!is_changed)
    });
    create_effect({
        let cell = cell.clone();
        move || {
            let day = text.with(|text| meant(&cell, text));
            if untrack(|| calendar.with(DatePickerState::selected)) != day {
                calendar.with_mut(|calendar| calendar.set_selected(day));
            }
        }
    });

    // Pressing something in the calendar takes the focus out of the field. The edit goes on, and the focus comes back.
    let in_calendar = StoredValue::new(false);
    let has_focus = StoredValue::new(false);
    let back_to_field = LocalSignal::new(0_u32);
    let refocus = move || back_to_field.with_mut(|times| *times = times.wrapping_add(1));
    let leave = {
        let cell = cell.clone();
        move || cell.table.leave_cell(&cell.record, &cell.field.id)
    };
    let choose = {
        let cell = cell.clone();
        move |day: CalendarDate| {
            if !is_edited(&cell) {
                return;
            }
            table.type_text(with_day(&cell, day));
            if cell.field.kind == FieldType::Date {
                table.leave();
                frame.edited(&cell.record);
            } else {
                refocus();
            }
        }
    };
    let key = {
        let cell = cell.clone();
        move |key: &str| {
            if !matches!(key, "ArrowDown" | "ArrowUp" | "PageDown" | "PageUp") {
                return false;
            }
            if !untrack(|| calendar.with(DatePickerState::is_open)) {
                calendar.with_mut(DatePickerState::open);
            } else if let DatePickerAction::Focused(day) = calendar.with_mut(|state| state.handle_grid_key(key, false)) {
                table.type_text(with_day(&cell, day));
            }
            true
        }
    };
    let on_blur = {
        let leave = leave.clone();
        move || {
            has_focus.set(false);
            if !in_calendar.get() {
                leave();
            }
        }
    };
    let on_focus = move || {
        has_focus.set(true);
        in_calendar.set(false);
    };
    let mut with = ModifierList::new();
    with.push(focus_with(back_to_field));
    let field = input::field(frame, cell.clone(), &id, key, on_blur, on_focus, with);

    let callbacks = CalendarCallbacks {
        on_prev: Callback::new(move |()| {
            calendar.with_mut(DatePickerState::prev_month);
            refocus();
        }),
        on_next: Callback::new(move |()| {
            calendar.with_mut(DatePickerState::next_month);
            refocus();
        }),
        on_select: Callback::new(choose.clone()),
        on_grid_key: Rc::new({
            move |cx| {
                let event = cx.event();
                let action = calendar.with_mut(|state| state.handle_grid_key(event.key(), event.shift()));
                if action != DatePickerAction::None {
                    cx.prevent_default();
                    cx.stop_propagation();
                }
                if let DatePickerAction::Selected(day) = action {
                    choose(day);
                }
            }
        }),
        on_hover_date: None,
        on_leave_grid: None,
        // People pressed somewhere else, or only want the calendar out of the way.
        on_close: Callback::new(move |()| {
            calendar.with_mut(DatePickerState::close);
            if !has_focus.get() {
                leave();
            }
        }),
    };
    let grid = Memo::new(move || calendar.with(DatePickerState::grid));
    let calendar_id = format!("{id}-calendar");
    let trigger = format!("{calendar_id}-trigger");
    let dialog = Show::new(move || calendar.with(DatePickerState::is_open), move || {
        let position = move || {
            dp_pos(
                CopyProp::from_static(None),
                CopyProp::from_static(None),
                CopyProp::from_static(None),
                CopyProp::from_static(None),
            )
        };
        let cell = cell.clone();
        Node::new()
            // The keys go on in the field, whatever people press in the calendar.
            .with(InteractionProps::new().keep_focus_on_press(true))
            .on_pointer(InteractionEvent::PointerDown, move |_| in_calendar.set(true))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if gives_up(cx.event().key()) {
                    cx.prevent_default();
                    cx.stop_propagation();
                    cancel(frame, &cell);
                }
            })
            .child(render_calendar_dialog(
                calendar_id.clone(),
                grid,
                CopyProp::from_static(NameWidth::Abbreviated),
                position,
                CopyProp::from_static(false),
                CalendarLabels {
                    previous: (move || frame.say(Phrase::PreviousMonth)).into_text_prop(),
                    next: (move || frame.say(Phrase::NextMonth)).into_text_prop(),
                },
                callbacks.clone(),
            ))
    });
    cover(table, id)
        .child(
            Node::new()
                .debug_id(trigger)
                .style(|| TypedStyle::new().width_pct(100.0).height_pct(100.0).min_width_px(0.0))
                .child(field),
        )
        .child(dialog)
}
