//! From a place in a view back to the fields that put a record there.
//!
//! A view puts every record in a place, because of its fields. This is the way back: dropping a card in another
//! column, an appointment on another day, or a row between two others changes the fields that define the place, and
//! the view then shows the record there by itself. No layout needs code of its own for what a drop means.

mod nested;

use std::collections::HashSet;
use std::fmt;

use nativeview_query::{EntityId, EntityValue, FieldMap, FieldOp, FieldPatch};

use crate::collection::{Collection, ViewId};
use crate::column::{Cell, Column, NO_CODE, Text, can_hold, id_in};
use crate::environment::Span;
use crate::formula::{Comparison, Formula};
use crate::live::level::{Divide, Key, Level};
use crate::rank::ranks_between;
use crate::read::{ViewRef, id_of};
use crate::schema::FieldType;

/// A record that is moved, and the group it is taken from.
#[derive(Debug, Clone, PartialEq)]
pub struct Moved {
    /// The record.
    pub record: EntityId,
    /// Values of the groups it is taken from, one for each division. It only matters where a record can be in
    /// several groups at once: it leaves this one and stays in the others.
    pub from: Vec<EntityValue>,
}

/// A place in a view.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place<'a> {
    /// Values of the groups, one for each division.
    pub group: &'a [EntityValue],
    /// The record above, if the view shows records below others, see [`ViewSpec::nest`](crate::ViewSpec::nest). Then
    /// the groups do not matter: what is below a record is where that is.
    pub below: Option<&'a EntityId>,
    /// The record it is in front of. Without one, or if that is not there any more, it is the end.
    pub before: Option<&'a EntityId>,
}

/// What to write so that records are in another place.
pub type Changes = Vec<(EntityId, FieldPatch)>;

/// Why a record cannot be put in a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceError {
    /// The view is closed.
    NoView,
    /// The record is not there.
    NoRecord(EntityId),
    /// The path does not lead to an innermost group, or to one no record can be in.
    NoGroup,
    /// Many values of this field belong to the group, so there is none to write.
    Ambiguous(String),
    /// The view shows no records below others.
    Flat,
    /// The record would stand below itself.
    Circle(EntityId),
}

impl fmt::Display for PlaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoView => f.write_str("the view is closed"),
            Self::NoRecord(id) => write!(f, "there is no record `{}`", id.as_str()),
            Self::NoGroup => f.write_str("there is no such group"),
            Self::Ambiguous(field) => {
                write!(f, "a group stands for many values of `{field}`, so none can be written")
            }
            Self::Flat => f.write_str("the view shows no records below others"),
            Self::Circle(id) => write!(f, "`{}` would stand below itself", id.as_str()),
        }
    }
}

impl std::error::Error for PlaceError {}

/// Records that no other refers to yet. Their codes count down from the end of all codes.
#[derive(Default)]
struct Unseen<'a>(Vec<&'a str>);

impl<'a> Unseen<'a> {
    fn code(&mut self, id: &'a str) -> u32 {
        let at = self.0.iter().position(|known| *known == id).unwrap_or_else(|| {
            self.0.push(id);
            self.0.len() - 1
        });
        u32::MAX - at as u32
    }

    fn id<'b>(&'b self, code: u32, column: &'b Column) -> &'b str {
        self.0.get((u32::MAX - code) as usize).copied().unwrap_or_else(|| column.id(code))
    }
}

impl Collection {
    /// What to write so that `moved` are next to each other in a place.
    ///
    /// The order only changes if people set it by hand, see [`ViewRef::is_ordered_by_hand`]. Records whose place in that
    /// order was never set get one if they stand in front of the moved ones, so there can be changes to more than those.
    ///
    /// Nothing has to be written if they are dropped where they were. A record that is moved twice is moved once, and
    /// one below another that is moved goes with it.
    ///
    /// # Errors
    ///
    /// If a record or the group is not there, if the group stands for many values, as a range of numbers does, or if a
    /// record would stand below itself.
    pub fn place(&self, view: ViewId, moved: &[Moved], to: Place<'_>) -> Result<Changes, PlaceError> {
        let shown = self.view(view).ok_or(PlaceError::NoView)?;
        let above = self.above_in(shown, to)?;
        let (path, unseen) = self.path(shown, to, above)?;
        let moved = self.moved_rows(shown, moved)?;
        if let Some((nest, above)) = shown.nest().zip(above) {
            let circle = nest.way_up(above).find(|row| moved.iter().any(|(moved, _)| moved == row));
            if let Some(row) = circle {
                return Err(PlaceError::Circle(id_of(&self.ids, row).clone()));
            }
        }
        let mut changes = Changes::with_capacity(moved.len());
        for (row, Moved { record, from }) in &moved {
            // What does not name a group takes nothing away. The other divisions still do.
            let from = shown.view.shape.levels.iter().zip(from).map(|(level, value)| self.key(level, value));
            let from: Vec<Option<Key>> = from.collect();
            let mut patch = FieldPatch::new();
            for (field, cell) in self.values_at(shown, &path, &from, Some(*row), Vec::new())? {
                self.write(&mut patch, field, Some(*row), &cell, &unseen);
            }
            self.write_above(&mut patch, shown, Some(*row), above)?;
            changes.push((record.clone(), patch));
        }
        if let Some(rank) = shown.view.rank {
            let rows: Vec<u32> = moved.iter().map(|(row, _)| *row).collect();
            let (ranks, others) = self.ranks(rank, &self.beside(shown, to.group, above), &rows, to.before);
            for (((_, patch), row), new) in changes.iter_mut().zip(&rows).zip(ranks) {
                self.write_rank(patch, rank, Some(*row), &new);
            }
            changes.extend(others);
        }
        changes.retain(|(_, patch)| !patch.is_empty());
        Ok(changes)
    }

    /// The fields of `count` new records that belong in a place, and what else to write.
    ///
    /// They also get the values the filter asks for, if there is one they have to have: a record made in a view of
    /// what is assigned to me is assigned to me.
    ///
    /// # Errors
    ///
    /// If the group or the record above is not there, or the group stands for many values, as a range of numbers does.
    pub fn fields_at(
        &self,
        view: ViewId,
        to: Place<'_>,
        count: usize,
    ) -> Result<(Vec<FieldMap>, Changes), PlaceError> {
        let shown = self.view(view).ok_or(PlaceError::NoView)?;
        let above = self.above_in(shown, to)?;
        let (path, unseen) = self.path(shown, to, above)?;
        let mut asked = Vec::new();
        if let Some(filter) = &shown.view.spec.filter {
            self.asked_for(filter, &mut asked);
        }
        let mut patch = FieldPatch::new();
        for (field, cell) in self.values_at(shown, &path, &[], None, asked)? {
            self.write(&mut patch, field, None, &cell, &unseen);
        }
        if above.is_some() {
            self.write_above(&mut patch, shown, None, above)?;
        }
        let mut patches = vec![patch; count];
        let mut others = Changes::new();
        if let Some(rank) = shown.view.rank {
            let ranks;
            let beside = self.beside(shown, to.group, above);
            (ranks, others) = self.ranks(rank, &beside, &vec![u32::MAX; count], to.before);
            for (patch, new) in patches.iter_mut().zip(ranks) {
                self.write_rank(patch, rank, None, &new);
            }
        }
        let set = |(field, change)| match change {
            FieldOp::Set(value) => Some((field, value)),
            FieldOp::Delete => None,
        };
        let records = patches.into_iter().map(|patch| patch.into_iter().filter_map(set).collect());
        Ok((records.collect(), others))
    }

    fn key(&self, level: &Level, value: &EntityValue) -> Option<Key> {
        level.key(value, &self.schema.fields()[level.field].kind, self.columns.get(level.field)?)
    }

    /// The keys of a path of group values. The groups need not be there yet. Below a record, there is none.
    fn path<'a>(
        &self,
        shown: ViewRef<'_>,
        to: Place<'a>,
        above: Option<u32>,
    ) -> Result<(Vec<Key>, Unseen<'a>), PlaceError> {
        let (levels, values) = (&shown.view.shape.levels, to.group);
        if above.is_some() {
            return Ok((Vec::new(), Unseen::default()));
        }
        if values.len() != levels.len() {
            return Err(PlaceError::NoGroup);
        }
        let mut unseen = Unseen::default();
        let mut key = |(depth, (level, value)): (usize, (&Level, &'a EntityValue))| {
            let kind = &self.schema.fields()[level.field].kind;
            let Some(key) = self.key(level, value) else {
                // Anybody can be given a record, also who has none.
                let is_reference = matches!(kind, FieldType::Reference { .. });
                let id = id_in(kind, value).filter(|_| is_reference)?;
                return Some(Key::Code(unseen.code(id)));
            };
            let column = self.columns.get(level.field)?;
            let is_there = || shown.group(&values[..=depth]).is_some();
            let is_group = match &key {
                // A day in the middle of a month is no month.
                Key::Number(number) => match level.divide {
                    Divide::Times(span) => {
                        span.start(*number as i64, self.environment.week_start) as f64 == *number
                    }
                    _ => level.start(*number, &self.environment) == *number,
                },
                // `Acme` is no first letter.
                Key::Text(text) => level.key_of(text, column) == key || is_there(),
                // A box is checked or not.
                Key::Nothing => *kind != FieldType::Checkbox,
                // An option that is gone from the schema is a group as long as records have it.
                Key::Code(code) if matches!(kind, FieldType::Choice { .. }) => {
                    column.is_option(*code) || is_there()
                }
                Key::Code(_) => true,
            };
            is_group.then_some(key)
        };
        let path = levels.iter().zip(values).enumerate().map(&mut key).collect::<Option<_>>();
        Ok((path.ok_or(PlaceError::NoGroup)?, unseen))
    }

    /// The values that put a record in the group at the end of `path`, by field.
    fn values_at(
        &self,
        shown: ViewRef<'_>,
        path: &[Key],
        from: &[Option<Key>],
        row: Option<u32>,
        mut values: Vec<(usize, Cell)>,
    ) -> Result<Vec<(usize, Cell)>, PlaceError> {
        let places = || shown.view.shape.levels.iter().zip(path);
        for (depth, (level, to)) in places().enumerate() {
            let Some(column) = self.columns.get(level.field) else {
                continue;
            };
            // The same field can divide twice, as by month and then by day. Each division adds to the last one.
            let known = values.iter().position(|(field, _)| *field == level.field);
            let at = known.unwrap_or_else(|| {
                values.push((level.field, column.cell(row.map(|row| row as usize))));
                values.len() - 1
            });
            let cell = &values[at].1;
            // What another division of the same field asks for stays.
            let stays = |key: &&Key| places().any(|(other, to)| other.field == level.field && to == *key);
            let from = from.get(depth).and_then(Option::as_ref).filter(|key| !stays(key));
            let moved = self.move_to(level, cell, from, to);
            let ambiguous = || PlaceError::Ambiguous(self.schema.fields()[level.field].id.clone());
            values[at].1 = moved.ok_or_else(ambiguous)?;
        }
        // A path can ask for two things at once that exclude each other, as March and a day in April.
        let holds = |(level, key): (&Level, &Key)| {
            let value = values.iter().find(|(field, _)| *field == level.field);
            value.is_none_or(|(_, cell)| self.is_in(level, cell, key))
        };
        // Or for what a field cannot hold, as an hour after the last day of all.
        let fits = |(field, cell): &(usize, Cell)| match cell {
            Cell::Number(number) if !number.is_nan() => {
                can_hold(&self.schema.fields()[*field].kind, *number)
            }
            _ => true,
        };
        if places().all(holds) && values.iter().all(fits) {
            Ok(values)
        } else {
            Err(PlaceError::NoGroup)
        }
    }

    /// Whether a record with this value is in a group.
    fn is_in(&self, level: &Level, cell: &Cell, key: &Key) -> bool {
        match (cell, key) {
            (Cell::Number(number), Key::Nothing) => number.is_nan(),
            (Cell::Number(number), Key::Number(start)) => {
                !number.is_nan() && level.start(*number, &self.environment) == *start
            }
            (Cell::One(code), Key::Nothing) => *code == NO_CODE,
            (Cell::One(code), Key::Code(key)) => code == key,
            (Cell::Many(codes), Key::Nothing) => codes.is_empty(),
            (Cell::Many(codes), Key::Code(key)) => codes.contains(key),
            (Cell::Text(text), Key::Nothing) => text.is_none(),
            (Cell::Text(Some(text)), key) => self
                .columns
                .get(level.field)
                .is_some_and(|column| level.key_of(text, column) == *key),
            _ => false,
        }
    }

    /// The value that is in the group `to` and otherwise as close to `cell` as can be.
    fn move_to(&self, level: &Level, cell: &Cell, from: Option<&Key>, to: &Key) -> Option<Cell> {
        let environment = &self.environment;
        Some(match (cell, to) {
            (Cell::Number(_), Key::Nothing) => Cell::Number(f64::NAN),
            _ if self.is_in(level, cell, to) && !matches!(cell, Cell::Many(_)) => cell.clone(),
            (Cell::Number(old), Key::Number(start)) => {
                let first = *start as i64;
                let week_start = environment.week_start;
                let within = |span: Span, day: i64| span.move_to(day, first, week_start);
                Cell::Number(match level.divide {
                    Divide::Value => *start,
                    Divide::Range(_) | Divide::Initial => return None,
                    Divide::Days(_) if old.is_nan() => *start,
                    Divide::Days(span) => within(span, *old as i64) as f64,
                    Divide::Times(_) if old.is_nan() => {
                        environment.start_of_day(first).map_or(f64::NAN, |ms| ms as f64)
                    }
                    Divide::Times(span) => {
                        let ms = *old as i64;
                        let day = within(span, environment.day_of(ms));
                        environment.move_to_day(ms, day).map_or(f64::NAN, |ms| ms as f64)
                    }
                })
            }
            (Cell::One(_), Key::Nothing) => Cell::One(NO_CODE),
            (Cell::One(_), Key::Code(code)) => Cell::One(*code),
            (Cell::Many(_), Key::Nothing) => Cell::Many(Box::default()),
            (Cell::Many(codes), Key::Code(new)) => {
                let mut codes = codes.to_vec();
                let left = match from {
                    Some(Key::Code(old)) => codes.iter().position(|code| code == old),
                    _ => None,
                };
                match (left, codes.contains(new)) {
                    (Some(at), true) => drop(codes.remove(at)),
                    (Some(at), false) => codes[at] = *new,
                    (None, true) => {}
                    (None, false) => codes.push(*new),
                }
                Cell::Many(codes.into())
            }
            (Cell::Text(_), Key::Nothing) => Cell::Text(None),
            (Cell::Text(_), Key::Text(text)) if level.divide != Divide::Initial => {
                Cell::Text(Some(text.clone()))
            }
            _ => return None,
        })
    }

    /// Adds a value to a patch, if the record does not have it yet.
    fn write(
        &self,
        patch: &mut FieldPatch,
        field: usize,
        row: Option<u32>,
        cell: &Cell,
        unseen: &Unseen<'_>,
    ) {
        let described = &self.schema.fields()[field];
        if let Some(column) = self.columns.get(field)
            && column.cell(row.map(|row| row as usize)) != *cell
        {
            let value = Column::stored(&described.kind, cell, |code| unseen.id(code, column));
            patch.insert(described.id.clone(), FieldOp::Set(value));
        }
    }

    fn write_rank(&self, patch: &mut FieldPatch, field: usize, row: Option<u32>, rank: &str) {
        let cell = Cell::Text(Some(Text::new(rank, None)));
        self.write(patch, field, row, &cell, &Unseen::default());
    }

    /// Ranks that put `moved` in front of `before` in the order of `all`, and changes to records whose rank is in the
    /// way.
    ///
    /// No ranks at all if the order is that already.
    fn ranks(
        &self,
        field: usize,
        all: &[u32],
        moved: &[u32],
        before: Option<&EntityId>,
    ) -> (Vec<String>, Changes) {
        let before = before.and_then(|before| self.rows.get(before));
        let place = all.iter().position(|row| Some(row) == before).unwrap_or(all.len());
        let moving: HashSet<u32> = moved.iter().copied().collect();
        let stays = |row: &&u32| !moving.contains(row);
        // Dropping something in front of itself is dropping it in front of what follows.
        let at = all[..place].iter().filter(stays).count();
        let rows: Vec<u32> = all.iter().filter(stays).copied().collect();
        if rows.len() + moved.len() == all.len() && all[at..].starts_with(moved) {
            return (Vec::new(), Changes::new());
        }

        let rank = |at: usize| {
            let text = self.columns.get(field)?.text(*rows.get(at)? as usize)?;
            Some(&*text.raw)
        };
        let high = rank(at);
        // Records without a rank stand at the end by themselves, but not in front of one that has a rank.
        let is_low = |at: usize| rank(at).is_some_and(|rank| high.is_none_or(|high| rank < high));
        let mut first = at;
        while first > 0 && !is_low(first - 1) {
            first -= 1;
        }
        let low = first.checked_sub(1).and_then(rank);
        let (first, ranks) = match ranks_between(low, high, at - first + moved.len()) {
            Some(ranks) => (first, ranks),
            // There is no room at all in front of the smallest rank there is. Everything gets a new one.
            None => (0, ranks_between(None, None, all.len() + moved.len()).unwrap_or_default()),
        };
        let mut ranks = ranks.into_iter();
        let mut others = Changes::new();
        let mut set = |row: u32, rank: String| {
            let mut patch = FieldPatch::new();
            self.write_rank(&mut patch, field, Some(row), &rank);
            if let (false, Some(record)) = (patch.is_empty(), &self.ids[row as usize]) {
                others.push((record.clone(), patch));
            }
        };
        rows[first..at].iter().zip(ranks.by_ref()).for_each(|(row, rank)| set(*row, rank));
        let own = ranks.by_ref().take(moved.len()).collect();
        rows[at..].iter().zip(ranks).for_each(|(row, rank)| set(*row, rank));
        (own, others)
    }

    /// The number a formula stands for, if it is the same for every record.
    fn number_of(&self, formula: &Formula) -> Option<f64> {
        let number = match formula {
            Formula::Value(EntityValue::Int(number)) => *number as f64,
            Formula::Value(EntityValue::Float(number)) => *number,
            Formula::Today => self.environment.today() as f64,
            Formula::Now => self.environment.now_ms as f64,
            Formula::DayOf(time) => self.environment.day_of(self.number_of(time)? as i64) as f64,
            Formula::Calculate(arithmetic, a, b) => {
                arithmetic.apply(self.number_of(a)?, self.number_of(b)?)
            }
            _ => return None,
        };
        number.is_finite().then_some(number + 0.0)
    }

    /// Values a record needs so that a filter lets it in, where there is only one that does.
    fn asked_for(&self, filter: &Formula, values: &mut Vec<(usize, Cell)>) {
        let (id, value) = match filter {
            Formula::All(tests) => {
                return tests.iter().for_each(|test| self.asked_for(test, values));
            }
            Formula::Field(id) => (id, &Formula::Value(EntityValue::Bool(true))),
            Formula::Compare(comparison, a, b) => match (comparison, &**a, &**b) {
                (Comparison::Equal | Comparison::Contains, Formula::Field(id), value)
                | (Comparison::Equal, value, Formula::Field(id)) => (id, value),
                _ => return,
            },
            Formula::OneOf(field, options) => match (&**field, options.as_slice()) {
                (Formula::Field(id), [value]) => (id, value),
                _ => return,
            },
            _ => return,
        };
        let Some(field) = self.schema.position(id) else {
            return;
        };
        let Some(column) = self.columns.get(field) else {
            return;
        };
        let kind = &self.schema.fields()[field].kind;
        // Containing a text does not say what the whole text is.
        if *kind == FieldType::Text && matches!(filter, Formula::Compare(Comparison::Contains, ..)) {
            return;
        }
        let cell = match (kind, value) {
            (FieldType::Number | FieldType::Integer | FieldType::Date | FieldType::DateTime, value) => {
                match self.number_of(value) {
                    Some(number) if can_hold(kind, number) => Cell::Number(number),
                    _ => return,
                }
            }
            (_, Formula::Value(value)) => column.read(kind, value),
            (_, Formula::Me) => match &self.environment.me {
                Some(me) => column.read(kind, &EntityValue::Ref(me.clone())),
                None => return,
            },
            _ => return,
        };
        match values.iter_mut().find(|(known, _)| *known == field) {
            Some((_, Cell::Many(codes))) => {
                if let Cell::Many(more) = cell {
                    let new = more.iter().filter(|code| !codes.contains(code));
                    *codes = codes.iter().chain(new).copied().collect();
                }
            }
            Some(_) => {}
            None => values.push((field, cell)),
        }
    }
}
