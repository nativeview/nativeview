//! The line below a collection: [`footer`].

use nativeview_abi::FlexAlign;
use nativeview_collection_view::prelude::{Aggregate, CellTotals, EditOn, Field, FieldType, Selection};
use nativeview_i18n::{format_decimal, format_integer};
use nativeview_query::EntityValue;
use nativeview_primitives::craft::truncate::{LRI, PDI};
use nativeview_reactive::{Memo, StoredValue, create_effect, on_cleanup};
use nativeview_style::{PlatformKind, TypedStyle};
use nativeview_tables::FlexWrap;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View};

use super::{CollectionFrame, Phrase, parts};
use crate::shortcuts::use_is_apple_platform;
use crate::theme::use_theme;

/// How long a message about something that was not done stays.
const MESSAGE_MS: u32 = 8_000;

/// How many records there are, or what the selected cells add up to, and why something was not done.
pub(crate) fn footer(frame: CollectionFrame) -> impl View {
    line(frame, Under::Lines)
}

/// Only why something was not done, below a single record.
pub(crate) fn footer_of_record(frame: CollectionFrame) -> impl View {
    line(frame, Under::Record)
}

/// The same below a table: with the keys that do most of the work while a single cell is selected.
pub(crate) fn footer_of_table(frame: CollectionFrame) -> impl View {
    line(frame, Under::Table)
}

/// What the footer stands below.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Under {
    Lines,
    Table,
    Record,
}

fn line(frame: CollectionFrame, under: Under) -> impl View {
    forget_in_time(frame);
    let is_hidden = Memo::new(move || under == Under::Record || frame.look.get().is_footer_hidden);
    let has_problem = Memo::new(move || frame.table.problem().is_some());
    // What went wrong is said also where nothing else is.
    Show::new(
        move || !is_hidden.get() || has_problem.get(),
        move || {
            Node::new()
                .test_id(frame.id(format_args!("footer")))
                .style(|| {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .flex_shrink(0.0)
                        .gap(theme.spacing.md)
                        .min_height_px(theme.scaled_control_px(34.0))
                        .padding_xy(theme.scaled_control_px(14.0), theme.scaled_control_px(6.0))
                        .border_top_width(1.0)
                        .border_top_color(theme.border.default)
                        .background(theme.surface.base)
                })
                .child(Show::new(move || !is_hidden.get(), move || facts(frame, under == Under::Table)))
                .child(message(frame, has_problem))
        },
    )
}

fn facts(frame: CollectionFrame, is_table: bool) -> impl View {
    let totals = Memo::new(move || if frame.is_list() { None } else { frame.table.totals() });
    // A list has records and no cells.
    let picked = Memo::new(move || {
        let (first, last) = frame.table.selection(Selection::range).filter(|_| frame.is_list())?;
        (last.record > first.record).then_some(last.record - first.record + 1)
    });
    let count = Memo::new(move || frame.table.view().read(|view| view.root().len()).unwrap_or(0));
    Node::new()
        .style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .flex_grow(1.0)
                .min_width_px(0.0)
                .gap(theme.spacing.md)
        })
        .child(KeyedRemount::new(
            move || (totals.get().is_some(), picked.get().is_some()),
            move |(is_range, is_picked): &(bool, bool)| {
                if *is_range {
                    sums(frame, totals).into_any_view()
                } else if *is_picked {
                    fact(None, move || {
                        let count = picked.get().unwrap_or(0);
                        let number = count_in(frame, count);
                        (frame.say(Phrase::Selected { count, number: &number }), number)
                    })
                    .into_any_view()
                } else {
                    counted(frame, count, is_table).into_any_view()
                }
            },
        ))
}

fn counted(frame: CollectionFrame, count: Memo<usize>, is_table: bool) -> impl View {
    let has_keys = is_table && !matches!(PlatformKind::runtime(), PlatformKind::Ios | PlatformKind::Android);
    let has_cursor = Memo::new(move || has_keys && frame.table.selection(|selection| selection.cursor().is_some()));
    (
        fact(Some(frame.id(format_args!("count"))), move || parts::records(frame, count.get())),
        Show::new(move || has_cursor.get(), move || hints(frame)),
    )
}

/// How many cells are selected, their sum and their average.
fn sums(frame: CollectionFrame, totals: Memo<Option<CellTotals>>) -> impl View {
    let has_numbers = Memo::new(move || totals.get().is_some_and(|totals| totals.numbers > 0));
    // If all numbers come from one column, they are written as there.
    let written = move |number: f64| {
        let fields = frame.table.selection(selected_fields);
        let fields = fields.map(|(first, last)| frame.table.fields().get(first..=last).map(<[_]>::to_vec));
        let numbers = fields.flatten().unwrap_or_default().into_iter().filter_map(|field| frame.field(&field));
        let mut numbers = numbers.filter(|field| matches!(field.kind, FieldType::Number | FieldType::Integer));
        match (numbers.next(), numbers.next()) {
            (Some(field), None) => number_in(frame, &field, number),
            _ => locale_of(frame, |locale| format_decimal(locale, number)),
        }
    };
    let cells = move || {
        let count = totals.get().map_or(0, |totals| totals.cells);
        let number = count_in(frame, count);
        (frame.say(Phrase::Cells { count, number: &number }), number)
    };
    let total = move |aggregate, number: Option<f64>| {
        let value = number.map_or_else(String::new, written);
        (frame.say(Phrase::Total { aggregate, value: &value }), value)
    };
    let sum = move || total(Aggregate::Sum, totals.get().map(|totals| totals.sum));
    let average = move || total(Aggregate::Average, totals.get().and_then(|totals| totals.average()));
    (fact(None, cells), Show::new(move || has_numbers.get(), move || (fact(None, sum), fact(None, average))))
}

/// A number that was made of the values of a field, as the values are written.
pub(crate) fn number_in(frame: CollectionFrame, field: &Field, number: f64) -> String {
    match frame.column(&field.id, |column| column.format.clone()) {
        // It gets what a record would have.
        Some(format) if field.kind == FieldType::Integer && number.fract() == 0.0 => {
            format(&EntityValue::Int(number as i64))
        }
        Some(format) => format(&EntityValue::Float(number)),
        None => locale_of(frame, |locale| format_decimal(locale, number)),
    }
}

/// How many there are, as people write that number.
pub(crate) fn count_in(frame: CollectionFrame, count: usize) -> String {
    locale_of(frame, |locale| format_integer(locale, i64::try_from(count).unwrap_or(i64::MAX)))
}

fn selected_fields(selection: &Selection) -> Option<(usize, usize)> {
    selection.range().map(|(first, last)| (first.field, last.field))
}

fn locale_of(frame: CollectionFrame, write: impl FnOnce(&nativeview_i18n::LocaleId) -> String) -> String {
    write(&frame.words.locale())
}

fn fact(id: Option<String>, said: impl Fn() -> (String, String) + 'static) -> impl View {
    parts::fact(id, said, |theme| TypedStyle::new().font_size(theme.typography.label.size).flex_shrink(0.0))
}

fn quiet_text() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new().font_size(theme.typography.label.size).color(theme.text.secondary).text_nowrap()
}

/// The keys that do most of the work.
fn hints(frame: CollectionFrame) -> impl View {
    let primary = if use_is_apple_platform() { "⌘" } else { "Ctrl " };
    let can = Memo::new(move || {
        let has_records = frame.table.rules(|rules| rules.add || rules.delete);
        (frame.can_edit(|on| on.enter), has_records || frame.can_edit(EditOn::is_possible))
    });
    let says = move |phrase: Phrase<'static>| move || frame.say(phrase);
    let all = KeyedRemount::new(move || can.get(), move |(enter, change): &(bool, bool)| {
        (
            enter.then(|| hint("↵", says(Phrase::EditKey))),
            hint("⇧ ←→", says(Phrase::SelectKey)),
            hint(&format!("{primary}C"), says(Phrase::CopyKey)),
            change.then(|| hint(&format!("{primary}Z"), says(Phrase::UndoKey))),
        )
    });
    // They say nothing that a screen reader does not know better.
    Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(|| {
            let theme = use_theme();
            TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(theme.spacing.md)
        })
        .child(all)
}

fn hint<D: Fn() -> String + 'static>(key: &str, does: D) -> impl View + use<D> {
    // Keys read from left to right in every language.
    let key = format!("{LRI}{key}{PDI}");
    let key = Node::new()
        .style(|| {
            let theme = use_theme();
            TypedStyle::new().padding_xy(5.0, 1.0).radius(theme.radius.sm).background(theme.surface.subtle)
        })
        .child(Text(key).style(|| {
            let theme = use_theme();
            TypedStyle::new().font_size(theme.typography.caption.size).color(theme.text.primary)
        }));
    Node::new()
        .style(|| TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(5.0).flex_shrink(0.0))
        .child((key, Text(does).style(quiet_text)))
}

/// Why the last thing was not done. The region is always there, so that a screen reader notices what comes into it.
fn message(frame: CollectionFrame, has_problem: Memo<bool>) -> impl View {
    let text = move || frame.table.problem().map(|problem| frame.say(Phrase::Problem(&problem))).unwrap_or_default();
    Text(text)
        .test_id(frame.id(format_args!("message")))
        .aria(AriaProps::new().role(AriaRole::Status).live(AriaLive::Polite))
        .style(move || {
            let theme = use_theme();
            let style = TypedStyle::new().font_size(theme.typography.label.size).color(theme.status.danger.text);
            if has_problem.get() { style } else { style.height_px(0.0) }
        })
}

/// Takes the message away once people had time to read it.
fn forget_in_time(frame: CollectionFrame) {
    let waiting = StoredValue::new(None::<nativeview_reactive::Task>);
    let stop = move || {
        if let Ok(Some(task)) = waiting.try_write(Option::take) {
            task.cancel();
        }
    };
    on_cleanup(stop);
    create_effect(move || {
        let problem = frame.table.problem();
        stop();
        if problem.is_none() {
            return;
        }
        let task = nativeview_reactive::spawn(async move {
            nativeview_timer::sleep_ms(MESSAGE_MS).await;
            if waiting.try_write(Option::take).is_ok() {
                frame.table.forget_problem();
            }
        });
        let _is_there = waiting.try_write(|waiting| *waiting = task);
    });
}
