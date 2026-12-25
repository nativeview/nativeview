//! Units on a [`RoomHandle`]: several writes that reach the room as one.

use std::collections::BTreeMap;

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, OpId, Unit};

use super::{InProcessRoom, RoomHandle, SyncRoomBackend};
use crate::StateKey;
use crate::doc::{SlotSnapshot, record_state_key};
use crate::error::SyncError;

/// The unit an in-process room is writing.
pub(crate) struct OpenUnit {
    /// Its first operation.
    first: u64,
    /// The slots it wrote to, as they were before. Texts take operations back without a copy.
    before: BTreeMap<StateKey, Option<SlotSnapshot>>,
}

impl InProcessRoom {
    /// Keeps the state of the slot `key` for the case that the open unit fails.
    pub(super) fn note_before(&mut self, key: StateKey) {
        if let Some(open) = &mut self.open_unit {
            let doc = &self.doc;
            open.before
                .entry(key)
                .or_insert_with(|| doc.snapshot_slot(key));
        }
    }

    fn end_unit(&mut self, is_ok: bool) {
        let Some(OpenUnit { first, before }) = self.open_unit.take() else {
            return;
        };
        let at = self
            .host_records
            .partition_point(|rec| rec.op_ids().id.seq < first);
        let len = (self.doc.last_local_seq() + 1 - first) as u32;
        let ids = IdSpan::new(OpId::new(self.doc.local_peer(), first), len);
        if is_ok {
            if self.host_records.len() - at > 1 {
                self.doc.units.insert(Unit { ids });
            }
            return;
        }
        for record in self.host_records.split_off(at).iter().rev() {
            if let (Some(key), CrdtRecord::Text { op, .. }) = (record_state_key(record), record) {
                self.doc.retract_text(key, op);
            }
        }
        for (key, slot) in before {
            self.doc.restore_slot(key, slot);
        }
        if len > 0 {
            self.host_records.push(CrdtRecord::Skipped { ids });
        }
    }
}

impl SyncRoomBackend {
    /// Begins a unit. `false` inside another one.
    pub(super) fn begin_unit(&mut self) -> bool {
        match self {
            Self::Client(c) => c.begin_unit(),
            Self::InProcess(ip) if ip.open_unit.is_some() => false,
            Self::InProcess(ip) => {
                ip.open_unit = Some(OpenUnit {
                    first: ip.doc.last_local_seq() + 1,
                    before: BTreeMap::new(),
                });
                true
            }
        }
    }

    /// Ends the unit that [`Self::begin_unit`] began. Unless `is_ok`, what it wrote is taken back.
    pub(super) fn end_unit(&mut self, is_ok: bool, now_ms: u64) -> Result<(), SyncError> {
        match self {
            Self::Client(c) if is_ok => c.end_unit(now_ms),
            Self::Client(c) => {
                c.abort_unit(now_ms);
                Ok(())
            }
            Self::InProcess(ip) => {
                ip.end_unit(is_ok);
                Ok(())
            }
        }
    }
}

impl RoomHandle {
    /// Runs `act` and makes everything it writes to this room one unit: the room accepts all of it
    /// or nothing, and everybody else gets it at once. Moving a card from one list to another is
    /// one, so that no refusal leaves it in both or in none.
    ///
    /// If `act` fails, or wrote more than [`crate::MAX_UNIT_BYTES`], what it wrote is taken back and
    /// nobody else ever sees it.
    pub fn unit<R>(&self, act: impl FnOnce(&Self) -> Result<R, SyncError>) -> Result<R, SyncError> {
        let is_outer = self.0.state.with(|st| st.backend.begin_unit());
        let out = act(self);
        if !is_outer {
            return out;
        }
        let ended = self.commit(|st| {
            let now_ms = st.clock.now_ms();
            st.backend.end_unit(out.is_ok(), now_ms)
        });
        out.and_then(|out| ended.map(|()| out))
    }

    /// The units among `records` that this handle wrote ([`Self::take_host_records`]).
    pub fn units_among(&self, records: &[CrdtRecord]) -> Vec<Unit> {
        self.with_doc(|doc| doc.units.among(records))
    }
}
