//! Per-table [`TableState`], lock-free typed overlay recomputation jobs, table-level
//! subscriptions, record status snapshots, and zero-alloc dirty batch types for
//! [`super::EntityCache`] and [`super::EntityStore`].

use core::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};

use crate::types::{Shared, SharedAny};

use super::cell::RecordCell;
use super::payload::{TypedPatchFn, TypedValue};
use super::types::{EntityChangeCallback, EntityRow, OverlayKind};
use super::value::{EntityId, FieldMap, RecordKey};

/// Stable table-level subscription handle returned by [`super::EntityCache::subscribe_table`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TableSubId(pub u64);

/// Callback invoked at most once per transaction when any record in a subscribed table changes.
#[cfg(not(target_arch = "wasm32"))]
pub type TableChangeCallback = Shared<dyn Fn(&str) + Send + Sync + 'static>;

/// Callback invoked at most once per transaction when any record in a subscribed table changes.
#[cfg(target_arch = "wasm32")]
pub type TableChangeCallback = Shared<dyn Fn(&str) + 'static>;

/// Effective optimistic and outbox status of a single entity record for UI pending/error badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct EntityRecordStatus {
    /// `true` while one or more optimistic overlays or queued outbox mutations affect this record.
    pub is_optimistic: bool,
    /// Count of `Pending` or `InFlight` outbox mutations targeting this record.
    pub pending_mutations: u32,
    /// Count of `Failed` or `TerminalFailed` outbox mutations targeting this record.
    pub failed_mutations: u32,
    /// Count of `Conflicted` outbox mutations targeting this record.
    pub conflicted_mutations: u32,
    /// `true` when this record's effective ID is a client-generated `tmp:` identifier.
    pub is_temp: bool,
}

impl EntityRecordStatus {
    /// Returns `true` when this record has any failed or conflicted outbox mutations.
    #[inline]
    pub const fn has_error(&self) -> bool {
        self.failed_mutations > 0 || self.conflicted_mutations > 0
    }
}

/// Notification recorded in [`EntityDirtyBatch`] when an atomic `tmp:` -> server ID promotion
/// succeeds so reactive hooks bound to `tmp_id` can follow `server_id` seamlessly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TempIdPromotion {
    /// Table containing the promoted record.
    pub table: String,
    /// Previous temporary identifier (`tmp:...`).
    pub tmp_id: EntityId,
    /// Newly assigned server identifier.
    pub server_id: EntityId,
}

/// Coalesced dirty record, table, and `tmp:` promotion events drained from [`super::EntityCache`]
/// or [`super::EntityStore`].
///
/// Reusing one [`EntityDirtyBatch`] across drains allocates zero heap memory in steady state.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EntityDirtyBatch {
    /// Distinct `(table, id, record_version)` entries dirtied since the last drain.
    pub dirty_records: Vec<(String, EntityId, u32)>,
    /// Distinct `(table, table_version)` entries dirtied since the last drain.
    pub dirty_tables: Vec<(String, u32)>,
    /// Atomic `tmp:` -> server ID promotions recorded since the last drain.
    pub temp_promotions: Vec<TempIdPromotion>,
    /// `true` when outbox status, offline state, or undo/redo availability changed since last drain.
    pub outbox_dirty: bool,
}

impl EntityDirtyBatch {
    /// Creates an empty reusable dirty batch.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all drained entries while retaining underlying `Vec` capacities for zero-alloc reuse.
    #[inline]
    pub fn clear(&mut self) {
        self.dirty_records.clear();
        self.dirty_tables.clear();
        self.temp_promotions.clear();
        self.outbox_dirty = false;
    }

    /// Returns `true` when no records, tables, `tmp:` promotions, or outbox changes were recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.dirty_records.is_empty()
            && self.dirty_tables.is_empty()
            && self.temp_promotions.is_empty()
            && !self.outbox_dirty
    }
}

pub(crate) enum EntityRecomputeStep {
    Insert(TypedValue, Option<FieldMap>),
    Patch(TypeId, TypedPatchFn),
    Fields(OverlayKind),
}

/// Lock-free snapshot of a record's typed/relational baseline and ordered optimistic overlay
/// closures so [`super::EntityStore`] executes all user patch closures strictly outside its lock.
pub(crate) struct EntityRecomputeJob {
    pub(crate) key: RecordKey,
    pub(crate) rev: u16,
    pub(crate) base: Option<TypedValue>,
    pub(crate) base_row: Option<EntityRow>,
    pub(crate) steps: Vec<EntityRecomputeStep>,
}

impl EntityRecomputeJob {
    /// Moves any owned typed [`SharedAny`] payloads out of this job into `drops` so callers inside
    /// `CacheLock` never run entity `Drop` implementations while holding the lock.
    pub(crate) fn drain_shared_any(self, drops: &mut Vec<SharedAny>) {
        drops.extend(self.base.map(TypedValue::into_value));
        for step in self.steps {
            if let EntityRecomputeStep::Insert(value, _) = step {
                drops.push(value.into_value());
            }
        }
    }
}

/// Inserts `job` into `jobs`, replacing any earlier entry for the same [`RecordKey`] so at most
/// one (latest-revision) recompute job per record is queued, collecting any displaced `SharedAny`
/// values into `drops`.
pub(crate) fn upsert_recompute_job(
    jobs: &mut Vec<EntityRecomputeJob>,
    job: EntityRecomputeJob,
    drops: &mut Vec<SharedAny>,
) {
    if let Some(existing) = jobs.iter_mut().find(|j| j.key == job.key) {
        let old = core::mem::replace(existing, job);
        old.drain_shared_any(drops);
    } else {
        jobs.push(job);
    }
}

fn dedup_latest_recompute_jobs_with(
    jobs: Vec<EntityRecomputeJob>,
    mut drops: Option<&mut Vec<SharedAny>>,
) -> Vec<EntityRecomputeJob> {
    if jobs.len() <= 1 {
        return jobs;
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(jobs.len());
    for job in jobs.into_iter().rev() {
        if seen.insert(job.key.clone()) {
            out.push(job);
        } else if let Some(ref mut d) = drops {
            job.drain_shared_any(d);
        }
    }
    out.reverse();
    out
}

/// Deduplicates `jobs` by [`RecordKey`], retaining only the last (latest-revision) job per record
/// while preserving deterministic order.
pub(crate) fn dedup_latest_recompute_jobs(
    jobs: Vec<EntityRecomputeJob>,
) -> Vec<EntityRecomputeJob> {
    dedup_latest_recompute_jobs_with(jobs, None)
}

/// Deduplicates `jobs` by [`RecordKey`], moving displaced typed payloads into `drops`.
pub(crate) fn dedup_latest_recompute_jobs_collecting(
    jobs: Vec<EntityRecomputeJob>,
    drops: &mut Vec<SharedAny>,
) -> Vec<EntityRecomputeJob> {
    dedup_latest_recompute_jobs_with(jobs, Some(drops))
}

/// A record with all its overlays.
pub(crate) struct Folded {
    pub(crate) typed: Option<(TypeId, SharedAny)>,
    pub(crate) row: Option<EntityRow>,
    /// How many overlays that are.
    pub(crate) overlays: usize,
}

/// Writes into a row what a patch has changed. Fields that the type does not know stay.
fn write_back(row: &mut Option<EntityRow>, id: &EntityId, [before, after]: [FieldMap; 2]) {
    match row {
        Some(row) if !row.deleted => {
            row.fields.retain(|field, _| after.contains_key(field) || !before.contains_key(field));
            row.fields.extend(after.into_iter().filter(|(field, value)| before.get(field) != Some(value)));
        }
        _ => *row = Some(EntityRow::new(id.clone(), after, 0)),
    }
}

/// Folds all overlay steps in FIFO order outside the store lock.
pub(crate) fn fold_entity_recompute_job(job: &EntityRecomputeJob) -> Folded {
    let id = &job.key.id;
    let known = |value: &TypedValue| (value.type_id, Shared::clone(&value.value), value.to_fields_fn());
    let mut typed = job.base.as_ref().map(known);
    let mut row = job.base_row.clone();
    for step in &job.steps {
        match step {
            EntityRecomputeStep::Insert(value, fields) => {
                typed = Some(known(value));
                row = fields.clone().map(|fields| EntityRow::new(id.clone(), fields, 0));
            }
            EntityRecomputeStep::Patch(type_id, apply) => {
                let same_type = typed.as_ref().filter(|(current, ..)| current == type_id);
                let value = same_type.map(|(_, value, _)| value.as_ref() as &dyn Any);
                let Some(patched) = apply(value, row.as_ref().filter(|row| !row.deleted)) else {
                    continue;
                };
                let to_fields = patched.to_fields.or(same_type.and_then(|(.., to_fields)| *to_fields));
                let fields = patched.fields.or_else(|| {
                    let to_fields = to_fields?;
                    Some([to_fields(value?)?, to_fields(patched.value.as_ref())?])
                });
                if let Some(fields) = fields {
                    write_back(&mut row, id, fields);
                }
                typed = Some((*type_id, patched.value, to_fields));
            }
            EntityRecomputeStep::Fields(kind) => {
                typed = None;
                kind.apply_to(id, &mut row);
            }
        }
    }
    Folded {
        typed: typed.map(|(type_id, value, _)| (type_id, value)),
        row,
        overlays: job.steps.len(),
    }
}

/// Per-table container holding monotonic watermark, table version, record cells in deterministic
/// [`EntityId`] order, and a version-keyed cached typed list for zero-allocation warm list reads.
pub(crate) struct TableState {
    pub(crate) watermark: u64,
    pub(crate) table_version: u32,
    pub(crate) dirty: bool,
    pub(crate) records: BTreeMap<EntityId, RecordCell>,
    pub(crate) cached_typed_list: Option<(u32, TypeId, bool, SharedAny)>,
}

impl Default for TableState {
    fn default() -> Self {
        Self::new()
    }
}

impl TableState {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            watermark: 0,
            table_version: 1,
            dirty: false,
            records: BTreeMap::new(),
            cached_typed_list: None,
        }
    }

    /// Increments `table_version` and clears any cached typed list, returning the evicted list
    /// payload so lock-free callers can drop it strictly outside `CacheLock`.
    #[inline]
    pub(crate) fn bump_version(&mut self) -> Option<SharedAny> {
        self.table_version = self.table_version.wrapping_add(1).max(1);
        self.cached_typed_list.take().map(|(_, _, _, any)| any)
    }
}

pub(crate) struct SubEntry {
    pub(super) key: RecordKey,
    pub(super) on_change: Option<EntityChangeCallback>,
}

pub(crate) struct TableSubEntry {
    pub(super) table: String,
    pub(super) on_change: Option<TableChangeCallback>,
}

pub(crate) enum OverlayTargets {
    One(RecordKey),
    Many(Vec<RecordKey>),
}

impl OverlayTargets {
    pub(super) fn push_unique(&mut self, key: RecordKey) {
        match self {
            Self::One(existing) => {
                if *existing != key {
                    let prev = existing.clone();
                    *self = Self::Many(vec![prev, key]);
                }
            }
            Self::Many(list) => {
                if !list.contains(&key) {
                    list.push(key);
                }
            }
        }
    }

    pub(super) fn replace_key(&mut self, old: &RecordKey, new: &RecordKey) {
        match self {
            Self::One(existing) => {
                if existing == old {
                    *existing = new.clone();
                }
            }
            Self::Many(list) => {
                let mut has_new = false;
                for k in list.iter_mut() {
                    if k == old {
                        *k = new.clone();
                    }
                    if k == new {
                        has_new = true;
                    }
                }
                if has_new {
                    let mut deduped = Vec::with_capacity(list.len());
                    for k in list.drain(..) {
                        if !deduped.contains(&k) {
                            deduped.push(k);
                        }
                    }
                    *list = deduped;
                }
            }
        }
    }
}

/// Deferred record and table subscriber notifications and lock-free entity drops drained out of
/// [`super::EntityStore`]'s lock so user callbacks and entity `Drop` impls always execute strictly
/// outside the lock.
#[derive(Default)]
pub(crate) struct PendingNotifications {
    pub(super) record_cbs: Vec<(EntityChangeCallback, RecordKey)>,
    pub(super) table_cbs: Vec<(TableChangeCallback, String)>,
    pub(super) deferred_drops: Vec<SharedAny>,
}

impl PendingNotifications {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.record_cbs.is_empty() && self.table_cbs.is_empty()
    }

    pub(crate) fn fire(self) {
        drop(self.deferred_drops);
        for (cb, key) in self.record_cbs {
            cb(&key);
        }
        for (cb, table) in self.table_cbs {
            cb(&table);
        }
    }
}
