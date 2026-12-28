//! Optimistic overlay management, atomic `tmp:` -> server ID rewriting, and effective row/table
//! queries on unified per-table [`super::table::TableState`] storage for [`super::EntityCache`].

use std::collections::BTreeSet;

use crate::types::MutationId;

use super::payload::{StoredOverlay, TypedOverlayKind};
use super::table::{upsert_recompute_job, EntityRecomputeJob, TempIdPromotion};
use super::types::{EntityRow, OptimisticOverlay, OverlayKind, SnapshotStamp};
use super::value::{EntityId, EntityRecord, RecordKey};
use super::{alloc_next_server_rev, EntityCache, OverlayTargets};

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
        let mut jobs = Vec::new();
        self.remove_overlay_inner(mutation_id, &mut changed, &mut jobs);
        if old_record_id.is_temp() && final_id != old_record_id {
            self.rewrite_temp_id_inner(table, old_record_id, final_id, &mut changed, &mut jobs);
        }
        let accepted = self.commit_server_row_inner(
            table.to_owned(),
            candidate_row,
            stamp,
            &mut changed,
            &mut jobs,
        );
        self.apply_recompute_jobs_inline(jobs);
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
        let mut jobs = Vec::new();
        let accepted = self.commit_server_row_inner(
            table.to_owned(),
            server_row,
            stamp,
            &mut changed,
            &mut jobs,
        );
        for &id in discard_overlays {
            self.remove_overlay_inner(id, &mut changed, &mut jobs);
        }
        if let Some(overlay) = replace_overlay {
            self.push_overlay_inner(overlay, &mut changed, &mut jobs);
        }
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
        accepted
    }

    /// Returns `true` when `mutation_id` currently owns an overlay in this cache (zero allocs).
    #[inline]
    pub fn has_overlay_id(&self, mutation_id: MutationId) -> bool {
        self.overlay_index.contains_key(&mutation_id)
    }

    /// Borrows the active field-level optimistic overlay owned by `mutation_id`, if present
    /// (zero allocs).
    #[inline]
    pub fn overlay_for_id(&self, mutation_id: MutationId) -> Option<&OptimisticOverlay> {
        let target = self.overlay_index.get(&mutation_id)?;
        let key = match target {
            OverlayTargets::One(k) => k,
            OverlayTargets::Many(list) => list.first()?,
        };
        self.tables
            .get(&key.table)?
            .records
            .get(&key.id)?
            .overlays
            .iter()
            .find_map(|o| {
                (o.mutation_id() == mutation_id)
                    .then(|| o.as_field())
                    .flatten()
            })
    }

    /// Finds an active field-level overlay on `(table, record_id)` matching durable
    /// `owner_tag != 0` and `kind`, enabling idempotent reattachment across repeated `adopt()`
    /// calls even after a prior foreign-collision remap.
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
        self.tables
            .get(table)?
            .records
            .get(record_id)?
            .overlays
            .iter()
            .find_map(|o| {
                let f = o.as_field()?;
                (f.owner_tag == owner_tag && f.kind == *kind).then_some(f.mutation_id)
            })
    }

    /// Pushes a non-mutating optimistic overlay onto the per-record stack and notifies subscribers.
    pub fn push_overlay(&mut self, overlay: OptimisticOverlay) {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        self.push_overlay_inner(overlay, &mut changed, &mut jobs);
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
    }

    pub(super) fn push_overlay_inner(
        &mut self,
        overlay: OptimisticOverlay,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) {
        let key = RecordKey::new(overlay.table.clone(), overlay.id.clone());
        let mutation_id = overlay.mutation_id;
        if let Some(OverlayTargets::One(old_key)) = self.overlay_index.get(&mutation_id)
            && *old_key != key
        {
            self.remove_overlay_inner(mutation_id, changed, jobs);
        }
        let (replaced_ov, prep) = {
            let tbl = self.tables.entry(key.table.clone()).or_default();
            let cell = tbl.records.entry(key.id.clone()).or_default();
            let replaced_ov = if let Some(existing) = cell
                .overlays
                .iter_mut()
                .find(|o| o.mutation_id() == mutation_id)
            {
                core::mem::replace(existing, StoredOverlay::Field(overlay)).into_typed_any()
            } else {
                cell.overlays.push(StoredOverlay::Field(overlay));
                self.total_overlays += 1;
                self.overlay_index
                    .entry(mutation_id)
                    .and_modify(|t| t.push_unique(key.clone()))
                    .or_insert_with(|| OverlayTargets::One(key.clone()));
                None
            };
            let prep = cell.prepare_recompute_job(&key.table, &key.id);
            (replaced_ov, prep)
        };
        self.push_deferred_drop_opt(replaced_ov);
        self.record_recompute_prep(jobs, prep);
        self.mark_record_dirty(&key.table, &key.id);
        changed.insert(key);
    }

    pub(crate) fn push_stored_overlay_only(
        &mut self,
        table: String,
        id: EntityId,
        overlay: StoredOverlay,
        changed: &mut BTreeSet<RecordKey>,
    ) {
        let mutation_id = overlay.mutation_id();
        let key = RecordKey::new(table, id);
        let tbl = self.tables.entry(key.table.clone()).or_default();
        let cell = tbl.records.entry(key.id.clone()).or_default();
        cell.overlays.push(overlay);
        self.total_overlays += 1;
        self.overlay_index
            .entry(mutation_id)
            .and_modify(|t| t.push_unique(key.clone()))
            .or_insert_with(|| OverlayTargets::One(key.clone()));
        self.mark_record_dirty(&key.table, &key.id);
        changed.insert(key);
    }

    /// Removes the optimistic overlay(s) for `mutation_id` in O(touched records) and notifies
    /// subscribers.
    pub fn remove_overlay(&mut self, mutation_id: MutationId) -> bool {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        let removed = self.remove_overlay_inner(mutation_id, &mut changed, &mut jobs);
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
        removed
    }

    pub(crate) fn remove_overlay_inner(
        &mut self,
        mutation_id: MutationId,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> bool {
        let Some(targets) = self.overlay_index.remove(&mutation_id) else {
            return false;
        };
        let keys: Vec<RecordKey> = match targets {
            OverlayTargets::One(k) => vec![k],
            OverlayTargets::Many(list) => list,
        };
        let mut removed_any = false;
        let mut drops = Vec::new();
        for key in keys {
            let mut removed_here = false;
            let mut should_remove_cell = false;
            let mut prep = (None, None);
            if let Some(tbl) = self.tables.get_mut(&key.table)
                && let Some(cell) = tbl.records.get_mut(&key.id)
            {
                let delta = cell.retain_overlays_for_mutation(mutation_id, &mut drops);
                if delta > 0 {
                    self.total_overlays = self.total_overlays.saturating_sub(delta);
                    removed_here = true;
                    removed_any = true;
                    if cell.is_empty() {
                        should_remove_cell = true;
                    } else {
                        prep = cell.prepare_recompute_job(&key.table, &key.id);
                    }
                }
            }
            if should_remove_cell
                && let Some(tbl) = self.tables.get_mut(&key.table)
                && let Some(removed) = tbl.records.remove(&key.id)
            {
                removed.drain_all_typed_any(&mut drops);
            }
            self.record_recompute_prep(jobs, prep);
            if removed_here {
                self.mark_record_dirty(&key.table, &key.id);
                changed.insert(key);
            }
        }
        self.push_deferred_drops(drops);
        removed_any
    }

    /// Clears all optimistic overlays while leaving server-committed tables completely intact.
    pub fn clear_overlays(&mut self) {
        let mut changed = BTreeSet::new();
        let all_targets: Vec<OverlayTargets> = self
            .overlay_index
            .values()
            .map(|t| match t {
                OverlayTargets::One(k) => OverlayTargets::One(k.clone()),
                OverlayTargets::Many(v) => OverlayTargets::Many(v.clone()),
            })
            .collect();
        self.overlay_index.clear();
        self.total_overlays = 0;

        let mut drops = Vec::new();
        for target in all_targets {
            let keys: Vec<RecordKey> = match target {
                OverlayTargets::One(k) => vec![k],
                OverlayTargets::Many(v) => v,
            };
            for key in keys {
                let mut remove_cell = false;
                if let Some(tbl) = self.tables.get_mut(&key.table)
                    && let Some(cell) = tbl.records.get_mut(&key.id)
                {
                    cell.clear_overlays_collecting(&mut drops);
                    if cell.is_empty() {
                        remove_cell = true;
                    } else {
                        let (_, replaced) = cell.prepare_recompute_job(&key.table, &key.id);
                        if let Some(any) = replaced {
                            drops.push(any);
                        }
                    }
                }
                if remove_cell
                    && let Some(tbl) = self.tables.get_mut(&key.table)
                    && let Some(removed) = tbl.records.remove(&key.id)
                {
                    removed.drain_all_typed_any(&mut drops);
                }
                self.mark_record_dirty(&key.table, &key.id);
                changed.insert(key);
            }
        }
        self.push_deferred_drops(drops);
        self.notify_changed(&changed);
    }

    /// Atomically rewrites `tmp_id` -> `server_id` across server tables (both relational fields
    /// and typed [`super::Entity`] payloads), foreign-key refs, deletion watermarks, stable
    /// subscription handles, and indexed overlays, recording a [`TempIdPromotion`] and notifying
    /// each affected subscriber once.
    pub fn rewrite_temp_id(&mut self, table: &str, tmp_id: &EntityId, server_id: &EntityId) {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        self.rewrite_temp_id_inner(table, tmp_id, server_id, &mut changed, &mut jobs);
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
    }

    pub(crate) fn rewrite_temp_id_inner(
        &mut self,
        table: &str,
        tmp_id: &EntityId,
        server_id: &EntityId,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) {
        if tmp_id == server_id {
            return;
        }
        let old_key = RecordKey::new(table.to_owned(), tmp_id.clone());
        let new_key = RecordKey::new(table.to_owned(), server_id.clone());
        if changed.remove(&old_key) {
            changed.insert(new_key.clone());
        }

        let mut drops = Vec::new();
        // Release cached typed list references first so uniquely owned `Shared<E>` values can
        // mutate in place during FK rewriting.
        for tbl in self.tables.values_mut() {
            if let Some((_, _, _, any)) = tbl.cached_typed_list.take()
                && self.defer_notifications
            {
                drops.push(any);
            }
        }

        let mut dirty_list: Vec<(String, EntityId)> = Vec::new();

        // 1. Move primary cell in `table` from `tmp_id` -> `server_id`.
        if let Some(tbl) = self.tables.get_mut(table)
            && let Some(mut moved_cell) = tbl.records.remove(tmp_id)
        {
            let rev = alloc_next_server_rev(&mut self.next_server_rev);
            let _ = moved_cell.rewrite_server_temp_id(rev, tmp_id, server_id, true);
            for ov in &mut moved_cell.overlays {
                if let StoredOverlay::Field(f) = ov {
                    f.id = server_id.clone();
                }
                if let Some(target) = self.overlay_index.get_mut(&ov.mutation_id()) {
                    target.replace_key(&old_key, &new_key);
                }
            }
            if let Some(existing) = tbl.records.get_mut(server_id) {
                let merge_rev = alloc_next_server_rev(&mut self.next_server_rev);
                existing.merge_moved_cell(merge_rev, moved_cell, &mut drops);
            } else {
                if let Some((_, any)) = moved_cell.materialized_typed.take() {
                    drops.push(any);
                }
                moved_cell.dirty = false;
                tbl.records.insert(server_id.clone(), moved_cell);
            }
            if let Some(cell) = tbl.records.get_mut(server_id) {
                let (job, replaced) = cell.prepare_recompute_job(table, server_id);
                if let Some(any) = replaced {
                    drops.push(any);
                }
                if let Some(job) = job {
                    upsert_recompute_job(jobs, job, &mut drops);
                }
            }
            dirty_list.push((table.to_owned(), server_id.clone()));
            changed.insert(new_key.clone());
        }

        // 2. Rewrite foreign-key references across ALL tables (server rows + overlays).
        for (tbl_name, tbl) in &mut self.tables {
            for (row_id, cell) in &mut tbl.records {
                let next_rev = self.next_server_rev.wrapping_add(1).max(1);
                let (mut touched, dropped_srv) =
                    cell.rewrite_server_temp_id(next_rev, tmp_id, server_id, false);
                if touched {
                    self.next_server_rev = next_rev;
                }
                if let Some(any) = dropped_srv {
                    drops.push(any);
                }
                for ov in &mut cell.overlays {
                    match ov {
                        StoredOverlay::Field(f) => match &mut f.kind {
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
                        },
                        StoredOverlay::Typed {
                            kind: TypedOverlayKind::Insert(tv),
                            ..
                        } => {
                            if tv.rewrite_temp_id(tmp_id, server_id) {
                                touched = true;
                            }
                        }
                        StoredOverlay::Typed { .. } => {}
                    }
                }
                if touched {
                    if let Some((_, any)) = cell.materialized_typed.take() {
                        drops.push(any);
                    }
                    let (job, replaced) = cell.prepare_recompute_job(tbl_name, row_id);
                    if let Some(any) = replaced {
                        drops.push(any);
                    }
                    if let Some(job) = job {
                        upsert_recompute_job(jobs, job, &mut drops);
                    }
                    dirty_list.push((tbl_name.clone(), row_id.clone()));
                    changed.insert(RecordKey::new(tbl_name.clone(), row_id.clone()));
                }
            }
        }
        self.push_deferred_drops(drops);

        // 3. Migrate deletion watermarks & stable record subscriptions.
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

        // 4. Mark all dirtied records/tables and emit TempIdPromotion event.
        for (tbl_name, rid) in dirty_list {
            self.mark_record_dirty(&tbl_name, &rid);
        }
        self.pending_temp_promotions.push(TempIdPromotion {
            table: table.to_owned(),
            tmp_id: tmp_id.clone(),
            server_id: server_id.clone(),
        });
    }

    /// Computes the effective visible relational row for `(table, id)` by folding field overlays
    /// in FIFO order.
    pub fn effective_row(&self, table: &str, id: &EntityId) -> Option<EntityRow> {
        self.tables.get(table)?.records.get(id)?.effective_row(id)
    }

    /// Returns all live effective relational rows in `table` in deterministic [`EntityId`] order
    /// in O(records in `table`) time.
    pub fn effective_table(&self, table: &str) -> Vec<EntityRow> {
        let Some(tbl) = self.tables.get(table) else {
            return Vec::new();
        };
        tbl.records
            .iter()
            .filter_map(|(id, cell)| cell.effective_row(id))
            .collect()
    }

    /// Reads an effective row decoded into a typed [`EntityRecord`].
    pub fn effective_record<R: EntityRecord>(&self, id: &EntityId) -> Option<R> {
        let row = self.effective_row(R::TABLE, id)?;
        R::from_fields(&row.id, &row.fields)
    }

    /// Returns `true` when `key` has one or more active optimistic overlays (zero allocations).
    #[inline]
    pub fn has_pending_overlay(&self, key: &RecordKey) -> bool {
        self.tables
            .get(&key.table)
            .and_then(|t| t.records.get(&key.id))
            .is_some_and(|c| !c.overlays.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::types::Shared;

    #[test]
    fn remove_overlay_inner_only_marks_keys_where_overlay_was_actually_removed() {
        let mut cache = EntityCache::new();
        let mid = MutationId(99);
        let k1 = RecordKey::new("tasks", "t1");
        let k2 = RecordKey::new("tasks", "t2");

        cache.push_overlay(OptimisticOverlay {
            mutation_id: mid,
            owner_tag: 0,
            table: "tasks".into(),
            id: EntityId::new("t1"),
            kind: OverlayKind::Insert(Default::default()),
        });
        // Add a second indexed target `k2` whose record cell has no overlay owned by `mid`.
        cache
            .overlay_index
            .entry(mid)
            .and_modify(|t| t.push_unique(k2.clone()));

        let k1_hits = Shared::new(AtomicUsize::new(0));
        let k2_hits = Shared::new(AtomicUsize::new(0));
        let c1 = Shared::clone(&k1_hits);
        let c2 = Shared::clone(&k2_hits);
        let _s1 = cache.subscribe_record(
            k1.clone(),
            Some(Shared::new(move |_| {
                c1.fetch_add(1, Ordering::Relaxed);
            })),
        );
        let _s2 = cache.subscribe_record(
            k2.clone(),
            Some(Shared::new(move |_| {
                c2.fetch_add(1, Ordering::Relaxed);
            })),
        );

        assert!(cache.remove_overlay(mid));
        assert_eq!(k1_hits.load(Ordering::Relaxed), 1);
        assert_eq!(
            k2_hits.load(Ordering::Relaxed),
            0,
            "secondary key without a removed overlay must not be spuriously notified"
        );
    }
}
