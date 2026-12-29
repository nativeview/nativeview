//! Moving records below others and out again, for views that show them that way, see
//! [`ViewSpec::nest`](crate::ViewSpec::nest).

use std::collections::{HashMap, HashSet};

use nativeview_query::{EntityId, EntityValue, FieldOp, FieldPatch};

use crate::collection::{Collection, ViewId};
use crate::live::nest::Nest;
use crate::read::{ViewRef, id_of};

use super::draft::{Draft, Lists, Siblings};
use super::{Changes, Moved, Place, PlaceError};

/// Rows that are moved, and where from.
type Rows<'a> = Vec<(u32, &'a Moved)>;

impl Collection {
    /// What to write so that `moved` stand below the record in front of them.
    ///
    /// That is the closest one above them on the same level that is not moved too. Records without one stay where they
    /// are.
    ///
    /// # Errors
    ///
    /// If a record is not there, if the view shows no records below others, or if two records that are in several
    /// groups would go below each other.
    pub fn indent(&self, view: ViewId, moved: &[Moved]) -> Result<Changes, PlaceError> {
        self.shift(view, moved, |shown, _, (above, group), rows| {
            let moving: HashMap<u32, &Moved> = rows.into_iter().collect();
            let beside = self.beside(shown, group, above);
            // Those that stay and those that move take turns.
            let turns = beside.chunk_by(|a, b| moving.contains_key(a) == moving.contains_key(b));
            let mut front = None;
            let mut steps = Vec::new();
            for turn in turns {
                let rows: Rows<'_> = turn.iter().filter_map(|row| Some((*row, *moving.get(row)?))).collect();
                if rows.is_empty() {
                    front = turn.last();
                } else if let Some(front) = front {
                    steps.push((rows, Place { below: Some(id_of(&self.ids, *front)), ..Place::default() }));
                }
            }
            steps
        })
    }

    /// What to write so that `moved` stand beside the record they are below, right after it.
    ///
    /// At the top, they are in the groups they were shown in, see [`Moved::from`]. Records that are at the top stay
    /// where they are.
    ///
    /// # Errors
    ///
    /// If a record is not there, or the view shows no records below others.
    pub fn outdent(&self, view: ViewId, moved: &[Moved]) -> Result<Changes, PlaceError> {
        let moving: HashSet<u32> = moved.iter().filter_map(|moved| self.rows.get(&moved.record).copied()).collect();
        self.shift(view, moved, |shown, nest, (above, group), rows| {
            let Some(above) = above else {
                return Vec::new();
            };
            let next = nest.above(above);
            let beside = self.beside(shown, group, next);
            // What goes out too is no neighbor any more. Only at the top, everything stays.
            let stays = |row: &&u32| next.is_none() || !moving.contains(row);
            let after = beside.iter().skip_while(|row| **row != above).skip(1).find(stays);
            let to = Place {
                group,
                below: next.map(|row| id_of(&self.ids, row)),
                before: after.map(|row| id_of(&self.ids, *row)),
            };
            vec![(rows, to)]
        })
    }

    /// Moves records to the places `steps` says, for each list of those that stand beside each other.
    fn shift<'a>(
        &'a self,
        view: ViewId,
        moved: &'a [Moved],
        steps: impl Fn(ViewRef<'a>, &'a Nest, Siblings<'a>, Rows<'a>) -> Vec<(Rows<'a>, Place<'a>)>,
    ) -> Result<Changes, PlaceError> {
        let shown = self.view(view).ok_or(PlaceError::NoView)?;
        let nest = shown.nest().ok_or(PlaceError::Flat)?;
        let mut lists: Lists<'a, Rows<'a>> = Lists::default();
        for (row, moved) in self.moved_rows(shown, moved)? {
            lists.of((nest.above(row), &moved.from), Vec::new).push((row, moved));
        }
        let lists = lists.into_all().into_iter();
        let steps: Vec<_> = lists.flat_map(|(siblings, rows)| steps(shown, nest, siblings, rows)).collect();
        let mut draft = Draft::with_leaving(steps.iter().flat_map(|(rows, _)| rows).map(|(row, _)| *row));
        for (rows, to) in &steps {
            self.put(shown, rows, *to, &mut draft)?;
        }
        Ok(draft.into_changes(self))
    }

    /// Records and all that is below them, also what the filter leaves out: what has to go if they are deleted. Each
    /// comes once, after the one it is below.
    ///
    /// Only the records themselves if the view shows none below others.
    #[must_use]
    pub fn with_below(&self, view: ViewId, records: &[EntityId]) -> Vec<EntityId> {
        let nest = self.view(view).and_then(|shown| shown.nest());
        let mut seen = HashSet::with_capacity(records.len());
        let mut all = Vec::with_capacity(records.len());
        let mut next: Vec<u32> = records.iter().rev().filter_map(|record| self.rows.get(record).copied()).collect();
        while let Some(row) = next.pop() {
            if seen.insert(row) {
                all.push(id_of(&self.ids, row).clone());
                next.extend(nest.into_iter().flat_map(|nest| nest.all_below(row)));
            }
        }
        all
    }

    /// The rows that are moved, without those below another one that is, which go with it.
    pub(super) fn moved_rows<'a>(
        &self,
        shown: ViewRef<'_>,
        moved: &'a [Moved],
    ) -> Result<Vec<(u32, &'a Moved)>, PlaceError> {
        let row = |moved: &Moved| {
            let row = self.rows.get(&moved.record).copied();
            row.ok_or_else(|| PlaceError::NoRecord(moved.record.clone()))
        };
        let rows = moved.iter().map(row).collect::<Result<Vec<u32>, _>>()?;
        let moving: HashSet<u32> = rows.iter().copied().collect();
        let goes_along = |row: u32| {
            shown.nest().is_some_and(|nest| nest.way_up(row).skip(1).any(|above| moving.contains(&above)))
        };
        let mut seen = HashSet::with_capacity(rows.len());
        let own = rows.into_iter().zip(moved).filter(|(row, _)| seen.insert(*row) && !goes_along(*row));
        Ok(own.collect())
    }

    /// The row above a place.
    pub(super) fn above_in(&self, shown: ViewRef<'_>, to: Place<'_>) -> Result<Option<u32>, PlaceError> {
        let Some(above) = to.below else {
            return Ok(None);
        };
        shown.nest().ok_or(PlaceError::Flat)?;
        let row = self.rows.get(above).copied();
        row.map(Some).ok_or_else(|| PlaceError::NoRecord(above.clone()))
    }

    /// The rows right below `above`, or without one those at the top of a group, in order.
    pub(super) fn beside(&self, shown: ViewRef<'_>, group: &[EntityValue], above: Option<u32>) -> Vec<u32> {
        let top = || shown.group(group).map_or(&[][..], |group| group.rows());
        let Some(nest) = shown.nest() else {
            return top().to_vec();
        };
        let rows = match above {
            Some(above) if !nest.is_shown(above) => &[],
            Some(above) => {
                let (view, len) = (shown.view, nest.below(above) + 1);
                let rows = view.shape.standing(&view.root, self.rows(), nest, nest.top(above), above, len);
                rows.get(1..).unwrap_or_default()
            }
            None => top(),
        };
        let next = |at: &usize| Some(at + 1 + nest.below(*rows.get(*at)?));
        std::iter::successors(Some(0), next).filter_map(|at| rows.get(at).copied()).collect()
    }

    /// Adds the record above to a patch, if it is not above the row yet.
    pub(super) fn write_above(
        &self,
        patch: &mut FieldPatch,
        shown: ViewRef<'_>,
        row: Option<u32>,
        above: Option<u32>,
    ) -> Result<(), PlaceError> {
        let Some(nest) = shown.nest() else {
            return Ok(());
        };
        let field = &self.schema.fields()[nest.field()].id;
        if row.and_then(|row| nest.above(row)) != above {
            match above {
                Some(above) => {
                    let above = EntityValue::Ref(id_of(&self.ids, above).clone());
                    patch.insert(field.clone(), FieldOp::Set(above));
                }
                // A division by the same field has its own word on it.
                None => drop(patch.entry(field.clone()).or_insert(FieldOp::Set(EntityValue::Null))),
            }
        }
        match patch.get(field) {
            // It would be below that record, and not at the top of a group.
            Some(FieldOp::Set(EntityValue::Ref(id))) if above.is_none() && self.rows.contains_key(id) => {
                Err(PlaceError::NoGroup)
            }
            _ => Ok(()),
        }
    }
}
