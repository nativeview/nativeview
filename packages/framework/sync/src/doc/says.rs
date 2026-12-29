//! Statements about the operations of a [`SyncDoc`], and undo on top of them.

use nativeview_crdt::says::{About, Effects, Slot, Stand};
use nativeview_crdt::text::{IdSpan, TextOp};
use nativeview_crdt::{
    CrdtRecord, History, OpId, PeerId, Say, Says, TextSeq, UndoTarget, Unsay, VersionVector,
};

use super::{SyncDoc, SyncSlotData, record_state_key, text_record};
use crate::error::SyncError;
use crate::handles::{StateKey, SyncSlotId};

/// Whether an operation is taken back by itself. Other slots go back to a copy.
pub(crate) const fn is_retractable(rec: &CrdtRecord) -> bool {
    matches!(
        rec,
        CrdtRecord::Text { .. } | CrdtRecord::Say(_) | CrdtRecord::Unsay(_)
    )
}

const fn key_of(slot: Slot) -> StateKey {
    StateKey::scoped(slot.namespace, slot.entity, 0)
}

impl SyncDoc {
    /// Who says that which operations are in effect.
    #[inline]
    pub const fn says(&self) -> &Says {
        &self.says
    }

    /// How statements name the text or the list under `key`.
    pub fn slot_name(&self, key: StateKey) -> Slot {
        let slot = self.slot_for_key(key).map(SyncSlotId::index);
        slot.map_or(
            Slot {
                namespace: 0,
                entity: key.raw(),
            },
            |ix| Slot {
                namespace: self.meta[ix].namespace,
                entity: self.payloads[ix].wire_entity_id,
            },
        )
    }

    /// Whether the entry `op` of the list under `key` is in effect, or a formatting of a text.
    ///
    /// A list keeps showing entries that are not: what that means is up to the application. A log
    /// skips them, and a list of suggestions shows them as declined.
    #[inline]
    pub fn stand(&self, key: StateKey, op: OpId) -> Stand {
        if !self.says.has_says() {
            return Stand::Unsaid;
        }
        self.says.stand(self.slot_name(key), op)
    }

    /// Whether `op` belongs to a proposed unit (no effect until a statement says `On`).
    #[inline]
    pub fn is_proposed(&self, op: OpId) -> bool {
        self.says.is_proposed(op)
    }

    /// Whether the entry or formatting `op` in `key` is currently in effect, accounting for
    /// proposed units.
    #[inline]
    pub fn is_on(&self, key: StateKey, op: OpId) -> bool {
        if self.says.is_empty() {
            return true;
        }
        self.says.is_on(self.slot_name(key), op)
    }

    /// Deleted (or visible) text records for `spans` in `key`, used by a room to answer a permitted
    /// [`crate::SyncClient::request_text`], bounded to `max_bytes` of estimated wire payload.
    pub(crate) fn hidden_text(
        &self,
        key: StateKey,
        spans: &[IdSpan],
        max_bytes: usize,
    ) -> Result<Vec<CrdtRecord>, SyncError> {
        let Some(text) = self.read_text(key) else {
            return Ok(Vec::new());
        };
        let slot = self.slot_name(key);
        let mut ops = Vec::new();
        let mut used_bytes = 0usize;
        for &span in spans {
            if !text.hidden_text_bounded(span, max_bytes, &mut used_bytes, &mut ops) {
                return Err(SyncError::PayloadTooLarge {
                    kind: "hidden_text",
                    len: used_bytes,
                    max: max_bytes,
                });
            }
        }
        Ok(ops.into_iter().map(|op| text_record(slot, op)).collect())
    }

    /// Operation ids of the currently standing [`Say`] statements about `(key, op)`.
    pub fn standing_says(&self, key: StateKey, op: OpId) -> Vec<OpId> {
        if !self.says.has_says() {
            return Vec::new();
        }
        self.says
            .standing(self.slot_name(key), op)
            .map(|say| say.op)
            .collect()
    }

    /// What a [`CrdtRecord::Say`] or [`CrdtRecord::Unsay`] is about: every slot with the operations
    /// in it, whose peers are their authors. A room policy decides by it who may switch what. `None`
    /// for other records, and for a statement this document does not have.
    pub fn statement<'a>(&'a self, record: &'a CrdtRecord) -> Option<&'a Say> {
        match record {
            CrdtRecord::Say(say) => Some(say),
            CrdtRecord::Unsay(unsay) => self.says.get(unsay.say),
            _ => None,
        }
    }

    /// Whether a record changes something other people made: their characters, what they deleted,
    /// formatted, or added to a list. Formatting always may, because a range names only its ends.
    /// Registers and counters belong to nobody.
    ///
    /// `is_same_person` tells whether another peer is the author as well, on a second device or in an
    /// earlier session ([`crate::People::is_same_person`]).
    pub fn concerns_others(
        &self,
        record: &CrdtRecord,
        is_same_person: impl Fn(PeerId) -> bool,
    ) -> bool {
        let author = record.op_ids().id.peer;
        let is_other = |peer: PeerId| peer != author && !is_same_person(peer);
        match record {
            CrdtRecord::Text { op, .. } => op.concerns_others(is_same_person),
            CrdtRecord::RgaDelete { target_id, .. } => is_other(target_id.peer),
            CrdtRecord::OrSetRemove { removed_tag, .. } => is_other(removed_tag.peer),
            _ => self.statement(record).is_some_and(|say| {
                let about = say.about.iter();
                let mut ids = about.flat_map(|about| about.ops.iter().chain(&about.chars));
                ids.any(|ids| is_other(ids.id.peer))
            }),
        }
    }

    /// Whether a record can make text disappear.
    pub fn hides_text(&self, record: &CrdtRecord) -> bool {
        match record {
            CrdtRecord::Text { op, .. } => op.hides_text(),
            CrdtRecord::Say(say) => say.on,
            // What held before holds again, whatever that was.
            CrdtRecord::Unsay(_) => true,
            _ => false,
        }
    }

    /// Calls `each` with the key of every slot a record touches.
    pub(crate) fn each_key(&self, rec: &CrdtRecord, mut each: impl FnMut(StateKey)) {
        if let Some(key) = record_state_key(rec) {
            each(key);
        }
        for about in self.statement(rec).iter().flat_map(|say| &say.about) {
            each(key_of(about.slot));
        }
    }

    /// Whether a record touches the slot `key`.
    pub(crate) fn touches(&self, rec: &CrdtRecord, key: StateKey) -> bool {
        let mut found = false;
        self.each_key(rec, |k| found |= k == key);
        found
    }

    fn about_of(&self, say: OpId) -> Vec<About> {
        self.says
            .get(say)
            .map_or_else(Vec::new, |say| say.about.clone())
    }

    /// Applies a statement. Returns whether it was new.
    pub(super) fn apply_say(&mut self, record: &CrdtRecord) -> Result<bool, SyncError> {
        let about = match record {
            CrdtRecord::Say(say) => {
                say.validate()?;
                if !self.says.insert(say.clone()) {
                    return Ok(false);
                }
                say.about.clone()
            }
            CrdtRecord::Unsay(unsay) => {
                unsay.validate()?;
                if !self.says.unsay(*unsay) {
                    return Ok(false);
                }
                // The own ones wait for the verdict of the room.
                if unsay.op.peer != self.local_peer {
                    self.says.settle(unsay.say, u64::MAX);
                }
                self.about_of(unsay.say)
            }
            _ => return Ok(false),
        };
        let is_own = record.op_ids().id.peer == self.local_peer;
        self.switch(&about, is_own);
        Ok(true)
    }

    /// Looks up again what is in effect.
    fn switch(&mut self, about: &[About], local: bool) {
        for About { slot, ops, .. } in about {
            let key = key_of(*slot);
            let Some(id) = self.slot_for_key(key) else {
                continue;
            };
            if let SyncSlotData::Text(text) = &mut self.payloads[id.index()].data {
                text.switch(ops, Effects::new(&self.says, *slot), local);
                let returned = text.seq.returned().iter();
                self.returned_text.extend(returned.map(|&span| (key, span)));
            }
            self.mark_slot_dirty(id);
        }
    }

    /// Takes back an own operation the room refused. Only for [`is_retractable`] ones.
    pub(crate) fn retract(&mut self, record: &CrdtRecord) {
        match record {
            CrdtRecord::Text { op, .. } => {
                if let Some(key) = record_state_key(record)
                    && let Some(id) = self.slot_for_key(key)
                {
                    let effects = Effects::new(&self.says, self.slot_name(key));
                    if let SyncSlotData::Text(text) = &mut self.payloads[id.index()].data {
                        text.retract(op, effects);
                    }
                    self.mark_slot_dirty(id);
                }
            }
            CrdtRecord::Say(say) => {
                if self.says.remove(say.op).is_some() {
                    self.switch(&say.about, false);
                }
            }
            CrdtRecord::Unsay(unsay) => {
                self.says.remove_unsay(*unsay);
                self.switch(&self.about_of(unsay.say), false);
            }
            _ => {}
        }
        // Nobody else has to be told: they never saw it.
        self.returned_text.clear();
    }

    /// The room has judged the own record `rec` and everything up to the number `through`.
    pub(crate) fn settle(&mut self, rec: &CrdtRecord, through: u64) {
        if let CrdtRecord::Unsay(unsay) = rec {
            self.says.settle(unsay.say, through);
        }
    }

    /// The statements somebody at `version` does not know. With `texts`, characters they know as
    /// deleted and that are visible now follow with their text.
    pub(super) fn says_since(
        &self,
        version: &VersionVector,
        texts: bool,
        out: &mut Vec<CrdtRecord>,
    ) {
        if self.says.is_empty() {
            return;
        }
        let (said, unsaid) = self.says.since(version);
        if texts {
            let again = unsaid.iter().filter_map(|unsay| self.says.get(unsay.say));
            let mut sent: Vec<(StateKey, IdSpan)> = Vec::new();
            for about in said.iter().copied().chain(again).flat_map(|say| &say.about) {
                let key = key_of(about.slot);
                let Some(text) = self.read_text(key) else {
                    continue;
                };
                for chars in about.ops.iter().flat_map(|&ops| text.deleted_by(ops)) {
                    let known = version.get(chars.id.peer);
                    if chars.id.seq > known || sent.contains(&(key, chars)) {
                        continue;
                    }
                    sent.push((key, chars));
                    let len = (known - chars.id.seq + 1).min(u64::from(chars.len)) as u32;
                    let mut ops = Vec::new();
                    text.visible_text(IdSpan::new(chars.id, len), &mut ops);
                    let (namespace, text_id) = (about.slot.namespace, about.slot.entity);
                    out.extend(ops.into_iter().map(|op| CrdtRecord::Text {
                        namespace,
                        text_id,
                        op,
                    }));
                }
            }
        }
        out.extend(said.into_iter().cloned().map(CrdtRecord::Say));
        out.extend(unsaid.into_iter().map(CrdtRecord::Unsay));
    }

    /// Whether the document lacks something a statement of `author` about `ops` in `slot` needs: an
    /// operation of somebody else. `there` is what comes along. A missing own one has no effect and
    /// harms nobody.
    pub(crate) fn lacks(
        &self,
        author: PeerId,
        slot: Slot,
        ops: IdSpan,
        there: impl Fn(IdSpan) -> Vec<IdSpan>,
    ) -> bool {
        if ops.id.peer == author {
            return false;
        }
        let key = key_of(slot);
        if let Some(text) = self.read_text(key) {
            let missing = text.missing_ops(ops).into_iter();
            return missing.flat_map(&there).next().is_some();
        }
        let list = self.read_rga(key);
        // Ends at the first missing one, so a span of any length costs no more than the list.
        (0..u64::from(ops.len)).any(|n| {
            let op = OpId::new(ops.id.peer, ops.id.seq + n);
            let is_known = list.is_some_and(|list| list.get(op).is_some());
            !is_known && !there(IdSpan::new(op, 1)).is_empty()
        })
    }

    /// Appends the text that is back and that its author, this peer, never sent.
    fn tell_words(&mut self, about: &[About], made: &mut Vec<CrdtRecord>) -> Result<(), SyncError> {
        for About { slot, ops, .. } in about {
            let key = key_of(*slot);
            let text = self.read_text(key);
            let parts = text.map_or_else(Vec::new, |t| t.unknown_to_others(self.local_peer, ops));
            if parts.is_empty() {
                continue;
            }
            let op = OpId::new(self.local_peer, self.next_seq);
            let record = text_record(*slot, TextOp::Fill { op, parts });
            self.apply_local(&record)?;
            made.push(record);
        }
        Ok(())
    }

    fn apply_local(&mut self, record: &CrdtRecord) -> Result<(), SyncError> {
        self.next_seq = record.op_ids().last().seq + 1;
        self.apply_record(record, 0)?;
        Ok(())
    }

    /// Says something. Appends the operations it takes to `made`, the statement first.
    pub(crate) fn say(
        &mut self,
        on: bool,
        mut about: Vec<About>,
        answers: Vec<IdSpan>,
        made: &mut Vec<CrdtRecord>,
    ) -> Result<OpId, SyncError> {
        about.sort_by_key(|about| about.slot);
        let op = OpId::new(self.local_peer, self.next_seq);
        let record = CrdtRecord::Say(Say {
            op,
            on,
            about: about.clone(),
            answers,
        });
        self.apply_local(&record)?;
        made.push(record);
        self.tell_words(&about, made)?;
        Ok(op)
    }

    /// What it takes to bring back the characters `chars` of the text `key`, whoever deleted them.
    pub(crate) fn restoring(&self, key: StateKey, chars: &[IdSpan]) -> Option<About> {
        let (ops, chars) = self.read_text(key)?.hiding(chars)?;
        Some(About {
            slot: self.slot_name(key),
            ops,
            chars,
        })
    }

    /// Undoes or redoes the latest step of `history`. Appends the operations to `made`, also those
    /// made before an error.
    pub(crate) fn shift(
        &mut self,
        history: &mut History,
        redo: bool,
        made: &mut Vec<CrdtRecord>,
    ) -> Result<bool, SyncError> {
        let mut doc = Shifting { doc: self, made };
        if redo {
            history.redo(&mut doc)
        } else {
            history.undo(&mut doc)
        }
    }
}

/// A document while an undo writes to it.
struct Shifting<'a> {
    doc: &'a mut SyncDoc,
    made: &'a mut Vec<CrdtRecord>,
}

impl UndoTarget for Shifting<'_> {
    type Error = SyncError;

    fn peer(&self) -> PeerId {
        self.doc.local_peer
    }

    fn says(&self) -> &Says {
        &self.doc.says
    }

    fn holds(&self, about: &About, on: bool) -> bool {
        let effects = Effects::new(&self.doc.says, about.slot);
        match self.doc.read_text(key_of(about.slot)) {
            Some(text) => text.holds(about, on, effects),
            None => TextSeq::new().holds(about, on, effects),
        }
    }

    fn delete(&mut self, slot: Slot, chars: &[IdSpan]) -> Result<Option<OpId>, SyncError> {
        let made = self.doc.delete_chars(key_of(slot), chars)?;
        let id = made.as_ref().map(|record| record.op_ids().id);
        self.made.extend(made);
        Ok(id)
    }

    fn say(
        &mut self,
        on: bool,
        about: Vec<About>,
        answers: Vec<IdSpan>,
    ) -> Result<OpId, SyncError> {
        self.doc.say(on, about, answers, self.made)
    }

    fn unsay(&mut self, say: OpId, taken: bool) -> Result<OpId, SyncError> {
        let op = OpId::new(self.doc.local_peer, self.doc.next_seq);
        let record = CrdtRecord::Unsay(Unsay { op, say, taken });
        self.doc.apply_local(&record)?;
        self.made.push(record);
        let about = self.doc.about_of(say);
        self.doc.tell_words(&about, self.made)?;
        Ok(op)
    }
}
