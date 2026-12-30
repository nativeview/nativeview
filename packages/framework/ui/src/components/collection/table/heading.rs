//! The heading of a group: what its records have in common, how many there are, and what they add up to.

use std::rc::Rc;

use nativeview_collection_view::prelude::{Aggregate, Field, GroupBy, GroupRef, Line};
use nativeview_query::EntityValue;
use nativeview_reactive::{Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View};
use nativeview_virtual_list::RecycledCell;

use super::boxes::cell_box;
use super::{HEADER_ROWS, Sheet, counted, has_rows};
use crate::components::collection::{Phrase, cell};
use crate::components::collection::footer::count_in;
use crate::components::collection::parts as shared;
use crate::theme::use_theme;

/// What a heading is about.
#[derive(Clone, PartialEq)]
struct Shared {
    field: Rc<Field>,
    by: GroupBy,
    value: EntityValue,
    depth: usize,
}

pub(super) fn cell(sheet: Sheet, slot: RecycledCell, is_first: bool) -> impl View {
    let table = sheet.frame.table;
    let line = Memo::new(move || slot.cell.get().map(|cell| cell.row.saturating_sub(HEADER_ROWS)));
    let is_open = Memo::new(move || {
        table.line(line.get()?, |_, line| match line {
            Line::Heading { is_open, .. } | Line::Record { is_open, .. } => is_open,
        })
    });
    let depth = Memo::new(move || {
        let depth = line.get().and_then(|line| {
            table.line(line, |_, line| match line {
                Line::Heading { depth, .. } | Line::Record { depth, .. } => depth,
            })
        });
        depth.unwrap_or(0)
    });
    let state = move || {
        is_open.get().filter(|_| is_first).map(|is_open| if is_open { AriaTriState::True } else { AriaTriState::False })
    };
    let toggle = move || {
        let Some(line) = untrack(|| line.get()) else {
            return;
        };
        if let Some((path, is_open)) = sheet.group_at(line) {
            table.set_open(&path, !is_open);
        }
    };
    let text = move || {
        let Some((line, column)) = line.get().zip(slot.cell.get().map(|cell| cell.col)) else {
            return String::new();
        };
        // Totals change with the values, and not only when lines do.
        table.view().read(|_| ());
        let totals = table.line(line, |_, line| match line {
            Line::Heading { group, .. } => totals(sheet, column, &group),
            Line::Record { .. } => Vec::new(),
        });
        written(sheet, column, &totals.unwrap_or_default())
    };
    Node::new()
        .debug_id(move || slot.in_use().map(|cell| sheet.cell_id(cell)))
        .test_id(move || slot.in_use().map(|cell| sheet.cell_id(cell)))
        .aria(
            AriaProps::new()
                .role(if is_first { AriaRole::RowHeader } else { AriaRole::GridCell })
                .expanded(state)
                .level(move || (is_first && !has_rows()).then(|| u8::try_from(depth.get() + 1).unwrap_or(u8::MAX))),
        )
        .with(counted(slot))
        .style(move || {
            let theme = use_theme();
            let style = cell_box(sheet, &theme, is_first, !is_first)
                .bg(shared::shaded(&theme, 10))
                .font_weight(550)
                .cursor(CursorKind::Pointer);
            if is_first { style } else { style.font_weight(500).color(theme.text.secondary) }
        })
        .on_press(move |cx| {
            cx.stop_propagation();
            toggle();
        })
        .child(is_first.then(|| name(sheet, line, is_open, depth)))
        .child(if is_first {
            // Few tables begin with something that adds up.
            let has_total = Memo::new(move || !text().is_empty());
            let style = || TypedStyle::new().color(use_theme().text.secondary).font_weight(500).flex_shrink(0.0);
            Show::new(move || has_total.get(), move || Node::new().style(style).child(total(text))).into_any_view()
        } else {
            total(text).into_any_view()
        })
}

fn name(sheet: Sheet, line: Memo<Option<usize>>, is_open: Memo<Option<bool>>, depth: Memo<usize>) -> impl View {
    let (frame, table) = (sheet.frame, sheet.frame.table);
    let shared = Memo::new(move || {
        let (value, depth) = table.line(line.get()?, |_, line| match line {
            Line::Heading { group, depth, .. } => Some((group.value(), depth)),
            Line::Record { .. } => None,
        })??;
        let (field, by) = table.spec().with(|spec| spec.groups.get(depth).map(|group| (group.field.clone(), group.by)))?;
        Some(Shared { field: frame.field(&field)?, by, value, depth })
    });
    let count = Memo::new(move || {
        table.view().read(|_| ());
        let count = line.get().and_then(|line| {
            table.line(line, |_, line| match line {
                Line::Heading { group, .. } => group.len(),
                Line::Record { .. } => 0,
            })
        });
        count.unwrap_or(0)
    });
    let can_add = Memo::new(move || {
        let path = line.get().and_then(|line| {
            table.line(line, |shown, found| match found {
                Line::Heading { .. } => Some(shown.outline.path(shown.view, line)),
                Line::Record { .. } => None,
            })
        });
        path.flatten().is_some_and(|path| table.can_add_to(&path))
    });
    (
        KeyedRemount::new(move || depth.get(), |depth: &usize| shared::indent(*depth)),
        Node::new()
            .style(|| TypedStyle::new().color(use_theme().text.secondary))
            .child(shared::chevron(move || sheet.is_rtl, move || is_open.get() == Some(true))),
        KeyedRemount::new(
            move || shared.get(),
            move |shared: &Option<Shared>| {
                shared.as_ref().map(|shared| cell::heading(frame, &shared.field, shared.by, &shared.value))
            },
        ),
        Text(move || count_in(frame, count.get())).style(|| {
            let theme = use_theme();
            TypedStyle::new().color(theme.text.secondary).font_weight(450).tabular_nums().flex_shrink(0.0)
        }),
        // The button and a total are at the end.
        Node::new().style(|| TypedStyle::new().flex_grow(1.0)),
        Show::new(
            move || can_add.get(),
            move || {
                let add = move || {
                    if let Some((path, _)) = untrack(|| line.get()).and_then(|line| sheet.group_at(line)) {
                        table.add_record(&path);
                    }
                };
                let id = move || line.get().map(|line| frame.id(format_args!("add-{line}")));
                let name = move || {
                    let name = |shared: &Shared| cell::group_name(frame, &shared.field, shared.by, &shared.value);
                    shared.with(|shared| shared.as_ref().map(name)).unwrap_or_default()
                };
                let label = move || frame.say(Phrase::AddTo(&name()));
                shared::button(id, label, shared::line_icon(shared::PLUS, 14.0), add)
            },
        ),
    )
}

/// A total in its column, in one line.
pub(super) fn total(text: impl Fn() -> String + 'static) -> impl View {
    Text(text).style(|| shared::one_line().tabular_nums())
}

/// What the view wants to know of a column, for the records of a group.
pub(super) fn totals(sheet: Sheet, column: usize, group: &GroupRef<'_>) -> Vec<(Aggregate, f64)> {
    let Some(field) = sheet.column(column) else {
        return Vec::new();
    };
    sheet.frame.table.spec().with(|spec| {
        let wanted = spec.totals.iter().enumerate().filter(|(_, total)| total.field.as_ref() == Some(&field.id));
        wanted.filter_map(|(at, total)| Some((total.aggregate, group.total(at)?))).collect()
    })
}

/// The same as people read it. Not while the view is read, because there nobody notices that the language changes.
pub(super) fn written(sheet: Sheet, column: usize, totals: &[(Aggregate, f64)]) -> String {
    let Some(field) = sheet.column(column) else {
        return String::new();
    };
    let texts = totals.iter().map(|(aggregate, total)| shared::total(sheet.frame, &field, *aggregate, *total));
    texts.collect::<Vec<_>>().join(" · ")
}

impl Sheet {
    /// The path of the group with its heading in this line, and whether it is open.
    pub(super) fn group_at(self, line: usize) -> Option<(Vec<EntityValue>, bool)> {
        untrack(|| {
            self.frame.table.line(line, |shown, found| match found {
                Line::Heading { is_open, .. } => Some((shown.outline.path(shown.view, line), is_open)),
                Line::Record { .. } => None,
            })
        })
        .flatten()
    }
}
