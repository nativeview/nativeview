//! One user action: edits of texts and entries in the log, undone together.

use std::collections::HashMap;

use nativeview_crdt::text::{IdSpan, TextUndo};
use nativeview_crdt::{OpIdShift, Undoable};
use nativeview_sync::{CborSync, StateKey, SyncClient, SyncError, TextCommand};

use crate::log::{Aspect, Behind, Change, Entry, Id, SegmentId, text_of_entry};
use crate::steps::hiding;
use crate::structure::{Block, Structure};

/// What reverts one part of a user action.
#[derive(Debug, Clone)]
pub(crate) enum Undo {
    Text(StateKey, TextUndo),
    /// Restores what an entry changed, as long as no later entry has changed it again.
    Entry {
        aspect: Aspect,
        entry: Id,
        restore: Change,
        /// The entry that was in effect before, which `restore` brings back.
        before: Option<Id>,
    },
}

/// Entries written by undo, and the earlier one each of them brings back (`None` = the state before
/// any entry). Steps made before still name the earlier one.
#[derive(Debug, Clone, Default)]
pub(crate) struct StandsFor(HashMap<Id, Option<Id>>);

impl StandsFor {
    fn resolve(&self, entry: Option<Id>) -> Option<Id> {
        let entry = entry?;
        self.0.get(&entry).copied().unwrap_or(Some(entry))
    }
}

impl Undoable for Undo {
    fn try_append(&mut self, next: &Self) -> bool {
        match (self, next) {
            (Self::Text(key, text), Self::Text(next_key, next)) => {
                key == next_key && text.try_append(next)
            }
            _ => false,
        }
    }

    fn forget(&mut self, ids: IdSpan) -> bool {
        match self {
            Self::Text(_, text) => text.forget(ids),
            Self::Entry { entry, .. } => !ids.contains((*entry).into()),
        }
    }

    fn renumber(&mut self, shift: &OpIdShift) {
        match self {
            Self::Text(_, text) => text.renumber(shift),
            Self::Entry { .. } => {}
        }
    }
}

/// The parts of one user action, first to last, with the operations that made them.
pub(crate) type Step = Vec<(Undo, IdSpan)>;

pub(crate) struct Transaction<'a> {
    pub(crate) client: &'a mut SyncClient,
    pub(crate) key: StateKey,
    pub(crate) now_ms: u64,
    /// The blocks as they were when the action began, with the entries made since.
    pub(crate) structure: Structure,
    pub(crate) step: Step,
}

impl<'a> Transaction<'a> {
    pub(crate) fn new(client: &'a mut SyncClient, key: StateKey, now_ms: u64) -> Self {
        let structure = Structure::read(client.doc(), key);
        Self {
            client,
            key,
            now_ms,
            structure,
            step: Step::new(),
        }
    }

    pub(crate) fn text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
    ) -> Result<(), SyncError> {
        if let Some(edit) = self.client.edit_text(key, command, self.now_ms)? {
            let ids = edit.op.op_ids();
            self.step.push((Undo::Text(key, edit.undo), ids));
        }
        Ok(())
    }

    fn write(&mut self, change: Change) -> Result<(Id, Aspect), SyncError> {
        let entry = Entry {
            rank: self.structure.next_rank,
            change: change.clone(),
        };
        let id: Id = self.client.rga_push(self.key, &CborSync(entry))?.into();
        let own = SegmentId {
            text: text_of_entry(self.key, id),
            separator: None,
        };
        let aspect = change.aspect(own);
        self.structure.next_rank += 1;
        if let Change::New { .. } | Change::Put { .. } = change {
            let segment = match &change {
                Change::Put { segment, .. } => *segment,
                _ => own,
            };
            self.structure.slots.insert(segment, id);
        }
        self.structure.latest.insert(aspect, (id, change));
        Ok((id, aspect))
    }

    /// Adds an entry, and to the undo step what restores the state before it.
    pub(crate) fn push(&mut self, change: Change) -> Result<Id, SyncError> {
        let nobody = SegmentId {
            text: 0,
            separator: None,
        };
        let old = change.aspect(nobody);
        let old_entry = self.structure.latest.get(&old).map(|(id, _)| *id);
        let before = match &change {
            Change::New { .. } => None,
            _ => self.before(old),
        };
        let (entry, aspect) = self.write(change)?;
        let restore = match (before, aspect) {
            // Undoing a new block removes it. Text somebody typed into it keeps it.
            (None, Aspect::Hidden(segment)) => Some(Change::Hide {
                segment,
                through: Behind {
                    text: segment.text,
                    char: segment.separator,
                },
            }),
            (before, _) => before,
        };
        if let Some(restore) = restore {
            let undo = Undo::Entry {
                aspect,
                entry,
                restore,
                before: old_entry,
            };
            self.step.push((undo, IdSpan::new(entry.into(), 1)));
        }
        Ok(entry)
    }

    /// Adds an entry that is undone by `restore` instead of by the state before it.
    pub(crate) fn push_undone_by(
        &mut self,
        change: Change,
        restore: Change,
    ) -> Result<(), SyncError> {
        let (entry, aspect) = self.write(change)?;
        let undo = Undo::Entry {
            aspect,
            entry,
            restore,
            before: None,
        };
        self.step.push((undo, IdSpan::new(entry.into(), 1)));
        Ok(())
    }

    /// The entry that would bring back what `aspect` is now. `None` when there is nothing to
    /// return to.
    fn before(&self, aspect: Aspect) -> Option<Change> {
        let latest = self.structure.latest.get(&aspect).map(|(_, change)| change);
        Some(match aspect {
            Aspect::Slot(segment) => Change::Return {
                segment,
                slot: *self.structure.slots.get(&segment)?,
            },
            Aspect::Joined(segment) => match latest {
                Some(join @ Change::Join { .. }) => join.clone(),
                _ => Change::Part { segment },
            },
            Aspect::Hidden(segment) => match latest {
                Some(hide @ Change::Hide { .. }) => hide.clone(),
                _ => Change::Show { segment },
            },
            Aspect::Kind(segment) => Change::Kind {
                segment,
                kind: self.block(segment)?.kind.clone(),
            },
            Aspect::Attribute(segment, name) => Change::Attribute {
                segment,
                name,
                value: match latest {
                    Some(Change::Attribute { value, .. }) => value.clone(),
                    _ => None,
                },
            },
        })
    }

    pub(crate) fn block(&self, id: SegmentId) -> Option<&Block> {
        self.structure.blocks.get(self.structure.block_of(id)?)
    }

    /// Reads the blocks again after edits.
    pub(crate) fn refresh(&mut self) {
        self.structure = Structure::read(self.client.doc(), self.key);
    }

    /// Reverts one part of a step. Returns what reverts that again.
    pub(crate) fn revert(
        &mut self,
        undo: &Undo,
        stands_for: &mut StandsFor,
    ) -> Result<Step, SyncError> {
        match undo {
            Undo::Text(key, undo) => self.text(*key, &TextCommand::Revert(undo))?,
            Undo::Entry {
                aspect,
                entry,
                restore,
                before,
            } => {
                let latest = self.structure.latest.get(aspect).map(|(id, _)| *id);
                if stands_for.resolve(latest) == stands_for.resolve(Some(*entry)) {
                    // Undoing a new block removes all of it, also what a split that was undone
                    // since has left as a part of its own.
                    let mut rest = Vec::new();
                    if let (Change::Hide { segment, .. }, None) = (restore, before) {
                        self.refresh();
                        if let Some(block) = self.block(*segment) {
                            rest = hiding(self.client.doc(), core::slice::from_ref(block));
                            rest.retain(|hide| hide.aspect(*segment) != *aspect);
                        }
                    }
                    let back = self.push(restore.clone())?;
                    for hide in rest {
                        self.push(hide)?;
                    }
                    let before = stands_for.resolve(*before);
                    stands_for.0.insert(back, before);
                    self.refresh();
                }
            }
        }
        Ok(core::mem::take(&mut self.step))
    }
}
