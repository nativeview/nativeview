//! The groups of a view and the rows in them.
//!
//! A batch of edits goes through in two halves. While the old values are still in the columns, every row that
//! changes is taken out, which only notes where it was. Once the new values are in, it is put in again, which only
//! notes that it comes. [`Tree::settle`] then closes the gaps and merges what came in one pass over the rows of the
//! groups that were touched. One edit therefore costs one search and one move of memory, and the first load is
//! nothing but a sort.

use std::cmp::Ordering;
use std::collections::HashMap;

use nativeview_query::EntityId;

use crate::column::Columns;
use crate::environment::Environment;
use crate::view::Order;

use super::level::{Key, Level};
use super::nest::Nest;
use super::totals::{Tally, TotalOf};

/// How a view divides, orders and adds up its rows.
#[derive(Debug)]
pub(crate) struct Shape {
    pub(crate) levels: Vec<Level>,
    pub(crate) sort: Vec<(usize, Order)>,
    pub(crate) totals: Vec<TotalOf>,
}

/// What comparing rows needs.
#[derive(Clone, Copy)]
pub(crate) struct Rows<'a> {
    pub(crate) columns: &'a Columns,
    pub(crate) environment: &'a Environment,
    /// Settles the order of rows that are equal, in the same way for everybody.
    pub(crate) ids: &'a [Option<EntityId>],
    pub(crate) by_id: &'a HashMap<EntityId, u32>,
}

impl Rows<'_> {
    /// The rows that have a record.
    pub(crate) fn all(self) -> impl Iterator<Item = u32> {
        self.ids.iter().enumerate().filter(|(_, id)| id.is_some()).map(|(row, _)| row as u32)
    }
}

/// Rows that come or go together: one, or a record and what is shown below it.
#[derive(Clone, Copy)]
pub(crate) struct Block<'a> {
    /// The row whose values say which groups they are in.
    pub(crate) root: u32,
    /// In order, so that all others are below the first.
    pub(crate) rows: &'a [u32],
    /// Whether they get or lose their place, or are only counted.
    pub(crate) is_placed: bool,
}

#[derive(Debug)]
pub(crate) struct Branch {
    pub(crate) key: Key,
    pub(crate) records: u32,
    pub(crate) tallies: Box<[Tally]>,
    /// Groups inside this one, in order. Only the innermost have rows.
    pub(crate) groups: Vec<Branch>,
    pub(crate) rows: Vec<u32>,
    /// Places in `rows` that are empty from now on.
    gone: Vec<u32>,
    /// Rows that belong into `rows`, each with what comes in below it.
    came: Vec<u32>,
    touched: bool,
}

impl Shape {
    /// Which of two rows of a group comes first.
    pub(crate) fn compare(&self, rows: Rows<'_>, nest: Option<&Nest>, a: u32, b: u32) -> Ordering {
        match nest {
            Some(nest) => nest.compare(a, b, |a, b| self.beside(rows, a, b)),
            None => self.beside(rows, a, b),
        }
    }

    /// Which of two rows comes first if both have the same row above them, or none.
    fn beside(&self, rows: Rows<'_>, a: u32, b: u32) -> Ordering {
        for (field, order) in &self.sort {
            if let Some(column) = rows.columns.get(*field) {
                let compared = column.compare(a as usize, b as usize, *order);
                if compared.is_ne() {
                    return compared;
                }
            }
        }
        rows.ids[a as usize].cmp(&rows.ids[b as usize])
    }

    /// Sorts rows as if none was above another. Many of them, as when a view opens, are sorted by numbers that stand next
    /// to each other in memory.
    pub(super) fn sort(&self, rows: Rows<'_>, came: &mut [u32]) {
        if came.len() < 64 {
            came.sort_unstable_by(|a, b| self.beside(rows, *a, *b));
            return;
        }
        let mut numbered: Vec<(u64, u32)> = came.iter().map(|row| (0, *row)).collect();
        self.sort_by_numbers(rows, &mut numbered, &self.sort);
        came.iter_mut().zip(numbered).for_each(|(row, (_, sorted))| *row = sorted);
    }

    fn sort_by_numbers(
        &self,
        rows: Rows<'_>,
        numbered: &mut [(u64, u32)],
        sort: &[(usize, Order)],
    ) {
        let Some(((field, order), rest)) = sort.split_first() else {
            numbered.sort_unstable_by(|a, b| self.beside(rows, a.1, b.1));
            return;
        };
        let mut exact = true;
        if let Some(column) = rows.columns.get(*field) {
            for (number, row) in numbered.iter_mut() {
                let (sorts_as, all) = column.sort_number(*row as usize, *order);
                *number = sorts_as;
                exact &= all;
            }
        }
        numbered.sort_unstable_by_key(|(number, _)| *number);
        for equal in numbered.chunk_by_mut(|a, b| a.0 == b.0).filter(|equal| equal.len() > 1) {
            if exact {
                self.sort_by_numbers(rows, equal, rest);
            } else {
                equal.sort_unstable_by(|a, b| self.beside(rows, a.1, b.1));
            }
        }
    }

    /// A group without rows. Only one that has some, or the whole view, is divided further.
    pub(crate) fn node(&self, key: Key) -> Branch {
        Branch {
            key,
            records: 0,
            tallies: self.totals.iter().map(|total| total.tally()).collect(),
            groups: Vec::new(),
            rows: Vec::new(),
            gone: Vec::new(),
            came: Vec::new(),
            touched: false,
        }
    }

    pub(crate) fn root(&self) -> Branch {
        let mut root = self.node(Key::Nothing);
        root.groups = self.standing_groups(0);
        root
    }

    fn standing_groups(&self, depth: usize) -> Vec<Branch> {
        let level = self.levels.get(depth);
        let keys = level.map_or(&[][..], |level| &level.always);
        keys.iter().map(|key| self.node(key.clone())).collect()
    }

    /// Where the group with this key is or would be.
    pub(crate) fn find(&self, node: &Branch, depth: usize, key: &Key, rows: Rows<'_>) -> Result<usize, usize> {
        let level = &self.levels[depth];
        let Some(column) = rows.columns.get(level.field) else {
            return Err(0);
        };
        node.groups.binary_search_by(|group| level.compare(&group.key, key, column))
    }

    /// The rows that stand at the place of `row`, which is below `root`, in the first group they are in.
    pub(crate) fn standing<'n>(
        &self,
        mut node: &'n Branch,
        rows: Rows<'_>,
        nest: &Nest,
        root: u32,
        row: u32,
        len: usize,
    ) -> &'n [u32] {
        for (depth, level) in self.levels.iter().enumerate() {
            let mut first = None;
            level.keys(rows.columns, rows.environment, root as usize, |key| {
                first.get_or_insert(key);
            });
            let group = first.and_then(|key| self.find(node, depth, &key, rows).ok());
            debug_assert!(group.is_some(), "a row is in its groups");
            let Some(group) = group else {
                return &[];
            };
            node = &node.groups[group];
        }
        let at = node.rows.partition_point(|other| self.compare(rows, Some(nest), *other, row).is_lt());
        &node.rows[at..at + len]
    }

    /// Notes that rows come or go, in every group they belong to.
    pub(crate) fn note(
        &self,
        node: &mut Branch,
        depth: usize,
        rows: Rows<'_>,
        nest: Option<&Nest>,
        block: Block<'_>,
        comes: bool,
    ) {
        node.touched = true;
        for row in block.rows.iter().filter(|row| nest.is_none_or(|nest| nest.is_match(**row))) {
            if comes {
                node.records += 1;
            } else {
                node.records -= 1;
            }
            for (total, tally) in self.totals.iter().zip(&mut node.tallies) {
                total.count(tally, rows.columns, *row as usize, comes);
            }
        }
        let Some(level) = self.levels.get(depth) else {
            match block.rows {
                [first, ..] if block.is_placed && comes => node.came.push(*first),
                [first, ..] if block.is_placed => {
                    let is_before = |other: &u32| self.compare(rows, nest, *other, *first).is_lt();
                    let at = node.rows.partition_point(is_before);
                    let places = at..at + block.rows.len();
                    debug_assert_eq!(node.rows.get(places.clone()), Some(block.rows), "rows are where they were put");
                    node.gone.extend(places.map(|at| at as u32));
                }
                _ => {}
            }
            return;
        };
        if node.groups.is_empty() {
            node.groups = self.standing_groups(depth);
        }
        level.keys(rows.columns, rows.environment, block.root as usize, |key| {
            let at = match self.find(node, depth, &key, rows) {
                Ok(at) => at,
                Err(at) => {
                    debug_assert!(comes, "a row only leaves groups it is in");
                    node.groups.insert(at, self.node(key));
                    at
                }
            };
            self.note(&mut node.groups[at], depth + 1, rows, nest, block, comes);
        });
    }

    /// Carries out what was noted. Returns whether there was anything.
    pub(crate) fn settle(&self, node: &mut Branch, depth: usize, rows: Rows<'_>, nest: Option<&Nest>) -> bool {
        if !std::mem::take(&mut node.touched) {
            return false;
        }
        if let Some(level) = self.levels.get(depth) {
            for group in &mut node.groups {
                self.settle(group, depth + 1, rows, nest);
            }
            if node.records == 0 && depth > 0 {
                node.groups.clear();
            } else {
                node.groups.retain(|group| group.records > 0 || level.always.contains(&group.key));
            }
        } else {
            close(&mut node.rows, &mut node.gone);
            match nest {
                // They come in order, except for those that something is above.
                Some(_) => node.came.sort_by(|a, b| self.compare(rows, nest, *a, *b)),
                None => self.sort(rows, &mut node.came),
            }
            merge(&mut node.rows, &mut node.came, nest, |a, b| self.compare(rows, nest, a, b));
        }
        let (groups, own) = (&node.groups, &node.rows);
        for (total, tally) in self.totals.iter().zip(&mut node.tallies) {
            total.settle(tally, rows.columns, |visit| {
                each_row(groups, own, &mut |row| {
                    if nest.is_none_or(|nest| nest.is_match(row)) {
                        visit(row);
                    }
                });
            });
        }
        true
    }
}

/// Every row of these groups, more than once if it is in several.
fn each_row(groups: &[Branch], rows: &[u32], visit: &mut dyn FnMut(u32)) {
    rows.iter().for_each(|row| visit(*row));
    for group in groups {
        each_row(&group.groups, &group.rows, visit);
    }
}

/// Removes the places in `gone`.
fn close(rows: &mut Vec<u32>, gone: &mut Vec<u32>) {
    gone.sort_unstable();
    let mut end = gone.first().map_or(rows.len(), |at| *at as usize);
    for (index, at) in gone.iter().enumerate() {
        let next = gone.get(index + 1).map_or(rows.len(), |next| *next as usize);
        let kept = *at as usize + 1..next;
        let length = kept.len();
        rows.copy_within(kept, end);
        end += length;
    }
    rows.truncate(end);
    gone.clear();
}

/// Puts the rows of `came`, which are in order, where they belong, each with what comes in below it. From the back, so
/// that every row moves once.
fn merge(
    rows: &mut Vec<u32>,
    came: &mut Vec<u32>,
    nest: Option<&Nest>,
    compare: impl Fn(u32, u32) -> Ordering,
) {
    fn piece<'a>(nest: Option<&'a Nest>, row: &'a u32) -> &'a [u32] {
        nest.map_or(std::slice::from_ref(row), |nest| nest.piece(*row))
    }
    let mut end = rows.len();
    let mut room: usize = came.iter().map(|row| piece(nest, row).len()).sum();
    rows.resize(end + room, 0);
    for row in came.iter().rev() {
        let at = rows[..end].partition_point(|other| compare(*other, *row).is_lt());
        rows.copy_within(at..end, at + room);
        let piece = piece(nest, row);
        room -= piece.len();
        rows[at + room..][..piece.len()].copy_from_slice(piece);
        end = at;
    }
    came.clear();
}
