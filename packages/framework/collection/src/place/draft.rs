//! Changes that are worked out one after the other before any of them is written: [`Draft`].

use std::collections::{HashMap, HashSet};

use nativeview_query::{EntityId, EntityValue, FieldOp, FieldPatch};

use crate::collection::Collection;
use crate::column::{Cell, Text};
use crate::rank::ranks_between;
use crate::read::{ViewRef, id_of};

use super::{Changes, Unseen};

/// Rows that stand beside each other: below this one, or at the top of these groups.
pub(super) type Siblings<'a> = (Option<u32>, &'a [EntityValue]);

/// Something for each list of siblings, in the order they were asked for.
pub(super) struct Lists<'a, T> {
    all: Vec<(Siblings<'a>, T)>,
    /// Where those below a row are.
    below: HashMap<u32, usize>,
}

impl<T> Default for Lists<'_, T> {
    fn default() -> Self {
        Self { all: Vec::new(), below: HashMap::new() }
    }
}

impl<'a, T> Lists<'a, T> {
    pub(super) fn of(&mut self, siblings: Siblings<'a>, make: impl FnOnce() -> T) -> &mut T {
        let known = match siblings.0 {
            // Below a record there are no groups, whatever the path says.
            Some(above) => self.below.get(&above).copied(),
            None => self.all.iter().position(|((above, group), _)| above.is_none() && *group == siblings.1),
        };
        let at = known.unwrap_or_else(|| {
            self.all.push((siblings, make()));
            let at = self.all.len() - 1;
            if let Some(above) = siblings.0 {
                self.below.insert(above, at);
            }
            at
        });
        &mut self.all[at].1
    }

    pub(super) fn into_all(self) -> Vec<(Siblings<'a>, T)> {
        self.all
    }
}

/// Moves that build on each other: each finds the rows where the last one has left them.
#[derive(Default)]
pub(super) struct Draft<'a> {
    patches: Vec<(u32, FieldPatch)>,
    /// Where the patch of a row is.
    at: HashMap<u32, usize>,
    /// What stands above the rows that have moved.
    above: HashMap<u32, Option<u32>>,
    lists: Lists<'a, Vec<u32>>,
    /// Rows that go to another list, so that they are no neighbors in the one they are in.
    leaving: HashSet<u32>,
}

impl Draft<'_> {
    pub(super) fn with_leaving(leaving: impl IntoIterator<Item = u32>) -> Self {
        Self { leaving: leaving.into_iter().collect(), ..Self::default() }
    }

    /// The patch of a row. It has no more than one, however often it is changed.
    pub(super) fn patch(&mut self, row: u32) -> &mut FieldPatch {
        let at = *self.at.entry(row).or_insert_with(|| {
            self.patches.push((row, FieldPatch::new()));
            self.patches.len() - 1
        });
        &mut self.patches[at].1
    }

    /// Notes that `rows` stand below `above` now.
    pub(super) fn put_below(&mut self, rows: impl IntoIterator<Item = u32>, above: Option<u32>) {
        self.above.extend(rows.into_iter().map(|row| (row, above)));
    }

    /// The row and all above it.
    pub(super) fn way_up(&self, shown: ViewRef<'_>, row: u32) -> impl Iterator<Item = u32> {
        let above = move |row: &u32| match self.above.get(row) {
            Some(above) => *above,
            None => shown.nest()?.above(*row),
        };
        std::iter::successors(Some(row), above)
    }

    pub(super) fn into_changes(self, collection: &Collection) -> Changes {
        let changes = self.patches.into_iter().filter(|(_, patch)| !patch.is_empty());
        changes.map(|(row, patch)| (id_of(&collection.ids, row).clone(), patch)).collect()
    }
}

impl Collection {
    /// Puts `moved` in front of `before` in a list of siblings, and returns their ranks. Records whose rank is in the
    /// way get others.
    ///
    /// No ranks at all if the order is that already.
    pub(super) fn ranks<'a>(
        &self,
        shown: ViewRef<'_>,
        rank: usize,
        siblings: Siblings<'a>,
        moved: &[u32],
        before: Option<&EntityId>,
        draft: &mut Draft<'a>,
    ) -> Vec<String> {
        let leaving = &draft.leaving;
        let all = std::mem::take(draft.lists.of(siblings, || {
            let mut rows = self.beside(shown, siblings.1, siblings.0);
            rows.retain(|row| !leaving.contains(row));
            rows
        }));
        let before = before.and_then(|before| self.rows.get(before));
        let place = all.iter().position(|row| Some(row) == before).unwrap_or(all.len());
        let moving: HashSet<u32> = moved.iter().copied().collect();
        let stays = |row: &&u32| !moving.contains(row);
        // Dropping something in front of itself is dropping it in front of what follows.
        let at = all[..place].iter().filter(stays).count();
        let mut rows: Vec<u32> = all.iter().filter(stays).copied().collect();
        if rows.len() + moved.len() == all.len() && all[at..].starts_with(moved) {
            *draft.lists.of(siblings, Vec::new) = all;
            return Vec::new();
        }

        let field = &self.schema.fields()[rank].id;
        let rank_at = |at: usize| {
            let row = *rows.get(at)?;
            // Another move can have given it one.
            let new = draft.at.get(&row).and_then(|at| draft.patches[*at].1.get(field));
            match new {
                Some(FieldOp::Set(value)) => value.as_str(),
                Some(FieldOp::Delete) => None,
                None => Some(&*self.columns.get(rank)?.text(row as usize)?.raw),
            }
        };
        let high = rank_at(at);
        // Records without a rank stand at the end by themselves, but not in front of one that has a rank.
        let is_low = |at: usize| rank_at(at).is_some_and(|rank| high.is_none_or(|high| rank < high));
        let mut first = at;
        while first > 0 && !is_low(first - 1) {
            first -= 1;
        }
        let low = first.checked_sub(1).and_then(rank_at);
        let (first, ranks) = match ranks_between(low, high, at - first + moved.len()) {
            Some(ranks) => (first, ranks),
            // There is no room at all in front of the smallest rank there is. Everything gets a new one.
            None => (0, ranks_between(None, None, all.len() + moved.len()).unwrap_or_default()),
        };
        let mut ranks = ranks.into_iter();
        for (row, new) in rows[first..at].iter().zip(ranks.by_ref()) {
            self.write_rank(draft.patch(*row), rank, Some(*row), &new);
        }
        let own = ranks.by_ref().take(moved.len()).collect();
        for (row, new) in rows[at..].iter().zip(ranks) {
            self.write_rank(draft.patch(*row), rank, Some(*row), &new);
        }
        rows.splice(at..at, moved.iter().copied());
        *draft.lists.of(siblings, Vec::new) = rows;
        own
    }

    pub(super) fn write_rank(&self, patch: &mut FieldPatch, field: usize, row: Option<u32>, rank: &str) {
        let cell = Cell::Text(Some(Text::new(rank, None)));
        self.write(patch, field, row, &cell, &Unseen::default());
    }
}
