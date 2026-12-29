//! Units: what a user does in one go reaches the room as a whole, and comes back as a whole if the
//! room refuses any of it.

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, OpId, Unit};

use super::{RoomStatus, SyncClient};
use crate::error::SyncError;

/// Most bytes one unit may take (4 MiB).
///
/// That is about 1,300 pages of plain text, or 1,000 pages in paragraphs of a document. A room has
/// to fit into one frame of 16 MiB for whoever joins, so one paste must not take all of it.
pub const MAX_UNIT_BYTES: usize = 4 * 1024 * 1024;

/// Bytes `record` takes in a frame, never less than it really does.
fn weight(record: &CrdtRecord) -> usize {
    record.heap_bytes() + 96
}

impl SyncClient {
    /// Runs `act` and makes everything it writes one unit: the room accepts all of it or nothing, and
    /// everybody else gets it at once. A unit inside another one belongs to the outer one.
    ///
    /// If `act` fails, or wrote more than [`MAX_UNIT_BYTES`], what it wrote is taken back and nobody
    /// ever sees it.
    pub fn unit<R, E: From<SyncError>>(
        &mut self,
        now_ms: u64,
        act: impl FnOnce(&mut Self) -> Result<R, E>,
    ) -> Result<R, E> {
        self.run_unit(now_ms, false, act)
    }

    /// Runs `act` and makes everything it writes one **proposed** unit: its deletes, formatting,
    /// and list entries have no effect until somebody says `On` about them.
    ///
    /// If `act` fails, or wrote more than [`MAX_UNIT_BYTES`], what it wrote is taken back and nobody
    /// ever sees it.
    pub fn proposed_unit<R, E: From<SyncError>>(
        &mut self,
        now_ms: u64,
        act: impl FnOnce(&mut Self) -> Result<R, E>,
    ) -> Result<R, E> {
        self.run_unit(now_ms, true, act)
    }

    fn run_unit<R, E: From<SyncError>>(
        &mut self,
        now_ms: u64,
        proposed: bool,
        act: impl FnOnce(&mut Self) -> Result<R, E>,
    ) -> Result<R, E> {
        if let Some((_, open_proposed)) = self.open_unit {
            if open_proposed != proposed {
                return Err(SyncError::InvalidValue("cannot nest mismatched unit kinds").into());
            }
            return act(self);
        }
        let _ = self.begin_unit_kind(proposed);
        match act(self) {
            Ok(out) => {
                self.end_unit(now_ms)?;
                Ok(out)
            }
            Err(error) => {
                self.abort_unit(now_ms);
                Err(error)
            }
        }
    }

    /// Begins a normal unit. `false` inside another one.
    pub(crate) fn begin_unit(&mut self) -> bool {
        self.begin_unit_kind(false)
    }

    fn begin_unit_kind(&mut self, proposed: bool) -> bool {
        if self.open_unit.is_some() {
            return false;
        }
        let first = self.doc.last_local_seq() + 1;
        self.open_unit = Some((first, proposed));
        if proposed {
            self.doc.says.set_open_proposed(Some((self.peer_id, first)));
        }
        true
    }

    /// Closes the open unit.
    pub(crate) fn end_unit(&mut self, now_ms: u64) -> Result<(), SyncError> {
        let Some((first, proposed)) = self.open_unit else {
            return Ok(());
        };
        let made = self.unacked_records.iter().rev();
        let made = made.take_while(|rec| rec.op_ids().id.seq >= first);
        let (count, bytes) = made.fold((0, 0), |(n, bytes), rec| (n + 1, bytes + weight(rec)));
        if bytes > MAX_UNIT_BYTES {
            self.abort_unit(now_ms);
            return Err(SyncError::PayloadTooLarge {
                kind: "unit",
                len: bytes,
                max: MAX_UNIT_BYTES,
            });
        }
        self.open_unit = None;
        self.doc.says.set_open_proposed(None);
        // A single normal record is a whole by itself; a proposed unit always records its flag.
        if (count > 1 || (proposed && count >= 1))
            && let Some(ids) = self.own_ids_from(first)
        {
            self.doc.add_unit(Unit { ids, proposed });
        }
        Ok(())
    }

    /// Takes back everything the open unit wrote.
    pub(crate) fn abort_unit(&mut self, now_ms: u64) {
        self.doc.says.set_open_proposed(None);
        let Some(ids) = self
            .open_unit
            .take()
            .and_then(|(from, _)| self.own_ids_from(from))
        else {
            return;
        };
        let _ = self.take_back(ids, now_ms, true);
        // Others have to know that these numbers never come. Offline, the next join tells them.
        if matches!(self.status, RoomStatus::Connected | RoomStatus::Syncing) {
            self.pending_records.push(CrdtRecord::Skipped { ids });
        }
    }

    fn own_ids_from(&self, first: u64) -> Option<IdSpan> {
        let len = (self.doc.last_local_seq() + 1).checked_sub(first)?;
        let len = u32::try_from(len).ok().filter(|&len| len > 0)?;
        Some(IdSpan::new(OpId::new(self.peer_id, first), len))
    }

    /// Whether a record that begins with `next` can join the one that ends with `last`: neither goes
    /// over the border of a unit.
    pub(super) fn can_join(&self, last: OpId, next: OpId) -> bool {
        self.open_unit.map(|(first, _)| first) != Some(next.seq) && self.doc.unit_of(last).is_none()
    }
}
