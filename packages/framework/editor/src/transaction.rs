//! One user action: edits of texts and entries in the log, undone together.

use nativeview_crdt::says::About;
use nativeview_crdt::text::IdSpan;
use nativeview_sync::{CborSync, StateKey, Step, SyncClient, SyncError, TextCommand};

use crate::log::{Change, Entry, Id, Ids, SegmentId, text_of_entry};
use crate::structure::Structure;

pub(crate) struct Transaction<'a> {
    pub(crate) client: &'a mut SyncClient,
    pub(crate) key: StateKey,
    pub(crate) now_ms: u64,
    /// The blocks as they were when the action began or at the last [`Self::refresh`], with the
    /// slots made since.
    pub(crate) structure: Structure,
    pub(crate) step: Step,
}

impl<'a> Transaction<'a> {
    pub(crate) fn new(
        client: &'a mut SyncClient,
        key: StateKey,
        now_ms: u64,
        structure: Structure,
    ) -> Self {
        Self {
            client,
            key,
            now_ms,
            structure,
            step: Step::default(),
        }
    }

    /// Edits a text. Returns the operations.
    pub(crate) fn text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
    ) -> Result<IdSpan, SyncError> {
        let record = self.client.edit_text(key, command, self.now_ms)?;
        self.step.add(&record);
        Ok(record.op_ids())
    }

    /// Deletes characters by id, also those somebody else has deleted. Returns the operation.
    pub(crate) fn delete(&mut self, text: u64, chars: &[IdSpan]) -> Result<Option<Ids>, SyncError> {
        let record = self.client.delete_text(StateKey(text), chars)?;
        Ok(record.map(|record| {
            self.step.add(&record);
            record.op_ids().into()
        }))
    }

    /// Adds a normal (non-proposed) log entry.
    pub(crate) fn push(&mut self, change: Change) -> Result<Id, SyncError> {
        let slot_of = match &change {
            Change::New { .. } => Some(None),
            Change::Put { segment, .. } => Some(Some(*segment)),
            _ => None,
        };
        let id = self.append(change, None)?;
        if let Some(segment) = slot_of {
            let own = || SegmentId::start(text_of_entry(self.key, id));
            if segment.is_none() {
                self.client
                    .watch_block_text(id.into(), StateKey(text_of_entry(self.key, id)));
            }
            self.structure.slots.insert(segment.unwrap_or_else(own), id);
        }
        Ok(id)
    }

    /// Adds an entry belonging to a proposed suggestion unit (`group` links parts of one suggestion).
    pub(crate) fn push_grouped(
        &mut self,
        change: Change,
        group: Option<Id>,
    ) -> Result<Id, SyncError> {
        self.append(change, group)
    }

    fn append(&mut self, change: Change, group: Option<Id>) -> Result<Id, SyncError> {
        let entry = CborSync(Entry { change, group });
        let id = self.client.rga_push(self.key, &entry)?;
        let slot = self.client.doc().slot_name(self.key);
        self.step.add_entries(slot, IdSpan::new(id, 1));
        Ok(id.into())
    }

    /// Emits a `Say` statement answering all currently known statements about `about`.
    pub(crate) fn say(&mut self, on: bool, about: Vec<About>) -> Result<(), SyncError> {
        if about.is_empty() {
            return Ok(());
        }
        let said = self.client.say(on, about, self.now_ms)?;
        self.step.add(&said);
        Ok(())
    }

    /// Emits a `Say` statement answering only statements by `self.client.peer_id()`.
    pub(crate) fn say_own(&mut self, on: bool, about: Vec<About>) -> Result<(), SyncError> {
        if about.is_empty() {
            return Ok(());
        }
        let own = Some(self.client.peer_id());
        let answers = self.client.doc().says().counting(&about, own);
        let said = self.client.say_answering(on, about, answers, self.now_ms)?;
        self.step.add(&said);
        Ok(())
    }

    /// Reads the blocks again after edits (incrementally when possible).
    pub(crate) fn refresh(&mut self) {
        self.structure.update(self.client.doc(), self.key);
    }
}
