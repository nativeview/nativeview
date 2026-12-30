//! What a group says about itself in every layout: what its records have in common, how many there are, and what they add
//! up to.

use std::rc::Rc;

use nativeview_collection_view::prelude::{Aggregate, Field, GroupBy, GroupRef};
use nativeview_query::EntityValue;
use nativeview_reactive::{Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, IntoAnyView, KeyedRemount, Text, View};
use nativeview_virtual_list::ItemKey;

use super::footer::count_in;
use super::{CollectionFrame, cell, parts};
use crate::theme::use_theme;

/// The values on the way to a group.
pub(super) type Path = Rc<[EntityValue]>;

/// Names a group for those who keep something about it.
pub(super) fn key_of(path: &Path) -> ItemKey {
    ItemKey::from_hash(format!("{path:?}").as_bytes())
}

/// Which totals there is room for.
#[derive(Clone, PartialEq, Default)]
pub(super) struct Room {
    /// The field that people think of first, as its numbers stand right below. Its total is the last one, without a name.
    pub(super) above: Option<String>,
    /// There is room for one only: the one above its numbers, or the first.
    pub(super) is_narrow: bool,
}

/// What a group says about itself.
#[derive(Clone, PartialEq, Default)]
struct Facts {
    len: usize,
    is_open: bool,
    totals: Vec<Sum>,
}

/// What the records of a group add up to.
#[derive(Clone, PartialEq)]
struct Sum {
    name: String,
    text: String,
    /// Nobody has to see the name of its field.
    is_plain: bool,
}

/// A group in a layout, with what it says about itself.
#[derive(Clone, Copy)]
pub(super) struct Section {
    frame: CollectionFrame,
    shared: StoredValue<Option<Shared>>,
    name: Memo<String>,
    facts: Memo<Facts>,
}

/// What the records of a group have in common: a value of a field, or a part of its values.
type Shared = (Rc<Field>, GroupBy, EntityValue);

fn shared(frame: CollectionFrame, path: &Path) -> Option<Shared> {
    let by = untrack(|| frame.table.spec().with(|spec| spec.groups.get(path.len().checked_sub(1)?).cloned()))?;
    Some((frame.field(&by.field)?, by.by, path.last()?.clone()))
}

/// What the records of the group at the end of a path have in common, in words.
pub(super) fn name_of(frame: CollectionFrame, path: &Path) -> String {
    shared(frame, path).map(|(field, by, value)| cell::group_name(frame, &field, by, &value)).unwrap_or_default()
}

impl Section {
    /// The group at the end of a path.
    pub(super) fn new(frame: CollectionFrame, path: &Path, room: impl Fn() -> Room + 'static) -> Self {
        let table = frame.table;
        let shared = StoredValue::new(shared(frame, path));
        let name = Memo::new({
            let path = Rc::clone(path);
            move || name_of(frame, &path)
        });
        let path = Rc::clone(path);
        let facts = Memo::new(move || {
            let wanted = Wanted::of(frame, room());
            // Totals change with the values, and not only when lines do.
            table.view().read(|_| ());
            let found = table.read(|shown| {
                let group = shown.view.group(&path)?;
                Some((group.len(), shown.outline.is_open(&path), wanted.numbers(&group)))
            });
            let (len, is_open, numbers) = found.flatten().unwrap_or_default();
            Facts { len, is_open, totals: wanted.sums(numbers) }
        });
        Self { frame, shared, name, facts }
    }

    /// What its records have in common, as it looks in a cell.
    pub(super) fn value(self) -> Option<AnyView> {
        self.shared.get().map(|(field, by, value)| cell::heading(self.frame, &field, by, &value))
    }

    /// What its records have in common, in words.
    pub(super) fn name(self) -> String {
        self.name.get()
    }

    pub(super) fn is_open(self) -> bool {
        self.facts.with(|facts| facts.is_open)
    }

    /// Everything it says, for screen readers.
    pub(super) fn label(self) -> String {
        self.facts.with(|facts| {
            let (count, _) = parts::records(self.frame, facts.len);
            let sums = facts.totals.iter().map(|sum| format!("{} {}", sum.name, sum.text));
            [self.name.get(), count].into_iter().chain(sums).collect::<Vec<_>>().join(", ")
        })
    }

    /// How many records it has.
    pub(super) fn count(self) -> impl View {
        Text(move || self.facts.with(|facts| count_in(self.frame, facts.len))).style(|| quiet().flex_shrink(0.0))
    }

    /// What they add up to: a text for every total.
    pub(super) fn totals(self) -> impl View {
        KeyedRemount::new(move || self.facts.with(|facts| facts.totals.clone()), |sums: &Vec<Sum>| {
            let texts = sums.iter().map(|sum| {
                if sum.is_plain { sum.text.clone() } else { format!("{} {}", sum.name, sum.text) }
            });
            texts.map(|text| Text(text).style(quiet).into_any_view()).collect::<Vec<_>>()
        })
    }
}

fn quiet() -> TypedStyle {
    let theme = use_theme();
    parts::one_line().color(theme.text.secondary).font_weight(450).tabular_nums()
}

/// The totals that the view asks for, in the order in which they are shown.
struct Wanted {
    frame: CollectionFrame,
    /// With their place in [`ViewSpec::totals`](nativeview_collection_view::prelude::ViewSpec::totals).
    totals: Vec<(usize, Rc<Field>, Aggregate)>,
    room: Room,
}

impl Wanted {
    /// The caller runs again when the view asks for something else.
    fn of(frame: CollectionFrame, room: Room) -> Self {
        let mut totals: Vec<_> = frame.table.spec().with(|spec| {
            let totals = spec.totals.iter().enumerate();
            // The number of records is there already.
            totals.filter_map(|(at, total)| Some((at, frame.field(total.field.as_deref()?)?, total.aggregate))).collect()
        });
        totals.sort_by_key(|(_, field, _)| Some(&field.id) == room.above.as_ref());
        Self { frame, totals, room }
    }

    fn numbers(&self, group: &GroupRef<'_>) -> Vec<Option<f64>> {
        self.totals.iter().map(|(at, ..)| group.total(*at)).collect()
    }

    /// The numbers as people read them. Not while the view is read, because there nobody notices that the language
    /// changes.
    fn sums(&self, numbers: Vec<Option<f64>>) -> Vec<Sum> {
        let sums = self.totals.iter().zip(numbers).filter_map(|((_, field, aggregate), number)| {
            let text = parts::total(self.frame, field, *aggregate, number?);
            Some(Sum { name: self.frame.title(field), text, is_plain: Some(&field.id) == self.room.above.as_ref() })
        });
        let mut sums: Vec<_> = sums.collect();
        if self.room.is_narrow {
            let best = sums.iter().position(|sum| sum.is_plain).unwrap_or(0);
            sums = sums.into_iter().skip(best).take(1).collect();
        }
        sums
    }
}
