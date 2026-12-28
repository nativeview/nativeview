//! Discard cascading and atomic `tmp:` ID rewriting in the queue and the undo history of
//! [`super::MutationQueue`].

use std::collections::BTreeSet;

use crate::entity::{EntityCache, EntityId, RecordKey};
use crate::types::MutationId;

use super::types::MutationKind;
use super::MutationQueue;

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

        let dropped: BTreeSet<MutationId> = discarded.iter().copied().collect();
        for steps in [&mut self.undo_stack, &mut self.redo_stack] {
            steps.retain_mut(|step| {
                step.retain(|entry| !dropped.contains(&entry.source_mutation_id));
                !step.is_empty()
            });
        }
        discarded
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
