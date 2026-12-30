//! Normalized relational and typed entity cache ([`EntityCache`]) and thread-safe [`EntityStore`]
//! with per-table [`TableState`] storage, zero-allocation warm typed reads, non-mutating
//! optimistic overlay patches, atomic `SnapshotStamp` watermarks, durable deletion watermarks
//! surviving tombstone GC, record- and table-level subscriptions, and atomic `tmp:` -> server ID
//! promotion.

mod cell;
mod overlay;
mod payload;
mod queue;
mod server_ops;
mod snapshot;
pub mod store;
pub mod table;
pub mod tx;
mod typed;
pub mod types;
pub mod value;
mod watch;

use core::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};

use crate::types::{MutationId, Shared, SharedAny};

pub use self::store::EntityStore;
pub use self::table::{
    EntityDirtyBatch, EntityRecordStatus, TableChangeCallback, TableSubId, TempIdPromotion,
};
pub use self::tx::{EntityOptimisticHandle, EntityOptimisticTx};
pub use self::types::{
    advance_mutation_id_floor, apply_field_patch, next_mutation_id, EntityChangeCallback,
    EntityRow, EntitySubId, MutationKind, OptimisticOverlay, OverlayKind, RealtimeRowPatch,
    SnapshotStamp, TableSnapshotBatch,
};
pub use self::value::{
    decode_field_map, decode_field_patch, encode_field_map, encode_field_patch, Entity, EntityId,
    EntityRecord, EntityValue, FieldMap, FieldOp, FieldPatch, RecordKey, MAX_ENTITY_VALUE_DEPTH,
    TEMP_ID_PREFIX,
};
pub use self::watch::TableWatch;

pub(crate) use self::table::PendingNotifications;
use self::table::{
    dedup_latest_recompute_jobs, dedup_latest_recompute_jobs_collecting, fold_entity_recompute_job,
    upsert_recompute_job, EntityRecomputeJob, OverlayTargets, SubEntry, TableState, TableSubEntry,
};
use self::watch::Watches;

/// Unified relational & typed entity cache keeping server-committed truth strictly separated
/// from per-record optimistic overlays, with durable deletion watermarks, zero-alloc warm typed
/// reads, record/table subscriptions, and single-notify per-transaction fanout.
#[derive(Default)]
pub struct EntityCache {
    pub(super) tables: BTreeMap<String, TableState>,
    /// Durable per-record deletion watermarks retained even after physical tombstone GC so older
    /// realtime upserts can never resurrect a deleted row.
    pub(super) deletion_watermarks: BTreeMap<RecordKey, u64>,
    pub(super) overlay_index: BTreeMap<MutationId, OverlayTargets>,
    pub(super) total_overlays: usize,
    next_sub_id: u64,
    pub(super) subs_by_id: BTreeMap<EntitySubId, SubEntry>,
    pub(super) subs_by_record: BTreeMap<RecordKey, Vec<EntitySubId>>,
    next_table_sub_id: u64,
    pub(super) table_subs_by_id: BTreeMap<TableSubId, TableSubEntry>,
    pub(super) table_subs_by_name: BTreeMap<String, Vec<TableSubId>>,
    pub(super) dirty_records: Vec<(String, EntityId)>,
    pub(super) dirty_tables: Vec<String>,
    pub(super) pending_temp_promotions: Vec<TempIdPromotion>,
    /// A record got another id. Any table can have been asked for what refers to it by the first one.
    pub(super) has_renamed: bool,
    pub(super) outbox_dirty: bool,
    pub(super) defer_notifications: bool,
    pub(super) deferred: PendingNotifications,
    pub(super) deferred_jobs: Vec<EntityRecomputeJob>,
    pub(super) empty_typed_lists: Vec<(TypeId, SharedAny)>,
    pub(super) snapshot_stamp: SnapshotStamp,
    pub(super) next_server_rev: u64,
    watches: Watches,
}

impl core::fmt::Debug for EntityCache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("EntityCache")
            .field("tables", &self.tables.len())
            .field("overlays", &self.total_overlays)
            .field("subscriptions", &self.subs_by_id.len())
            .field("table_subscriptions", &self.table_subs_by_id.len())
            .field("snapshot_stamp", &self.snapshot_stamp)
            .finish()
    }
}

impl EntityCache {
    /// Creates an empty entity cache at [`SnapshotStamp::default`].
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn new_deferred() -> Self {
        Self {
            defer_notifications: true,
            ..Self::default()
        }
    }

    pub(crate) fn take_deferred_notifications(&mut self) -> PendingNotifications {
        core::mem::take(&mut self.deferred)
    }

    #[inline]
    pub(super) fn alloc_server_rev(&mut self) -> u64 {
        alloc_next_server_rev(&mut self.next_server_rev)
    }

    #[inline]
    pub(super) fn push_deferred_drop(&mut self, val: SharedAny) {
        if self.defer_notifications {
            self.deferred.deferred_drops.push(val);
        }
    }

    #[inline]
    pub(super) fn push_deferred_drop_opt(&mut self, val: Option<SharedAny>) {
        if let Some(any) = val {
            self.push_deferred_drop(any);
        }
    }

    #[inline]
    pub(super) fn push_deferred_drops(&mut self, mut drops: Vec<SharedAny>) {
        if self.defer_notifications {
            self.deferred.deferred_drops.append(&mut drops);
        }
    }

    #[inline]
    pub(crate) fn drain_deferred_drops_into(&mut self, out: &mut Vec<SharedAny>) {
        out.append(&mut self.deferred.deferred_drops);
    }

    #[inline]
    pub(crate) fn take_deferred_drops(&mut self) -> Vec<SharedAny> {
        core::mem::take(&mut self.deferred.deferred_drops)
    }

    pub(super) fn record_recompute_prep(
        &mut self,
        jobs: &mut Vec<EntityRecomputeJob>,
        prep: (Option<EntityRecomputeJob>, Option<SharedAny>),
    ) {
        let (job, replaced) = prep;
        self.push_deferred_drop_opt(replaced);
        if let Some(job) = job {
            if self.defer_notifications {
                upsert_recompute_job(jobs, job, &mut self.deferred.deferred_drops);
            } else {
                let mut ignored = Vec::new();
                upsert_recompute_job(jobs, job, &mut ignored);
            }
        }
    }

    pub(crate) fn prepare_recompute_for_key(
        &mut self,
        table: &str,
        id: &EntityId,
        jobs: &mut Vec<EntityRecomputeJob>,
    ) {
        let prep = match self
            .tables
            .get_mut(table)
            .and_then(|t| t.records.get_mut(id))
        {
            Some(cell) => cell.prepare_recompute_job(table, id),
            None => return,
        };
        self.record_recompute_prep(jobs, prep);
    }

    pub(crate) fn take_deferred_jobs(&mut self) -> Vec<EntityRecomputeJob> {
        let raw = core::mem::take(&mut self.deferred_jobs);
        if raw.is_empty() {
            return raw;
        }
        let deduped = if self.defer_notifications {
            dedup_latest_recompute_jobs_collecting(raw, &mut self.deferred.deferred_drops)
        } else {
            dedup_latest_recompute_jobs(raw)
        };
        let mut active = Vec::with_capacity(deduped.len());
        for job in deduped {
            let matches = self
                .tables
                .get(&job.key.table)
                .and_then(|t| t.records.get(&job.key.id))
                .is_some_and(|c| c.optimistic_rev == job.rev);
            if matches {
                active.push(job);
            } else if self.defer_notifications {
                job.drain_shared_any(&mut self.deferred.deferred_drops);
            }
        }
        active
    }

    pub(crate) fn has_dirty(&self) -> bool {
        !self.dirty_records.is_empty()
            || !self.dirty_tables.is_empty()
            || !self.pending_temp_promotions.is_empty()
            || self.outbox_dirty
    }

    /// Marks outbox summary / offline / undo state dirty so reactive UI hooks wake on next drain.
    #[inline]
    pub(crate) fn mark_outbox_dirty(&mut self) {
        self.outbox_dirty = true;
    }

    /// Marks `(table, id)`'s record status dirty without invalidating table list caches (used when
    /// an outbox mutation changes status between `Pending`/`InFlight`/`Failed` on that record).
    pub(crate) fn mark_record_status_dirty(&mut self, table: &str, id: &EntityId) {
        if let Some(tbl) = self.tables.get_mut(table)
            && let Some(cell) = tbl.records.get_mut(id)
        {
            cell.bump_version();
            if !cell.dirty {
                cell.dirty = true;
                self.dirty_records.push((table.to_owned(), id.clone()));
            }
            return;
        }
        if !self
            .dirty_records
            .iter()
            .any(|(t, rid)| t == table && rid == id)
        {
            self.dirty_records.push((table.to_owned(), id.clone()));
        }
    }

    /// Drops every cached server table, table watermark, durable deletion watermark, and
    /// optimistic overlay, resetting [`Self::snapshot_stamp`] to default while keeping active
    /// record and table subscriptions registered and notifying each subscriber once.
    pub fn clear(&mut self) {
        let mut changed: BTreeSet<RecordKey> = self.subs_by_record.keys().cloned().collect();
        let mut changed_tables: BTreeSet<String> =
            self.table_subs_by_name.keys().cloned().collect();
        for (tbl_name, tbl) in &self.tables {
            changed_tables.insert(tbl_name.clone());
            for id in tbl.records.keys() {
                self.watches.note(tbl_name, id);
                changed.insert(RecordKey::new(tbl_name.clone(), id.clone()));
            }
        }
        if self.defer_notifications {
            for (_, mut tbl) in core::mem::take(&mut self.tables) {
                if let Some((_, _, _, list_any)) = tbl.cached_typed_list.take() {
                    self.deferred.deferred_drops.push(list_any);
                }
                for (_, cell) in tbl.records {
                    cell.drain_all_typed_any(&mut self.deferred.deferred_drops);
                }
            }
            for job in self.deferred_jobs.drain(..) {
                job.drain_shared_any(&mut self.deferred.deferred_drops);
            }
        } else {
            self.tables.clear();
            self.deferred_jobs.clear();
        }
        self.deletion_watermarks.clear();
        self.overlay_index.clear();
        self.total_overlays = 0;
        self.pending_temp_promotions.clear();
        self.snapshot_stamp = SnapshotStamp::default();
        self.dirty_records.clear();
        self.dirty_tables.clear();
        self.outbox_dirty = true;
        for key in &changed {
            self.dirty_records.push((key.table.clone(), key.id.clone()));
        }
        for tbl in &changed_tables {
            self.dirty_tables.push(tbl.clone());
        }
        self.notify_changed_with_tables(&changed, &changed_tables);
    }

    /// Returns the highest server [`SnapshotStamp`] applied across all tables.
    #[inline]
    pub const fn snapshot_stamp(&self) -> SnapshotStamp {
        self.snapshot_stamp
    }

    /// Returns the last snapshot sequence watermark applied to `table` (zero allocations).
    #[inline]
    pub fn table_watermark(&self, table: &str) -> u64 {
        self.tables.get(table).map_or(0, |t| t.watermark)
    }

    /// Returns the monotonic version of `(table, id)` (`0` if absent; zero allocations).
    #[inline]
    pub fn record_version(&self, table: &str, id: &str) -> u32 {
        self.tables
            .get(table)
            .and_then(|t| t.records.get(id))
            .map_or(0, |c| c.record_version)
    }

    /// Returns the monotonic version of `table` (`0` if absent; zero allocations).
    #[inline]
    pub fn table_version(&self, table: &str) -> u32 {
        self.tables.get(table).map_or(0, |t| t.table_version)
    }

    /// Returns the durable deletion watermark for `key`, if any (survives physical tombstone GC).
    #[inline]
    pub fn deletion_watermark(&self, key: &RecordKey) -> Option<u64> {
        self.deletion_watermarks.get(key).copied()
    }

    /// Returns the total number of active optimistic overlays (zero allocations).
    #[inline]
    pub const fn overlay_count(&self) -> usize {
        self.total_overlays
    }

    /// Returns the total number of live effective records across all tables (server non-tombstone
    /// records plus optimistic inserts minus optimistic deletes; zero heap allocations).
    #[inline]
    pub fn record_count(&self) -> usize {
        self.tables
            .values()
            .flat_map(|tbl| tbl.records.values())
            .filter(|cell| cell.is_effectively_live())
            .count()
    }

    /// Returns `true` when no live effective records exist across any table (zero heap
    /// allocations).
    #[inline]
    pub fn is_empty(&self) -> bool {
        !self
            .tables
            .values()
            .flat_map(|tbl| tbl.records.values())
            .any(cell::RecordCell::is_effectively_live)
    }

    /// Returns zero-allocation overlay status for `(table, id)`.
    #[inline]
    pub fn record_overlay_status(&self, table: &str, id: &str) -> EntityRecordStatus {
        match self.tables.get(table).and_then(|t| t.records.get(id)) {
            Some(cell) => cell.overlay_status(id),
            None => EntityRecordStatus {
                is_temp: id.starts_with(TEMP_ID_PREFIX),
                ..EntityRecordStatus::default()
            },
        }
    }

    /// Drains all coalesced dirty record versions, dirty table versions, and `tmp:` promotions
    /// since the last drain into `out` (zero heap allocations in steady state when reusing `out`).
    pub fn drain_dirty(&mut self, out: &mut EntityDirtyBatch) {
        out.clear();
        for (table, id) in self.dirty_records.drain(..) {
            let ver = if let Some(tbl) = self.tables.get_mut(&table)
                && let Some(cell) = tbl.records.get_mut(&id)
            {
                cell.dirty = false;
                cell.record_version
            } else {
                0
            };
            out.dirty_records.push((table, id, ver));
        }
        for table in self.dirty_tables.drain(..) {
            let ver = if let Some(tbl) = self.tables.get_mut(&table) {
                tbl.dirty = false;
                tbl.table_version
            } else {
                0
            };
            out.dirty_tables.push((table, ver));
        }
        out.temp_promotions
            .append(&mut self.pending_temp_promotions);
        out.outbox_dirty = self.outbox_dirty;
        self.outbox_dirty = false;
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

    /// Subscribes to all changes in `table` with an optional change callback, returning a stable
    /// [`TableSubId`].
    pub fn subscribe_table(
        &mut self,
        table: impl Into<String>,
        on_change: Option<TableChangeCallback>,
    ) -> TableSubId {
        let table = table.into();
        self.next_table_sub_id = self.next_table_sub_id.wrapping_add(1).max(1);
        let sub_id = TableSubId(self.next_table_sub_id);
        self.table_subs_by_name
            .entry(table.clone())
            .or_default()
            .push(sub_id);
        self.table_subs_by_id
            .insert(sub_id, TableSubEntry { table, on_change });
        sub_id
    }

    /// Unsubscribes table subscription `sub_id`. Returns `true` if the handle was active.
    pub fn unsubscribe_table(&mut self, sub_id: TableSubId) -> bool {
        let Some(entry) = self.table_subs_by_id.remove(&sub_id) else {
            return false;
        };
        if let Some(list) = self.table_subs_by_name.get_mut(&entry.table) {
            list.retain(|id| *id != sub_id);
            if list.is_empty() {
                self.table_subs_by_name.remove(&entry.table);
            }
        }
        true
    }

    /// Returns the active subscriber count for `table` (zero allocations).
    #[inline]
    pub fn table_subscriber_count(&self, table: &str) -> usize {
        self.table_subs_by_name.get(table).map_or(0, Vec::len)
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

    pub(super) fn mark_record_dirty(&mut self, table: &str, id: &EntityId) {
        self.watches.note(table, id);
        let evicted = if let Some(tbl) = self.tables.get_mut(table) {
            let evicted = tbl.bump_version();
            if !tbl.dirty {
                tbl.dirty = true;
                self.dirty_tables.push(table.to_owned());
            }
            if let Some(cell) = tbl.records.get_mut(id) {
                cell.bump_version();
                if !cell.dirty {
                    cell.dirty = true;
                    self.dirty_records.push((table.to_owned(), id.clone()));
                }
            } else {
                self.dirty_records.push((table.to_owned(), id.clone()));
            }
            evicted
        } else {
            None
        };
        self.push_deferred_drop_opt(evicted);
    }

    pub(super) fn notify_changed(&mut self, changed: &BTreeSet<RecordKey>) {
        if changed.is_empty() {
            return;
        }
        let mut tables: BTreeSet<String> = changed.iter().map(|k| k.table.clone()).collect();
        if core::mem::take(&mut self.has_renamed) {
            tables.extend(self.table_subs_by_name.keys().cloned());
        }
        self.notify_changed_with_tables(changed, &tables);
    }

    fn notify_changed_with_tables(
        &mut self,
        changed: &BTreeSet<RecordKey>,
        changed_tables: &BTreeSet<String>,
    ) {
        if self.subs_by_id.is_empty() && self.table_subs_by_id.is_empty() {
            return;
        }
        let mut batch = PendingNotifications::default();
        if !self.subs_by_id.is_empty() && !changed.is_empty() {
            let mut notified_subs = BTreeSet::new();
            for key in changed {
                if let Some(sub_ids) = self.subs_by_record.get(key) {
                    for &sub_id in sub_ids {
                        if notified_subs.insert(sub_id)
                            && let Some(cb) =
                                self.subs_by_id.get(&sub_id).and_then(|e| e.on_change.as_ref())
                        {
                            batch.record_cbs.push((Shared::clone(cb), key.clone()));
                        }
                    }
                }
            }
        }
        if !self.table_subs_by_id.is_empty() && !changed_tables.is_empty() {
            let mut notified_tbl_subs = BTreeSet::new();
            for table in changed_tables {
                if let Some(sub_ids) = self.table_subs_by_name.get(table) {
                    for &sub_id in sub_ids {
                        if notified_tbl_subs.insert(sub_id)
                            && let Some(cb) = self
                                .table_subs_by_id
                                .get(&sub_id)
                                .and_then(|e| e.on_change.as_ref())
                        {
                            batch.table_cbs.push((Shared::clone(cb), table.clone()));
                        }
                    }
                }
            }
        }
        if batch.is_empty() {
            return;
        }
        if self.defer_notifications {
            self.deferred.record_cbs.extend(batch.record_cbs);
            self.deferred.table_cbs.extend(batch.table_cbs);
        } else {
            batch.fire();
        }
    }

    pub(super) fn notify_one(&mut self, key: &RecordKey) {
        let mut set = BTreeSet::new();
        set.insert(key.clone());
        self.notify_changed(&set);
    }

    pub(crate) fn apply_recompute_jobs_inline(&mut self, jobs: Vec<EntityRecomputeJob>) {
        if jobs.is_empty() {
            return;
        }
        if self.defer_notifications {
            for job in jobs {
                upsert_recompute_job(
                    &mut self.deferred_jobs,
                    job,
                    &mut self.deferred.deferred_drops,
                );
            }
            return;
        }
        for job in dedup_latest_recompute_jobs(jobs) {
            let result = fold_entity_recompute_job(&job);
            if let Some(tbl) = self.tables.get_mut(&job.key.table)
                && let Some(cell) = tbl.records.get_mut(&job.key.id)
                && cell.optimistic_rev == job.rev
            {
                drop(cell.set_folded(result));
                self.mark_record_dirty(&job.key.table, &job.key.id);
            }
        }
    }
}

#[inline]
pub(super) fn alloc_next_server_rev(counter: &mut u64) -> u64 {
    *counter = counter.wrapping_add(1).max(1);
    *counter
}
