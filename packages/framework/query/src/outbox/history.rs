//! Discard cascading, bounded mutation-backed Undo/Redo, and atomic `tmp:` ID rewriting for
//! [`super::MutationQueue`].

use std::collections::BTreeSet;

use crate::entity::{EntityCache, EntityId, RecordKey};
use crate::types::MutationId;

use super::types::{MutationKind, OutboxError};
use super::{alloc_unique_mutation_id, MutationQueue};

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
        self.undo_stack
            .retain(|e| !dropped.contains(&e.source_mutation_id));
        self.redo_stack
            .retain(|e| !dropped.contains(&e.source_mutation_id));
        discarded
    }

    /// Undoes the most recent user mutation enforcing `max_queue_len` and exact durable bounds.
    ///
    /// Allocates and reserves the collision-free [`MutationId`] BEFORE popping `undo_stack` so the
    /// popped entry's ID can never be reused and [`OutboxError::IdSpaceExhausted`] leaves history
    /// untouched.
    pub fn try_undo(
        &mut self,
        cache: &mut EntityCache,
        now_ms: u64,
    ) -> Result<Option<MutationId>, OutboxError> {
        let Some(entry) = self.undo_stack.last() else {
            return Ok(None);
        };
        self.validate_prospective_enqueue(
            cache,
            &entry.table,
            &entry.record_id,
            &entry.inverse,
            None,
        )?;
        let used_ids = self.collect_used_mutation_ids();
        let id = alloc_unique_mutation_id(self.client_id, cache, &used_ids)?;
        let Some(entry) = self.undo_stack.pop() else {
            return Ok(None);
        };
        let id = self.enqueue_internal_with_id(
            cache,
            id,
            entry.table.clone(),
            entry.record_id.clone(),
            entry.inverse.clone(),
            now_ms,
        );
        self.redo_stack.push(entry);
        Ok(Some(id))
    }

    /// Redoes the most recently undone mutation enforcing `max_queue_len` and exact durable bounds.
    ///
    /// Allocates and reserves the collision-free [`MutationId`] BEFORE popping `redo_stack`.
    pub fn try_redo(
        &mut self,
        cache: &mut EntityCache,
        now_ms: u64,
    ) -> Result<Option<MutationId>, OutboxError> {
        let Some(entry) = self.redo_stack.last() else {
            return Ok(None);
        };
        self.validate_prospective_enqueue(
            cache,
            &entry.table,
            &entry.record_id,
            &entry.forward,
            None,
        )?;
        let used_ids = self.collect_used_mutation_ids();
        let id = alloc_unique_mutation_id(self.client_id, cache, &used_ids)?;
        let Some(entry) = self.redo_stack.pop() else {
            return Ok(None);
        };
        let id = self.enqueue_internal_with_id(
            cache,
            id,
            entry.table.clone(),
            entry.record_id.clone(),
            entry.forward.clone(),
            now_ms,
        );
        self.undo_stack.push(entry);
        Ok(Some(id))
    }

    /// Returns the record keys that currently have queued mutations.
    pub fn touched_records(&self) -> Vec<RecordKey> {
        let mut keys = BTreeSet::new();
        for m in &self.queue {
            keys.insert(RecordKey::new(m.table.clone(), m.record_id.clone()));
        }
        keys.into_iter().collect()
    }

    pub(super) fn rewrite_temp_id_in_queue_only(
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
        for entry in self.undo_stack.iter_mut().chain(self.redo_stack.iter_mut()) {
            if entry.table == table && entry.record_id == *tmp_id {
                entry.record_id = server_id.clone();
            }
            entry.forward.rewrite_temp_id(tmp_id, server_id);
            entry.inverse.rewrite_temp_id(tmp_id, server_id);
        }
    }
}
