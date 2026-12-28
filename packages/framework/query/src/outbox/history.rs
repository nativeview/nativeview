//! Discard cascading and atomic `tmp:` ID rewriting in the queue and the undo history of
//! [`super::MutationQueue`].

use std::collections::BTreeSet;

use crate::entity::{EntityCache, EntityId, RecordKey};
use crate::types::MutationId;

use super::types::{hand_down, MutationKind, UndoEntry, UndoStep};
use super::MutationQueue;

/// Takes the changes out of `steps` whose last undo or redo is among `dropped`, those of one step together.
fn take_failed(steps: &mut Vec<UndoStep>, dropped: &BTreeSet<MutationId>) -> Vec<UndoStep> {
    let mut failed = Vec::new();
    steps.retain_mut(|step| {
        let part = step.extract_if(.., |entry| dropped.contains(&entry.last_mutation_id));
        let part: UndoStep =
            part.map(|entry| UndoEntry { last_mutation_id: entry.source_mutation_id, ..entry }).collect();
        if !part.is_empty() {
            failed.push(part);
        }
        !step.is_empty()
    });
    failed
}

impl MutationQueue {
    /// Discards `id`, rolls back its overlay, cascades to `tmp:` dependents, and prunes undo state.
    pub fn discard(&mut self, cache: &mut EntityCache, id: MutationId) -> Vec<MutationId> {
        let discarded = self.discard_queue_only(id);
        for dropped_id in &discarded {
            cache.remove_overlay(*dropped_id);
        }
        discarded
    }

    pub(super) fn discard_queue_only(&mut self, id: MutationId) -> Vec<MutationId> {
        let Some(pos) = self.queue.iter().position(|m| m.id == id) else {
            return Vec::new();
        };
        let removed = self.queue.remove(pos);
        let mut discarded = vec![removed.id];

        if matches!(removed.kind, MutationKind::Insert { .. }) && removed.record_id.is_temp() {
            let mut dead_tmps: BTreeSet<EntityId> = BTreeSet::new();
            dead_tmps.insert(removed.record_id);
            loop {
                let mut newly_dead = Vec::new();
                let mut refs = BTreeSet::new();
                for m in &self.queue {
                    refs.clear();
                    m.kind.collect_temp_refs(&mut refs);
                    if dead_tmps.contains(&m.record_id)
                        || refs.iter().any(|r| dead_tmps.contains(r))
                    {
                        newly_dead.push(m.id);
                    }
                }
                if newly_dead.is_empty() {
                    break;
                }
                for dep_id in newly_dead {
                    if let Some(p) = self.queue.iter().position(|m| m.id == dep_id) {
                        let dep = self.queue.remove(p);
                        discarded.push(dep.id);
                        if matches!(dep.kind, MutationKind::Insert { .. })
                            && dep.record_id.is_temp()
                        {
                            dead_tmps.insert(dep.record_id);
                        }
                    }
                }
            }
        }

        self.forget(&discarded.iter().copied().collect());
        discarded
    }

    /// Makes the history right again after mutations are gone that never got to the server.
    fn forget(&mut self, dropped: &BTreeSet<MutationId>) {
        let mut gone_too = dropped.clone();
        for id in dropped {
            // From the first change to the last, whether it is undone or not.
            let mut timeline = self.undo_stack.iter_mut().chain(self.redo_stack.iter_mut().rev()).flatten();
            if let Some(gone) = timeline.find(|entry| entry.source_mutation_id == *id) {
                gone_too.extend(hand_down(gone, timeline));
            }
        }
        for steps in [&mut self.undo_stack, &mut self.redo_stack] {
            steps.retain_mut(|step| {
                step.retain(|entry| !gone_too.contains(&entry.source_mutation_id));
                !step.is_empty()
            });
        }
        // What was undone in vain is still done, and the other way round.
        let undone = take_failed(&mut self.redo_stack, dropped);
        let redone = take_failed(&mut self.undo_stack, dropped);
        self.undo_stack.extend(undone.into_iter().rev());
        self.redo_stack.extend(redone.into_iter().rev());
    }

    /// Returns the record keys that currently have queued mutations.
    pub fn touched_records(&self) -> Vec<RecordKey> {
        let mut keys = BTreeSet::new();
        for m in &self.queue {
            keys.insert(RecordKey::new(m.table.clone(), m.record_id.clone()));
        }
        keys.into_iter().collect()
    }

    pub(crate) fn rewrite_temp_id_in_queue_only(
        &mut self,
        table: &str,
        tmp_id: &EntityId,
        server_id: &EntityId,
    ) {
        self.id_rewrites.insert(tmp_id.clone(), server_id.clone());
        self.saved_size = None;
        for m in &mut self.queue {
            if m.table == table && m.record_id == *tmp_id {
                m.record_id = server_id.clone();
            }
            m.kind.rewrite_temp_id(tmp_id, server_id);
            if let Some(ref mut base) = m.base_fields {
                for v in base.values_mut() {
                    v.rewrite_temp_id(tmp_id, server_id);
                }
            }
        }
        for entry in self.history_mut() {
            if entry.table == table && entry.record_id == *tmp_id {
                entry.record_id = server_id.clone();
            }
            entry.forward.rewrite_temp_id(tmp_id, server_id);
            entry.inverse.rewrite_temp_id(tmp_id, server_id);
        }
    }
}
