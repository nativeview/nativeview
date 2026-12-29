//! The values of one field of all records, in the form that comparing them needs.

use std::cmp::Ordering;
use std::collections::HashMap;

use nativeview_i18n::{CollationOptions, LocaleId, sort_key};
use nativeview_query::{EntityId, EntityValue};
use nativeview_search::fold;

use crate::rank::is_rank;
use crate::schema::{FieldType, Schema};
use crate::view::Order;

/// Code of an unchecked checkbox. Zero is no code, it stands for "empty" where a list of codes can ask for that.
pub(crate) const UNCHECKED: u32 = 1;
/// Code of a checked checkbox.
pub(crate) const CHECKED: u32 = 2;
/// Stands for "no value" in [`Column::has_one_of`].
pub(crate) const NO_CODE: u32 = 0;

/// The largest distance from 1970 that a date can have in days, as in JavaScript: 273,790 years.
pub(crate) const MAX_DAYS: i64 = 100_000_000;
const MS_PER_DAY: i64 = 86_400_000;

/// A text and how it is written for finding it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Text {
    pub(crate) raw: Box<str>,
    /// Only if it differs from `raw`, and something is left of it: a text of accents alone is found by those.
    folded: Option<Box<str>>,
    /// Bytes that sort as the text does. Empty until a view needs the order.
    order: Box<[u8]>,
}

impl Text {
    /// A text that is only looked at, or also sorted if there is a language to sort it in.
    pub(crate) fn new(raw: &str, order: Option<&LocaleId>) -> Self {
        let folded = fold(raw);
        Self {
            folded: (folded != raw && !folded.is_empty()).then(|| folded.into_boxed_str()),
            raw: raw.into(),
            order: order.map(|locale| Self::order_of(raw, locale)).unwrap_or_default(),
        }
    }

    fn order_of(raw: &str, locale: &LocaleId) -> Box<[u8]> {
        // Numbers inside a text count as numbers: `Item 2` comes before `Item 10`.
        sort_key(locale, raw, CollationOptions::default().with_numeric(true)).into()
    }

    pub(crate) fn folded(&self) -> &str {
        self.folded.as_deref().unwrap_or(&self.raw)
    }

    pub(crate) fn compare(&self, other: &Self) -> Ordering {
        self.order.cmp(&other.order)
    }
}

/// Numbers for the ids of options and records, so that comparing two is comparing integers.
#[derive(Debug, Default)]
struct Dictionary {
    ids: Vec<Box<str>>,
    codes: HashMap<Box<str>, u32>,
    /// So many codes are options of the schema, in its order.
    options: usize,
}

impl Dictionary {
    fn code(&mut self, id: &str) -> u32 {
        if let Some(code) = self.codes.get(id) {
            return *code;
        }
        self.ids.push(id.into());
        let code = self.ids.len() as u32;
        self.codes.insert(id.into(), code);
        code
    }

    /// Options in the order of the schema, then everything else by id.
    fn compare(&self, a: u32, b: u32) -> Ordering {
        let known = |code: u32| code as usize <= self.options;
        match (known(a), known(b)) {
            (false, false) => self.ids[a as usize - 1].cmp(&self.ids[b as usize - 1]),
            _ => a.cmp(&b),
        }
    }
}

#[derive(Debug)]
enum Values {
    /// `NaN` where there is none.
    Number(Vec<f64>),
    /// [`NO_CODE`] where there is none.
    One(Vec<u32>),
    Many(Vec<Box<[u32]>>),
    Text(Vec<Option<Text>>),
}

/// A value on its way into a column.
#[derive(Debug, Clone)]
pub(crate) enum Cell {
    Number(f64),
    One(u32),
    Many(Box<[u32]>),
    Text(Option<Text>),
}

impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            // Two missing numbers are the same, which `NaN` is not.
            (Self::Number(a), Self::Number(b)) => a.to_bits() == b.to_bits(),
            (Self::One(a), Self::One(b)) => a == b,
            (Self::Many(a), Self::Many(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Column {
    values: Values,
    dictionary: Dictionary,
    /// The language texts are sorted in, if a view sorts them.
    language: Option<LocaleId>,
    /// Texts are ranks, which compare byte by byte in every language.
    ranks: bool,
    checkbox: bool,
    codes: Vec<u32>,
}

/// A number that can be compared and added up: no infinity, and one zero. `NaN` stands for none.
pub(crate) const fn canonical(number: f64) -> f64 {
    if number.is_finite() { number + 0.0 } else { f64::NAN }
}

/// 2^63, the first number that is too large for an integer. Turning it into an `i64` would hide that.
const TOO_LARGE: f64 = 9_223_372_036_854_775_808.0;

/// The number a field of this kind holds, `NaN` if it cannot hold the value.
pub(crate) fn number_in(kind: &FieldType, value: Option<&EntityValue>) -> f64 {
    match (kind, value) {
        (FieldType::Number, Some(EntityValue::Float(value))) => canonical(*value),
        // Some programs write whole numbers as `2.0`.
        (FieldType::Integer, Some(EntityValue::Float(value))) => {
            let is_whole = *value < TOO_LARGE && (*value as i64) as f64 == *value;
            if is_whole { canonical(*value) } else { f64::NAN }
        }
        (FieldType::Number | FieldType::Integer, Some(EntityValue::Int(value))) => *value as f64,
        (FieldType::Date, Some(EntityValue::Int(day))) if day.unsigned_abs() <= MAX_DAYS as u64 => {
            *day as f64
        }
        (FieldType::DateTime, Some(EntityValue::Int(ms)))
            if ms.unsigned_abs() <= (MAX_DAYS * MS_PER_DAY) as u64 =>
        {
            *ms as f64
        }
        _ => f64::NAN,
    }
}

/// Whether a field of this kind can hold a number. There is a last day, and there are no halves of an integer.
pub(crate) fn can_hold(kind: &FieldType, number: f64) -> bool {
    let stored = Column::stored(kind, &Cell::Number(number), |_| "");
    (*kind != FieldType::Integer || number < TOO_LARGE) && number_in(kind, Some(&stored)) == number
}

/// The text a field of this kind holds. An empty one is none.
pub(crate) fn text_in<'a>(kind: &FieldType, value: Option<&'a EntityValue>) -> Option<&'a str> {
    match value {
        Some(EntityValue::Text(text)) if *kind == FieldType::Rank => is_rank(text).then_some(text),
        Some(EntityValue::Text(text)) => (!text.is_empty()).then_some(text),
        _ => None,
    }
}

/// The id an option or a record is stored under.
pub(crate) fn id_in<'a>(kind: &FieldType, value: &'a EntityValue) -> Option<&'a str> {
    match (kind, value) {
        (FieldType::Choice { .. }, EntityValue::Text(id))
        | (FieldType::Reference { .. }, EntityValue::Ref(EntityId(id))) => {
            (!id.is_empty()).then_some(id.as_str())
        }
        _ => None,
    }
}

/// An option, a record or the state of a box as a record stores it.
fn stored_id(kind: &FieldType, id: &str) -> EntityValue {
    match kind {
        FieldType::Checkbox => EntityValue::Bool(id == "true"),
        FieldType::Reference { .. } => EntityValue::Ref(id.into()),
        _ => EntityValue::Text(id.to_owned()),
    }
}

impl Column {
    /// A column without any value for `rows` records.
    pub(crate) fn new(kind: &FieldType, rows: usize) -> Self {
        let mut dictionary = Dictionary::default();
        let values = match kind {
            FieldType::Text | FieldType::Rank => Values::Text(vec![None; rows]),
            FieldType::Number | FieldType::Integer | FieldType::Date | FieldType::DateTime => {
                Values::Number(vec![f64::NAN; rows])
            }
            FieldType::Checkbox => {
                // In the order of `UNCHECKED` and `CHECKED`.
                dictionary.code("false");
                dictionary.options = dictionary.code("true") as usize;
                Values::One(vec![UNCHECKED; rows])
            }
            FieldType::Choice { options, .. } => {
                for option in options {
                    dictionary.code(&option.id);
                }
                dictionary.options = options.len();
                Self::codes(kind, rows)
            }
            FieldType::Reference { .. } => Self::codes(kind, rows),
        };
        Self {
            values,
            dictionary,
            language: None,
            ranks: *kind == FieldType::Rank,
            checkbox: *kind == FieldType::Checkbox,
            codes: Vec::new(),
        }
    }

    fn codes(kind: &FieldType, rows: usize) -> Values {
        if kind.is_many() {
            Values::Many(vec![Box::default(); rows])
        } else {
            Values::One(vec![NO_CODE; rows])
        }
    }

    /// Makes sure that texts can be sorted in this language.
    pub(crate) fn sort_in(&mut self, locale: &LocaleId) {
        if let Values::Text(texts) = &mut self.values
            && !self.ranks
            && self.language.as_ref() != Some(locale)
        {
            for text in texts.iter_mut().flatten() {
                text.order = Text::order_of(&text.raw, locale);
            }
            self.language = Some(locale.clone());
        }
    }

    /// A text as this column holds it.
    pub(crate) fn as_text(&self, raw: &str) -> Text {
        Text::new(raw, self.language.as_ref())
    }

    pub(crate) fn push_empty(&mut self, kind: &FieldType) {
        match &mut self.values {
            Values::Number(numbers) => numbers.push(f64::NAN),
            Values::One(codes) => codes.push(match kind {
                FieldType::Checkbox => UNCHECKED,
                _ => NO_CODE,
            }),
            Values::Many(sets) => sets.push(Box::default()),
            Values::Text(texts) => texts.push(None),
        }
    }

    /// Reads a value of a record. `None` if the row already holds it, which costs no memory to find out.
    pub(crate) fn change(
        &mut self,
        kind: &FieldType,
        row: usize,
        value: Option<&EntityValue>,
    ) -> Option<Cell> {
        match &self.values {
            Values::Number(numbers) => {
                let new = number_in(kind, value);
                (new.to_bits() != numbers[row].to_bits()).then_some(Cell::Number(new))
            }
            Values::One(codes) => {
                let new = match (kind, value) {
                    (FieldType::Checkbox, value) => {
                        let checked = matches!(value, Some(EntityValue::Bool(true)));
                        if checked { CHECKED } else { UNCHECKED }
                    }
                    (_, Some(value)) => {
                        id_in(kind, value).map_or(NO_CODE, |id| self.dictionary.code(id))
                    }
                    _ => NO_CODE,
                };
                (new != codes[row]).then_some(Cell::One(new))
            }
            Values::Many(sets) => {
                self.codes.clear();
                let items = match value {
                    Some(EntityValue::List(items)) => items.as_slice(),
                    // A field that held one value before it could hold several.
                    Some(one) => std::slice::from_ref(one),
                    None => &[],
                };
                for id in items.iter().filter_map(|item| id_in(kind, item)) {
                    let code = self.dictionary.code(id);
                    if !self.codes.contains(&code) {
                        self.codes.push(code);
                    }
                }
                (*self.codes != *sets[row]).then(|| Cell::Many(self.codes.as_slice().into()))
            }
            Values::Text(texts) => {
                let new = text_in(kind, value);
                let old = texts[row].as_ref().map(|text| &*text.raw);
                (new != old).then(|| Cell::Text(new.map(|raw| Text::new(raw, self.language.as_ref()))))
            }
        }
    }

    /// The value in this row, or that of a new record.
    pub(crate) fn cell(&self, row: Option<usize>) -> Cell {
        match &self.values {
            Values::Number(numbers) => Cell::Number(row.map_or(f64::NAN, |row| numbers[row])),
            Values::One(codes) => Cell::One(match row {
                Some(row) => codes[row],
                None if self.checkbox => UNCHECKED,
                None => NO_CODE,
            }),
            Values::Many(sets) => Cell::Many(row.map(|row| sets[row].clone()).unwrap_or_default()),
            Values::Text(texts) => Cell::Text(row.and_then(|row| texts[row].clone())),
        }
    }

    /// A stored value, as it would be in this column. Options and records it has never seen are none.
    pub(crate) fn read(&self, kind: &FieldType, value: &EntityValue) -> Cell {
        let code = |value: &EntityValue| id_in(kind, value).and_then(|id| self.known_code(id));
        match &self.values {
            Values::Number(_) => Cell::Number(number_in(kind, Some(value))),
            Values::One(_) if self.checkbox => Cell::One(match value {
                EntityValue::Bool(true) => CHECKED,
                _ => UNCHECKED,
            }),
            Values::One(_) => Cell::One(code(value).unwrap_or(NO_CODE)),
            Values::Many(_) => Cell::Many(code(value).into_iter().collect()),
            Values::Text(_) => Cell::Text(text_in(kind, Some(value)).map(|text| self.as_text(text))),
        }
    }

    /// A value as a record stores it. `id` knows what is behind a code.
    pub(crate) fn stored<'a>(kind: &FieldType, cell: &Cell, id: impl Fn(u32) -> &'a str) -> EntityValue {
        let stored = |code: &u32| stored_id(kind, id(*code));
        match cell {
            Cell::Number(number) if number.is_nan() => EntityValue::Null,
            Cell::Number(number) if *kind == FieldType::Number => EntityValue::Float(*number),
            Cell::Number(number) => EntityValue::Int(*number as i64),
            Cell::One(NO_CODE) | Cell::Text(None) => EntityValue::Null,
            Cell::One(code) => stored(code),
            Cell::Many(codes) => EntityValue::List(codes.iter().map(stored).collect()),
            Cell::Text(Some(text)) => EntityValue::Text(text.raw.to_string()),
        }
    }

    pub(crate) fn stored_code(&self, kind: &FieldType, code: u32) -> EntityValue {
        stored_id(kind, self.id(code))
    }

    pub(crate) fn set(&mut self, row: usize, cell: Cell) {
        match (&mut self.values, cell) {
            (Values::Number(numbers), Cell::Number(number)) => numbers[row] = number,
            (Values::One(codes), Cell::One(code)) => codes[row] = code,
            (Values::Many(sets), Cell::Many(set)) => sets[row] = set,
            (Values::Text(texts), Cell::Text(text)) => texts[row] = text,
            _ => debug_assert!(false, "a cell belongs to the column that read it"),
        }
    }

    /// The number in this row, `NaN` if there is none.
    pub(crate) fn number(&self, row: usize) -> f64 {
        match &self.values {
            Values::Number(numbers) => numbers[row],
            _ => f64::NAN,
        }
    }

    /// The codes in this row. A field that holds one value is one that never holds more.
    pub(crate) fn codes_in(&self, row: usize) -> &[u32] {
        match &self.values {
            Values::One(codes) if codes[row] != NO_CODE => std::slice::from_ref(&codes[row]),
            Values::Many(sets) => &sets[row],
            _ => &[],
        }
    }

    pub(crate) fn text(&self, row: usize) -> Option<&Text> {
        match &self.values {
            Values::Text(texts) => texts[row].as_ref(),
            _ => None,
        }
    }

    /// Whether a value of this row is among `codes`, or [`NO_CODE`] is and there is none.
    pub(crate) fn has_one_of(&self, row: usize, codes: &[u32]) -> bool {
        match self.codes_in(row) {
            [] => codes.contains(&NO_CODE),
            values => values.iter().any(|value| codes.contains(value)),
        }
    }

    /// Whether people see a value here. A box that is not checked is none.
    pub(crate) fn is_filled(&self, row: usize) -> bool {
        match &self.values {
            Values::Number(numbers) => !numbers[row].is_nan(),
            Values::One(codes) if self.checkbox => codes[row] == CHECKED,
            Values::One(codes) => codes[row] != NO_CODE,
            Values::Many(sets) => !sets[row].is_empty(),
            Values::Text(texts) => texts[row].is_some(),
        }
    }

    /// The code of an option or a record, whether or not a row has it yet.
    pub(crate) fn code(&mut self, id: &str) -> u32 {
        self.dictionary.code(id)
    }

    /// The code of an option or a record that was seen before.
    pub(crate) fn known_code(&self, id: &str) -> Option<u32> {
        self.dictionary.codes.get(id).copied()
    }

    /// The last code there is. They start at one.
    pub(crate) fn last_code(&self) -> u32 {
        self.dictionary.ids.len() as u32
    }

    /// Whether a code is an option of the schema.
    pub(crate) const fn is_option(&self, code: u32) -> bool {
        code as usize <= self.dictionary.options
    }

    /// The option or record behind a code.
    pub(crate) fn id(&self, code: u32) -> &str {
        &self.dictionary.ids[code as usize - 1]
    }

    pub(crate) fn compare_codes(&self, a: u32, b: u32) -> Ordering {
        self.dictionary.compare(a, b)
    }

    /// A number that sorts as the row does, as far as eight bytes go, and whether rows with the same number are equal.
    pub(crate) fn sort_number(&self, row: usize, order: Order) -> (u64, bool) {
        const LAST: u64 = u64::MAX;
        let first_bytes = |bytes: &[u8]| {
            let mut first = [0; 8];
            let length = bytes.len().min(8);
            first[..length].copy_from_slice(&bytes[..length]);
            u64::from_be_bytes(first)
        };
        let (number, exact) = match &self.values {
            Values::Number(numbers) if numbers[row].is_nan() => return (LAST, true),
            Values::Number(numbers) => {
                // The order of `total_cmp`: negative numbers count backwards.
                let bits = numbers[row].to_bits();
                let sign = 1 << 63;
                (if bits & sign == 0 { bits | sign } else { !bits }, true)
            }
            Values::One(_) | Values::Many(_) => match self.codes_in(row) {
                [] => return (LAST, true),
                [code, rest @ ..] => match *code as usize <= self.dictionary.options {
                    true => (u64::from(*code), rest.is_empty() && matches!(self.values, Values::One(_))),
                    // After all options, in an order that only the ids know.
                    false => (u64::from(u32::MAX), false),
                },
            },
            Values::Text(texts) => match &texts[row] {
                None => return (LAST, true),
                Some(text) if self.ranks => (first_bytes(text.raw.as_bytes()), false),
                Some(text) => (first_bytes(&text.order), false),
            },
        };
        match order {
            Order::Ascending => (number.min(LAST - 1), exact),
            Order::Descending => ((LAST - 1) - number.min(LAST - 1), exact),
        }
    }

    /// Which of two rows comes first. Rows without a value come last either way.
    pub(crate) fn compare(&self, a: usize, b: usize, order: Order) -> Ordering {
        let smallest_first = match &self.values {
            Values::Number(numbers) => {
                let (a, b) = (numbers[a], numbers[b]);
                if a.is_nan() || b.is_nan() {
                    return a.is_nan().cmp(&b.is_nan());
                }
                a.total_cmp(&b)
            }
            Values::One(_) | Values::Many(_) => {
                let (a, b) = (self.codes_in(a), self.codes_in(b));
                if a.is_empty() || b.is_empty() {
                    return a.is_empty().cmp(&b.is_empty());
                }
                let codes = a.iter().zip(b).map(|(a, b)| self.dictionary.compare(*a, *b));
                codes
                    .into_iter()
                    .find(|order| order.is_ne())
                    .unwrap_or(a.len().cmp(&b.len()))
            }
            Values::Text(texts) => match (&texts[a], &texts[b]) {
                (Some(a), Some(b)) if self.ranks => a.raw.cmp(&b.raw),
                (Some(a), Some(b)) => a.compare(b),
                (a, b) => return a.is_none().cmp(&b.is_none()),
            },
        };
        order.of(smallest_first)
    }
}

impl Order {
    pub(crate) const fn of(self, smallest_first: Ordering) -> Ordering {
        match self {
            Self::Ascending => smallest_first,
            Self::Descending => smallest_first.reverse(),
        }
    }
}

/// The columns that open views need. The others are not kept.
#[derive(Debug)]
pub(crate) struct Columns {
    slots: Vec<Slot>,
}

#[derive(Debug, Default)]
struct Slot {
    column: Option<Column>,
    views: u32,
}

impl Columns {
    pub(crate) fn new(schema: &Schema) -> Self {
        Self {
            slots: schema.fields().iter().map(|_| Slot::default()).collect(),
        }
    }

    /// The column of a field that a view uses.
    pub(crate) fn get(&self, field: usize) -> Option<&Column> {
        self.slots[field].column.as_ref()
    }

    /// The column of a field, without values if no view used it before.
    pub(crate) fn require(&mut self, field: usize, kind: &FieldType, rows: usize) -> &mut Column {
        self.slots[field].column.get_or_insert_with(|| Column::new(kind, rows))
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (usize, &mut Column)> {
        let columns = self.slots.iter_mut().enumerate();
        columns.filter_map(|(field, slot)| slot.column.as_mut().map(|column| (field, column)))
    }

    /// Whether the field had no column before a view that is opening asked for it.
    pub(crate) fn is_new(&self, field: usize) -> bool {
        self.slots[field].views == 0
    }

    pub(crate) fn acquire(&mut self, fields: &[usize]) {
        fields.iter().for_each(|field| self.slots[*field].views += 1);
    }

    pub(crate) fn release(&mut self, fields: &[usize]) {
        fields.iter().for_each(|field| self.slots[*field].views -= 1);
        self.drop_unused();
    }

    pub(crate) fn drop_unused(&mut self) {
        for slot in self.slots.iter_mut().filter(|slot| slot.views == 0) {
            slot.column = None;
        }
    }
}
