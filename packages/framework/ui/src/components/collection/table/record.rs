//! The cells of a record.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_collection_view::prelude::{CellAt, Field, Line};
use nativeview_query::EntityId;
use nativeview_reactive::{Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::TouchAction;
use nativeview_tables::tables::{AriaRole, AriaTriState, BorderStyle, CursorKind};
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, Node, Show, View};
use nativeview_virtual_list::RecycledCell;

use super::boxes::{cell_box, has_line_behind};
use super::marks::Marks;
use super::pointer::{Grip, hovers};
use super::{HEADER_ROWS, Sheet, counted, has_rows};
use crate::components::collection::act::act;
use crate::components::collection::parts as shared;
use crate::components::collection::{Phrase, cell};
use crate::theme::use_theme;

/// An arrow that leaves a box.
const OPEN: &str = "M6.2 3.4H3.6v9h9V9.8M9 3.4h3.6V7M12.4 3.6L7.6 8.4";

/// The record of a line, and its place among the others.
#[derive(Clone, PartialEq)]
struct Place {
    record: EntityId,
    line: usize,
    at: usize,
    depth: usize,
    children: usize,
    is_open: bool,
    /// No if it is only shown because of what is below it.
    is_match: bool,
}

/// What a cell holds. Another one of these is another content.
#[derive(Clone)]
struct Held {
    record: EntityId,
    field: Rc<Field>,
}

impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        self.record == other.record && (Rc::ptr_eq(&self.field, &other.field) || self.field == other.field)
    }
}

pub(super) fn cell(sheet: Sheet, slot: RecycledCell, is_first: bool) -> impl View {
    let (frame, table) = (sheet.frame, sheet.frame.table);
    let place = Memo::new(move || {
        let line = slot.cell.get()?.row.checked_sub(HEADER_ROWS)?;
        table.line(line, |_, found| match found {
            Line::Record { id, at, depth, children, is_open, is_match } => {
                Some(Place { record: id.clone(), line, at, depth, children, is_open, is_match })
            }
            Line::Heading { .. } => None,
        })?
    });
    let field = Memo::new(move || sheet.column(slot.cell.get()?.col));
    let held = Memo::new(move || {
        Some(Held { record: place.with(|place| Some(place.as_ref()?.record.clone()))?, field: field.get()? })
    });
    let marks = Memo::new(move || {
        let (at, line) = place.with(|place| place.as_ref().map(|place| (place.at, place.line)))?;
        let field = slot.cell.get()?.col;
        Some(sheet.selected.get()?.marks(CellAt { record: at, field }, line))
    });
    let marks = move || marks.get().unwrap_or_default();
    let is_hovered =
        Memo::new(move || sheet.hovered.get().is_some() && sheet.hovered.get() == slot.cell.get().map(|cell| cell.row));
    let is_at_end = Memo::new(move || field.get().is_some_and(|field| cell::is_end_aligned(frame, &field)));
    // The text of the editor changes with every key, but only this decides whether there is one. The record can get
    // another id meanwhile, and the editor stays.
    let edited = Memo::new(move || {
        let edit = table.editing()?;
        held.with(|held| held.as_ref().is_some_and(|held| held.record == edit.record && held.field.id == edit.field))
            .then_some(edit.id)
    });
    let is_match = Memo::new(move || place.with(|place| place.as_ref().is_none_or(|place| place.is_match)));
    let can_change =
        Memo::new(move || field.get().is_some_and(|field| table.rules(|rules| rules.of(&field.id).is_possible())));
    Node::new()
        .debug_id(move || slot.in_use().map(|cell| sheet.cell_id(cell)))
        .test_id(move || slot.in_use().map(|cell| sheet.cell_id(cell)))
        .aria(
            AriaProps::new()
                .role(if is_first { AriaRole::RowHeader } else { AriaRole::GridCell })
                .selected(move || Some(if marks().is_selected { AriaTriState::True } else { AriaTriState::False }))
                .read_only(move || !can_change.get())
                .expanded(move || {
                    let nested = place
                        .with(|place| place.as_ref().filter(|place| place.children > 0).map(|place| place.is_open));
                    nested
                        .filter(|_| is_first)
                        .map(|is_open| if is_open { AriaTriState::True } else { AriaTriState::False })
                })
                .level(move || {
                    let depth = place.with(|place| place.as_ref().map_or(0, |place| place.depth));
                    (is_first && depth > 0 && !has_rows()).then(|| u8::try_from(depth + 1).unwrap_or(u8::MAX))
                }),
        )
        .with(counted(slot))
        .with(hovers(sheet, slot))
        .style(move || {
            let (theme, marks) = (use_theme(), marks());
            let style = cell_box(sheet, &theme, is_first, is_at_end.get()).cursor(CursorKind::Default);
            let style = if is_first { style.font_weight(500) } else { style };
            let style = if is_match.get() { style } else { style.color(theme.text.tertiary) };
            let style = if marks.is_tinted || marks.is_filled {
                style.bg(shared::tinted(&theme))
            } else if is_hovered.get() {
                style.bg(shared::shaded(&theme, 7))
            } else {
                style
            };
            // The outline of the selection takes the place of the lines beside it.
            let style = if marks.is_above { style.border_bottom_color(theme.surface.base) } else { style };
            if marks.is_before { style.border_end_color(theme.surface.base) } else { style }
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            let (Some(held), Some(at)) = (untrack(|| held.get()), untrack(|| sheet.cell_at(slot))) else {
                return;
            };
            if !sheet.grab(cx, Grip::Cell(held.record, held.field.id.clone())) {
                return;
            }
            // A finger may be about to scroll. What it taps is selected when it goes up.
            match sheet.hand.with(|hand| (hand.is_finger, hand.has_shift)) {
                (true, _) => {}
                (false, true) => table.extend(at),
                (false, false) => table.select(at),
            }
        })
        .on_press(move |cx| {
            let Some(grip) = sheet.click() else {
                return;
            };
            let (is_finger, has_shift) = sheet.hand.with(|hand| (hand.is_finger, hand.has_shift));
            let is_pointer = grip.is_some();
            if is_pointer && has_shift {
                return;
            }
            // The click can have ended an edit, and that can have sorted another record to this place.
            let at = untrack(|| match grip {
                Some(Grip::Cell(record, field)) => sheet.cell_of(slot, &record, &field),
                _ => sheet.cell_at(slot),
            });
            let Some(at) = at else {
                return;
            };
            // Double taps are hard to find. A tap on the cell that is selected already does the same.
            let is_again =
                is_pointer && is_finger && untrack(|| sheet.selected.get()).is_some_and(|now| now.is_only(at));
            let clicks = if is_again { 2 } else { cx.event().click_count().max(1) };
            act(frame, table.press(at, clicks, false));
        })
        .child(is_first.then(|| nested(sheet, place)))
        .child(KeyedRemount::new(
            move || held.get(),
            move |held: &Option<Held>| {
                held.as_ref().map(|held| {
                    cell::content(frame, frame.context(&held.record, &held.field))
                })
            },
        ))
        .child(is_first.then(|| {
            let is_marked = Memo::new(move || marks().is_tinted || marks().is_filled);
            opener(sheet, slot, place, Around { is_hovered, is_at_end, is_marked })
        }))
        // An editor has an outline of its own.
        .child(outline(sheet, move || if edited.get().is_some() { Marks::default() } else { marks() }, is_first))
        .child(KeyedRemount::new(
            move || edited.get(),
            move |edited: &Option<u64>| {
                untrack(|| held.get()).filter(|_| edited.is_some()).map(|held| {
                    let anchor = untrack(|| slot.cell.get()).map(|cell| sheet.cell_id(cell)).unwrap_or_default();
                    cell::editor(frame, frame.context(&held.record, &held.field), &anchor)
                })
            },
        ))
}

/// Moves a record in that is under others, and lets people close what is under it.
fn nested(sheet: Sheet, place: Memo<Option<Place>>) -> impl View {
    let table = sheet.frame.table;
    let shape = Memo::new(move || {
        place.with(|place| place.as_ref().map_or((0, false), |place| (place.depth, place.children > 0)))
    });
    let is_nested = Memo::new(move || table.spec().with(|spec| spec.nest.is_some()));
    KeyedRemount::new(
        move || (shape.get(), is_nested.get()),
        move |((depth, has_children), is_nested): &((usize, bool), bool)| {
            let toggle = move || {
                if let Some(place) = untrack(|| place.get()) {
                    table.set_record_open(&place.record, !place.is_open);
                }
            };
            let is_open = move || place.with(|place| place.as_ref().is_some_and(|place| place.is_open));
            let id = move || {
                place.with(|place| place.as_ref().map(|place| sheet.frame.id(format_args!("open-{}", place.line))))
            };
            let has_children = *has_children;
            is_nested.then(|| {
                // One without children has the same room, so that all names of a level begin at the same place.
                let mark = if has_children {
                    shared::button(
                        id,
                        move || sheet.frame.say(Phrase::Below),
                        shared::chevron(move || sheet.is_rtl, is_open),
                        toggle,
                    )
                    .into_any_view()
                } else {
                    Node::new()
                        .style(|| TypedStyle::new().width_px(use_theme().scaled_control_px(22.0)).flex_shrink(0.0))
                        .into_any_view()
                };
                (shared::indent(*depth), mark)
            })
        },
    )
}

/// What the cell around a button looks like.
#[derive(Clone, Copy)]
struct Around {
    is_hovered: Memo<bool>,
    /// Its value stands at the end.
    is_at_end: Memo<bool>,
    /// It has the colour of the selection.
    is_marked: Memo<bool>,
}

/// Shows the record on its own, if the app has something to show. The key for that is Space.
fn opener(sheet: Sheet, slot: RecycledCell, place: Memo<Option<Place>>, around: Around) -> impl View {
    let Around { is_hovered, is_at_end, is_marked } = around;
    let (open, table) = (sheet.frame.on_open, sheet.frame.table);
    // It lies where the value ends, and not on the start of a number or on what opens the record.
    let is_at_start = Memo::new(move || is_at_end.get() && table.spec().with(|spec| spec.nest.is_none()));
    let has_cursor = move || {
        sheet.selected.get().is_some_and(|selected| {
            place.with(|place| place.as_ref().is_some_and(|place| place.at == selected.cursor.record))
        })
    };
    let is_shown = Memo::new(move || open.is_some() && (is_hovered.get() || has_cursor()));
    Show::new(
        move || is_shown.get(),
        move || {
            let press = move || {
                if let Some((open, place)) = open.zip(untrack(|| place.get())) {
                    // What people typed belongs to what they see then.
                    table.leave();
                    open.call(place.record);
                }
            };
            let id = move || slot.in_use().map(|cell| sheet.frame.id(format_args!("show-{}", cell.row - HEADER_ROWS)));
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    let style = TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_bottom_px(0.0)
                        .padding_xy(6.0, 0.0)
                        .flex_row()
                        .align_items(nativeview_abi::FlexAlign::Center)
                        .bg(if is_marked.get() {
                            shared::tinted(&theme)
                        } else {
                            shared::shaded(&theme, if is_hovered.get() { 7 } else { 0 })
                        });
                    if sheet.is_rtl != is_at_start.get() { style.inset_left_px(2.0) } else { style.inset_right_px(2.0) }
                })
                .child(shared::button(id, move || sheet.frame.say(Phrase::Open), shared::line_icon(OPEN, 14.0), press))
        },
    )
}

/// The outline of the selection, as far as it runs through this cell, and the knob at its end.
fn outline(sheet: Sheet, marks: impl Fn() -> Marks + Copy + 'static, is_first: bool) -> impl View {
    // It covers the lines that the cell draws itself.
    let behind = move || if has_line_behind(sheet, is_first) { -1.0 } else { 0.0 };
    let edges = Memo::new(move || {
        let marks = marks();
        (marks.edges, marks.is_filled)
    });
    let has_edges = Memo::new(move || edges.get().0 != Default::default());
    let has_knob = Memo::new(move || marks().has_knob);
    (
        Show::new(
            move || has_edges.get(),
            move || {
                Node::new().style(move || {
                    let (edges, is_filled) = edges.get();
                    let color = use_theme().border.focus;
                    let width = |is_there| match (is_there, is_filled) {
                        (false, _) => 0.0,
                        (true, false) => 2.0,
                        (true, true) => 1.0,
                    };
                    let style = TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_bottom_px(-1.0)
                        .pointer_events_none()
                        .border_style(if is_filled { BorderStyle::Dashed } else { BorderStyle::Solid })
                        .border_top_width(width(edges.top))
                        .border_bottom_width(width(edges.bottom))
                        .border_start_width(width(edges.start))
                        .border_end_width(width(edges.end))
                        .border_color(color);
                    if sheet.is_rtl {
                        style.inset_left_px(behind()).inset_right_px(0.0)
                    } else {
                        style.inset_left_px(0.0).inset_right_px(behind())
                    }
                })
            },
        ),
        Show::new(move || has_knob.get(), move || knob(sheet, behind)),
    )
}

/// Fills the cells below or above with what is selected when people drag it there.
fn knob(sheet: Sheet, behind: impl Fn() -> f32 + 'static) -> impl View {
    Node::new()
        .test_id(sheet.frame.id(format_args!("knob")))
        // The key for it is Command or Control and D.
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let theme = use_theme();
            let style = TypedStyle::new()
                .position_absolute()
                .inset_bottom_px(-1.0)
                .width_px(8.0)
                .min_height_px(8.0)
                .hit_outset(shared::reach(8.0, 8.0))
                .bg(theme.border.focus)
                .border_top_width(1.5)
                .border_start_width(1.5)
                .border_color(theme.surface.base)
                .cursor(CursorKind::Crosshair)
                .touch_action(TouchAction::NONE);
            if sheet.is_rtl { style.inset_left_px(behind()) } else { style.inset_right_px(behind()) }
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            sheet.grab(cx, Grip::Knob);
        })
        .on_press(|cx| cx.stop_propagation())
}

impl Sheet {
    /// The place of the cell that a slot shows.
    fn cell_at(self, slot: RecycledCell) -> Option<CellAt> {
        let cell = slot.cell.get()?;
        self.frame.table.line(cell.row.checked_sub(HEADER_ROWS)?, |_, line| match line {
            Line::Record { at, .. } => Some(CellAt { record: at, field: cell.col }),
            Line::Heading { .. } => None,
        })?
    }

    /// The place of the cell of a record, as close as possible to a slot.
    fn cell_of(self, slot: RecycledCell, record: &EntityId, field: &str) -> Option<CellAt> {
        let near = self.cell_at(slot).map_or(0, |cell| cell.record);
        let field = self.column_of(field)?;
        let at = self.frame.table.read(|shown| shown.outline.find(shown.view, record, near)).flatten()?;
        Some(CellAt { record: at, field })
    }
}
