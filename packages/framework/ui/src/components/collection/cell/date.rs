//! The editor of dates and times: a field to type in, with a calendar below it.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_collection_view::prelude::FieldType;
use nativeview_i18n::{CalendarDate, NameWidth};
use nativeview_query::EntityValue;
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::{EventListener, IntoTextProp, Node, Show, View};

use super::text::date;
use super::{cover, input, is_edited, takes_focus};
use crate::components::collection::{CellContext, CollectionFrame, Phrase};
use crate::components::date_picker_calendar::{
    CalendarCallbacks, CalendarLabels, DEFAULT_FALLBACK_DATE, dp_pos, render_calendar_dialog,
};
use crate::components::date_picker_state::{DatePickerAction, DatePickerState};

/// How far a finger moves at most in a tap, in logical pixels.
const TAP: f32 = nativeview_abi::runtime::TOUCH_SLOP_DP as f32;

/// A finger on the field, and where it went down.
#[derive(Clone, Copy, PartialEq)]
struct Finger {
    id: u32,
    x: f32,
    y: f32,
    is_up: bool,
}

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
    let has_focus = LocalSignal::new(takes_focus(table));
    // A tap brings the focus after the finger has gone up, and the calendar can close before that.
    let finger = LocalSignal::new(None::<Finger>);
    let field = input::field(frame, cell.clone(), &id, has_focus, key, leave.clone());
    // A finger that has moved or goes on to scroll is no tap, so it brings no focus.
    let lift: EventListener = Rc::new({
        let leave = leave.clone();
        move |cx| {
            let event = cx.event();
            let Some(down) = untrack(|| finger.get()).filter(|down| !down.is_up && down.id == event.pointer_id()) else {
                return;
            };
            let is_near = (event.x() - down.x).hypot(event.y() - down.y) <= TAP;
            let is_tap = event.interaction() == Some(InteractionEvent::PointerUp) && is_near;
            finger.set(is_tap.then_some(Finger { is_up: true, ..down }));
            if !is_tap && !untrack(|| has_focus.get() || calendar.with(DatePickerState::is_open)) {
                leave();
            }
        }
    });

    let callbacks = CalendarCallbacks {
        on_prev: Callback::new(move |()| calendar.with_mut(DatePickerState::prev_month)),
        on_next: Callback::new(move |()| calendar.with_mut(DatePickerState::next_month)),
        on_select: Callback::new(choose),
        // The focus stays in the field, and so do the keys.
        on_grid_key: None,
        on_hover_date: None,
        on_leave_grid: None,
        // The edit goes on as long as the field has the focus.
        on_close: Callback::new(move |()| {
            calendar.with_mut(DatePickerState::close);
            if !untrack(|| has_focus.get() || finger.get().is_some()) {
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
        render_calendar_dialog(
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
        )
    });
    cover(table, id)
        .child(
            Node::new()
                .debug_id(trigger)
                .on_pointer(InteractionEvent::PointerDown, move |cx| {
                    let event = cx.event();
                    let is_first = untrack(|| finger.get()).is_none_or(|finger| finger.is_up);
                    if is_first && event.pointer_button() == 0 {
                        finger.set(Some(Finger { id: event.pointer_id(), x: event.x(), y: event.y(), is_up: false }));
                    }
                })
                .on_pointer(InteractionEvent::PointerUp, { let lift = Rc::clone(&lift); move |cx| lift(cx) })
                .on_pointer(InteractionEvent::PointerCancel, move |cx| lift(cx))
                .style(|| TypedStyle::new().width_pct(100.0).height_pct(100.0).min_width_px(0.0))
                .child(field),
        )
        .child(dialog)
}
