//! Records below others: which of them a view shows, and in which order.
//!
//! The rows of a group stay one list. A record is followed by everything below it, so what is below a record is next
//! to each other, and moves as one piece. [`Nest::compare`] is the order of that list. It only looks at the records
//! that are above the two, so a place is found by halving, as in a view without anything below.
//!
//! A batch goes through in the same two halves. While the old values are still there, every piece that moves is taken
//! out. With the new ones, everything the filter lets in is put in again, together with the records above it: they are
//! shown whether the filter lets them in or not, but only count if it does.

mod links;

use std::cmp::Ordering;

use crate::batch::{Batch, Changed};
use crate::column::{Cell, NO_CODE};

use super::tree::{Block, Branch, Rows, Shape};
use links::Links;
pub(crate) use links::NONE;

#[derive(Debug)]
pub(crate) struct Nest {
    /// The field that refers to the record above.
    field: usize,
    links: Links,
    /// What is known of every row.
    places: Vec<Place>,
    /// Rows that are taken out and may come back.
    out: Vec<u32>,
    /// Rows that come in, first in the order of the view alone, then each followed by what is below it.
    came: Vec<u32>,
    /// The first of each piece of `came`.
    tops: Vec<u32>,
    /// Room to work in.
    stack: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
struct Place {
    /// The filter lets it in.
    is_match: bool,
    is_shown: bool,
    /// It is taken out in this batch, with everything below it. Or, later on, it comes in.
    is_moving: bool,
    /// How many rows are shown below it, at any depth.
    below: u32,
    /// How many of these are right below it.
    children: u32,
    /// Where its piece starts in `came`.
    at: u32,
    /// While pieces are put together: the first row right below it, and the next one beside it.
    first: u32,
    next: u32,
}

impl Place {
    const EMPTY: Self = Self {
        is_match: false,
        is_shown: false,
        is_moving: false,
        below: 0,
        children: 0,
        at: 0,
        first: NONE,
        next: NONE,
    };
}

impl Nest {
    pub(crate) fn new(field: usize) -> Self {
        Self {
            field,
            links: Links::default(),
            places: Vec::new(),
            out: Vec::new(),
            came: Vec::new(),
            tops: Vec::new(),
            stack: Vec::new(),
        }
    }

    pub(crate) const fn field(&self) -> usize {
        self.field
    }

    fn place(&self, row: u32) -> &Place {
        &self.places[row as usize]
    }

    fn place_mut(&mut self, row: u32) -> &mut Place {
        &mut self.places[row as usize]
    }

    /// Whether the filter lets a row in, so that it counts.
    pub(crate) fn is_match(&self, row: u32) -> bool {
        self.place(row).is_match
    }

    pub(crate) fn is_shown(&self, row: u32) -> bool {
        self.place(row).is_shown
    }

    /// How many rows are shown below a row, at any depth.
    pub(crate) fn below(&self, row: u32) -> usize {
        self.place(row).below as usize
    }

    /// How many of these are right below it.
    pub(crate) fn children(&self, row: u32) -> usize {
        self.place(row).children as usize
    }

    /// The row above a row, if there is one.
    pub(crate) fn above(&self, row: u32) -> Option<u32> {
        Some(self.links.above(row)).filter(|above| *above != NONE)
    }

    /// All rows right below a row, also those that are not shown.
    pub(crate) fn all_below(&self, row: u32) -> impl Iterator<Item = u32> + '_ {
        self.links.below(row)
    }

    /// A row and those above it, up to the top.
    pub(crate) fn way_up(&self, row: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(Some(row), |row| self.above(*row))
    }

    /// The row at the top of the ones above a row.
    pub(crate) fn top(&self, mut row: u32) -> u32 {
        while let Some(above) = self.above(row) {
            row = above;
        }
        row
    }

    /// Which of two rows comes first, if `beside` knows that for two below the same row.
    pub(crate) fn compare(&self, mut a: u32, mut b: u32, beside: impl Fn(u32, u32) -> Ordering) -> Ordering {
        if self.links.above(a) != self.links.above(b) {
            let depth = |row| self.way_up(row).count();
            let (deep_a, deep_b) = (depth(a), depth(b));
            for _ in deep_b..deep_a {
                a = self.links.above(a);
            }
            for _ in deep_a..deep_b {
                b = self.links.above(b);
            }
            if a == b {
                // One is somewhere above the other.
                return deep_a.cmp(&deep_b);
            }
            while self.links.above(a) != self.links.above(b) {
                (a, b) = (self.links.above(a), self.links.above(b));
            }
        }
        beside(a, b)
    }

    /// The rows that come in with `top`, which is the first of them.
    pub(super) fn piece(&self, top: u32) -> &[u32] {
        let Place { at, below, .. } = *self.place(top);
        &self.came[at as usize..=(at + below) as usize]
    }

    fn begin(&mut self, rows: Rows<'_>) {
        self.places.resize(rows.ids.len(), Place::EMPTY);
        if let Some(column) = rows.columns.get(self.field) {
            self.links.begin(column, rows);
        }
        self.out.clear();
    }

    /// Links all rows there are, for a view that opens.
    pub(super) fn link_all(&mut self, rows: Rows<'_>) {
        let Some(column) = rows.columns.get(self.field) else {
            return;
        };
        self.begin(rows);
        for row in rows.all() {
            self.links.arrive(row, column, rows);
        }
        for row in rows.all() {
            self.links.refer(row, column.codes_in(row as usize).first().copied().unwrap_or(NO_CODE));
        }
        self.links.resolve(rows);
        self.links.apply();
    }

    /// Takes out what a batch moves, while the old values are still there.
    ///
    /// `matters` says whether a change matters to the view, and `moves` whether it puts the record elsewhere.
    pub(super) fn leave(
        &mut self,
        shape: &Shape,
        root: &mut Branch,
        rows: Rows<'_>,
        batch: &Batch,
        matters: impl Fn(&Changed<'_>) -> bool,
    ) {
        let Some(column) = rows.columns.get(self.field) else {
            return;
        };
        self.begin(rows);
        let refers = |change: &Changed<'_>| change.has_any([self.field]);
        for change in batch.changes().filter(|change| change.was_there && refers(change)) {
            self.links.expect(change.row);
        }
        for change in batch.changes() {
            match (change.was_there, change.is_there) {
                (_, false) => self.links.depart(change.row),
                (false, true) => self.links.arrive(change.row, column, rows),
                _ => {}
            }
        }
        for (row, cell) in batch.cells(self.field) {
            if let Cell::One(code) = cell {
                self.links.refer(row, *code);
            }
        }
        self.links.resolve(rows);

        // What moves, moves with everything below it. The marks tell which of them are below another one that does.
        let mut moving = std::mem::take(&mut self.stack);
        moving.extend(self.links.moved.iter().map(|(row, _)| *row));
        for change in batch.changes().filter(|change| change.was_there && matters(change)) {
            let sorts = change.has_any(shape.sort.iter().map(|(field, _)| *field));
            let divides = || change.has_any(shape.levels.iter().map(|level| level.field));
            if sorts || (self.above(change.row).is_none() && divides()) {
                moving.push(change.row);
            }
        }
        moving.iter().for_each(|row| self.place_mut(*row).is_moving = true);
        // Whether the filter still lets these in is not known yet.
        for change in batch.changes().filter(|change| change.was_there && matters(change)) {
            if self.is_match(change.row) {
                self.count(shape, root, rows, change.row, false);
                self.place_mut(change.row).is_match = false;
            }
        }
        for row in &moving {
            let is_below = self.way_up(*row).skip(1).any(|above| self.place(above).is_moving);
            if self.place(*row).is_shown && !is_below {
                self.take_out(shape, root, rows, *row);
            }
        }
        moving.iter().for_each(|row| self.place_mut(*row).is_moving = false);
        // A record that does not count is only shown because of what is below it.
        let changed = batch.changes().filter(|change| change.was_there && matters(change));
        moving.extend(changed.map(|change| change.row));
        for row in moving.drain(..) {
            let mut next = Some(row);
            while let Some(row) = next {
                let Place { is_match, is_shown, below, .. } = *self.place(row);
                if is_shown && (is_match || below > 0) {
                    break;
                }
                next = self.above(row);
                if is_shown {
                    self.take_out(shape, root, rows, row);
                }
            }
        }
        self.stack = moving;
        self.links.apply();
    }

    /// Counts a row that is shown in, or out.
    fn count(&self, shape: &Shape, root: &mut Branch, rows: Rows<'_>, row: u32, comes: bool) {
        let block = Block { root: self.top(row), rows: &[row], is_placed: false };
        shape.note(root, 0, rows, Some(self), block, comes);
    }

    /// Takes out a row and everything below it.
    fn take_out(&mut self, shape: &Shape, root: &mut Branch, rows: Rows<'_>, row: u32) {
        let (top, len) = (self.top(row), self.place(row).below + 1);
        let from = self.out.len();
        let standing = shape.standing(root, rows, self, top, row, len as usize);
        self.out.extend_from_slice(standing);
        let block = Block { root: top, rows: &self.out[from..], is_placed: true };
        shape.note(root, 0, rows, Some(self), block, false);
        for at in from..self.out.len() {
            let place = self.place_mut(self.out[at]);
            (place.is_shown, place.below, place.children) = (false, 0, 0);
        }
        self.count_above(row, |below| below - len, |children| children - 1);
    }

    fn count_above(&mut self, row: u32, below: impl Fn(u32) -> u32, children: impl Fn(u32) -> u32) {
        let mut above = self.links.above(row);
        if above != NONE {
            let place = self.place_mut(above);
            place.children = children(place.children);
        }
        while above != NONE {
            let place = self.place_mut(above);
            place.below = below(place.below);
            above = self.links.above(above);
        }
    }

    /// Puts in what the filter lets in now, and what is above that. `changed` are the rows with new values.
    pub(super) fn enter(
        &mut self,
        shape: &Shape,
        root: &mut Branch,
        rows: Rows<'_>,
        changed: impl Iterator<Item = u32>,
        lets_in: impl Fn(u32) -> bool,
    ) {
        self.came.clear();
        for row in changed.filter(|row| lets_in(*row)) {
            let place = self.place_mut(row);
            place.is_match = true;
            // One that has just come in, because it is above another one, is counted with its piece.
            if place.is_shown && !place.is_moving {
                self.count(shape, root, rows, row, true);
            } else {
                self.come(row);
            }
        }
        for at in 0..self.out.len() {
            if self.is_match(self.out[at]) {
                self.come(self.out[at]);
            }
        }
        shape.sort(rows, &mut self.came);
        self.put_together();
        for top in &self.tops {
            let block = Block { root: self.top(*top), rows: self.piece(*top), is_placed: true };
            shape.note(root, 0, rows, Some(self), block, true);
        }
    }

    /// Notes that a row comes in, and those above it that are not shown yet.
    fn come(&mut self, mut row: u32) {
        while row != NONE && !self.place(row).is_shown {
            let place = self.place_mut(row);
            (place.is_shown, place.is_moving) = (true, true);
            self.came.push(row);
            row = self.links.above(row);
        }
    }

    /// Turns the sorted rows in `came` into pieces: each is a row that has nothing above it in `came`, and what is
    /// below that.
    ///
    /// What is below a row that comes in comes in too: it was not shown without it. So a piece is complete.
    fn put_together(&mut self) {
        self.tops.clear();
        for at in (0..self.came.len()).rev() {
            let row = self.came[at];
            match self.links.above(row) {
                above if above != NONE && self.place(above).is_moving => {
                    let next = std::mem::replace(&mut self.place_mut(above).first, row);
                    self.place_mut(row).next = next;
                }
                _ => self.tops.push(row),
            }
        }
        self.tops.reverse();
        self.came.iter().for_each(|row| self.places[*row as usize].is_moving = false);
        self.came.clear();
        for at in 0..self.tops.len() {
            let top = self.tops[at];
            let start = self.came.len();
            self.place_mut(top).at = start as u32;
            self.stack.push(top);
            while let Some(row) = self.stack.pop() {
                self.came.push(row);
                let place = self.place_mut(row);
                let first = std::mem::replace(&mut place.first, NONE);
                let next = std::mem::replace(&mut place.next, NONE);
                self.stack.extend([next, first].into_iter().filter(|row| *row != NONE));
            }
            for at in (start + 1..self.came.len()).rev() {
                let row = self.came[at];
                let below = self.place(row).below + 1;
                let above = self.links.above(row);
                let place = self.place_mut(above);
                place.below += below;
                place.children += 1;
            }
            let len = (self.came.len() - start) as u32;
            self.count_above(top, |below| below + len, |children| children + 1);
        }
    }
}
