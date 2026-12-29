//! Changes on their way into the columns: [`Batch`].

use crate::column::Cell;

#[derive(Debug, Default)]
pub(crate) struct Batch {
    changes: Vec<Change>,
    /// New values, those of one change next to each other.
    cells: Vec<(u32, u32, Cell)>,
    /// A bit per field and change, set if the value is new.
    fields: Vec<u64>,
    /// How many numbers those bits take for one change.
    words: usize,
    /// For every row, one more than the place of its last change.
    last: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
struct Change {
    row: u32,
    was_there: bool,
    is_there: bool,
    /// Something later in the batch is about the same record.
    outdated: bool,
}

/// What a batch does to a record.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Changed<'a> {
    pub(crate) row: u32,
    pub(crate) was_there: bool,
    pub(crate) is_there: bool,
    fields: &'a [u64],
}

impl Changed<'_> {
    /// Whether one of these fields has a new value. All of them have if the record comes or goes.
    pub(crate) fn has_any(&self, fields: impl IntoIterator<Item = usize>) -> bool {
        self.was_there != self.is_there
            || fields.into_iter().any(|field| self.fields[field / 64] >> (field % 64) & 1 == 1)
    }
}

impl Batch {
    /// Starts to read changes of records with so many fields.
    pub(crate) fn begin(&mut self, fields: usize) {
        self.words = fields.div_ceil(64).max(1);
    }

    /// Notes a change of a row. New values follow with [`Self::set`].
    pub(crate) fn push(&mut self, row: u32, is_new: bool, is_there: bool) {
        if self.last.len() <= row as usize {
            self.last.resize(row as usize + 1, 0);
        }
        let earlier = std::mem::replace(&mut self.last[row as usize], self.changes.len() as u32 + 1);
        let was_there = match earlier.checked_sub(1) {
            Some(earlier) => {
                let earlier = &mut self.changes[earlier as usize];
                earlier.outdated = true;
                earlier.was_there
            }
            None => !is_new,
        };
        self.changes.push(Change { row, was_there, is_there, outdated: false });
        self.fields.resize(self.fields.len() + self.words, 0);
    }

    /// Notes a new value of the change that was pushed last.
    pub(crate) fn set(&mut self, field: usize, cell: Cell) {
        let bits = self.fields.len() - self.words;
        self.fields[bits + field / 64] |= 1 << (field % 64);
        self.cells.push((self.changes.len() as u32 - 1, field as u32, cell));
    }

    /// The last change of each record.
    pub(crate) fn changes(&self) -> impl Iterator<Item = Changed<'_>> {
        let changes = self.changes.iter().zip(self.fields.chunks_exact(self.words.max(1)));
        changes.filter(|(change, _)| !change.outdated).map(|(change, fields)| Changed {
            row: change.row,
            was_there: change.was_there,
            is_there: change.is_there,
            fields,
        })
    }

    /// The new values of one field, by row.
    pub(crate) fn cells(&self, field: usize) -> impl Iterator<Item = (u32, &Cell)> {
        self.cells.iter().filter_map(move |(change, of, cell)| {
            let change = &self.changes[*change as usize];
            (*of as usize == field && !change.outdated).then_some((change.row, cell))
        })
    }

    /// Hands out all new values, by row and field.
    pub(crate) fn take_cells(&mut self, mut set: impl FnMut(u32, usize, Cell)) {
        for (change, field, cell) in self.cells.drain(..) {
            let change = &self.changes[change as usize];
            if !change.outdated {
                set(change.row, field as usize, cell);
            }
        }
    }

    /// Forgets everything, and calls `gone` with the rows that have no record any more.
    pub(crate) fn finish(&mut self, mut gone: impl FnMut(u32)) {
        for change in self.changes.drain(..) {
            self.last[change.row as usize] = 0;
            if !change.outdated && !change.is_there {
                gone(change.row);
            }
        }
        self.fields.clear();
    }
}
