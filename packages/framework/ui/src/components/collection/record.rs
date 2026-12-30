//! One record, with its fields below each other: [`layout`].
//!
//! This is a table that is turned on its side. The arrows go up and down from field to field, and Tab goes on to the
//! next one while people fill them in. A press on a value edits it. If the view has several records, it shows the one
//! with the cursor, or the first.
//!
//! Nothing that people do there changes another record, or one of the pictures: they do not see those as fields.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_collection_view::prelude::{
    CellAt, Command, CursorStep, EditOn, Field, FieldType, Outcome, Schema, Selection,
};
use nativeview_primitives::{ScrollIntoViewOptions, live_region, use_scroll_into_view};
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::{LocalSignal, Memo, StoredValue, create_effect, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaLive, AriaRole, AriaTriState, CursorKind, UserSelect};
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View, use_node_ref};

use super::cell::CELL_PADDING;
use super::footer::footer_of_record;
use super::{CellContext, CollectionFrame, Phrase, Reference, act, cell, parts, picture};
use crate::components::interactive::{InteractionProps, hover_bg};
use crate::theme::use_theme;

/// How wide the names of the fields are, before the scale of the text.
const NAMES: f32 = 132.0;
/// How much room a value needs beside its name, before the scale of the text. Without it, the name stands above the value.
const VALUES: f32 = 120.0;
/// Room between two fields.
const GAP: f32 = 2.0;
/// Room above and below options, which can have several lines too.
const CHIP_ROOM: f32 = 5.0;

/// The page of a record.
#[derive(Clone, Copy)]
struct Page {
    frame: CollectionFrame,
    record: Memo<Option<Shown>>,
    /// The first and the last field that are selected, and the one with the cursor.
    selected: Memo<Option<(usize, usize, usize)>>,
    has_focus: LocalSignal<bool>,
    /// The pointer went down with Shift. A press does not say which keys are down.
    has_shift: StoredValue<bool>,
    /// The names stand above the values.
    is_narrow: Memo<bool>,
}

/// The record on the page, and how many stand above it in the view.
#[derive(Clone, PartialEq)]
struct Shown {
    record: EntityId,
    at: usize,
}

/// The fields of a page, each with its place among all that the view shows.
#[derive(Clone, PartialEq, Default)]
struct Places {
    /// What the record is called.
    title: Option<(usize, Rc<Field>)>,
    lines: Vec<(usize, Rc<Field>)>,
    cover: Option<Rc<Field>>,
    avatar: Option<Rc<Field>>,
}

impl Places {
    /// Gives the fields of the view their places. The caller runs again when they change.
    fn of(frame: CollectionFrame) -> Self {
        let fields = frame.table.fields();
        let mut lines: Vec<_> =
            fields.iter().enumerate().filter_map(|(at, field)| Some((at, frame.field(field)?))).collect();
        // The first field is what every layout calls the record.
        let has_title = lines.first().is_some_and(|(_, field)| field.kind == FieldType::Text);
        let title = has_title.then(|| lines.remove(0));
        Self { title, lines, cover: frame.role("cover"), avatar: frame.role("avatar") }
    }
}

/// The fields that are pictures here and no lines. The caller runs again when they change.
fn pictures(frame: CollectionFrame) -> Vec<String> {
    let (cover, avatar) = (frame.role("cover"), frame.role("avatar"));
    let table = frame.table;
    let is_cover = |field: &String| cover.as_ref().is_some_and(|cover| cover.id == *field);
    let title = table.spec().with(|spec| {
        // As in `Places::of`.
        let is_name = |schema: &Schema, id: &String| schema.field(id).is_some_and(|field| field.kind == FieldType::Text);
        let title = |schema: &Schema| {
            spec.shown_fields(schema).find(|field| !is_cover(field)).filter(|field| is_name(schema, field)).cloned()
        };
        untrack(|| table.collection().with(|collection| title(collection.schema())))
    });
    // The initials of the name need no field of their own.
    let avatar = avatar.as_ref().filter(|avatar| Some(&avatar.id) != title.as_ref());
    cover.iter().chain(avatar).map(|field| field.id.clone()).collect()
}

pub(super) fn layout(frame: CollectionFrame) -> impl View {
    let frame = frame.for_page();
    let table = frame.table;
    let pictures = Memo::new(move || pictures(frame));
    create_effect(move || pictures.with(|pictures| untrack(|| table.set_aside(pictures.clone()))));
    untrack(|| table.set_aside(pictures.get()));
    on_cleanup(move || table.set_aside(Vec::new()));
    // Another layout can have selected several records. Nobody sees the others here, so they do not change with this one.
    let has_others = Memo::new(move || {
        table.selection(|selection| selection.range().is_some_and(|(first, last)| first.record != last.record))
    });
    create_effect(move || {
        if has_others.get() {
            untrack(|| table.run(Command::Collapse));
        }
    });
    let width = LocalSignal::new(0.0_f32);
    let page = Page {
        frame,
        record: Memo::new(move || {
            let chosen = table.selection(|selection| selection.cursor().map(|cursor| cursor.record)).unwrap_or(0);
            table.read(|shown| {
                let there = |at| Some(Shown { record: shown.outline.record(shown.view, at)?.clone(), at });
                there(chosen).or_else(|| there(0))
            })?
        }),
        selected: Memo::new(move || {
            let (first, last) = table.selection(Selection::range)?;
            Some((first.field, last.field, table.selection(Selection::cursor)?.field))
        }),
        has_focus: LocalSignal::new(false),
        has_shift: StoredValue::new(false),
        is_narrow: Memo::new(move || {
            let width = width.get();
            width > 0.0 && width < use_theme().scaled_control_px(NAMES + VALUES)
        }),
    };
    let places = Memo::new(move || Places::of(frame));
    let is_there = Memo::new(move || page.record.with(Option::is_some));
    let last = StoredValue::new(None::<EntityId>);
    let record = Memo::new(move || {
        let now = page.record.get().map(|shown| shown.record);
        last.with_mut(|last| {
            let is_renamed = last.as_ref().zip(now.as_ref()).is_some_and(|(last, now)| frame.is_renamed(last, now));
            if !is_renamed {
                *last = now;
            }
            last.clone()
        })
    });
    let id = frame.id(format_args!("grid"));
    let active = Memo::new(move || {
        let (.., cursor) = page.selected.get().filter(|_| is_there.get() && table.editing().is_none())?;
        Some(page.id(cursor))
    });
    Node::new()
        .style(|| TypedStyle::new().flex_col().flex_grow(1.0).width_pct(100.0).min_width_px(0.0).min_height_px(0.0))
        .child(
            Node::new()
                .debug_id(id.clone())
                .test_id(id)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Grid)
                        .label(move || frame.label())
                        .read_only(move || !frame.can_edit(EditOn::is_possible))
                        .active_descendant(move || active.get()),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0_i16))
                .with(frame.takes_focus())
                .with(act::commands(frame, || false, move |command| page.run(command)))
                .with(act::paste(frame, || false, move |text| page.paste(text)))
                .on_resize(move |cx| width.set(cx.event().width()))
                .on_pointer(InteractionEvent::PointerDown, move |cx| page.has_shift.set(cx.event().shift()))
                .on_focus(move |cx| {
                    page.has_focus.set(true);
                    // Without a cursor, the arrow keys have nowhere to start.
                    if cx.event().flags().focus_visible() && untrack(|| page.selected.get()).is_none() {
                        page.select(0);
                    }
                })
                .on_blur(move |_| page.has_focus.set(false))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_col()
                        .gap(theme.spacing.md)
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .user_select(UserSelect::None)
                        .color(theme.text.primary)
                        .font_size(frame.text_size(&theme))
                        // The field with the cursor shows where the focus is.
                        .on_focus_visible_with(|ring| ring.outline(0.0, theme.border.focus))
                })
                .child(KeyedRemount::new(
                    move || (record.get(), places.get()),
                    move |(record, places): &(Option<EntityId>, Places)| match record {
                        Some(record) => content(page, record, places).into_any_view(),
                        None => missing(frame).into_any_view(),
                    },
                )),
        )
        .child(footer_of_record(frame))
        // The region is always there, so that a screen reader notices when the record goes.
        .child(live_region(AriaLive::Polite, move || {
            if is_there.get() { String::new() } else { why_missing(frame) }
        }))
}

impl Page {
    /// What a value is called in tests, and for screen readers.
    fn id(self, at: usize) -> String {
        self.frame.id(format_args!("field-{at}"))
    }

    fn cell(self, field: usize) -> Option<CellAt> {
        untrack(|| self.record.with(|shown| Some(CellAt { record: shown.as_ref()?.at, field })))
    }

    fn select(self, field: usize) {
        if let Some(cell) = self.cell(field) {
            self.frame.table.select(cell);
        }
    }

    /// The field with the cursor.
    fn cursor(self) -> Option<CellContext> {
        untrack(|| {
            let (.., at) = self.selected.get()?;
            let field = self.frame.field(self.frame.table.fields().get(at)?)?;
            self.record.with(|shown| Some(self.frame.context(&shown.as_ref()?.record, &field)))
        })
    }

    /// What people do with a value: they edit it, or check it. With Shift, everything up to it is selected.
    fn press(self, at: usize, field: &str, extend: bool) {
        let table = self.frame.table;
        let has_shift = self.has_shift.with_mut(std::mem::take);
        let Some(cell) = self.cell(at) else { return };
        if extend || has_shift {
            table.extend(cell);
            return;
        }
        table.select(cell);
        // There is nothing else to do with a value here, so one click is enough also where a table wants two.
        let starts = untrack(|| table.rules(|rules| rules.of(field)));
        if starts.is_by_pointer() && !table.edit(None) {
            table.run(Command::Press);
        }
    }

    /// Puts in what people paste, from the field with the cursor on.
    fn paste(self, text: &str) {
        let table = self.frame.table;
        let rows = act::cells_of(text);
        // Several lines are the lines of one text, if that is where people are. A copied column still goes down the fields.
        let is_one = rows.len() > 1 && !table.has_copied(&rows) && !untrack(|| table.selection(Selection::is_range));
        let cell = self.cursor().filter(|cell| is_one && cell.field.kind == FieldType::Text);
        let Some(cell) = cell else { return table.paste_into_record(rows) };
        let is_name = untrack(|| table.fields()).first() == Some(&cell.field.id);
        let lines = text.lines().map(str::trim_end);
        // What a record is called has no lines.
        let text = if is_name {
            lines.map(str::trim_start).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
        } else {
            lines.collect::<Vec<_>>().join("\n").trim_end().to_owned()
        };
        table.set(&cell.record, &cell.field.id, &EntityValue::Text(text));
    }

    /// Does what a key means here, where the fields are below each other.
    fn run(self, command: Command<'_>) -> Outcome {
        let command = match command {
            Command::Go { step, extend } => {
                let step = match step {
                    CursorStep::Up(1) => CursorStep::Before,
                    CursorStep::Down(1) => CursorStep::After,
                    CursorStep::Up(_) | CursorStep::Top | CursorStep::First => CursorStep::First,
                    CursorStep::Down(_) | CursorStep::Bottom | CursorStep::Last => CursorStep::Last,
                    // Nothing is beside a field.
                    CursorStep::Before | CursorStep::After => return Outcome::Ignored,
                };
                Command::Go { step, extend }
            }
            Command::Press => {
                let Some(cell) = self.cursor() else { return Outcome::Ignored };
                if let Some(reference) = untrack(|| self.frame.reference(&cell)) {
                    self.frame.follow(reference);
                    return Outcome::Done;
                }
                if cell.field.kind == FieldType::Checkbox { Command::Press } else { Command::Edit }
            }
            // All that people see are the fields of this record.
            Command::SelectAll => {
                let last = untrack(|| self.frame.table.fields().len()).checked_sub(1);
                let Some((first, last)) = self.cell(0).zip(last.and_then(|last| self.cell(last))) else {
                    return Outcome::Ignored;
                };
                self.frame.table.select(first);
                self.frame.table.extend(last);
                return Outcome::Done;
            }
            // These are about the lines of a table, and here is only one.
            Command::FillDown
            | Command::SetOpen(_)
            | Command::Indent
            | Command::Outdent
            | Command::Raise
            | Command::Lower => return Outcome::Ignored,
            other => other,
        };
        match self.frame.table.run(command) {
            // It is open already.
            Outcome::Open(_) => Outcome::Done,
            outcome => outcome,
        }
    }
}

/// Everything about a record: its picture, what it is called, and its fields.
fn content(page: Page, record: &EntityId, places: &Places) -> impl View + use<> {
    let frame = page.frame;
    let name = Memo::new({
        let title = places.title.as_ref().map(|(_, field)| frame.context(record, field));
        move || {
            let name = title.as_ref().map(|cell| cell::text(frame, &cell.field, &cell.value())).unwrap_or_default();
            if name.is_empty() { frame.say(Phrase::Untitled) } else { name }
        }
    });
    let is_name = |field: &Rc<Field>| places.title.as_ref().is_some_and(|(_, title)| title.id == field.id);
    let cover = places.cover.as_ref().map(|field| {
        Node::new()
            .style(|| TypedStyle::new().radius(use_theme().radius.lg).overflow_clip().max_width_pct(100.0))
            .child(picture::cover(frame, name, record, field))
    });
    let avatar = places.avatar.as_ref().map(|field| picture::avatar(frame, name, record, field, is_name(field)));
    let has_avatar = avatar.is_some();
    let title = places.title.as_ref().map(|(at, field)| value(page, frame.for_headline(), record, *at, field));
    let head = (has_avatar || title.is_some()).then(|| {
        Node::new()
            .aria(AriaProps::new().role(AriaRole::Row))
            .style(move || {
                // The name begins where the names of the fields do.
                let start = if has_avatar { 0.0 } else { -CELL_PADDING };
                let style = TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0).min_width_px(0.0);
                style.margin_inline_start(start)
            })
            .child(avatar)
            .child(title)
    });
    let lines = places.lines.iter().map(|(at, field)| line(page, record, *at, field).into_any_view());
    let lines = Node::new()
        .style(|| TypedStyle::new().flex_col().gap(GAP).min_width_px(0.0))
        .children(lines.collect::<Vec<_>>());
    (cover, head, lines)
}

/// The name of a field, and its value beside it.
fn line(page: Page, record: &EntityId, at: usize, field: &Rc<Field>) -> impl View + use<> {
    let frame = page.frame;
    let icon = parts::field_icon(field);
    let title = frame.title(field);
    let id = field.id.clone();
    Node::new()
        .test_id(frame.id(format_args!("line-{at}")))
        .aria(AriaProps::new().role(AriaRole::Row))
        .style(move || {
            let style = TypedStyle::new().min_width_px(0.0);
            if page.is_narrow.get() { style.flex_col() } else { style.flex_row().align_items(FlexAlign::FlexStart) }
        })
        // For a finger, the name is a part of the value.
        .on_press(move |cx| {
            cx.stop_propagation();
            page.press(at, &id, cx.event().shift());
        })
        .child(
            Node::new()
                .aria(AriaProps::new().role(AriaRole::RowHeader))
                .style(move || {
                    let theme = use_theme();
                    let style = TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .flex_shrink(0.0)
                        .min_width_px(0.0)
                        .color(theme.text.secondary)
                        .cursor(CursorKind::Default);
                    if page.is_narrow.get() {
                        return style.padding_top(theme.spacing.xs);
                    }
                    style.width_px(theme.scaled_control_px(NAMES)).min_height_px(parts::line_height(super::frame::VALUE))
                })
                .child(icon)
                .child(Text(title).style(parts::one_line)),
        )
        .child(value(page, frame, record, at, field))
}

/// A value, and the editor for it. `frame` says how large its text is.
fn value(page: Page, frame: CollectionFrame, record: &EntityId, at: usize, field: &Rc<Field>) -> impl View + use<> {
    let table = frame.table;
    let cell = CellContext { is_end_aligned: false, ..frame.context(record, field) };
    let is_title = frame.is_headline();
    let is_text = field.kind == FieldType::Text;
    let is_edited = Memo::new({
        let cell = cell.clone();
        move || table.editing().is_some() && table.is_edited(&cell.record, &cell.field.id)
    });
    let can_change = Memo::new({
        let field = Rc::clone(field);
        move || table.rules(|rules| rules.of(&field.id).is_possible())
    });
    let answers = Memo::new({
        let field = Rc::clone(field);
        move || table.rules(|rules| rules.of(&field.id).is_by_pointer())
    });
    let is_selected = Memo::new(move || {
        page.selected.get().is_some_and(|(first, last, _)| first < last && (first..=last).contains(&at))
    });
    let has_cursor = Memo::new(move || page.selected.get().is_some_and(|(.., cursor)| cursor == at));
    let has_ring = Memo::new(move || page.has_focus.get() && has_cursor.get() && !is_edited.get());
    let is_blank = Memo::new({
        let cell = cell.clone();
        // A name has words of its own for that, and an editor a place to type.
        move || !is_title && !is_edited.get() && cell::is_empty(frame, &cell)
    });
    let node = use_node_ref();
    use_scroll_into_view(node, move || has_cursor.get() && page.has_focus.get(), ScrollIntoViewOptions::nearest());
    let id = page.id(at);
    let (edited, pressed) = (cell.clone(), field.id.clone());
    // Without a name beside it, a screen reader would only hear the value.
    let label = {
        let (cell, name) = (cell.clone(), frame.title(field));
        move || {
            is_title.then(|| {
                let value = cell::text(frame, &cell.field, &cell.value());
                format!("{name}, {}", if value.is_empty() { frame.say(Phrase::Untitled) } else { value })
            })
        }
    };
    let reference = Memo::new({
        let cell = cell.clone();
        move || frame.reference(&cell)
    });
    Node::new()
        .node_ref(node)
        .debug_id(id.clone())
        .test_id(id.clone())
        .aria(
            AriaProps::new()
                .role(AriaRole::GridCell)
                .label(label)
                .key_shortcuts(move || reference.with(Option::is_some).then_some("Space"))
                .selected(move || {
                    let is_selected = is_selected.get() || has_cursor.get();
                    Some(if is_selected { AriaTriState::True } else { AriaTriState::False })
                })
                .read_only(move || !can_change.get()),
        )
        .on_press(move |cx| {
            cx.stop_propagation();
            page.press(at, &pressed, cx.event().shift());
        })
        .style(move || {
            let theme = use_theme();
            let base = if is_selected.get() { parts::tinted(&theme) } else { theme.surface.base };
            let hover = hover_bg(&theme, base);
            let style = TypedStyle::new()
                .position_relative()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .min_width_px(0.0)
                // Every value is as high as one line of a text, and grows with its lines.
                .min_height_px(frame.value_height())
                .padding_xy(CELL_PADDING, if is_text { frame.text_room(&theme) } else { CHIP_ROOM })
                .radius(theme.radius.md)
                .bg(base)
                .font_size(frame.text_size(&theme))
                .font_weight(frame.weight());
            let style = if page.is_narrow.get() && !is_title {
                style.margin_inline_start(-CELL_PADDING)
            } else {
                style.flex_grow(1.0).flex_basis_px(0.0)
            };
            let style = if answers.get() {
                style.cursor(CursorKind::Pointer).on_hover_with(|style| style.bg(hover))
            } else {
                style.cursor(CursorKind::Default)
            };
            if has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(-1.0) } else { style }
        })
        .child(
            Node::new()
                .style(|| {
                    let style = TypedStyle::new().flex_row().align_items(FlexAlign::Center);
                    style.flex_grow(1.0).flex_basis_px(0.0).min_width_px(0.0)
                })
                .child(cell::below_editor(frame, cell, is_edited, is_blank, Phrase::Blank)),
        )
        .child(follow(page, &edited, at, reference))
        .child(Show::new(move || is_edited.get(), move || cell::editor(frame, edited.clone(), &id)))
}

/// The button that shows the record that a value refers to.
fn follow(page: Page, cell: &CellContext, at: usize, reference: Memo<Option<Reference>>) -> impl View + use<> {
    let frame = page.frame;
    let name = {
        let cell = cell.clone();
        move || frame.say(Phrase::Follow(&cell::text(frame, &cell.field, &cell.value())))
    };
    Show::new(move || reference.with(Option::is_some), move || {
        let press = move || {
            if let Some(reference) = untrack(|| reference.get()) {
                frame.follow(reference);
            }
        };
        let id = move || Some(frame.id(format_args!("follow-{at}")));
        // Its line is no higher than those without a button.
        Node::new()
            .style(|| TypedStyle::new().flex_shrink(0.0).margin_top(-3.0).margin_bottom(-3.0))
            .child(parts::button(id, name.clone(), parts::line_icon(parts::OPEN, 14.0), press))
    })
}

/// What stands there without the record. An app can only know what to say if the view itself is right.
fn missing(frame: CollectionFrame) -> impl View {
    let is_right = Memo::new(move || frame.table.view().error().is_none());
    KeyedRemount::new(move || is_right.get(), move |is_right: &bool| match frame.empty.filter(|_| *is_right) {
        Some(empty) => empty.render(()),
        None => Text(move || why_missing(frame)).style(|| parts::quiet().max_lines(3)).into_any_view(),
    })
}

/// It is not there yet, somebody has deleted it, or nobody can say which one is meant.
fn why_missing(frame: CollectionFrame) -> String {
    match frame.table.view().error() {
        Some(error) => frame.say(Phrase::BadView(&error)),
        None => frame.say(Phrase::Gone),
    }
}
