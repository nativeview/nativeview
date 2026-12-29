//! Which operations of a [`SyncDoc`] count together or not at all ([`Unit`]).

use std::collections::BTreeMap;

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, OpId, Unit, VersionVector};

use super::{SyncDoc, text_part};

/// Units by author and first operation. They never overlap.
#[derive(Debug, Clone, Default)]
pub(crate) struct Units(BTreeMap<(u64, u64), Unit>);

impl Units {
    /// The unit `id` belongs to.
    pub(crate) fn of(&self, id: OpId) -> Option<Unit> {
        let before = self.0.range(..=(id.peer.0, id.seq)).next_back();
        before
            .map(|(_, unit)| *unit)
            .filter(|unit| unit.ids.contains(id))
    }

    fn overlaps(&self, ids: IdSpan) -> bool {
        let last = ids.last();
        let before = self.0.range(..=(last.peer.0, last.seq)).next_back();
        before.is_some_and(|(&(peer, _), unit)| {
            peer == last.peer.0 && unit.ids.last().seq >= ids.id.seq
        })
    }

    /// Adds a unit. One that overlaps another of the same author stays out: the first one stands.
    /// Returns `true` when the unit was newly added.
    pub(crate) fn insert(&mut self, unit: Unit) -> bool {
        if !self.overlaps(unit.ids) {
            self.0.insert((unit.ids.id.peer.0, unit.ids.id.seq), unit);
            true
        } else {
            false
        }
    }

    /// Drops the units that were refused, returning them.
    pub(crate) fn remove(&mut self, ids: IdSpan) -> Vec<Unit> {
        let end = (ids.id.peer.0, ids.last().seq);
        let refused: Vec<_> = self
            .0
            .range((ids.id.peer.0, ids.id.seq)..=end)
            .map(|(&key, _)| key)
            .collect();
        refused
            .into_iter()
            .filter_map(|key| self.0.remove(&key))
            .collect()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// The units somebody at `version` does not know, in ascending order.
    pub(crate) fn since(&self, version: &VersionVector) -> Vec<Unit> {
        let units = self
            .0
            .values()
            .filter(|unit| !version.contains(unit.ids.last()));
        units.copied().collect()
    }

    /// The units of `records`, in ascending order.
    pub(crate) fn among(&self, records: &[CrdtRecord]) -> Vec<Unit> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let units = records.iter().filter_map(|rec| self.of(rec.op_ids().id));
        let mut units: Vec<Unit> = units.collect();
        units.sort_unstable_by_key(|unit| (unit.ids.id.peer.0, unit.ids.id.seq));
        units.dedup();
        units
    }

    /// `ids` widened to the borders of the units it touches.
    pub(crate) fn widen(&self, ids: IdSpan) -> IdSpan {
        let first = self.of(ids.id).map_or(ids.id, |unit| unit.ids.id);
        let last = self
            .of(ids.last())
            .map_or(ids.last(), |unit| unit.ids.last());
        IdSpan::new(first, (last.seq - first.seq + 1) as u32)
    }
}

/// Consecutive records that get one verdict.
#[derive(Debug)]
pub(crate) struct Group {
    /// Set when they are a unit, and not a single record.
    pub(crate) unit: Option<Unit>,
    pub(crate) records: Vec<CrdtRecord>,
}

/// Puts the records of each unit together. A text record that reaches over the border of a unit, as
/// typing on after one does in a catch-up, is cut there.
pub(crate) fn group(records: Vec<CrdtRecord>, units: &[Unit]) -> Vec<Group> {
    if units.is_empty() {
        return records
            .into_iter()
            .map(|record| Group {
                unit: None,
                records: vec![record],
            })
            .collect();
    }
    let mut out: Vec<Group> = Vec::with_capacity(records.len());
    let mut place: Vec<Option<usize>> = vec![None; units.len()];
    for record in records {
        let ids = record.op_ids();
        let peer = ids.id.peer;
        let end = ids.id.seq + u64::from(ids.len);
        let mut at = ids.id.seq;
        while at < end {
            let next = units.partition_point(|unit| {
                let last = unit.ids.last();
                (last.peer.0, last.seq) < (peer.0, at)
            });
            let unit = units.get(next).filter(|unit| unit.ids.id.peer == peer);
            let inside = unit.is_some_and(|unit| unit.ids.id.seq <= at);
            let stop = unit.map_or(end, |unit| {
                if inside {
                    unit.ids.last().seq + 1
                } else {
                    unit.ids.id.seq
                }
            });
            let stop = stop.min(end);
            let part = if at == ids.id.seq && stop == end {
                record.clone()
            } else {
                text_part(&record, (at - ids.id.seq) as u32, (stop - at) as u32)
            };
            at = stop;
            if !inside {
                out.push(Group {
                    unit: None,
                    records: vec![part],
                });
                continue;
            }
            if let Some(group) = place[next] {
                out[group].records.push(part);
            } else {
                place[next] = Some(out.len());
                out.push(Group {
                    unit: Some(units[next]),
                    records: vec![part],
                });
            }
        }
    }
    for group in &mut out {
        group.records.sort_by_key(|record| record.op_ids().id.seq);
    }
    out
}

impl SyncDoc {
    /// The unit an operation belongs to: what its author did in one go. `None` for an operation that
    /// stands for itself, like a keystroke.
    #[inline]
    pub fn unit_of(&self, id: OpId) -> Option<Unit> {
        self.units.of(id)
    }

    /// Registers `unit` on this document, updating `says` when it is proposed.
    pub(crate) fn add_unit(&mut self, unit: Unit) {
        if self.units.insert(unit) && unit.proposed {
            self.says.propose(unit.ids);
        }
    }

    /// Removes units overlapping `ids`, clearing any proposed marks they installed.
    pub(crate) fn remove_units(&mut self, ids: IdSpan) {
        for unit in self.units.remove(ids) {
            if unit.proposed {
                self.says.unpropose(unit.ids);
            }
        }
    }
}
