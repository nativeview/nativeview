//! Everything a collection says in words of its own: [`Phrase`].

use std::fmt;
use std::rc::Rc;

use nativeview_collection_view::prelude::{Aggregate, FieldType, Near, Order, Problem, ViewError};

/// Something a [`CollectionView`](super::CollectionView) says in words of its own, and what that is about.
///
/// It is written in English. For another language, an app gives the collection a function that turns a phrase into a
/// text, or into `None` where the English text can stay:
///
/// ```rust
/// use nativeview_collection_view::UseTable;
/// use nativeview_ui::prelude::*;
/// use nativeview_view::View;
///
/// fn german(phrase: &Phrase<'_>) -> Option<String> {
///     match phrase {
///         Phrase::Records { count: 1, .. } => Some("Ein Datensatz".to_owned()),
///         Phrase::Records { number, .. } => Some(format!("{number} Datensätze")),
///         _ => None,
///     }
/// }
///
/// fn deals(table: UseTable) -> impl View {
///     CollectionView::builder().table(table).phrases(german).build()
/// }
///
/// assert_eq!(Phrase::Records { count: 1_200, number: "1,200" }.to_string(), "1,200 records");
/// assert_eq!(german(&Phrase::Records { count: 1_200, number: "1.200" }).unwrap(), "1.200 Datensätze");
/// ```
///
/// The function runs where the text is shown. If it reads the language from a signal, all texts change with it.
///
/// Numbers and dates in a phrase are already written in the language of the collection's
/// [`Environment`](nativeview_collection_view::prelude::Environment). Names of fields, options and records are what the
/// app calls them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Phrase<'a> {
    /// `Records`: what screen readers call the collection if the app has no name for it.
    Collection,
    /// `12 records`. Where a line shows this, `number` stands out from the text around it.
    Records {
        /// How many, to choose between singular and plural.
        count: usize,
        /// The same as people write it.
        number: &'a str,
    },
    /// `12 cells`: how many are selected. `number` stands out here too.
    Cells {
        /// How many, to choose between singular and plural.
        count: usize,
        /// The same as people write it.
        number: &'a str,
    },
    /// `3 selected`: how many records of a list are. `number` stands out here too.
    Selected {
        /// How many.
        count: usize,
        /// The same as people write it.
        number: &'a str,
    },
    /// `Total`: the line below the records that says what they add up to.
    Totals,
    /// `Average 85`: what values add up to. `value` stands out if this is about the selected cells.
    ///
    /// Below a column, a sum stands without a name.
    Total {
        /// What was made of the values.
        aggregate: Aggregate,
        /// The result, as the values are written.
        value: &'a str,
    },

    /// `No records yet`.
    Empty,
    /// `No records match the filter`.
    NoMatch,
    /// `This record is not here`: the page of a record that is not there yet, or that somebody has deleted.
    Gone,
    /// `This view cannot be shown: there is no field …`.
    BadView(&'a ViewError),
    /// Why something was not done, for example `3 cells could not take the value`.
    Problem(&'a Problem),

    /// `Untitled`: a record without a name.
    Untitled,
    /// `Empty`: stands on the page of a record where a field has no value.
    Blank,
    /// `Open Harbour Logistics`: the button beside a record that a field refers to.
    Follow(&'a str),
    /// `No stage`: the group of the records that have no value in this field.
    No(&'a str),
    /// `Checked`.
    Checked,
    /// `Not checked`.
    NotChecked,
    /// `10 to 20`: a group of numbers.
    Range {
        /// The first number in it.
        from: &'a str,
        /// The first number that is not in it.
        to: &'a str,
    },
    /// `Q4 2026`: a group of dates.
    Quarter {
        /// From 1 to 4.
        quarter: u8,
        /// The year.
        year: &'a str,
    },
    /// `Tomorrow`, `Next 7 days`: a group of dates around today.
    Near(Near),

    /// `New`: the line below the records that adds one.
    New,
    /// `New record`: the same for screen readers, and in a collection without records.
    NewRecord,
    /// `Add a record to Won`: the button in the heading of a group.
    AddTo(&'a str),
    /// `Delete`: what a swipe uncovers.
    Delete,
    /// `Delete Harbour bridge`: the same for screen readers.
    DeleteRecord(&'a str),
    /// `Open`: the button that shows a record on its own.
    Open,
    /// `Show or hide what is below`: the button in front of a record with others below it.
    Below,

    /// `Find owner`: the field to search in the options or records for a cell.
    Find(&'a str),
    /// `Nothing found`: there.
    NothingFound,
    /// `This is not a number`: why an editor does not take a text, for a field of this type.
    Refused(&'a FieldType),
    /// `Previous month`: a button of the calendar.
    PreviousMonth,
    /// `Next month`: a button of the calendar.
    NextMonth,

    /// `Hidden`: stands above the stages of a board that people have hidden.
    Hidden,
    /// `Move up`: puts a card in front of the one before it.
    MoveUp,
    /// `Move down`: puts a card behind the one after it.
    MoveDown,
    /// `Move to`: stands above the stages that a card can go to.
    MoveTo,
    /// `Harbour bridge picked up`: screen readers hear this when people take a card.
    PickedUp(&'a str),
    /// `Over Won`: and this while they hold it over a stage.
    Over(&'a str),
    /// `Harbour bridge moved to Won`: and this when they let go of it.
    MovedTo {
        /// What the card is called.
        record: &'a str,
        /// What the stage is called.
        group: &'a str,
    },
    /// `Harbour bridge put back`: or this, if it stays where it was.
    PutBack(&'a str),

    /// `Options of Amount`: the button that opens the menu of a column, a stage or a card.
    OptionsOf(&'a str),
    /// `Sort smallest first`: sorts by a field of this type.
    Sort {
        /// What the field holds.
        kind: &'a FieldType,
        /// The direction.
        order: Order,
    },
    /// `Do not sort`.
    DoNotSort,
    /// `Move left`.
    MoveLeft,
    /// `Move right`.
    MoveRight,
    /// `Wider`.
    Wider,
    /// `Narrower`.
    Narrower,
    /// `Usual width`: takes back how wide people made the column.
    UsualWidth,
    /// `Hide`.
    Hide,
    /// `Show after this column`: stands above the fields that are hidden.
    ShowAfter,

    /// `edit`: what the key beside it does.
    EditKey,
    /// `select`: what the keys beside it do.
    SelectKey,
    /// `copy`: what the keys beside it do.
    CopyKey,
    /// `undo`: what the keys beside it do.
    UndoKey,
}

impl fmt::Display for Phrase<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Self::Records { count, number } => {
                return write!(f, "{number} {}", if count == 1 { "record" } else { "records" });
            }
            Self::Cells { count, number } => {
                return write!(f, "{number} {}", if count == 1 { "cell" } else { "cells" });
            }
            Self::Selected { count: _, number } => return write!(f, "{number} selected"),
            Self::Total { aggregate, value } => return write!(f, "{} {value}", name_of(aggregate)),
            Self::BadView(error) => return write!(f, "This view cannot be shown: {error}"),
            Self::Problem(problem) => return sentence(f, &problem.to_string()),
            Self::No(field) => return write!(f, "No {}", field.to_lowercase()),
            Self::Range { from, to } => return write!(f, "{from} to {to}"),
            Self::Quarter { quarter, year } => return write!(f, "Q{quarter} {year}"),
            Self::Near(Near::Last(days)) => return write!(f, "Last {days} days"),
            Self::Near(Near::Next(days)) => return write!(f, "Next {days} days"),
            Self::AddTo(group) => return write!(f, "Add a record to {group}"),
            Self::DeleteRecord(record) => return write!(f, "Delete {record}"),
            Self::PickedUp(record) => return write!(f, "{record} picked up"),
            Self::Over(group) => return write!(f, "Over {group}"),
            Self::MovedTo { record, group } => return write!(f, "{record} moved to {group}"),
            Self::PutBack(record) => return write!(f, "{record} put back"),
            Self::Follow(record) => return write!(f, "Open {record}"),
            Self::Find(field) => return write!(f, "Find {}", field.to_lowercase()),
            Self::OptionsOf(field) => return write!(f, "Options of {field}"),
            Self::Sort { kind, order } => sort(kind, order),
            Self::Refused(FieldType::Number) => "This is not a number",
            Self::Refused(FieldType::Integer) => "This is not a whole number",
            Self::Refused(FieldType::Date) => "This is not a date",
            Self::Refused(FieldType::DateTime) => "This is not a date and a time",
            Self::Refused(_) => "This does not fit here",
            Self::Collection => "Records",
            Self::Totals => "Total",
            Self::Empty => "No records yet",
            Self::NoMatch => "No records match the filter",
            Self::Gone => "This record is not here",
            Self::Untitled => "Untitled",
            Self::Blank => "Empty",
            Self::Checked => "Checked",
            Self::NotChecked => "Not checked",
            Self::Near(Near::Earlier) => "Earlier",
            Self::Near(Near::Yesterday) => "Yesterday",
            Self::Near(Near::Today) => "Today",
            Self::Near(Near::Tomorrow) => "Tomorrow",
            Self::Near(Near::Later) => "Later",
            Self::New => "New",
            Self::NewRecord => "New record",
            Self::Delete => "Delete",
            Self::Open => "Open",
            Self::Below => "Show or hide what is below",
            Self::NothingFound => "Nothing found",
            Self::PreviousMonth => "Previous month",
            Self::NextMonth => "Next month",
            Self::DoNotSort => "Do not sort",
            Self::Hidden => "Hidden",
            Self::MoveUp => "Move up",
            Self::MoveDown => "Move down",
            Self::MoveTo => "Move to",
            Self::MoveLeft => "Move left",
            Self::MoveRight => "Move right",
            Self::Wider => "Wider",
            Self::Narrower => "Narrower",
            Self::UsualWidth => "Usual width",
            Self::Hide => "Hide",
            Self::ShowAfter => "Show after this column",
            Self::EditKey => "edit",
            Self::SelectKey => "select",
            Self::CopyKey => "copy",
            Self::UndoKey => "undo",
        })
    }
}

/// Errors begin with a small letter, because they can be a part of others.
fn sentence(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    let mut rest = text.chars();
    if let Some(first) = rest.next() {
        write!(f, "{}", first.to_uppercase())?;
    }
    f.write_str(rest.as_str())
}

const fn name_of(aggregate: Aggregate) -> &'static str {
    match aggregate {
        Aggregate::Count => "Count",
        Aggregate::Filled => "Filled",
        Aggregate::Empty => "Empty",
        Aggregate::Distinct => "Different",
        Aggregate::Sum => "Sum",
        Aggregate::Average => "Average",
        Aggregate::Min => "Min",
        Aggregate::Max => "Max",
    }
}

const fn sort(kind: &FieldType, order: Order) -> &'static str {
    match (kind, order) {
        (FieldType::Text, Order::Ascending) => "Sort A to Z",
        (FieldType::Text, Order::Descending) => "Sort Z to A",
        (FieldType::Number | FieldType::Integer, Order::Ascending) => "Sort smallest first",
        (FieldType::Number | FieldType::Integer, Order::Descending) => "Sort largest first",
        (FieldType::Date | FieldType::DateTime, Order::Ascending) => "Sort earliest first",
        (FieldType::Date | FieldType::DateTime, Order::Descending) => "Sort latest first",
        (_, Order::Ascending) => "Sort ascending",
        (_, Order::Descending) => "Sort descending",
    }
}

type Say = dyn Fn(&Phrase<'_>) -> Option<String>;

/// The function with which an app turns every [`Phrase`] into its language. Any
/// `Fn(&Phrase<'_>) -> Option<String>` is one.
#[derive(Clone)]
pub struct Phrases(Rc<Say>);

impl Phrases {
    pub(super) fn say(&self, phrase: &Phrase<'_>) -> Option<String> {
        (self.0)(phrase)
    }
}

impl<F: Fn(&Phrase<'_>) -> Option<String> + 'static> From<F> for Phrases {
    fn from(say: F) -> Self {
        Self(Rc::new(say))
    }
}

impl fmt::Debug for Phrases {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Phrases").finish_non_exhaustive()
    }
}
