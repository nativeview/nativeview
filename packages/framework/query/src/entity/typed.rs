//! Typed [`Entity`] and dual-mode [`EntityRecord`] reads, writes, version-cached table lists,
//! and durable-watermark server deletions on [`super::EntityCache`].

use core::any::{Any, TypeId};
use std::collections::BTreeSet;

use crate::types::{downcast_shared, Shared, SharedAny};

use super::table::{
    upsert_recompute_job, EntityRecomputeJob, RecordCell, RowPayload, ServerRecord, ToFieldsFn,
    TypedValue,
};
use super::types::EntityRow;
use super::value::{Entity, EntityId, EntityRecord, FieldMap, RecordKey};
use super::EntityCache;

fn typed_to_fields<R: EntityRecord>(any: &dyn Any) -> Option<FieldMap> {
    #[expect(
        clippy::disallowed_methods,
        reason = "syncing typed EntityRecord server baseline back to relational FieldMap"
    )]
    any.downcast_ref::<R>().map(EntityRecord::to_fields)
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
        let tbl = self.tables.entry(table.to_owned()).or_default();
        let cell = tbl.records.entry(id.clone()).or_default();
        let next_ver = if version > 0 {
            version
        } else {
            cell.server_version()
        };
        cell.server = Some(ServerRecord::from_typed(TypedValue::new(item), next_ver));
        if let Some(job) = cell.prepare_recompute_job(table, &id) {
            upsert_recompute_job(jobs, job);
        }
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
        let tbl = self.tables.entry(table.to_owned()).or_default();
        let cell = tbl.records.entry(id.clone()).or_default();
        let next_ver = if version > 0 {
            version
        } else {
            cell.server_version()
        };
        let row = EntityRow::new(id.clone(), record.to_fields(), next_ver);
        let mut tv = TypedValue::new(record);
        tv.to_fields_fn = Some(typed_to_fields::<R>);
        cell.server = Some(ServerRecord::from_record(row, tv));
        if let Some(job) = cell.prepare_recompute_job(table, &id) {
            upsert_recompute_job(jobs, job);
        }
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
        let Some(tbl) = self.tables.get_mut(table) else {
            return;
        };
        let Some(cell) = tbl.records.get_mut(&entity_id) else {
            return;
        };
        let mut deleted_version = 0u64;
        if let Some(srv) = cell.server.as_mut() {
            deleted_version = srv.version;
            srv.deleted = true;
            if let Some(row) = srv.as_entity_row_mut() {
                row.fields.clear();
                row.deleted = true;
            }
        }
        if deleted_version > 0 {
            self.deletion_watermarks
                .entry(key.clone())
                .and_modify(|w| *w = (*w).max(deleted_version))
                .or_insert(deleted_version);
        }
        if cell.overlays.is_empty() {
            cell.optimistic_rev = cell.optimistic_rev.wrapping_add(1);
            cell.materialized_typed = None;
            tbl.records.remove(&entity_id);
        } else if let Some(job) = cell.prepare_recompute_job(table, &entity_id) {
            upsert_recompute_job(jobs, job);
        }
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

    /// Zero-allocation warm read of ONLY the live server-committed [`Entity`] in `E::TABLE`,
    /// ignoring all active optimistic overlays.
    ///
    /// Returns `None` if no live server baseline of type `E` exists (including tombstoned rows or
    /// optimistic-only inserts).
    #[inline]
    pub fn get_server_typed<E: Entity>(&self, id: &str) -> Option<Shared<E>> {
        self.tables
            .get(E::TABLE)?
            .records
            .get(id)?
            .get_server_typed_fast::<E>()
    }

    /// Mutates ONLY the live server-committed baseline of `(E::TABLE, id)` via `f`, rebasing all
    /// surviving optimistic overlays onto the updated baseline and notifying subscribers once.
    ///
    /// Returns `true` if a live server baseline of type `E` existed and was updated, or `false`
    /// otherwise.
    pub fn patch_server_typed<E: Entity + Clone>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut E),
    ) -> bool {
        let mut changed = BTreeSet::new();
        let mut jobs = Vec::new();
        let patched = self.patch_server_typed_inner(id, f, &mut changed, &mut jobs);
        if patched {
            self.apply_recompute_jobs_inline(jobs);
            self.notify_changed(&changed);
        }
        patched
    }

    /// Patches ONLY the live server-committed baseline of `(E::TABLE, id)` via `f`, incrementing
    /// `srv.version`, marking the record and table dirty, and preparing any overlay recompute job
    /// without firing notifications yet.
    pub(crate) fn patch_server_typed_inner<E: Entity + Clone>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut E),
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> bool {
        let Some((baseline, _ver, to_fields)) = self.server_typed_snapshot::<E>(id) else {
            return false;
        };
        let mut next = (*baseline).clone();
        f(&mut next);
        let next_fields = to_fields.and_then(|tf| tf(&next));
        self.commit_patched_server_typed_inner(id, next, next_fields, None, changed, jobs)
            .is_ok()
    }

    /// Captures a live typed server baseline, its server version, and any relational field
    /// serializer so [`super::EntityStore::patch_server`] can execute user closures strictly
    /// outside the store lock.
    pub(crate) fn server_typed_snapshot<E: Entity>(
        &self,
        id: &str,
    ) -> Option<(Shared<E>, u64, Option<ToFieldsFn>)> {
        let srv = self
            .tables
            .get(E::TABLE)?
            .records
            .get(id)?
            .server
            .as_ref()
            .filter(|s| !s.deleted)?;
        let tv = match &srv.payload {
            RowPayload::Typed(tv) => Some(tv),
            RowPayload::Fields { typed, .. } => typed.as_ref(),
        }?;
        if tv.type_id != TypeId::of::<E>() {
            return None;
        }
        let shared = downcast_shared::<E>(&tv.value)?;
        Some((shared, srv.version, tv.to_fields_fn))
    }

    pub(crate) fn commit_patched_server_typed_inner<E: Entity>(
        &mut self,
        id: &str,
        next: E,
        next_fields: Option<FieldMap>,
        expected: Option<(*const (), u64)>,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> Result<TypedValue, (E, Option<FieldMap>)> {
        let Some(tbl) = self.tables.get_mut(E::TABLE) else {
            return Err((next, next_fields));
        };
        let Some(cell) = tbl.records.get_mut(id) else {
            return Err((next, next_fields));
        };
        let Some(srv) = cell.server.as_mut().filter(|s| !s.deleted) else {
            return Err((next, next_fields));
        };
        let (tv_ref, row_opt) = match &mut srv.payload {
            RowPayload::Typed(tv) => (tv, None),
            RowPayload::Fields {
                row,
                typed: Some(tv),
            } => (tv, Some(row)),
            RowPayload::Fields { typed: None, .. } => return Err((next, next_fields)),
        };
        if tv_ref.type_id != TypeId::of::<E>() {
            return Err((next, next_fields));
        }
        if let Some((ptr, ver)) = expected
            && (srv.version != ver
                || !core::ptr::eq(Shared::as_ptr(&tv_ref.value).cast::<()>(), ptr))
        {
            return Err((next, next_fields));
        }

        let next_ver = srv.version.saturating_add(1);
        let mut new_tv = TypedValue::new(next);
        new_tv.to_fields_fn = tv_ref.to_fields_fn;
        let old = core::mem::replace(tv_ref, new_tv);
        if let Some(row) = row_opt {
            if let Some(fields) = next_fields {
                row.fields = fields;
            }
            row.version = next_ver;
        }
        srv.version = next_ver;

        let entity_id = EntityId::new(id);
        if let Some(job) = cell.prepare_recompute_job(E::TABLE, &entity_id) {
            upsert_recompute_job(jobs, job);
        }
        self.mark_record_dirty(E::TABLE, &entity_id);
        changed.insert(RecordKey::new(E::TABLE.to_owned(), entity_id));
        Ok(old)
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
