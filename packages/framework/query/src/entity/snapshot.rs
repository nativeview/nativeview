//! Server snapshot ingestion, realtime row patch application, tombstone GC with durable deletion
//! watermarks, and authoritative baseline queries for [`super::EntityCache`].

use std::collections::BTreeSet;

use super::payload::ServerRecord;
use super::table::{upsert_recompute_job, EntityRecomputeJob};
use super::types::{EntityRow, RealtimeRowPatch, SnapshotStamp, TableSnapshotBatch};
use super::value::{EntityId, EntityValue, RecordKey};
use super::{alloc_next_server_rev, EntityCache};

impl EntityCache {
    /// Garbage-collects unsubscribed server rows and physical tombstones at `version <= max_seq`
    /// while **preserving `deletion_watermarks`** so older realtime upserts can never resurrect a
    /// deleted row. Returns evicted physical row count.
    pub fn gc_unreferenced(&mut self, max_tombstone_seq: u64) -> usize {
        let mut evicted = 0usize;
        let mut drops = Vec::new();
        for (table, tbl) in &mut self.tables {
            let table_is_used = self.watches.has(table)
                || self
                    .table_subs_by_name
                    .get(table)
                    .is_some_and(|v| !v.is_empty());
            let mut to_remove = Vec::new();
            for (id, cell) in &tbl.records {
                if !cell.overlays.is_empty() {
                    continue;
                }
                let Some(srv) = cell.server() else {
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
                } else if !table_is_used {
                    to_remove.push(id.clone());
                }
            }
            if !to_remove.is_empty() {
                for id in to_remove {
                    if let Some(removed) = tbl.records.remove(&id) {
                        if self.defer_notifications {
                            removed.drain_all_typed_any(&mut drops);
                        }
                        evicted += 1;
                    }
                }
                if let Some(old_list) = tbl.bump_version()
                    && self.defer_notifications
                {
                    drops.push(old_list);
                }
            }
        }
        self.push_deferred_drops(drops);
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
        let mut jobs = Vec::new();
        for batch in batches {
            if self.apply_table_snapshot_inner(
                batch.table,
                batch.rows,
                stamp,
                batch.replace_table,
                &mut changed,
                &mut jobs,
            ) {
                applied += 1;
            }
        }
        self.apply_recompute_jobs_inline(jobs);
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
        let mut jobs = Vec::new();
        let ok = self.apply_table_snapshot_inner(
            table.into(),
            rows,
            stamp,
            replace_table,
            &mut changed,
            &mut jobs,
        );
        self.apply_recompute_jobs_inline(jobs);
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
        jobs: &mut Vec<EntityRecomputeJob>,
    ) -> bool {
        let watermark = self.table_watermark(&table);
        if stamp.sequence > 0 && stamp.sequence <= watermark {
            return false;
        }
        let mut seen_ids = BTreeSet::new();
        let mut dirty_ids = Vec::new();
        let mut drops = Vec::new();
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
                    .and_then(|c| c.server())
                    .is_none_or(|existing| row.version >= existing.version);
                if accept {
                    if row.deleted {
                        self.deletion_watermarks
                            .entry(key.clone())
                            .and_modify(|w| *w = (*w).max(row.version))
                            .or_insert(row.version);
                    }
                    let id = row.id.clone();
                    let rev = alloc_next_server_rev(&mut self.next_server_rev);
                    let cell = tbl.records.entry(id.clone()).or_default();
                    if let Some(any) = cell.set_server(ServerRecord::from_row(row), rev) {
                        drops.push(any);
                    }
                    let (job, replaced) = cell.prepare_recompute_job(&table, &id);
                    if let Some(any) = replaced {
                        drops.push(any);
                    }
                    if let Some(job) = job {
                        upsert_recompute_job(jobs, job, &mut drops);
                    }
                    dirty_ids.push(id);
                    changed.insert(key);
                }
            }
            if replace_table {
                for (id, cell) in &mut tbl.records {
                    if !seen_ids.contains(id)
                        && let Some(prev_ver) = cell
                            .server()
                            .filter(|srv| srv.version <= stamp.sequence)
                            .map(|srv| srv.version)
                    {
                        let next_ver = prev_ver.max(stamp.sequence);
                        let rev = alloc_next_server_rev(&mut self.next_server_rev);
                        let (_, dropped) = cell.tombstone_server(rev, Some(next_ver));
                        if let Some(any) = dropped {
                            drops.push(any);
                        }
                        let (job, replaced) = cell.prepare_recompute_job(&table, id);
                        if let Some(any) = replaced {
                            drops.push(any);
                        }
                        if let Some(job) = job {
                            upsert_recompute_job(jobs, job, &mut drops);
                        }
                        let key = RecordKey::new(table.clone(), id.clone());
                        self.deletion_watermarks
                            .entry(key.clone())
                            .and_modify(|w| *w = (*w).max(next_ver))
                            .or_insert(next_ver);
                        dirty_ids.push(id.clone());
                        changed.insert(key);
                    }
                }
            }
            if stamp.sequence > tbl.watermark {
                tbl.watermark = stamp.sequence;
            }
        }
        self.push_deferred_drops(drops);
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
                let (dropped_srv, prep) = {
                    let tbl = self.tables.entry(table.clone()).or_default();
                    if tbl
                        .records
                        .get(&id)
                        .and_then(|c| c.server())
                        .is_some_and(|existing| sequence > 0 && sequence <= existing.version)
                    {
                        return false;
                    }
                    let rev = alloc_next_server_rev(&mut self.next_server_rev);
                    let cell = tbl.records.entry(id.clone()).or_default();
                    let dropped_srv = cell.set_server(
                        ServerRecord::from_row(EntityRow::new(id.clone(), fields, sequence)),
                        rev,
                    );
                    let prep = cell.prepare_recompute_job(&table, &id);
                    (dropped_srv, prep)
                };
                self.push_deferred_drop_opt(dropped_srv);
                let mut jobs = Vec::new();
                self.record_recompute_prep(&mut jobs, prep);
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
                self.mark_record_dirty(&table, &id);
                self.apply_recompute_jobs_inline(jobs);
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
                let next_rev = self.next_server_rev.wrapping_add(1).max(1);
                let patched = {
                    let Some(cell) = self
                        .tables
                        .get_mut(&table)
                        .and_then(|tbl| tbl.records.get_mut(&id))
                    else {
                        return false;
                    };
                    cell.patch_server_fields(next_rev, &patch, sequence)
                        .map(|old_typed| (old_typed, cell.prepare_recompute_job(&table, &id)))
                };
                let Some((old_typed, prep)) = patched else {
                    return false;
                };
                self.next_server_rev = next_rev;
                self.push_deferred_drop_opt(old_typed);
                let mut jobs = Vec::new();
                self.record_recompute_prep(&mut jobs, prep);
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
                self.mark_record_dirty(&table, &id);
                self.apply_recompute_jobs_inline(jobs);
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
                let (dropped_srv, prep) = {
                    let tbl = self.tables.entry(table.clone()).or_default();
                    if tbl
                        .records
                        .get(&id)
                        .and_then(|c| c.server())
                        .is_some_and(|existing| sequence > 0 && sequence <= existing.version)
                    {
                        return false;
                    }
                    self.deletion_watermarks
                        .entry(key.clone())
                        .and_modify(|w| *w = (*w).max(sequence))
                        .or_insert(sequence);
                    let rev = alloc_next_server_rev(&mut self.next_server_rev);
                    let cell = tbl.records.entry(id.clone()).or_default();
                    let dropped_srv = cell.set_server(
                        ServerRecord::from_row(EntityRow::tombstone(id.clone(), sequence)),
                        rev,
                    );
                    let prep = cell.prepare_recompute_job(&table, &id);
                    (dropped_srv, prep)
                };
                self.push_deferred_drop_opt(dropped_srv);
                let mut jobs = Vec::new();
                self.record_recompute_prep(&mut jobs, prep);
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
                self.mark_record_dirty(&table, &id);
                self.apply_recompute_jobs_inline(jobs);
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
        let mut jobs = Vec::new();
        let accepted =
            self.commit_server_row_inner(table.into(), row, stamp, &mut changed, &mut jobs);
        self.apply_recompute_jobs_inline(jobs);
        self.notify_changed(&changed);
        accepted
    }

    pub(super) fn commit_server_row_inner(
        &mut self,
        table: String,
        row: EntityRow,
        stamp: Option<SnapshotStamp>,
        changed: &mut BTreeSet<RecordKey>,
        jobs: &mut Vec<EntityRecomputeJob>,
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
        let (dropped_srv, prep) = {
            let tbl = self.tables.entry(table.clone()).or_default();
            let accept = tbl
                .records
                .get(&id)
                .and_then(|c| c.server())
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
            let rev = alloc_next_server_rev(&mut self.next_server_rev);
            let cell = tbl.records.entry(id.clone()).or_default();
            let dropped_srv = cell.set_server(ServerRecord::from_row(row), rev);
            let prep = cell.prepare_recompute_job(&table, &id);
            (dropped_srv, prep)
        };
        self.push_deferred_drop_opt(dropped_srv);
        self.record_recompute_prep(jobs, prep);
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
}
