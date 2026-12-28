//! Server snapshot ingestion, realtime row patch application, typed reads/writes, tombstone GC
//! with durable deletion watermarks, and authoritative baseline queries for [`super::EntityCache`].

use core::any::TypeId;
use std::collections::BTreeSet;

use crate::types::{downcast_shared, Shared, SharedAny};

use super::table::{EntityRecomputeJob, RecordCell, ServerRecord, TypedValue};
use super::types::{
    apply_field_patch, EntityRow, RealtimeRowPatch, SnapshotStamp, TableSnapshotBatch,
};
use super::value::{Entity, EntityId, EntityRecord, EntityValue, RecordKey};
use super::EntityCache;

impl EntityCache {
    /// Garbage-collects unsubscribed server rows and physical tombstones at `version <= max_seq`
    /// while **preserving `deletion_watermarks`** so older realtime upserts can never resurrect a
    /// deleted row. Returns evicted physical row count.
    pub fn gc_unreferenced(&mut self, max_tombstone_seq: u64) -> usize {
        let mut evicted = 0usize;
        for (table, tbl) in &mut self.tables {
            let table_has_subs = self
                .table_subs_by_name
                .get(table)
                .is_some_and(|v| !v.is_empty());
            let mut to_remove = Vec::new();
            for (id, cell) in &tbl.records {
                if !cell.overlays.is_empty() {
                    continue;
                }
                let Some(srv) = cell.server.as_ref() else {
                    to_remove.push(id.clone());
                    continue;
                };
                let key = RecordKey::new(table.clone(), id.clone());
                if self.subs_by_record.contains_key(&key) {
                    continue;
                }
                if srv.deleted {
                    if srv.version <= max_tombstone_seq {
                        self.deletion_watermarks
                            .entry(key)
                            .and_modify(|w| *w = (*w).max(srv.version))
                            .or_insert(srv.version);
                        to_remove.push(id.clone());
                    }
                } else if !table_has_subs {
                    to_remove.push(id.clone());
                }
            }
            if !to_remove.is_empty() {
                for id in to_remove {
                    tbl.records.remove(&id);
                    evicted += 1;
                }
                tbl.bump_version();
            }
        }
        evicted
    }

    /// Applies multiple table snapshots atomically at `stamp`, notifying each affected subscriber
    /// at most once at transaction end. Returns the number of tables applied.
    pub fn apply_multi_table_snapshot(
        &mut self,
        batches: Vec<TableSnapshotBatch>,
        stamp: SnapshotStamp,
    ) -> usize {
        let mut applied = 0usize;
        let mut changed = BTreeSet::new();
        for batch in batches {
            if self.apply_table_snapshot_inner(
                batch.table,
                batch.rows,
                stamp,
                batch.replace_table,
                &mut changed,
            ) {
                applied += 1;
            }
        }
        self.notify_changed(&changed);
        applied
    }

    /// Applies a server snapshot for `table` if `stamp.sequence` is newer than `table`'s watermark.
    pub fn apply_table_snapshot(
        &mut self,
        table: impl Into<String>,
        rows: impl IntoIterator<Item = EntityRow>,
        stamp: SnapshotStamp,
        replace_table: bool,
    ) -> bool {
        let mut changed = BTreeSet::new();
        let ok = self.apply_table_snapshot_inner(
            table.into(),
            rows,
            stamp,
            replace_table,
            &mut changed,
        );
        self.notify_changed(&changed);
        ok
    }

    fn apply_table_snapshot_inner(
        &mut self,
        table: String,
        rows: impl IntoIterator<Item = EntityRow>,
        stamp: SnapshotStamp,
        replace_table: bool,
        changed: &mut BTreeSet<RecordKey>,
    ) -> bool {
        let watermark = self.table_watermark(&table);
        if stamp.sequence > 0 && stamp.sequence <= watermark {
            return false;
        }
        let mut seen_ids = BTreeSet::new();
        let mut dirty_ids = Vec::new();
        {
            let tbl = self.tables.entry(table.clone()).or_default();
            for mut row in rows {
                if row.version == 0 {
                    row.version = stamp.sequence;
                }
                let key = RecordKey::new(table.clone(), row.id.clone());
                if let Some(&del_seq) = self.deletion_watermarks.get(&key)
                    && row.version <= del_seq
                {
                    continue;
                }
                seen_ids.insert(row.id.clone());
                let accept = tbl
                    .records
                    .get(&row.id)
                    .and_then(|c| c.server.as_ref())
                    .is_none_or(|existing| row.version >= existing.version);
                if accept {
                    if row.deleted {
                        self.deletion_watermarks
                            .entry(key.clone())
                            .and_modify(|w| *w = (*w).max(row.version))
                            .or_insert(row.version);
                    }
                    let id = row.id.clone();
                    let cell = tbl.records.entry(id.clone()).or_default();
                    cell.server = Some(ServerRecord::from_row(row));
                    cell.materialized_typed = None;
                    dirty_ids.push(id);
                    changed.insert(key);
                }
            }
            if replace_table {
                for (id, cell) in &mut tbl.records {
                    if !seen_ids.contains(id)
                        && let Some(srv) = cell.server.as_mut()
                        && srv.version <= stamp.sequence
                    {
                        let next_ver = srv.version.max(stamp.sequence);
                        srv.deleted = true;
                        srv.version = next_ver;
                        if let Some(row) = srv.as_entity_row_mut() {
                            row.fields.clear();
                            row.deleted = true;
                            row.version = next_ver;
                        }
                        cell.materialized_typed = None;
                        let key = RecordKey::new(table.clone(), id.clone());
                        self.deletion_watermarks
                            .entry(key.clone())
                            .and_modify(|w| *w = (*w).max(srv.version))
                            .or_insert(srv.version);
                        dirty_ids.push(id.clone());
                        changed.insert(key);
                    }
                }
            }
            if stamp.sequence > tbl.watermark {
                tbl.watermark = stamp.sequence;
            }
        }
        for id in &dirty_ids {
            self.mark_record_dirty(&table, id);
        }
        if stamp.sequence > self.snapshot_stamp.sequence {
            self.snapshot_stamp = stamp;
        }
        true
    }

    /// Applies an incoming realtime server row event to server truth without mutating overlays.
    ///
    /// Rejects stale events (`sequence <= existing.version` OR `sequence <= deletion_watermark`),
    /// and rejects sparse `Patch` events targeting missing or tombstoned rows.
    pub fn apply_realtime_patch(&mut self, event: RealtimeRowPatch) -> bool {
        match event {
            RealtimeRowPatch::Upsert {
                table,
                id,
                fields,
                sequence,
            } => {
                let key = RecordKey::new(table.clone(), id.clone());
                if sequence > 0
                    && self
                        .deletion_watermarks
                        .get(&key)
                        .is_some_and(|&del| sequence <= del)
                {
                    return false;
                }
                let tbl = self.tables.entry(table.clone()).or_default();
                if tbl
                    .records
                    .get(&id)
                    .and_then(|c| c.server.as_ref())
                    .is_some_and(|existing| sequence > 0 && sequence <= existing.version)
                {
                    return false;
                }
                let cell = tbl.records.entry(id.clone()).or_default();
                cell.server = Some(ServerRecord::from_row(EntityRow::new(
                    id.clone(),
                    fields,
                    sequence,
                )));
                cell.materialized_typed = None;
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
                self.mark_record_dirty(&table, &id);
                self.notify_one(&key);
                true
            }
            RealtimeRowPatch::Patch {
                table,
                id,
                patch,
                sequence,
            } => {
                let key = RecordKey::new(table.clone(), id.clone());
                if sequence > 0
                    && self
                        .deletion_watermarks
                        .get(&key)
                        .is_some_and(|&del| sequence <= del)
                {
                    return false;
                }
                let Some(cell) = self
                    .tables
                    .get_mut(&table)
                    .and_then(|tbl| tbl.records.get_mut(&id))
                else {
                    return false;
                };
                let Some(srv) = cell.server.as_mut() else {
                    return false;
                };
                if srv.deleted || (sequence > 0 && sequence <= srv.version) {
                    return false;
                }
                let Some(row) = srv.as_entity_row_mut() else {
                    return false;
                };
                apply_field_patch(&mut row.fields, &patch);
                row.version = row.version.max(sequence);
                srv.version = row.version;
                cell.materialized_typed = None;
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
                self.mark_record_dirty(&table, &id);
                self.notify_one(&key);
                true
            }
            RealtimeRowPatch::Delete {
                table,
                id,
                sequence,
            } => {
                let key = RecordKey::new(table.clone(), id.clone());
                if sequence > 0
                    && self
                        .deletion_watermarks
                        .get(&key)
                        .is_some_and(|&del| sequence <= del)
                {
                    return false;
                }
                let tbl = self.tables.entry(table.clone()).or_default();
                if tbl
                    .records
                    .get(&id)
                    .and_then(|c| c.server.as_ref())
                    .is_some_and(|existing| sequence > 0 && sequence <= existing.version)
                {
                    return false;
                }
                self.deletion_watermarks
                    .entry(key.clone())
                    .and_modify(|w| *w = (*w).max(sequence))
                    .or_insert(sequence);
                let cell = tbl.records.entry(id.clone()).or_default();
                cell.server = Some(ServerRecord::from_row(EntityRow::tombstone(
                    id.clone(),
                    sequence,
                )));
                cell.materialized_typed = None;
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
                self.mark_record_dirty(&table, &id);
                self.notify_one(&key);
                true
            }
        }
    }

    /// Read-only preview of the authoritative row that [`Self::commit_server_row`] would retain
    /// for `(table, candidate)` without mutating cache state (including durable deletion watermark
    /// versions after physical tombstone GC).
    pub fn preview_commit_server_row(&self, table: &str, candidate: &EntityRow) -> EntityRow {
        let key = RecordKey::new(table.to_owned(), candidate.id.clone());
        if let Some(&del) = self.deletion_watermarks.get(&key)
            && candidate.version > 0
            && (candidate.version < del || (!candidate.deleted && candidate.version == del))
        {
            return self
                .server_row_raw(table, &candidate.id)
                .cloned()
                .unwrap_or_else(|| EntityRow::tombstone(candidate.id.clone(), del));
        }
        if let Some(existing) = self.server_row_raw(table, &candidate.id)
            && candidate.version > 0
            && candidate.version < existing.version
        {
            return existing.clone();
        }
        candidate.clone()
    }

    /// Returns the authoritative server row or tombstone for `(table, id)`, honoring durable
    /// `deletion_watermarks` even after physical tombstone GC.
    pub fn authoritative_row_or_tombstone(
        &self,
        table: &str,
        id: &EntityId,
        fallback_seq: u64,
    ) -> EntityRow {
        if let Some(row) = self.server_row_raw(table, id) {
            return row.clone();
        }
        let key = RecordKey::new(table.to_owned(), id.clone());
        let seq = self
            .deletion_watermarks
            .get(&key)
            .copied()
            .unwrap_or(fallback_seq);
        EntityRow::tombstone(id.clone(), seq)
    }

    /// Commits a server-confirmed row to server truth if it is not older than existing server
    /// version or deletion watermark. Returns `true` if accepted.
    pub fn commit_server_row(
        &mut self,
        table: impl Into<String>,
        row: EntityRow,
        stamp: Option<SnapshotStamp>,
    ) -> bool {
        let mut changed = BTreeSet::new();
        let accepted = self.commit_server_row_inner(table.into(), row, stamp, &mut changed);
        self.notify_changed(&changed);
        accepted
    }

    pub(super) fn commit_server_row_inner(
        &mut self,
        table: String,
        row: EntityRow,
        stamp: Option<SnapshotStamp>,
        changed: &mut BTreeSet<RecordKey>,
    ) -> bool {
        let id = row.id.clone();
        let key = RecordKey::new(table.clone(), id.clone());
        if row.version > 0
            && self
                .deletion_watermarks
                .get(&key)
                .is_some_and(|&del| row.version < del || (!row.deleted && row.version == del))
        {
            return false;
        }
        let tbl = self.tables.entry(table.clone()).or_default();
        let accept = tbl
            .records
            .get(&id)
            .and_then(|c| c.server.as_ref())
            .is_none_or(|existing| row.version == 0 || row.version >= existing.version);
        if !accept {
            return false;
        }
        if row.deleted {
            self.deletion_watermarks
                .entry(key.clone())
                .and_modify(|w| *w = (*w).max(row.version))
                .or_insert(row.version);
        }
        let cell = tbl.records.entry(id.clone()).or_default();
        cell.server = Some(ServerRecord::from_row(row));
        cell.materialized_typed = None;
        if let Some(st) = stamp
            && st.sequence > self.snapshot_stamp.sequence
        {
            self.snapshot_stamp = st;
        }
        self.mark_record_dirty(&table, &id);
        changed.insert(key);
        true
    }

    /// Returns the pure server-committed live row (zero allocations, ignoring overlays).
    #[inline]
    pub fn server_row(&self, table: &str, id: &EntityId) -> Option<&EntityRow> {
        self.tables
            .get(table)?
            .records
            .get(id)?
            .server_entity_row()
            .filter(|row| !row.deleted)
    }

    /// Returns the raw server row including tombstones (zero allocations).
    #[inline]
    pub fn server_row_raw(&self, table: &str, id: &EntityId) -> Option<&EntityRow> {
        self.tables.get(table)?.records.get(id)?.server_entity_row()
    }

    /// Borrows a scalar field directly from the server baseline without allocating.
    #[inline]
    pub fn server_field(&self, table: &str, id: &EntityId, field: &str) -> Option<&EntityValue> {
        self.server_row(table, id)?.fields.get(field)
    }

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
            jobs.push(job);
        }
        self.mark_record_dirty(table, &id);
        changed.insert(key);
    }

    /// Deletes (tombstones) the server record at `(table, id)`, preserving any active overlays
    /// and marking the record and table dirty.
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
        if let Some(srv) = cell.server.as_mut() {
            srv.deleted = true;
            if let Some(row) = srv.as_entity_row_mut() {
                row.fields.clear();
                row.deleted = true;
            }
        }
        if cell.overlays.is_empty() {
            cell.materialized_typed = None;
            tbl.records.remove(&entity_id);
        } else if let Some(job) = cell.prepare_recompute_job(table, &entity_id) {
            jobs.push(job);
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
        Some(shared)
    }

    /// Returns all live typed [`Entity`] items in `E::TABLE` in deterministic [`EntityId`] order,
    /// caching the result keyed by `(table_version, TypeId::of::<E>())` so warm list reads perform
    /// zero heap allocations.
    pub fn table_typed<E: Entity>(&mut self) -> Shared<Vec<Shared<E>>> {
        let Some(tbl) = self.tables.get_mut(E::TABLE) else {
            return Shared::new(Vec::new());
        };
        if let Some((ver, tid, ref any)) = tbl.cached_typed_list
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
        tbl.cached_typed_list = Some((tbl.table_version, TypeId::of::<E>(), any));
        shared
    }

    /// Returns all live relational [`EntityRecord`] items in `R::TABLE` as a version-cached
    /// `Shared<Vec<Shared<R>>>` (zero heap allocations on warm reads).
    pub fn table_records_shared<R: EntityRecord>(&mut self) -> Shared<Vec<Shared<R>>> {
        let Some(tbl) = self.tables.get_mut(R::TABLE) else {
            return Shared::new(Vec::new());
        };
        if let Some((ver, tid, ref any)) = tbl.cached_typed_list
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
        tbl.cached_typed_list = Some((tbl.table_version, TypeId::of::<R>(), any));
        shared
    }
}
