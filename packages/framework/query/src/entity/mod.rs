//! Normalized relational entity cache ([`EntityCache`]) with per-record indexed non-mutating
//! optimistic overlay patches, per-table/multi-table atomic `SnapshotStamp` watermarks,
//! durable deletion watermarks surviving tombstone GC, stable [`EntitySubId`] subscription
//! handles with single-notification-per-transaction fanout, and atomic `tmp:` -> server ID
//! foreign-key rewriting.

mod overlay;
pub mod types;
pub mod value;

use std::collections::{BTreeMap, BTreeSet};

use crate::types::MutationId;

pub use self::types::{
    advance_mutation_id_floor, apply_field_patch, next_mutation_id, EntityChangeCallback,
    EntityRow, EntitySubId, OptimisticOverlay, OverlayKind, RealtimeRowPatch, SnapshotStamp,
    TableSnapshotBatch,
};
pub use self::value::{
    decode_field_map, decode_field_patch, encode_field_map, encode_field_patch, EntityId,
    EntityRecord, EntityValue, FieldMap, FieldOp, FieldPatch, RecordKey, MAX_ENTITY_VALUE_DEPTH,
    TEMP_ID_PREFIX,
};

struct SubEntry {
    key: RecordKey,
    on_change: Option<EntityChangeCallback>,
}

/// Normalized relational entity store keeping server-committed truth strictly separated from
/// per-record indexed optimistic overlays, with durable deletion watermarks and single-notify
/// per-transaction subscription handles.
#[derive(Default)]
pub struct EntityCache {
    server_tables: BTreeMap<String, BTreeMap<EntityId, EntityRow>>,
    table_watermarks: BTreeMap<String, u64>,
    /// Durable per-record deletion watermarks retained even after physical tombstone GC so older
    /// realtime upserts can never resurrect a deleted row.
    deletion_watermarks: BTreeMap<RecordKey, u64>,
    overlays_by_record: BTreeMap<RecordKey, Vec<OptimisticOverlay>>,
    overlay_record_by_id: BTreeMap<MutationId, RecordKey>,
    next_sub_id: u64,
    subs_by_id: BTreeMap<EntitySubId, SubEntry>,
    subs_by_record: BTreeMap<RecordKey, Vec<EntitySubId>>,
    snapshot_stamp: SnapshotStamp,
}

impl core::fmt::Debug for EntityCache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("EntityCache")
            .field("tables", &self.server_tables.len())
            .field("overlays", &self.overlay_record_by_id.len())
            .field("subscriptions", &self.subs_by_id.len())
            .field("snapshot_stamp", &self.snapshot_stamp)
            .finish()
    }
}

impl EntityCache {
    /// Creates an empty relational entity cache at [`SnapshotStamp::default`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops every cached server table, table watermark, durable deletion watermark, and
    /// optimistic overlay, resetting [`Self::snapshot_stamp`] to default while keeping active
    /// record subscriptions registered and notifying each subscribed record once.
    ///
    /// On account sign-out / user switch, call this alongside [`crate::QueryClient::clear`] and
    /// [`crate::MutationQueue::clear`] (or [`crate::MutationQueue::clear_persisted`]).
    pub fn clear(&mut self) {
        self.server_tables.clear();
        self.table_watermarks.clear();
        self.deletion_watermarks.clear();
        self.overlays_by_record.clear();
        self.overlay_record_by_id.clear();
        self.snapshot_stamp = SnapshotStamp::default();
        if !self.subs_by_record.is_empty() {
            let changed: BTreeSet<RecordKey> = self.subs_by_record.keys().cloned().collect();
            self.notify_changed(&changed);
        }
    }

    /// Returns the highest server [`SnapshotStamp`] applied across all tables.
    #[inline]
    pub const fn snapshot_stamp(&self) -> SnapshotStamp {
        self.snapshot_stamp
    }

    /// Returns the last snapshot sequence watermark applied to `table`.
    #[inline]
    pub fn table_watermark(&self, table: &str) -> u64 {
        self.table_watermarks.get(table).copied().unwrap_or(0)
    }

    /// Returns the durable deletion watermark for `key`, if any (survives physical tombstone GC).
    #[inline]
    pub fn deletion_watermark(&self, key: &RecordKey) -> Option<u64> {
        self.deletion_watermarks.get(key).copied()
    }

    /// Returns the total number of active optimistic overlays (zero allocations).
    #[inline]
    pub fn overlay_count(&self) -> usize {
        self.overlay_record_by_id.len()
    }

    /// Subscribes to `key` with an optional change callback, returning a stable [`EntitySubId`]
    /// that survives atomic `tmp:` -> server ID rewrites cleanly.
    pub fn subscribe_record(
        &mut self,
        key: RecordKey,
        on_change: Option<EntityChangeCallback>,
    ) -> EntitySubId {
        self.next_sub_id = self.next_sub_id.wrapping_add(1).max(1);
        let sub_id = EntitySubId(self.next_sub_id);
        self.subs_by_record
            .entry(key.clone())
            .or_default()
            .push(sub_id);
        self.subs_by_id.insert(sub_id, SubEntry { key, on_change });
        sub_id
    }

    /// Unsubscribes `sub_id` regardless of whether its target key was rewritten from `tmp:` to a
    /// server ID. Returns `true` if the handle was active.
    pub fn unsubscribe_record(&mut self, sub_id: EntitySubId) -> bool {
        let Some(entry) = self.subs_by_id.remove(&sub_id) else {
            return false;
        };
        if let Some(list) = self.subs_by_record.get_mut(&entry.key) {
            list.retain(|id| *id != sub_id);
            if list.is_empty() {
                self.subs_by_record.remove(&entry.key);
            }
        }
        true
    }

    /// Returns the active subscriber count for `key` (zero allocations).
    #[inline]
    pub fn subscriber_count(&self, key: &RecordKey) -> usize {
        self.subs_by_record.get(key).map_or(0, Vec::len)
    }

    /// Returns the total number of active record subscriptions across all tables (zero allocs).
    #[inline]
    pub fn total_subscription_count(&self) -> usize {
        self.subs_by_id.len()
    }

    pub(super) fn notify_changed(&self, changed: &BTreeSet<RecordKey>) {
        if self.subs_by_id.is_empty() || changed.is_empty() {
            return;
        }
        let mut notified_subs = BTreeSet::new();
        for key in changed {
            if let Some(sub_ids) = self.subs_by_record.get(key) {
                for &sub_id in sub_ids {
                    if notified_subs.insert(sub_id)
                        && let Some(cb) = self.subs_by_id.get(&sub_id).and_then(|e| e.on_change.as_ref())
                    {
                        cb(key);
                    }
                }
            }
        }
    }

    pub(super) fn notify_one(&self, key: &RecordKey) {
        if let Some(sub_ids) = self.subs_by_record.get(key) {
            for &sub_id in sub_ids {
                if let Some(cb) = self.subs_by_id.get(&sub_id).and_then(|e| e.on_change.as_ref()) {
                    cb(key);
                }
            }
        }
    }

    /// Garbage-collects unsubscribed server rows and physical tombstones at `version <= max_seq`
    /// while **preserving `deletion_watermarks`** so older realtime upserts can never resurrect a
    /// deleted row. Returns evicted physical row count.
    pub fn gc_unreferenced(&mut self, max_tombstone_seq: u64) -> usize {
        let mut evicted = 0usize;
        for (table, tbl) in &mut self.server_tables {
            let mut to_remove = Vec::new();
            for (id, row) in tbl.iter() {
                let key = RecordKey::new(table.clone(), id.clone());
                if self.subs_by_record.contains_key(&key)
                    || self.overlays_by_record.contains_key(&key)
                {
                    continue;
                }
                if row.deleted {
                    if row.version <= max_tombstone_seq {
                        self.deletion_watermarks
                            .entry(key)
                            .and_modify(|w| *w = (*w).max(row.version))
                            .or_insert(row.version);
                        to_remove.push(id.clone());
                    }
                } else {
                    to_remove.push(id.clone());
                }
            }
            for id in to_remove {
                tbl.remove(&id);
                evicted += 1;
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
        let tbl = self.server_tables.entry(table.clone()).or_default();
        let mut seen_ids = BTreeSet::new();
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
                .get(&row.id)
                .is_none_or(|existing| row.version >= existing.version);
            if accept {
                if row.deleted {
                    self.deletion_watermarks
                        .entry(key.clone())
                        .and_modify(|w| *w = (*w).max(row.version))
                        .or_insert(row.version);
                }
                tbl.insert(row.id.clone(), row);
                changed.insert(key);
            }
        }
        if replace_table {
            for (id, row) in tbl.iter_mut() {
                if !seen_ids.contains(id) && row.version <= stamp.sequence {
                    row.fields.clear();
                    row.deleted = true;
                    row.version = row.version.max(stamp.sequence);
                    let key = RecordKey::new(table.clone(), id.clone());
                    self.deletion_watermarks
                        .entry(key.clone())
                        .and_modify(|w| *w = (*w).max(row.version))
                        .or_insert(row.version);
                    changed.insert(key);
                }
            }
        }
        if stamp.sequence > watermark {
            self.table_watermarks.insert(table, stamp.sequence);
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
                let tbl = self.server_tables.entry(table).or_default();
                if tbl
                    .get(&id)
                    .is_some_and(|existing| sequence > 0 && sequence <= existing.version)
                {
                    return false;
                }
                tbl.insert(id.clone(), EntityRow::new(id, fields, sequence));
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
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
                let Some(row) = self
                    .server_tables
                    .get_mut(&table)
                    .and_then(|tbl| tbl.get_mut(&id))
                else {
                    return false;
                };
                if row.deleted || (sequence > 0 && sequence <= row.version) {
                    return false;
                }
                apply_field_patch(&mut row.fields, &patch);
                row.version = row.version.max(sequence);
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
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
                let tbl = self.server_tables.entry(table).or_default();
                if tbl
                    .get(&id)
                    .is_some_and(|existing| sequence > 0 && sequence <= existing.version)
                {
                    return false;
                }
                self.deletion_watermarks
                    .entry(key.clone())
                    .and_modify(|w| *w = (*w).max(sequence))
                    .or_insert(sequence);
                tbl.insert(id.clone(), EntityRow::tombstone(id, sequence));
                if sequence > self.snapshot_stamp.sequence {
                    self.snapshot_stamp.sequence = sequence;
                }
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
        let key = RecordKey::new(table.clone(), row.id.clone());
        if row.version > 0
            && self
                .deletion_watermarks
                .get(&key)
                .is_some_and(|&del| row.version < del || (!row.deleted && row.version == del))
        {
            return false;
        }
        let tbl = self.server_tables.entry(table).or_default();
        let accept = tbl
            .get(&row.id)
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
        tbl.insert(row.id.clone(), row);
        if let Some(st) = stamp
            && st.sequence > self.snapshot_stamp.sequence
        {
            self.snapshot_stamp = st;
        }
        changed.insert(key);
        true
    }

    /// Returns the pure server-committed live row (zero allocations, ignoring overlays).
    pub fn server_row(&self, table: &str, id: &EntityId) -> Option<&EntityRow> {
        self.server_tables
            .get(table)
            .and_then(|tbl| tbl.get(id))
            .filter(|row| !row.deleted)
    }

    /// Returns the raw server row including tombstones (zero allocations).
    pub fn server_row_raw(&self, table: &str, id: &EntityId) -> Option<&EntityRow> {
        self.server_tables.get(table).and_then(|tbl| tbl.get(id))
    }

    /// Borrows a scalar field directly from the server baseline without allocating.
    #[inline]
    pub fn server_field(&self, table: &str, id: &EntityId, field: &str) -> Option<&EntityValue> {
        self.server_row(table, id)?.fields.get(field)
    }
}
