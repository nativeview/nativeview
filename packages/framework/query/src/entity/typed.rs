//! Typed [`Entity`] and dual-mode [`EntityRecord`] reads, writes, server-baseline patches,
//! version-cached table lists, and durable-watermark server deletions on [`super::EntityCache`].

use core::any::TypeId;
use std::collections::BTreeSet;

use crate::types::{downcast_shared, Shared, SharedAny};

use super::cell::RecordCell;
use super::payload::{RowPayload, ServerRecord, ToFieldsFn, TypedValue};
use super::table::EntityRecomputeJob;
use super::types::EntityRow;
use super::value::{Entity, EntityId, EntityRecord, FieldMap, RecordKey};
use super::EntityCache;

/// Lock-free snapshot of a live server record for [`super::EntityStore::get_server_record`] and
/// [`super::EntityStore::patch_server_record`].
pub(crate) enum ServerRecordSnapshot<R: EntityRecord> {
    /// Already populated with typed `R` (zero decode cost, zero alloc on warm reads).
    Typed {
        baseline: Shared<R>,
        server_rev: u64,
        is_fields_backed: bool,
    },
    /// Field-backed relational row requiring `R::from_fields` outside `CacheLock`.
    Fields {
        row_id: EntityId,
        fields: FieldMap,
        server_rev: u64,
    },
}

impl EntityCache {
    /// Upserts a typed [`Entity`] into `E::TABLE`, rebasing any active typed overlays cleanly.
    pub fn upsert_typed<E: Entity>(&mut self, item: E) {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        self.upsert_typed_inner(item, 0, &mut changed, &mut jobs);
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
    }

    /// Upserts a batch of typed [`Entity`] items into `E::TABLE`, notifying each affected record
    /// and table subscriber at most once at batch end.
    pub fn upsert_typed_batch<E: Entity>(&mut self, items: impl IntoIterator<Item = E>) {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        for item in items {
            self.upsert_typed_inner(item, 0, &mut changed, &mut jobs);
        }
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
    }

    pub(crate) fn upsert_typed_inner<E: Entity>(
        &mut self,
        item: E,
        version: u64,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) {
        let table = E::TABLE;
        let id = item.entity_id();
        let key = RecordKey::new(table.to_owned(), id.clone());
        let rev = self.alloc_server_rev();
        let (dropped_srv, prep) = {
            let tbl = self.tables.entry(table.to_owned()).or_default();
            let cell = tbl.records.entry(id.clone()).or_default();
            let next_ver = if version > 0 {
                version
            } else {
                cell.server_version()
            };
            let dropped_srv = cell.set_server(
                ServerRecord::from_typed(TypedValue::new(item), next_ver),
                rev,
            );
            let prep = cell.prepare_recompute_job(table, &id);
            (dropped_srv, prep)
        };
        self.push_deferred_drop_opt(dropped_srv);
        self.record_recompute_prep(jobs, prep);
        self.mark_record_dirty(table, &id);
        changed.insert(key);
    }

    /// Upserts a typed [`EntityRecord`] storing both its normalized [`super::FieldMap`] row and
    /// its typed value so the record supports sparse [`super::RealtimeRowPatch::Patch`] updates,
    /// 3-way conflict merges, and zero-allocation `get_record`/`patch_record` reads.
    pub fn upsert_record<R: EntityRecord>(&mut self, record: R, version: u64) {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        self.upsert_record_inner(record, version, &mut changed, &mut jobs);
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
    }

    pub(crate) fn upsert_record_inner<R: EntityRecord>(
        &mut self,
        record: R,
        version: u64,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) {
        let table = R::TABLE;
        let id = record.entity_id();
        let key = RecordKey::new(table.to_owned(), id.clone());
        let rev = self.alloc_server_rev();
        let (dropped_srv, prep) = {
            let tbl = self.tables.entry(table.to_owned()).or_default();
            let cell = tbl.records.entry(id.clone()).or_default();
            let next_ver = if version > 0 {
                version
            } else {
                cell.server_version()
            };
            let row = EntityRow::new(id.clone(), record.to_fields(), next_ver);
            let dropped_srv = cell.set_server(ServerRecord::from_record(row, record), rev);
            let prep = cell.prepare_recompute_job(table, &id);
            (dropped_srv, prep)
        };
        self.push_deferred_drop_opt(dropped_srv);
        self.record_recompute_prep(jobs, prep);
        self.mark_record_dirty(table, &id);
        changed.insert(key);
    }

    /// Deletes (tombstones) the server record at `(table, id)`, preserving any active overlays,
    /// recording any non-zero server version into `deletion_watermarks`, and marking dirty.
    pub fn delete_record(&mut self, table: &str, id: &str) {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        self.delete_record_inner(table, id, &mut changed, &mut jobs);
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
    }

    pub(crate) fn delete_record_inner(
        &mut self,
        table: &str,
        id: &str,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) {
        let entity_id = EntityId::new(id);
        let key = RecordKey::new(table.to_owned(), entity_id.clone());
        if !self
            .tables
            .get(table)
            .is_some_and(|tbl| tbl.records.contains_key(&entity_id))
        {
            return;
        }
        let rev = self.alloc_server_rev();
        let mut drops = Vec::new();
        let (deleted_version, prep) = {
            let Some(tbl) = self.tables.get_mut(table) else {
                return;
            };
            let Some(cell) = tbl.records.get_mut(&entity_id) else {
                return;
            };
            let (deleted_version, dropped_srv) = cell.tombstone_server(rev, None);
            if let Some(any) = dropped_srv {
                drops.push(any);
            }
            let prep = if cell.overlays.is_empty() {
                cell.optimistic_rev = cell.optimistic_rev.wrapping_add(1);
                if let Some(removed) = tbl.records.remove(&entity_id) {
                    removed.drain_all_typed_any(&mut drops);
                }
                (None, None)
            } else {
                cell.prepare_recompute_job(table, &entity_id)
            };
            (deleted_version, prep)
        };
        if deleted_version > 0 {
            self.deletion_watermarks
                .entry(key.clone())
                .and_modify(|w| *w = (*w).max(deleted_version))
                .or_insert(deleted_version);
        }
        self.push_deferred_drops(drops);
        self.record_recompute_prep(jobs, prep);
        self.mark_record_dirty(table, &entity_id);
        changed.insert(key);
    }

    /// Zero-allocation warm read of a typed [`Entity`] stored in `E::TABLE`.
    #[inline]
    pub fn get_typed<E: Entity>(&self, id: &str) -> Option<Shared<E>> {
        self.tables
            .get(E::TABLE)?
            .records
            .get(id)?
            .get_typed_fast::<E>()
    }

    /// Zero-allocation warm read of ONLY the live server-committed typed [`Entity`] in `E::TABLE`,
    /// ignoring all active optimistic overlays.
    ///
    /// Reads typed ([`Self::upsert_typed`]) and populated dual-payload ([`Self::upsert_record`])
    /// rows. Returns `None` if no live typed server baseline of type `E` exists (including
    /// tombstoned rows, optimistic-only inserts, or undecoded relational rows populated by
    /// [`Self::apply_table_snapshot`], [`Self::apply_realtime_patch`], or outbox commits — use
    /// [`Self::get_server_record`] for relational [`EntityRecord`] rows).
    #[inline]
    pub fn get_server_typed<E: Entity>(&self, id: &str) -> Option<Shared<E>> {
        self.tables
            .get(E::TABLE)?
            .records
            .get(id)?
            .get_server_typed_fast::<E>()
    }

    /// Reads ONLY the live server-committed [`EntityRecord`] in `R::TABLE`, ignoring all active
    /// optimistic overlays.
    ///
    /// Works across typed, dual-payload, and relational rows populated by snapshots, realtime
    /// patches, or outbox commits. Decoded rows are memoized inside the server record so every
    /// subsequent warm read allocates zero heap memory.
    pub fn get_server_record<R: EntityRecord>(&mut self, id: &str) -> Option<Shared<R>> {
        let tbl = self.tables.get_mut(R::TABLE)?;
        let cell = tbl.records.get_mut(id)?;
        if let Some(hit) = cell.get_server_typed_fast::<R>() {
            return Some(hit);
        }
        let srv = cell.server().filter(|s| !s.deleted)?;
        let RowPayload::Fields { row, .. } = &srv.payload else {
            return None;
        };
        let decoded = R::from_fields(&row.id, &row.fields)?;
        let shared = Shared::new(decoded);
        let tv = TypedValue::from_shared_record(Shared::clone(&shared));
        let _ = cell.cache_server_record_typed(tv);
        if matches!(tbl.cached_typed_list, Some((_, _, false, _))) {
            tbl.cached_typed_list = None;
        }
        Some(shared)
    }

    fn run_server_patch(
        &mut self,
        f: impl FnOnce(&mut Self, &mut BTreeSet<RecordKey>, &mut Vec<EntityRecomputeJob>) -> bool,
    ) -> bool {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        let patched = f(self, &mut changed, &mut jobs);
        if patched {
            self.apply_recompute_jobs_inline(jobs);
            self.notify_changed(&changed);
        }
        patched
    }

    /// Mutates ONLY the live server-committed baseline of `(E::TABLE, id)` via `f`, preserving its
    /// authoritative server version, rebasing all surviving optimistic overlays onto the updated
    /// baseline, and notifying subscribers once.
    ///
    /// Operates on typed ([`Self::upsert_typed`]) and populated dual-payload
    /// ([`Self::upsert_record`]) rows; for relational [`EntityRecord`] rows populated by
    /// snapshots, realtime patches, or outbox commits, use [`Self::patch_server_record`].
    ///
    /// `f` must not mutate `entity_id()`: if `entity_id()` changes, the patch is rejected without
    /// modifying the record and `false` is returned.
    pub fn patch_server_typed<E: Entity + Clone>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut E),
    ) -> bool {
        self.run_server_patch(|this, changed, jobs| {
            this.patch_server_typed_inner(id, f, changed, jobs)
        })
    }

    pub(crate) fn patch_server_typed_inner<E: Entity + Clone>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut E),
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> bool {
        let Some((baseline, _server_rev, to_fields)) = self.server_typed_snapshot::<E>(id) else {
            return false;
        };
        let mut next = (*baseline).clone();
        f(&mut next);
        if next.entity_id().as_str() != id {
            return false;
        }
        let next_fields = to_fields.and_then(|tf| tf(&next));
        self.commit_patched_server_typed_inner(id, next, next_fields, None, changed, jobs)
            .is_ok()
    }

    /// Mutates ONLY the live server-committed [`EntityRecord`] baseline of `(R::TABLE, id)` via
    /// `f`, preserving its authoritative server version, syncing relational [`FieldMap`] fields,
    /// rebasing surviving optimistic overlays, and notifying subscribers once.
    ///
    /// Works seamlessly across typed, dual-payload, and undecoded relational rows populated by
    /// [`Self::apply_table_snapshot`], [`Self::apply_realtime_patch`], or outbox commits.
    ///
    /// `f` must not mutate `entity_id()`: if `entity_id()` changes, the patch is rejected without
    /// modifying the record and `false` is returned.
    pub fn patch_server_record<R: EntityRecord>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut R),
    ) -> bool {
        self.run_server_patch(|this, changed, jobs| {
            this.patch_server_record_inner(id, f, changed, jobs)
        })
    }

    pub(crate) fn patch_server_record_inner<R: EntityRecord>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut R),
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> bool {
        let (mut next, needs_fields) = match self.server_record_snapshot::<R>(id) {
            Some(ServerRecordSnapshot::Typed {
                baseline,
                is_fields_backed,
                ..
            }) => ((*baseline).clone(), is_fields_backed),
            Some(ServerRecordSnapshot::Fields { row_id, fields, .. }) => {
                let Some(decoded) = R::from_fields(&row_id, &fields) else {
                    return false;
                };
                (decoded, true)
            }
            None => return false,
        };
        f(&mut next);
        if next.entity_id().as_str() != id {
            return false;
        }
        let next_fields = needs_fields.then(|| next.to_fields());
        self.commit_patched_server_record_inner(id, next, next_fields, None, changed, jobs)
            .is_ok()
    }

    /// Captures a live typed server baseline, its monotonic `server_rev`, and any relational field
    /// serializer so [`super::EntityStore::patch_server`] executes user closures outside locks.
    pub(crate) fn server_typed_snapshot<E: Entity>(
        &self,
        id: &str,
    ) -> Option<(Shared<E>, u64, Option<ToFieldsFn>)> {
        let cell = self.tables.get(E::TABLE)?.records.get(id)?;
        let srv = cell.server().filter(|s| !s.deleted)?;
        let tv = match &srv.payload {
            RowPayload::Typed(tv) => Some(tv),
            RowPayload::Fields { typed, .. } => typed.as_ref(),
        }?;
        if tv.type_id != TypeId::of::<E>() {
            return None;
        }
        let shared = downcast_shared::<E>(&tv.value)?;
        Some((shared, cell.server_rev(), tv.to_fields_fn()))
    }

    /// Captures a live server record snapshot for [`super::EntityStore::get_server_record`] and
    /// [`super::EntityStore::patch_server_record`], hitting the warm typed path with zero
    /// allocations when already populated.
    pub(crate) fn server_record_snapshot<R: EntityRecord>(
        &self,
        id: &str,
    ) -> Option<ServerRecordSnapshot<R>> {
        let cell = self.tables.get(R::TABLE)?.records.get(id)?;
        let srv = cell.server().filter(|s| !s.deleted)?;
        if let Some(baseline) = cell.get_server_typed_fast::<R>() {
            return Some(ServerRecordSnapshot::Typed {
                baseline,
                server_rev: cell.server_rev(),
                is_fields_backed: matches!(srv.payload, RowPayload::Fields { .. }),
            });
        }
        let RowPayload::Fields { row, .. } = &srv.payload else {
            return None;
        };
        Some(ServerRecordSnapshot::Fields {
            row_id: row.id.clone(),
            fields: row.fields.clone(),
            server_rev: cell.server_rev(),
        })
    }

    /// Best-effort memoization of a decoded [`EntityRecord`] onto an unchanged live relational
    /// server row, returning any displaced/unused [`SharedAny`] payloads for lock-free dropping.
    pub(crate) fn memoize_server_record_typed<R: EntityRecord>(
        &mut self,
        id: &str,
        expected_server_rev: u64,
        tv: TypedValue,
    ) -> (Option<SharedAny>, Option<SharedAny>) {
        let Some(tbl) = self.tables.get_mut(R::TABLE) else {
            return (Some(tv.into_value()), None);
        };
        let Some(cell) = tbl.records.get_mut(id) else {
            return (Some(tv.into_value()), None);
        };
        if cell.server_rev() != expected_server_rev {
            return (Some(tv.into_value()), None);
        }
        match cell.cache_server_record_typed(tv) {
            Ok(replaced) => {
                let evicted_list = if matches!(tbl.cached_typed_list, Some((_, _, false, _))) {
                    tbl.cached_typed_list.take().map(|(_, _, _, any)| any)
                } else {
                    None
                };
                (replaced, evicted_list)
            }
            Err(unused) => (Some(unused), None),
        }
    }

    pub(crate) fn commit_patched_server_typed_inner<E: Entity>(
        &mut self,
        id: &str,
        next: E,
        next_fields: Option<FieldMap>,
        expected_server_rev: Option<u64>,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> Result<(), (E, Option<FieldMap>)> {
        let next_rev = self.next_server_rev.wrapping_add(1).max(1);
        let entity_id = EntityId::new(id);
        let res = {
            let Some(cell) = self
                .tables
                .get_mut(E::TABLE)
                .and_then(|t| t.records.get_mut(id))
            else {
                return Err((next, next_fields));
            };
            cell.commit_server_typed_patch(next_rev, next, next_fields, expected_server_rev)
                .map(|old_any| (old_any, cell.prepare_recompute_job(E::TABLE, &entity_id)))
        };
        let (old_any, prep) = res?;
        self.next_server_rev = next_rev;
        self.push_deferred_drop_opt(old_any);
        self.record_recompute_prep(jobs, prep);
        self.mark_record_dirty(E::TABLE, &entity_id);
        changed.insert(RecordKey::new(E::TABLE.to_owned(), entity_id));
        Ok(())
    }

    pub(crate) fn commit_patched_server_record_inner<R: EntityRecord>(
        &mut self,
        id: &str,
        next: R,
        next_fields: Option<FieldMap>,
        expected_server_rev: Option<u64>,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> Result<(), (R, Option<FieldMap>)> {
        let next_rev = self.next_server_rev.wrapping_add(1).max(1);
        let entity_id = EntityId::new(id);
        let res = {
            let Some(cell) = self
                .tables
                .get_mut(R::TABLE)
                .and_then(|t| t.records.get_mut(id))
            else {
                return Err((next, next_fields));
            };
            cell.commit_server_record_patch(next_rev, next, next_fields, expected_server_rev)
                .map(|old_any| (old_any, cell.prepare_recompute_job(R::TABLE, &entity_id)))
        };
        let (old_any, prep) = res?;
        self.next_server_rev = next_rev;
        self.push_deferred_drop_opt(old_any);
        self.record_recompute_prep(jobs, prep);
        self.mark_record_dirty(R::TABLE, &entity_id);
        changed.insert(RecordKey::new(R::TABLE.to_owned(), entity_id));
        Ok(())
    }

    /// Reads a typed [`EntityRecord`] as a [`Shared<R>`], caching the decoded value inside its
    /// [`RecordCell`] so every subsequent warm read allocates zero heap memory.
    pub fn get_record_shared<R: EntityRecord>(&mut self, id: &str) -> Option<Shared<R>> {
        let tbl = self.tables.get_mut(R::TABLE)?;
        let cell = tbl.records.get_mut(id)?;
        if let Some(hit) = cell.get_typed_fast::<R>() {
            return Some(hit);
        }
        let eid = EntityId::new(id);
        let row = cell.effective_row(&eid)?;
        let decoded = R::from_fields(&row.id, &row.fields)?;
        let shared = Shared::new(decoded);
        let cloned = Shared::clone(&shared);
        let any: SharedAny = cloned;
        cell.materialized_typed = Some((TypeId::of::<R>(), any));
        if matches!(tbl.cached_typed_list, Some((_, _, false, _))) {
            tbl.cached_typed_list = None;
        }
        Some(shared)
    }

    fn empty_typed_list<E: Entity>(&mut self) -> Shared<Vec<Shared<E>>> {
        let tid = TypeId::of::<E>();
        if let Some((_, any)) = self.empty_typed_lists.iter().find(|(t, _)| *t == tid)
            && let Some(hit) = downcast_shared::<Vec<Shared<E>>>(any)
        {
            return hit;
        }
        let shared: Shared<Vec<Shared<E>>> = Shared::new(Vec::new());
        let cloned = Shared::clone(&shared);
        let any: SharedAny = cloned;
        self.empty_typed_lists.push((tid, any));
        shared
    }

    /// Returns all live typed [`Entity`] items in `E::TABLE` in deterministic [`EntityId`] order,
    /// caching the result keyed by `(table_version, TypeId::of::<E>())` so warm list reads perform
    /// zero heap allocations.
    pub fn table_typed<E: Entity>(&mut self) -> Shared<Vec<Shared<E>>> {
        let Some(tbl) = self.tables.get_mut(E::TABLE) else {
            return self.empty_typed_list::<E>();
        };
        if let Some((ver, tid, _decoded, ref any)) = tbl.cached_typed_list
            && ver == tbl.table_version
            && tid == TypeId::of::<E>()
            && let Some(hit) = downcast_shared::<Vec<Shared<E>>>(any)
        {
            return hit;
        }
        let items: Vec<Shared<E>> = tbl
            .records
            .values()
            .filter_map(RecordCell::get_typed_fast::<E>)
            .collect();
        let shared = Shared::new(items);
        let cloned = Shared::clone(&shared);
        let any: SharedAny = cloned;
        tbl.cached_typed_list = Some((tbl.table_version, TypeId::of::<E>(), false, any));
        shared
    }

    /// Returns all live relational [`EntityRecord`] items in `R::TABLE` as a version-cached
    /// `Shared<Vec<Shared<R>>>` (zero heap allocations on warm reads).
    pub fn table_records_shared<R: EntityRecord>(&mut self) -> Shared<Vec<Shared<R>>> {
        let Some(tbl) = self.tables.get_mut(R::TABLE) else {
            return self.empty_typed_list::<R>();
        };
        if let Some((ver, tid, decoded, ref any)) = tbl.cached_typed_list
            && decoded
            && ver == tbl.table_version
            && tid == TypeId::of::<R>()
            && let Some(hit) = downcast_shared::<Vec<Shared<R>>>(any)
        {
            return hit;
        }
        let mut items = Vec::with_capacity(tbl.records.len());
        for (id, cell) in &mut tbl.records {
            if let Some(hit) = cell.get_typed_fast::<R>() {
                items.push(hit);
            } else if let Some(row) = cell.effective_row(id)
                && let Some(decoded) = R::from_fields(&row.id, &row.fields)
            {
                let shared = Shared::new(decoded);
                let cloned = Shared::clone(&shared);
                let any: SharedAny = cloned;
                cell.materialized_typed = Some((TypeId::of::<R>(), any));
                items.push(shared);
            }
        }
        let shared = Shared::new(items);
        let cloned = Shared::clone(&shared);
        let any: SharedAny = cloned;
        tbl.cached_typed_list = Some((tbl.table_version, TypeId::of::<R>(), true, any));
        shared
    }
}
