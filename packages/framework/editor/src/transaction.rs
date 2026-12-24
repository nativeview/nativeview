//! One user action: edits of texts and entries in the log, undone together.

use std::collections::HashMap;

use nativeview_crdt::text::{IdSpan, TextUndo};
use nativeview_crdt::{OpIdShift, Undoable};
use nativeview_sync::{CborSync, StateKey, SyncClient, SyncError, TextCommand};

use crate::log::{Aspect, Behind, Change, Entry, Id, Ids, SegmentId, Suggested, text_of_entry};
use crate::steps::hiding;
use crate::structure::{Block, Structure};

/// What reverts one part of a user action.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant, reason = "a handful per user action")]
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
    /// Withdraws entries that put a replacement into effect.
    Withdraw {
        replacement: Id,
        voices: Vec<Id>,
    },
    /// Puts a replacement into effect again, with the deletes on its passage that were known.
    Accept {
        replacement: Id,
        voices: Vec<Id>,
        known: Vec<Ids>,
        beside: bool,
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
            // The history knows the entry that made them.
            Self::Withdraw { .. } | Self::Accept { .. } => true,
        }
    }

    fn renumber(&mut self, shift: &OpIdShift) {
        if let Self::Text(_, text) = self {
            text.renumber(shift);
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
    /// Operations on texts made in this transaction.
    made: Vec<IdSpan>,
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
            made: Vec::new(),
        }
    }

    pub(crate) fn text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
    ) -> Result<(), SyncError> {
        if let Some(edit) = self.client.edit_text(key, command, self.now_ms)? {
            let ids = edit.op.op_ids();
            self.made.push(ids);
            self.step.push((Undo::Text(key, edit.undo), ids));
        }
        Ok(())
    }

    /// Writes an entry that has no effect until somebody accepts it. Undo declines it.
    pub(crate) fn suggest(&mut self, change: Change, as_part: Suggested) -> Result<Id, SyncError> {
        let entry = self.append_as(change, Some(as_part))?;
        let aspect = Aspect::Declined(entry);
        let waits = Change::Reopen { entry };
        self.structure.latest.insert(aspect, (entry, waits));
        let undo = Undo::Entry {
            aspect,
            entry,
            restore: Change::Decline { entry },
            before: None,
        };
        self.step.push((undo, IdSpan::new(entry.into(), 1)));
        Ok(entry)
    }

    fn append(&mut self, change: Change) -> Result<Id, SyncError> {
        self.append_as(change, None)
    }

    fn append_as(&mut self, change: Change, suggested: Option<Suggested>) -> Result<Id, SyncError> {
        let entry = Entry {
            rank: self.structure.next_rank,
            change,
            suggested,
        };
        self.structure.next_rank += 1;
        Ok(self.client.rga_push(self.key, &CborSync(entry))?.into())
    }

    /// Replaces a passage, or puts a replacement into effect again. Returns the entry.
    pub(crate) fn replace(
        &mut self,
        change: Change,
        replacement: Option<Id>,
    ) -> Result<Id, SyncError> {
        let voice = self.append(change)?;
        let undo = Undo::Withdraw {
            replacement: replacement.unwrap_or(voice),
            voices: vec![voice],
        };
        self.step.push((undo, IdSpan::new(voice.into(), 1)));
        Ok(voice)
    }

    /// Withdraws everything that puts `replacement` into effect.
    pub(crate) fn withdraw(&mut self, replacement: Id, voices: Vec<Id>) -> Result<(), SyncError> {
        let own = self.structure.replacements.iter();
        let own = own.filter(|r| r.id == replacement);
        let beside = own.clone().any(|r| r.is_beside);
        let known = own.flat_map(|r| &r.voices);
        let known = known.filter(|(voice, _)| voices.contains(voice));
        let known = known.flat_map(|(_, ops)| ops.iter().map(|&op| op.into()));
        let known = known.collect();
        let by = self.append(Change::Withdraw {
            voices: voices.clone(),
            withdrawn: true,
        })?;
        let undo = Undo::Accept {
            replacement,
            voices,
            known,
            beside,
        };
        self.step.push((undo, IdSpan::new(by.into(), 1)));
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

    /// Puts `replacement` into effect, knowing `deletes`.
    pub(crate) fn accept(
        &mut self,
        replacement: Id,
        deletes: Vec<Ids>,
        beside: bool,
    ) -> Result<(), SyncError> {
        let change = Change::Accept {
            entry: replacement,
            deletes,
            beside,
        };
        self.replace(change, Some(replacement))?;
        Ok(())
    }

    /// Takes back that this person withdrew `voices`.
    fn revive(
        &mut self,
        replacement: Id,
        voices: &[Id],
        mut known: Vec<Ids>,
        beside: bool,
    ) -> Result<(), SyncError> {
        let own = self.append(Change::Withdraw {
            voices: voices.to_vec(),
            withdrawn: false,
        })?;
        let undo = Undo::Withdraw {
            replacement,
            voices: voices.to_vec(),
        };
        self.step.push((undo, IdSpan::new(own.into(), 1)));
        // Text that somebody else keeps alive had to be deleted anew, and an entry somebody else
        // has withdrawn as well does not come back by itself.
        let made = self.deletes_on_passage(replacement);
        let made: Vec<Ids> = made
            .into_iter()
            .filter(|ops| self.made.contains(&(*ops).into()) && !known.contains(ops))
            .collect();
        self.refresh();
        if !made.is_empty() || !self.structure.is_in_effect(replacement) {
            known.extend(made);
            self.accept(replacement, known, beside)?;
        }
        Ok(())
    }

    fn write(&mut self, change: Change) -> Result<(Id, Option<Aspect>), SyncError> {
        let id = self.append(change.clone())?;
        let own = SegmentId::start(text_of_entry(self.key, id));
        let aspect = change.aspect(own);
        if let Change::New { .. } | Change::Put { .. } = change {
            let segment = match &change {
                Change::Put { segment, .. } => *segment,
                _ => own,
            };
            self.structure.slots.insert(segment, id);
        }
        if let Some(aspect) = aspect {
            self.structure.latest.insert(aspect, (id, change));
        }
        Ok((id, aspect))
    }

    /// Adds an entry, and to the undo step what restores the state before it.
    pub(crate) fn push(&mut self, change: Change) -> Result<Id, SyncError> {
        let old = change.aspect(SegmentId::start(0));
        let old_entry = old.and_then(|old| self.structure.latest.get(&old).map(|(id, _)| *id));
        let before = match &change {
            Change::New { .. } => None,
            _ => old.and_then(|old| self.before(old)),
        };
        let (entry, aspect) = self.write(change)?;
        let Some(aspect) = aspect else {
            return Ok(entry);
        };
        let restore = match (before, aspect) {
            // Undoing a new block removes it. Text somebody typed into it keeps it.
            (None, Aspect::Hidden(segment)) => Some(Change::Hide {
                segment,
                through: Behind {
                    segment,
                    char: None,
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
        let (entry, Some(aspect)) = self.write(change)? else {
            return Ok(());
        };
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
                // Around a replaced passage, a segment continues the one before it by itself.
                None if segment.cut != 0 => Change::Join {
                    segment,
                    onto: None,
                },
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
            Aspect::Declined(entry) => match latest {
                Some(decline @ Change::Decline { .. }) => decline.clone(),
                _ => Change::Reopen { entry },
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
            Undo::Withdraw {
                replacement,
                voices,
            } => self.withdraw(*replacement, voices.clone())?,
            Undo::Accept {
                replacement,
                voices,
                known,
                beside,
            } => self.revive(*replacement, voices, known.clone(), *beside)?,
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
                            rest.retain(|hide| hide.aspect(*segment) != Some(*aspect));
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
