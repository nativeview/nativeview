//! Optimistic overlay queries and atomic `tmp:` -> server ID rewriting for [`super::EntityCache`].

use std::collections::BTreeSet;

use crate::types::MutationId;

use super::types::{apply_field_patch, EntityRow, OptimisticOverlay, OverlayKind, SnapshotStamp};
use super::value::{EntityId, EntityRecord, RecordKey};
use super::EntityCache;

impl EntityCache {
    /// Removes `mutation_id`'s overlay, atomically rewrites `old_record_id` -> `final_id` (when
    /// `old_record_id` is a `tmp:` ID), and commits `candidate_row` inside ONE notification batch
    /// so every affected subscriber receives at most ONE callback for the entire settlement.
    pub fn commit_mutation_batch(
        &mut self,
        mutation_id: MutationId,
        table: &str,
        old_record_id: &EntityId,
        final_id: &EntityId,
        candidate_row: EntityRow,
        stamp: Option<SnapshotStamp>,
    ) -> bool {
        let mut changed = BTreeSet::new();
        self.remove_overlay_inner(mutation_id, &mut changed);
        if old_record_id.is_temp() && final_id != old_record_id {
            self.rewrite_temp_id_inner(table, old_record_id, final_id, &mut changed);
        }
        let accepted = self.commit_server_row_inner(table.to_owned(), candidate_row, stamp, &mut changed);
        self.notify_changed(&changed);
        accepted
    }

    /// Applies a conflict resolution (server row commit + overlay discard or replacement) inside
    /// ONE notification batch so every affected subscriber receives at most ONE callback.
    pub fn apply_conflict_batch(
        &mut self,
        table: &str,
        server_row: EntityRow,
        stamp: Option<SnapshotStamp>,
        discard_overlays: &[MutationId],
        replace_overlay: Option<OptimisticOverlay>,
    ) -> bool {
        let mut changed = BTreeSet::new();
        let accepted =
            self.commit_server_row_inner(table.to_owned(), server_row, stamp, &mut changed);
        for &id in discard_overlays {
            self.remove_overlay_inner(id, &mut changed);
        }
        if let Some(overlay) = replace_overlay {
            self.push_overlay_inner(overlay, &mut changed);
        }
        self.notify_changed(&changed);
        accepted
    }

    /// Returns `true` when `mutation_id` currently owns an overlay in this cache (zero allocs).
    #[inline]
    pub fn has_overlay_id(&self, mutation_id: MutationId) -> bool {
        self.overlay_record_by_id.contains_key(&mutation_id)
    }

    /// Borrows the active optimistic overlay owned by `mutation_id`, if present (zero allocs).
    #[inline]
    pub fn overlay_for_id(&self, mutation_id: MutationId) -> Option<&OptimisticOverlay> {
        let key = self.overlay_record_by_id.get(&mutation_id)?;
        self.overlays_by_record
            .get(key)?
            .iter()
            .find(|o| o.mutation_id == mutation_id)
    }

    /// Finds an active overlay on `(table, record_id)` matching durable `owner_tag != 0` and
    /// `kind`, enabling idempotent reattachment across repeated `adopt()` calls even after a prior
    /// foreign-collision remap.
    pub fn find_overlay_by_owner_tag(
        &self,
        owner_tag: u64,
        table: &str,
        record_id: &EntityId,
        kind: &OverlayKind,
    ) -> Option<MutationId> {
        if owner_tag == 0 {
            return None;
        }
        let key = RecordKey::new(table.to_owned(), record_id.clone());
        self.overlays_by_record.get(&key)?.iter().find_map(|o| {
            (o.owner_tag == owner_tag && o.kind == *kind).then_some(o.mutation_id)
        })
    }

    /// Pushes a non-mutating optimistic overlay onto the per-record stack and notifies subscribers.
    pub fn push_overlay(&mut self, overlay: OptimisticOverlay) {
        let mut changed = BTreeSet::new();
        self.push_overlay_inner(overlay, &mut changed);
        self.notify_changed(&changed);
    }

    pub(super) fn push_overlay_inner(
        &mut self,
        overlay: OptimisticOverlay,
        changed: &mut BTreeSet<RecordKey>,
    ) {
        let key = RecordKey::new(overlay.table.clone(), overlay.id.clone());
        if let Some(old_key) = self.overlay_record_by_id.get(&overlay.mutation_id).cloned()
            && old_key != key
        {
            self.remove_overlay_inner(overlay.mutation_id, changed);
        }
        let list = self.overlays_by_record.entry(key.clone()).or_default();
        if let Some(existing) = list.iter_mut().find(|o| o.mutation_id == overlay.mutation_id) {
            *existing = overlay;
        } else {
            self.overlay_record_by_id
                .insert(overlay.mutation_id, key.clone());
            list.push(overlay);
        }
        changed.insert(key);
    }

    /// Removes the optimistic overlay for `mutation_id` in O(log N) and notifies subscribers.
    pub fn remove_overlay(&mut self, mutation_id: MutationId) -> bool {
        let mut changed = BTreeSet::new();
        let removed = self.remove_overlay_inner(mutation_id, &mut changed);
        self.notify_changed(&changed);
        removed
    }

    pub(super) fn remove_overlay_inner(
        &mut self,
        mutation_id: MutationId,
        changed: &mut BTreeSet<RecordKey>,
    ) -> bool {
        let Some(key) = self.overlay_record_by_id.remove(&mutation_id) else {
            return false;
        };
        if let Some(list) = self.overlays_by_record.get_mut(&key) {
            list.retain(|o| o.mutation_id != mutation_id);
            if list.is_empty() {
                self.overlays_by_record.remove(&key);
            }
        }
        changed.insert(key);
        true
    }

    /// Clears all optimistic overlays while leaving server-committed tables completely intact.
    pub fn clear_overlays(&mut self) {
        let changed: BTreeSet<RecordKey> = self.overlays_by_record.keys().cloned().collect();
        self.overlays_by_record.clear();
        self.overlay_record_by_id.clear();
        self.notify_changed(&changed);
    }

    /// Atomically rewrites `tmp_id` -> `server_id` across server tables, foreign-key refs,
    /// deletion watermarks, stable subscription handles, and indexed overlays, notifying each
    /// affected subscriber once.
    pub fn rewrite_temp_id(&mut self, table: &str, tmp_id: &EntityId, server_id: &EntityId) {
        let mut changed = BTreeSet::new();
        self.rewrite_temp_id_inner(table, tmp_id, server_id, &mut changed);
        self.notify_changed(&changed);
    }

    pub(super) fn rewrite_temp_id_inner(
        &mut self,
        table: &str,
        tmp_id: &EntityId,
        server_id: &EntityId,
        changed: &mut BTreeSet<RecordKey>,
    ) {
        if tmp_id == server_id {
            return;
        }
        let old_key = RecordKey::new(table.to_owned(), tmp_id.clone());
        let new_key = RecordKey::new(table.to_owned(), server_id.clone());
        if changed.remove(&old_key) {
            changed.insert(new_key.clone());
        }

        if let Some(tbl) = self.server_tables.get_mut(table)
            && let Some(mut row) = tbl.remove(tmp_id)
        {
            row.id = server_id.clone();
            tbl.insert(server_id.clone(), row);
            changed.insert(new_key.clone());
        }
        for (tbl_name, tbl) in &mut self.server_tables {
            for (row_id, row) in tbl.iter_mut() {
                let mut touched = false;
                for val in row.fields.values_mut() {
                    if val.rewrite_temp_id(tmp_id, server_id) {
                        touched = true;
                    }
                }
                if touched {
                    changed.insert(RecordKey::new(tbl_name.clone(), row_id.clone()));
                }
            }
        }
        if let Some(del_seq) = self.deletion_watermarks.remove(&old_key) {
            self.deletion_watermarks
                .entry(new_key.clone())
                .and_modify(|w| *w = (*w).max(del_seq))
                .or_insert(del_seq);
        }
        if let Some(moved_subs) = self.subs_by_record.remove(&old_key) {
            for &sub_id in &moved_subs {
                if let Some(entry) = self.subs_by_id.get_mut(&sub_id) {
                    entry.key = new_key.clone();
                }
            }
            self.subs_by_record
                .entry(new_key.clone())
                .or_default()
                .extend(moved_subs);
            changed.insert(new_key.clone());
        }
        if let Some(mut moved) = self.overlays_by_record.remove(&old_key) {
            for overlay in &mut moved {
                overlay.id = server_id.clone();
                self.overlay_record_by_id
                    .insert(overlay.mutation_id, new_key.clone());
            }
            self.overlays_by_record
                .entry(new_key.clone())
                .or_default()
                .extend(moved);
            changed.insert(new_key);
        }
        for (rec_key, list) in &mut self.overlays_by_record {
            let mut touched = false;
            for overlay in list {
                match &mut overlay.kind {
                    OverlayKind::Insert(fields) => {
                        for val in fields.values_mut() {
                            if val.rewrite_temp_id(tmp_id, server_id) {
                                touched = true;
                            }
                        }
                    }
                    OverlayKind::Patch(patch) => {
                        for op in patch.values_mut() {
                            if op.rewrite_temp_id(tmp_id, server_id) {
                                touched = true;
                            }
                        }
                    }
                    OverlayKind::Delete => {}
                }
            }
            if touched {
                changed.insert(rec_key.clone());
            }
        }
    }

    /// Computes the effective visible row for `(table, id)` by folding indexed overlays in FIFO order.
    pub fn effective_row(&self, table: &str, id: &EntityId) -> Option<EntityRow> {
        let mut current: Option<EntityRow> = self
            .server_tables
            .get(table)
            .and_then(|tbl| tbl.get(id))
            .cloned();

        let key = RecordKey::new(table.to_owned(), id.clone());
        if let Some(list) = self.overlays_by_record.get(&key) {
            for overlay in list {
                match &overlay.kind {
                    OverlayKind::Insert(fields) => {
                        let version = current.as_ref().map_or(0, |r| r.version);
                        current = Some(EntityRow::new(id.clone(), fields.clone(), version));
                    }
                    OverlayKind::Patch(patch) => {
                        if let Some(ref mut row) = current
                            && !row.deleted
                        {
                            apply_field_patch(&mut row.fields, patch);
                        }
                    }
                    OverlayKind::Delete => {
                        let version = current.as_ref().map_or(0, |r| r.version);
                        current = Some(EntityRow::tombstone(id.clone(), version));
                    }
                }
            }
        }

        current.filter(|r| !r.deleted)
    }

    /// Returns all live effective rows in `table` in deterministic [`EntityId`] order.
    pub fn effective_table(&self, table: &str) -> Vec<EntityRow> {
        let mut ids: BTreeSet<EntityId> = BTreeSet::new();
        if let Some(tbl) = self.server_tables.get(table) {
            for id in tbl.keys() {
                ids.insert(id.clone());
            }
        }
        for key in self.overlays_by_record.keys() {
            if key.table == table {
                ids.insert(key.id.clone());
            }
        }
        ids.into_iter()
            .filter_map(|id| self.effective_row(table, &id))
            .collect()
    }

    /// Reads an effective row decoded into a typed [`EntityRecord`].
    pub fn effective_record<R: EntityRecord>(&self, id: &EntityId) -> Option<R> {
        let row = self.effective_row(R::TABLE, id)?;
        R::from_fields(&row.id, &row.fields)
    }

    /// Returns `true` when `key` has one or more active optimistic overlays (zero allocations).
    pub fn has_pending_overlay(&self, key: &RecordKey) -> bool {
        self.overlays_by_record.contains_key(key)
    }
}
