//! The line of a record, and the one that adds a record.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_collection_view::prelude::{Field, FieldType};
use nativeview_primitives::use_swipe_reveal;
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::{Memo, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View};

use super::lines::{Found, HEIGHT};
use super::{List, SIDE, Stop, card, counted, done, fields, picture, roomy};
use crate::components::collection::frame::TITLE_ROOM;
use crate::components::collection::{CellContext, CollectionFrame, Phrase, cell, parts};
use crate::components::interactive::{InteractionProps, active_bg, hover_bg};
use crate::theme::{Theme, use_theme};

/// How wide the button behind a record is, before the scale of the text.
const DELETE: f32 = 88.0;
/// How high a line without a second one is.
const LOW: f32 = 48.0;
/// Room between two fields in the second line.
const GAP: f32 = 12.0;
/// How much sooner than an option a name gets shorter.
const NAME_SHRINK: f32 = 10.0;
/// How much sooner than an option several tags get shorter. A name beside them loses less than a layout rounds away.
const TAGS_SHRINK: f32 = 1e6;

/// A record in its line, whatever it looks like.
#[derive(Clone, Copy)]
pub(super) struct Row {
    pub(super) found: Memo<Found>,
    pub(super) is_selected: Memo<bool>,
    pub(super) has_ring: Memo<bool>,
}

impl Row {
    pub(super) fn new(list: List, line: Memo<usize>) -> Self {
        let found = Memo::new(move || list.found(line.get()).unwrap_or_default());
        let is_selected = Memo::new(move || {
            let at = found.get().at;
            list.frame.table.selection(|selection| {
                selection.range().is_some_and(|(first, last)| (first.record..=last.record).contains(&at))
            })
        });
        let has_ring = Memo::new(move || list.has_ring.get() && list.cursor.get() == Some(line.get()));
        Self { found, is_selected, has_ring }
    }

    /// The node of the record: what it is for screen readers, and that a press selects and opens it, if `is_press`.
    pub(super) fn node(
        self,
        list: List,
        record: &EntityId,
        line: Memo<usize>,
        is_press: impl Fn() -> bool + 'static,
    ) -> Node {
        let (frame, table, found) = (list.frame, list.frame.table, self.found);
        let id = move || list.id(line.get());
        let label = {
            let record = record.clone();
            move || list.fields.with(|fields| fields.label(frame, &record))
        };
        let record = record.clone();
        Node::new()
            .debug_id(id)
            .test_id(id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::TreeItem)
                    .label(label)
                    .level(move || {
                        let groups = table.spec().with(|spec| spec.groups.len());
                        u8::try_from(groups + found.get().depth + 1).ok()
                    })
                    .selected(move || Some(if self.is_selected.get() { AriaTriState::True } else { AriaTriState::False }))
                    .expanded(move || {
                        let found = found.get();
                        found.has_children.then_some(if found.is_open { AriaTriState::True } else { AriaTriState::False })
                    }),
            )
            .with(counted(list, line))
            .on_pointer(InteractionEvent::PointerDown, move |cx| list.has_shift.set(cx.event().shift()))
            .on_press(move |cx| {
                // Not every host says with the press which keys are held.
                let has_shift = list.has_shift.with_mut(std::mem::take);
                if is_press() {
                    list.press(&record, untrack(|| found.get()).at, has_shift || cx.event().shift());
                }
            })
    }
}

/// The line of a record. A tap selects and opens it. A finger pulls it aside to show a button that deletes it.
pub(super) fn record(list: List, record: EntityId, line: Memo<usize>) -> impl View {
    let (frame, table) = (list.frame, list.frame.table);
    let row = Row::new(list, line);
    let Row { found, is_selected, has_ring } = row;
    let can_delete = Memo::new(move || table.rules(|rules| rules.delete));
    // What the system covers at this side is no place for the button.
    let covered = move || if list.is_rtl.get() { list.edges.get().left } else { list.edges.get().right };
    let width = Memo::new(move || use_theme().scaled_control_px(DELETE) + covered());
    let swipe = use_swipe_reveal(move || width.get());
    let nests = Memo::new(move || table.spec().with(|spec| spec.nest.is_some()));
    let pulls = move || {
        let other = list.pulled.with_mut(|pulled| pulled.replace(swipe));
        if let Some(other) = other.filter(|other| *other != swipe) {
            other.set_open(false);
        }
    };
    // It can go while it is aside, as when people delete it. Then no other line has to wait for it.
    on_cleanup(move || {
        if list.pulled.try_with_untracked(|pulled| *pulled == Some(swipe)) == Ok(true) {
            let _is_there = list.pulled.try_set(None);
        }
    });
    let front = Node::new()
        .test_id(move || frame.id(format_args!("line-{}-front", line.get())))
        .with(swipe.movement(move || list.is_rtl.get()))
        .when(move || can_delete.get(), move || swipe.gesture(move || list.is_rtl.get(), pulls))
        .style(move || {
            let theme = use_theme();
            let (edges, found) = (list.edges.get(), found.get());
            let has_more = list.fields.with(|fields| !fields.more.is_empty());
            let height = theme.scaled_control_px(if has_more { HEIGHT } else { LOW }).max(LOW);
            let base = if is_selected.get() { parts::tinted(&theme) } else { theme.surface.base };
            let (hover, active) = (hover_bg(&theme, base), active_bg(&theme, base));
            let style = TypedStyle::new()
                .position_relative()
                // It covers the button.
                .z_index(1)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(12.0)
                .width_pct(100.0)
                .min_height_px(height)
                .padding_top(10.0)
                .padding_bottom(10.0)
                .padding_left(SIDE + edges.left)
                .padding_right(SIDE + edges.right)
                .border_bottom_width(1.0)
                .border_bottom_color(theme.border.subtle)
                .bg(base)
                .color(if found.is_match { theme.text.primary } else { theme.text.tertiary })
                .font_size(frame.text_size(&theme))
                .cursor(CursorKind::Pointer)
                .on_hover_with(|style| style.bg(hover))
                .on_active_with(|style| style.bg(active));
            if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-2.0) } else { style }
        })
        .child(Show::new(move || nests.get(), {
            let record = record.clone();
            move || nested(list, record.clone(), line)
        }))
        .child(KeyedRemount::new(move || list.fields.get(), {
            let record = record.clone();
            move |fields: &fields::Fields| content(list, &record, fields, line)
        }))
        // While a record is aside, its boxes and buttons and those of the others do not take the press.
        .child(Show::new(move || list.is_aside.get(), || {
            let style = TypedStyle::new().position_absolute().inset_top_px(0.0).inset_bottom_px(0.0);
            Node::new().style(move || style.clone().inset_left_px(0.0).inset_right_px(0.0).z_index(1))
        }));
    // The end of a swipe is no press, and a press closes what a swipe has opened.
    row.node(list, &record, line, move || !swipe.takes_press() && !list.put_back())
        .style(|| TypedStyle::new().position_relative().width_pct(100.0).overflow_clip())
        .child(front)
        // Screen readers have it after the record: there, nobody can swipe.
        .child(Show::new(move || can_delete.get(), move || {
            let (name, record) = (record.clone(), record.clone());
            let name = move || frame.say(Phrase::DeleteRecord(&list.fields.with(|fields| fields.name(frame, &name))));
            Node::new()
                .test_id(move || frame.id(format_args!("delete-{}", line.get())))
                .aria(AriaProps::new().role(AriaRole::Button).label(name))
                .with(InteractionProps::new().tab_index(-1_i16).keep_focus_on_press(true))
                .style(move || {
                    let theme = use_theme();
                    let pulled = swipe.pulled();
                    let style = TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(0.0)
                        .inset_bottom_px(0.0)
                        // It grows with a line that is pulled further.
                        .width_px(width.get().max(pulled))
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .cursor(CursorKind::Pointer)
                        .font_size(frame.text_size(&theme))
                        .font_weight(500);
                    let style = if list.is_rtl.get() {
                        style.inset_left_px(0.0).padding_left(covered())
                    } else {
                        style.inset_right_px(0.0).padding_right(covered())
                    };
                    // Nothing of it shines through at the edge of a line that is closed.
                    if pulled > 0.0 {
                        style.bg(theme.status.danger.solid).color(theme.status.danger.on_solid)
                    } else {
                        style.color(ColorRgba::TRANSPARENT)
                    }
                })
                .on_press(move |cx| {
                    cx.stop_propagation();
                    table.delete_record(&record);
                })
                .child(Text(move || frame.say(Phrase::Delete)).style(|| TypedStyle::new().max_lines(1)))
        }))
}

/// The button that shows and hides what is below a record, if there is something.
pub(super) fn toggle(list: List, record: EntityId, line: Memo<usize>) -> impl View {
    let found = Memo::new(move || list.found(line.get()).unwrap_or_default());
    let has_children = Memo::new(move || found.get().has_children);
    let toggle = move || list.frame.table.set_record_open(&record, !untrack(|| found.get()).is_open);
    let id = move || Some(list.frame.id(format_args!("toggle-{}", line.get())));
    Show::new(move || has_children.get(), move || {
        let icon = parts::chevron(move || list.is_rtl.get(), move || found.get().is_open);
        let button = parts::button(id, move || list.frame.say(Phrase::Below), icon, toggle.clone());
        roomy(11.0, done(toggle.clone()), button)
    })
}

/// What stands in front of a record in a view with records below others.
fn nested(list: List, record: EntityId, line: Memo<usize>) -> impl View {
    let depth = Memo::new(move || list.found(line.get()).unwrap_or_default().depth);
    // Records without others below them are in line with those that have some.
    let chevron = Node::new()
        .style(|| TypedStyle::new().width_px(use_theme().scaled_control_px(22.0)).flex_shrink(0.0))
        .child(toggle(list, record, line));
    // Together they are one item of the line, so that the first level has no gap more than the others.
    Node::new()
        .style(|| TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_shrink(0.0))
        .child(KeyedRemount::new(move || depth.get(), |depth: &usize| parts::indent(*depth)))
        .child(chevron)
}

/// The round picture beside what a record is called, if the view has one.
pub(super) fn avatar(list: List, record: &EntityId, fields: &fields::Fields) -> Option<impl View + use<>> {
    let is_name = |field: &Rc<Field>| fields.title.as_ref().is_some_and(|title| title.id == field.id);
    fields.avatar.as_ref().map(|field| picture::avatar(list.frame, list.name(record), record, field, is_name(field)))
}

/// The box in front of a record, if there is one.
pub(super) fn boxed(list: List, record: &EntityId, fields: &fields::Fields, line: Memo<usize>) -> Option<impl View + use<>> {
    let (frame, table) = (list.frame, list.frame.table);
    fields.check.as_ref().map(|field| {
        let cell = CellContext { is_end_aligned: false, ..frame.context(record, field) };
        let small = cell::content(frame, cell.clone());
        let check = move || {
            let is_possible = untrack(|| table.rules(|rules| rules.of(&cell.field.id).is_by_pointer()));
            if is_possible {
                cell.set(&EntityValue::Bool(untrack(|| cell.value()).as_bool() != Some(true)));
            }
            is_possible
        };
        roomy(14.0, check, small).test_id(move || frame.id(format_args!("line-{}-check", line.get())))
    })
}

fn content(list: List, record: &EntityId, fields: &fields::Fields, line: Memo<usize>) -> impl View + use<> {
    let frame = list.frame;
    // The list has its own places for the fields, whatever their columns in the table say.
    let cell = |field: &Rc<Field>| CellContext { is_end_aligned: false, ..frame.context(record, field) };
    let at_end = |cell: CellContext| CellContext { is_end_aligned: true, ..cell };
    let check = boxed(list, record, fields, line);
    let avatar = avatar(list, record, fields);
    let title = title(list, record, fields, line);
    let more: Vec<_> = fields.more.iter().map(cell).collect();
    // How many of them say something.
    let filled = Memo::new({
        let more = more.clone();
        move || more.iter().filter(|cell| !cell::is_empty(frame, cell)).count()
    });
    let first = Node::new()
        .style(|| TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(10.0).min_width_px(0.0))
        .child(Node::new().style(|| TypedStyle::new().flex_grow(1.0).flex_basis_px(0.0).min_width_px(0.0).font_weight(550)).child(title))
        .child(fields.end.as_ref().map(|field| value(list, at_end(cell(field)), |style| style.min_width_px(0.0).max_width_pct(50.0))));
    let second = Show::new(move || filled.get() > 0, move || {
        let mut more = more.clone();
        // Of several, the last has its place at the end, also where the others are empty.
        let last = if more.len() > 1 { more.pop().map(at_end) } else { None };
        let field = move |cell: CellContext, is_last: bool| {
            let is_many = cell.field.kind.is_many();
            let (shrink, most) = yielding(&cell.field.kind, is_last);
            value(list, cell, move |style| {
                // Several tags keep room for one of them and the number of the others: that is the least their line can be.
                let style = if is_many { style } else { style.min_width_px(0.0) };
                // One that has the line for itself takes all of it.
                style.flex_shrink(shrink).max_width_pct(if filled.get() > 1 { most } else { 100.0 })
            })
        };
        let row = Node::new()
            .style(|| {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(GAP)
                    .min_width_px(0.0)
                    .overflow_clip()
                    .color(theme.text.secondary)
                    .font_size(theme.typography.ui.size)
            })
            .children(more.into_iter().map(|cell| field(cell, false).into_any_view()).collect::<Vec<_>>());
        let Some(last) = last else { return row };
        // What is left of the line. It has no gap of its own.
        row.child(Node::new().style(|| TypedStyle::new().flex_grow(1.0).flex_basis_px(0.0).margin_inline_start(-GAP)))
            .child(field(last, true))
    });
    (
        check,
        avatar,
        Node::new()
            .style(|| TypedStyle::new().flex_col().flex_grow(1.0).flex_basis_px(0.0).min_width_px(0.0).gap(3.0))
            .child(first)
            .child(second),
    )
}

/// How much sooner than others a field in the second line gets shorter, and how much of the line it takes at most, in percent.
fn yielding(kind: &FieldType, is_last: bool) -> (f32, f32) {
    match kind {
        // Half a date says nothing.
        FieldType::Date | FieldType::DateTime => (0.0, 100.0),
        // A single option is short.
        FieldType::Choice { many: false, .. } => (1.0, 50.0),
        // Names can end in dots, so they give way first. Even sooner go tags, as long as a number can stand for some of them.
        kind => (if kind.is_many() { TAGS_SHRINK } else { NAME_SHRINK }, if is_last { 50.0 } else { 100.0 }),
    }
}

/// A value, or nothing if there is none, so that it leaves no gap.
pub(super) fn value(list: List, cell: CellContext, style: impl Fn(TypedStyle) -> TypedStyle + Copy + 'static) -> impl View {
    let frame = list.frame;
    let is_there = Memo::new({
        let cell = cell.clone();
        move || !cell::is_empty(frame, &cell)
    });
    Show::new(move || is_there.get(), move || {
        Node::new()
            .style(move || style(TypedStyle::new().flex_row().align_items(FlexAlign::Center)))
            .child(cell::content(frame, cell.clone()))
    })
}

/// What the record is called, and the editor for that.
pub(super) fn title(list: List, record: &EntityId, fields: &fields::Fields, line: Memo<usize>) -> AnyView {
    let frame = list.frame;
    match &fields.title {
        Some(field) => {
            // On a page around it, a list has room for all that a name says.
            KeyedRemount::new(move || frame.look.get().is_in_page, {
                let (record, field) = (record.clone(), Rc::clone(field));
                move |is_in_page: &bool| {
                    let frame = if *is_in_page { frame.for_title() } else { frame };
                    let cell = CellContext { is_end_aligned: false, ..frame.context(&record, &field) };
                    edited_title(list, frame, cell, line)
                }
            })
            .into_any_view()
        }
        None => {
            let record = record.clone();
            Text(move || list.fields.with(|fields| fields.name(frame, &record))).style(parts::one_line).into_any_view()
        }
    }
}

fn edited_title(list: List, frame: CollectionFrame, cell: CellContext, line: Memo<usize>) -> impl View {
    let table = frame.table;
    let is_edited = Memo::new({
        let cell = cell.clone();
        move || {
            let is_this = table.editing().is_some() && table.is_edited(&cell.record, &cell.field.id);
            // A record can be in several groups. The one that people chose is edited.
            is_this && list.cursor.get() == Some(line.get())
        }
    });
    let is_missing = Memo::new({
        let cell = cell.clone();
        move || cell::is_empty(frame, &cell)
    });
    let edited = cell.clone();
    Node::new()
        .style(|| TypedStyle::new().position_relative().flex_row().align_items(FlexAlign::Center).min_width_px(0.0))
        .child(KeyedRemount::new(move || is_missing.get(), move |is_missing: &bool| {
            if *is_missing {
                cell::untitled(frame, &cell).into_any_view()
            } else {
                cell::content(frame, cell.clone())
            }
        }))
        .child(Show::new(move || is_edited.get(), move || {
            let anchor = frame.id(format_args!("title"));
            Node::new()
                .debug_id(anchor.clone())
                .test_id(anchor.clone())
                // The editor is larger than the text by its padding, so that the text stays where it is.
                .style(|| {
                    TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(-TITLE_ROOM)
                        .inset_bottom_px(-TITLE_ROOM)
                        .inset_left_px(-cell::CELL_PADDING)
                        .inset_right_px(-cell::CELL_PADDING)
                        .z_index(1)
                })
                .child(cell::editor(frame, edited.clone(), &anchor))
        }))
}

/// The line below the records: it adds one, and leaves room for what the system covers.
pub(super) fn end(list: List) -> impl View {
    let frame = list.frame;
    let has_line = Memo::new(move || list.end.get().line.is_some());
    let has_ring = Memo::new(move || list.has_ring.get() && list.stop.with(|stop| *stop == Some(Stop::New(list.group()))));
    let id = move || list.end_id();
    (
        Show::new(move || has_line.get(), move || {
            Node::new()
                .debug_id(id)
                .test_id(id)
                .aria(AriaProps::new().role(AriaRole::TreeItem).label(move || frame.say(Phrase::NewRecord)))
                .style(move || {
                    let theme = use_theme();
                    let (left, right) = list.sides(false);
                    let style = TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .width_pct(100.0)
                        .min_height_px(theme.scaled_control_px(LOW).max(LOW))
                        .padding_left(left)
                        .padding_right(right)
                        .color(theme.text.secondary)
                        .font_size(frame.text_size(&theme))
                        .cursor(CursorKind::Pointer);
                    let style = hovered(style, &theme, list.cards.map_or(theme.surface.base, |cards| cards.ground.get()));
                    // In a gallery, it looks like a card that is not there yet.
                    let style = if list.has_columns() {
                        style.padding_xy(card::PADDING, 0.0).radius(theme.radius.lg)
                    } else {
                        style
                    };
                    if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-2.0) } else { style }
                })
                .on_press(move |cx| {
                    cx.stop_propagation();
                    list.has_ring.set(false);
                    if !list.put_back() {
                        list.add(list.group().as_deref().unwrap_or_default());
                    }
                })
                .child(parts::line_icon(parts::PLUS, 16.0))
                .child(Text(move || frame.say(Phrase::New)).style(parts::one_line))
        }),
        Show::new(move || list.end.get().room > 0.0, move || {
            Node::new()
                .test_id(frame.id(format_args!("room")))
                .style(move || TypedStyle::new().min_height_px(list.end.get().room))
        }),
    )
}

fn hovered(style: TypedStyle, theme: &Theme, ground: ColorRgba) -> TypedStyle {
    let (hover, active) = (hover_bg(theme, ground), active_bg(theme, ground));
    style.on_hover_with(|style| style.bg(hover)).on_active_with(|style| style.bg(active))
}
