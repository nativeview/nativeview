//! Several cells at once: copy, paste, clear and drag them further.
//!
//! All of them only say what to write. An app writes it in one step, so that one undo takes it back.

mod series;
mod text;

pub use text::Names;

use std::collections::HashMap;

use nativeview_query::{EntityId, EntityValue, FieldOp, FieldPatch};

use crate::collection::{Collection, Records};
use crate::column::{id_in, number_in, text_in};
use crate::place::Changes;
use crate::schema::{Field, FieldType};

/// Cells next to each other: records below each other, and fields side by side.
#[derive(Debug, Clone, Copy)]
pub struct Cells<'a> {
    /// Ids of the records, from top to bottom.
    pub records: &'a [EntityId],
    /// Ids of the fields, from left to right.
    pub fields: &'a [String],
}

/// Cells that were copied, or that come from another program.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Block {
    rows: Vec<Vec<Copied>>,
}

#[derive(Debug, Clone, PartialEq)]
struct Copied {
    text: String,
    /// The value itself, for fields of the same kind. A text can say less, as which of two people of one name.
    value: Option<(FieldType, EntityValue)>,
}

/// What to write to change some cells.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Edit {
    /// The changes. Cells that stay as they are have none.
    pub changes: Changes,
    /// How many cells were left alone, because they cannot hold what was meant for them.
    pub refused: usize,
}

/// Which way cells are dragged further.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Towards {
    /// Down, to later lines.
    #[default]
    End,
    /// Up, to earlier lines.
    Start,
}

impl Block {
    /// Cells from another program, row by row.
    #[must_use]
    pub fn from_text(rows: Vec<Vec<String>>) -> Self {
        let cell = |text| Copied { text, value: None };
        Self {
            rows: rows.into_iter().map(|row| row.into_iter().map(cell).collect()).collect(),
        }
    }

    /// The text of a cell, for other programs.
    #[must_use]
    pub fn text(&self, row: usize, field: usize) -> &str {
        self.rows.get(row).and_then(|row| row.get(field)).map_or("", |cell| &cell.text)
    }

    /// How many rows and fields there are.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        (self.rows.len(), self.rows.iter().map(Vec::len).max().unwrap_or(0))
    }

    /// How many rows and fields to paste into, if so many are selected: all of them if the block fits in several times
    /// without a rest, and else as many as the block has.
    #[must_use]
    pub fn size_over(&self, rows: usize, fields: usize) -> (usize, usize) {
        let (own_rows, own_fields) = self.size();
        let fits = |selected: usize, own: usize| own > 0 && selected >= own && selected.is_multiple_of(own);
        if fits(rows, own_rows) && fits(fields, own_fields) {
            (rows, fields)
        } else {
            (own_rows, own_fields)
        }
    }
}

/// Collects changes, one patch for each record.
struct Edits<'a, R> {
    collection: &'a Collection,
    records: &'a R,
    edit: Edit,
    /// Where the changes of a record are. One that is in several groups can be selected twice.
    at: HashMap<EntityId, usize>,
}

impl<'a, R: Records> Edits<'a, R> {
    fn new(collection: &'a Collection, records: &'a R) -> Self {
        Self {
            collection,
            records,
            edit: Edit::default(),
            at: HashMap::new(),
        }
    }

    fn field(&self, id: &str) -> Option<&'a Field> {
        // The order people set by hand is nothing they write.
        self.collection.schema().field(id).filter(|field| field.kind != FieldType::Rank)
    }

    /// Notes the new value of a cell, or that it cannot have one.
    fn set(&mut self, record: &EntityId, field: &Field, value: Option<EntityValue>) {
        let Some(value) = value else {
            self.edit.refused += 1;
            return;
        };
        let old = self.records.value(record, &field.id).unwrap_or(EntityValue::Null);
        let changes = &mut self.edit.changes;
        let known = self.at.get(record).copied();
        if is_same(&field.kind, &old, &value) {
            // Something further up in the same edit may have set it.
            if let Some(at) = known {
                changes[at].1.remove(&field.id);
            }
            return;
        }
        let at = known.unwrap_or_else(|| {
            changes.push((record.clone(), FieldPatch::new()));
            self.at.insert(record.clone(), changes.len() - 1);
            changes.len() - 1
        });
        changes[at].1.insert(field.id.clone(), FieldOp::Set(value));
    }

    fn done(mut self) -> Edit {
        self.edit.changes.retain(|(_, patch)| !patch.is_empty());
        self.edit
    }
}

impl Collection {
    /// What is in some cells.
    pub fn copy(&self, cells: Cells<'_>, records: &impl Records, names: &dyn Names) -> Block {
        let cell = |record: &EntityId, id: &String| {
            let kind = &self.schema().field(id)?.kind;
            let value = records.value(record, id).unwrap_or(EntityValue::Null);
            Some(Copied {
                text: kind.write(&value, self.environment(), names),
                value: Some((kind.clone(), value)),
            })
        };
        let empty = || Copied { text: String::new(), value: None };
        let row = |record| cells.fields.iter().map(|id| cell(record, id).unwrap_or_else(empty)).collect();
        Block { rows: cells.records.iter().map(row).collect() }
    }

    /// Puts copied cells into others, over and over if there are more of them.
    ///
    /// A value goes into a field of the same kind as it is, and into any other as the text people would type. See
    /// [`Block::size_over`] for how many cells to give.
    pub fn paste(&self, block: &Block, into: Cells<'_>, records: &impl Records, names: &dyn Names) -> Edit {
        let mut edits = Edits::new(self, records);
        let (rows, fields) = block.size();
        if rows == 0 || fields == 0 {
            return edits.done();
        }
        for (row, record) in into.records.iter().enumerate() {
            for (at, id) in into.fields.iter().enumerate() {
                let Some(field) = edits.field(id) else {
                    edits.edit.refused += 1;
                    continue;
                };
                // Rows of a text can have different lengths. What is missing is empty.
                let value = match block.rows[row % rows].get(at % fields) {
                    None => Some(field.kind.empty()),
                    Some(Copied { value: Some((kind, value)), .. }) if *kind == field.kind => Some(value.clone()),
                    Some(cell) => field.kind.read(&cell.text, self.environment(), names),
                };
                edits.set(record, field, value);
            }
        }
        edits.done()
    }

    /// Takes the values out of some cells.
    pub fn clear(&self, cells: Cells<'_>, records: &impl Records) -> Edit {
        let mut edits = Edits::new(self, records);
        for record in cells.records {
            for id in cells.fields {
                match edits.field(id) {
                    Some(field) => edits.set(record, field, Some(field.kind.empty())),
                    None => edits.edit.refused += 1,
                }
            }
        }
        edits.done()
    }

    /// Drags cells further, to the records `to`, the closest one first.
    ///
    /// Two or more numbers, dates or numbered texts with the same step between them go on with that step: the first of
    /// two months with the first of the next one, nine o'clock on two days with nine o'clock on the day after, also
    /// when clocks change. Everything else is repeated.
    pub fn extend(&self, cells: Cells<'_>, to: &[EntityId], towards: Towards, records: &impl Records) -> Edit {
        let mut edits = Edits::new(self, records);
        for id in cells.fields {
            let Some(field) = edits.field(id) else {
                edits.edit.refused += to.len();
                continue;
            };
            let value = |record| records.value(record, id).unwrap_or(EntityValue::Null);
            let mut values: Vec<EntityValue> = cells.records.iter().map(value).collect();
            if towards == Towards::Start {
                values.reverse();
            }
            if values.is_empty() {
                continue;
            }
            for (record, value) in to.iter().zip(series::continued(&field.kind, &values, self.environment())) {
                edits.set(record, field, value);
            }
        }
        edits.done()
    }
}

/// Whether a field holds the same with either value. What it cannot hold is the same as nothing.
fn is_same(kind: &FieldType, a: &EntityValue, b: &EntityValue) -> bool {
    let ids = |value: &EntityValue| -> Vec<String> {
        let values = match value {
            EntityValue::List(values) if kind.is_many() => values.as_slice(),
            value => std::slice::from_ref(value),
        };
        let mut ids: Vec<String> = Vec::new();
        for id in values.iter().filter_map(|value| id_in(kind, value)) {
            if !ids.iter().any(|known| known == id) {
                ids.push(id.to_owned());
            }
        }
        ids
    };
    match kind {
        FieldType::Text | FieldType::Rank => text_in(kind, Some(a)) == text_in(kind, Some(b)),
        FieldType::Checkbox => (*a == EntityValue::Bool(true)) == (*b == EntityValue::Bool(true)),
        FieldType::Choice { .. } | FieldType::Reference { .. } => ids(a) == ids(b),
        _ => number_in(kind, Some(a)).to_bits() == number_in(kind, Some(b)).to_bits(),
    }
}
