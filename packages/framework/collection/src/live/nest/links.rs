//! Which record refers to which, and what is above what because of that: [`Links`].
//!
//! Records can refer to each other in a circle, for example if two people move two of them at once. Following such a
//! circle upwards would never end, so it is cut: the record with the smallest id in it stands at the top. This only
//! depends on the records, not on the order in which they came, and so it is the same for everybody.

use crate::column::Column;
use crate::live::tree::Rows;

/// Stands for "no row".
pub(crate) const NONE: u32 = u32::MAX;

#[derive(Debug, Default)]
pub(super) struct Links {
    /// For every row, the code of the record it refers to, or zero.
    refers: Vec<u32>,
    /// For every row, the ones before and after it among those that refer to the same record.
    neighbours: Vec<[u32; 2]>,
    /// For every row, the code of its own record, or zero if none ever referred to it.
    own: Vec<u32>,
    /// For every row, the row above it, without circles.
    above: Vec<u32>,
    /// For every code, the row of the record, if it is there. The first is no code.
    rows: Vec<u32>,
    /// For every code, the first row that refers to it.
    first: Vec<u32>,
    /// Rows that may have another one above them once the batch is through.
    asked: Vec<u32>,
    /// For every row, the batch that asked for it.
    asked_in: Vec<u64>,
    /// For every row, the last way up that came by.
    seen: Vec<u64>,
    /// For every row, the last batch that found it at the cut of a circle.
    cut_in: Vec<u64>,
    /// Counts ways up. The first of a batch is its number.
    ways: u64,
    batch: u64,
    /// Rows that get another one above them, and that one.
    pub(super) moved: Vec<(u32, u32)>,
}

impl Links {
    /// The row above another one.
    pub(super) fn above(&self, row: u32) -> u32 {
        self.above[row as usize]
    }

    /// The rows right below a row, in no order.
    pub(super) fn below(&self, row: u32) -> impl Iterator<Item = u32> + '_ {
        let first = self.first_below(self.own[row as usize]);
        let next = |row: &u32| Some(self.neighbours[*row as usize][1]).filter(|row| *row != NONE);
        let all = std::iter::successors(first, next);
        // The cut of a circle refers to a row too, but does not stand below it.
        all.filter(move |below| self.above(*below) == row)
    }

    fn first_below(&self, code: u32) -> Option<u32> {
        // Nothing is known of a code before its batch has begun.
        self.first.get(code as usize).copied().filter(|row| code != 0 && *row != NONE)
    }

    /// The row that a row refers to, whether or not that is in a circle.
    fn referred(&self, row: u32) -> u32 {
        self.rows[self.refers[row as usize] as usize]
    }

    /// Makes room for rows and codes that are new.
    pub(super) fn begin(&mut self, column: &Column, rows: Rows<'_>) {
        let len = rows.ids.len();
        self.refers.resize(len, 0);
        self.neighbours.resize(len, [NONE; 2]);
        self.own.resize(len, 0);
        self.above.resize(len, NONE);
        self.asked_in.resize(len, 0);
        self.seen.resize(len, 0);
        self.cut_in.resize(len, 0);
        if self.rows.is_empty() {
            self.rows.push(NONE);
            self.first.push(NONE);
        }
        for code in self.rows.len() as u32..=column.last_code() {
            let row = rows.by_id.get(column.id(code)).copied();
            if let Some(row) = row {
                self.own[row as usize] = code;
            }
            self.rows.push(row.unwrap_or(NONE));
            self.first.push(NONE);
        }
        self.ways += 1;
        self.batch = self.ways;
        self.asked.clear();
        self.moved.clear();
    }

    fn ask(&mut self, row: u32) {
        if std::mem::replace(&mut self.asked_in[row as usize], self.batch) != self.batch {
            self.asked.push(row);
        }
    }

    /// Says that a row is about to refer to another record. Has to be said for all of them before the first does.
    pub(super) fn expect(&mut self, row: u32) {
        // If the way up ends at a cut, the row can be in that circle, and open it.
        let mut top = row;
        while self.above(top) != NONE {
            top = self.above(top);
        }
        if self.referred(top) != NONE {
            self.ask(top);
        }
    }

    /// A record is there from now on. It refers to nothing yet.
    pub(super) fn arrive(&mut self, row: u32, column: &Column, rows: Rows<'_>) {
        let id = rows.ids[row as usize].as_ref();
        let code = id.and_then(|id| column.known_code(id.as_str())).unwrap_or(0);
        self.own[row as usize] = code;
        self.ask(row);
        if code != 0 {
            self.rows[code as usize] = row;
            self.ask_below(code);
        }
    }

    /// A record is gone.
    pub(super) fn depart(&mut self, row: u32) {
        self.refer(row, 0);
        self.ask(row);
        let code = std::mem::take(&mut self.own[row as usize]);
        if code != 0 {
            self.rows[code as usize] = NONE;
            self.ask_below(code);
        }
    }

    fn ask_below(&mut self, code: u32) {
        let mut next = self.first[code as usize];
        while next != NONE {
            self.ask(next);
            next = self.neighbours[next as usize][1];
        }
    }

    /// A row refers to the record with this code from now on.
    pub(super) fn refer(&mut self, row: u32, code: u32) {
        let old = std::mem::replace(&mut self.refers[row as usize], code);
        if old == code {
            return;
        }
        self.ask(row);
        if old != 0 {
            let [before, after] = std::mem::replace(&mut self.neighbours[row as usize], [NONE; 2]);
            match before {
                NONE => self.first[old as usize] = after,
                before => self.neighbours[before as usize][1] = after,
            }
            if after != NONE {
                self.neighbours[after as usize][0] = before;
            }
        }
        if code != 0 {
            let after = std::mem::replace(&mut self.first[code as usize], row);
            self.neighbours[row as usize] = [NONE, after];
            if after != NONE {
                self.neighbours[after as usize][0] = row;
            }
        }
    }

    /// Finds out which rows get another one above them, into [`Self::moved`]. [`Self::above`] stays as it was.
    ///
    /// Goes up from every row that was asked for, and stops where another way came by, so it never goes anywhere
    /// twice.
    pub(super) fn resolve(&mut self, rows: Rows<'_>) {
        for at in 0..self.asked.len() {
            self.ways += 1;
            let mut row = self.asked[at];
            while row != NONE && self.seen[row as usize] < self.batch {
                self.seen[row as usize] = self.ways;
                row = self.referred(row);
            }
            if row == NONE || self.seen[row as usize] != self.ways {
                continue;
            }
            // The way came back to itself.
            let (start, mut cut) = (row, row);
            loop {
                row = self.referred(row);
                if row == start {
                    break;
                }
                if rows.ids[row as usize] < rows.ids[cut as usize] {
                    cut = row;
                }
            }
            self.cut_in[cut as usize] = self.batch;
            self.ask(cut);
        }
        for row in &self.asked {
            let is_cut = self.cut_in[*row as usize] == self.batch;
            let above = if is_cut { NONE } else { self.referred(*row) };
            if above != self.above(*row) {
                self.moved.push((*row, above));
            }
        }
    }

    /// Carries out what [`Self::resolve`] found.
    pub(super) fn apply(&mut self) {
        for (row, above) in self.moved.drain(..) {
            self.above[row as usize] = above;
        }
    }
}
