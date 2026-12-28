//! One user action: edits of texts and entries in the log, undone together.

use nativeview_crdt::says::About;
use nativeview_crdt::text::IdSpan;
use nativeview_sync::{CborSync, StateKey, Step, SyncClient, SyncError, TextCommand};

use crate::log::{Change, Entry, Id, Ids, SegmentId, Suggested, text_of_entry};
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

    /// Adds an entry.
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

    /// Adds an entry that has no effect until somebody accepts it. Undo declines it.
    pub(crate) fn suggest(&mut self, change: Change, as_part: Suggested) -> Result<Id, SyncError> {
        self.append(change, Some(as_part))
    }

    fn append(&mut self, change: Change, suggested: Option<Suggested>) -> Result<Id, SyncError> {
        let entry = CborSync(Entry { change, suggested });
        let id = self.client.rga_push(self.key, &entry)?;
        let slot = self.client.doc().slot_name(self.key);
        self.step.add_entries(slot, IdSpan::new(id, 1));
        Ok(id.into())
    }

    /// Says that entries of the log are not in effect.
    pub(crate) fn turn_off(&mut self, entries: &[Id]) -> Result<(), SyncError> {
        self.turn_off_with(entries, Vec::new())
    }

    /// Says that entries of the log and operations of texts are not in effect, as one statement.
    pub(crate) fn turn_off_with(
        &mut self,
        entries: &[Id],
        mut about: Vec<About>,
    ) -> Result<(), SyncError> {
        about.push(About {
            slot: self.client.doc().slot_name(self.key),
            ops: entries
                .iter()
                .map(|&id| IdSpan::new(id.into(), 1))
                .collect(),
            chars: Vec::new(),
        });
        let said = self.client.say(false, about, self.now_ms)?;
        self.step.add(&said);
        Ok(())
    }

    /// Every delete there is now on the passage of `replacement`.
    pub(crate) fn deletes_on_passage(&self, replacement: Id) -> Vec<Ids> {
        let mut deletes: Vec<Ids> = Vec::new();
        let own = self.structure.replacements.iter();
        for stretch in own
            .filter(|r| r.id == replacement)
            .flat_map(|r| &r.stretches)
        {
            if let Some(text) = self.client.doc().read_text(StateKey(stretch.text)) {
                let on = text.deletes_on(&stretch.chars());
                deletes.extend(on.into_iter().map(|d| Ids::from(d.ops)));
            }
        }
        deletes.dedup();
        deletes
    }

    /// Reads the blocks again after edits (incrementally when possible).
    pub(crate) fn refresh(&mut self) {
        self.structure.update(self.client.doc(), self.key);
    }
}
