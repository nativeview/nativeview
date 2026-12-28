//! Per-table [`TableState`], unified relational/typed [`RecordCell`], lock-free typed overlay
//! recomputation jobs, table-level subscriptions, record status snapshots, and zero-alloc dirty
//! batch types for [`super::EntityCache`] and [`super::EntityStore`].

use core::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};

use crate::types::{downcast_shared, into_shared_any, MutationId, Shared, SharedAny};

use super::types::{apply_field_patch, EntityRow, OptimisticOverlay, OverlayKind};
use super::value::{Entity, EntityId, FieldMap, RecordKey, TEMP_ID_PREFIX};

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

/// Type-erased transform closure for one typed optimistic patch layer.
///
/// Receives the current typed value (if materialized) and the current relational [`EntityRow`]
/// (if backed by relational fields) so both `Entity` patches and `EntityRecord` patches over
/// field-backed rows fold strictly outside the store lock.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type TypedPatchFn = Shared<
    dyn Fn(Option<&dyn Any>, Option<&EntityRow>) -> Option<SharedAny> + Send + Sync + 'static,
>;

/// Type-erased transform closure for one typed optimistic patch layer.
#[cfg(target_arch = "wasm32")]
pub(crate) type TypedPatchFn =
    Shared<dyn Fn(Option<&dyn Any>, Option<&EntityRow>) -> Option<SharedAny> + 'static>;

/// Optional type-erased field serializer preserving relational consistency when a dual-payload
/// [`super::EntityRecord`] server baseline is patched via typed [`super::EntityStore::patch_server`].
pub(crate) type ToFieldsFn = fn(&dyn Any) -> Option<FieldMap>;

/// Copy-on-write typed entity box preserving `TypeId` and a type-specific `rewrite_temp_id`
/// function pointer so atomic `tmp:` promotions rewrite typed foreign keys even while UI snapshots
/// hold previous `Shared<E>` handles.
#[derive(Clone)]
pub(crate) struct TypedValue {
    pub(crate) type_id: TypeId,
    pub(crate) value: SharedAny,
    rewrite_fn: fn(&mut SharedAny, &EntityId, &EntityId) -> bool,
    pub(crate) to_fields_fn: Option<ToFieldsFn>,
}

fn rewrite_typed_any<E: Entity>(
    any: &mut SharedAny,
    tmp_id: &EntityId,
    server_id: &EntityId,
) -> bool {
    let placeholder = into_shared_any(());
    let owned = core::mem::replace(any, placeholder);
    let mut typed = match owned.downcast::<E>() {
        Ok(t) => t,
        Err(orig) => {
            *any = orig;
            return false;
        }
    };
    if let Some(inner) = Shared::get_mut(&mut typed) {
        let changed = inner.rewrite_temp_id(tmp_id, server_id);
        *any = typed;
        return changed;
    }
    let mut cloned = (*typed).clone();
    let changed = cloned.rewrite_temp_id(tmp_id, server_id);
    *any = if changed {
        into_shared_any(cloned)
    } else {
        typed
    };
    changed
}

impl TypedValue {
    #[inline]
    pub(crate) fn new<E: Entity>(item: E) -> Self {
        Self {
            type_id: TypeId::of::<E>(),
            value: into_shared_any(item),
            rewrite_fn: rewrite_typed_any::<E>,
            to_fields_fn: None,
        }
    }

    #[inline]
    pub(crate) fn rewrite_temp_id(&mut self, tmp_id: &EntityId, server_id: &EntityId) -> bool {
        (self.rewrite_fn)(&mut self.value, tmp_id, server_id)
    }
}

pub(crate) enum RowPayload {
    Fields {
        row: EntityRow,
        typed: Option<TypedValue>,
    },
    Typed(TypedValue),
}

pub(crate) struct ServerRecord {
    pub(crate) version: u64,
    pub(crate) deleted: bool,
    pub(crate) payload: RowPayload,
}

impl ServerRecord {
    #[inline]
    pub(crate) fn from_row(row: EntityRow) -> Self {
        Self {
            version: row.version,
            deleted: row.deleted,
            payload: RowPayload::Fields { row, typed: None },
        }
    }

    #[inline]
    pub(crate) fn from_record(row: EntityRow, val: TypedValue) -> Self {
        Self {
            version: row.version,
            deleted: row.deleted,
            payload: RowPayload::Fields {
                row,
                typed: Some(val),
            },
        }
    }

    #[inline]
    pub(crate) fn from_typed(val: TypedValue, version: u64) -> Self {
        Self {
            version,
            deleted: false,
            payload: RowPayload::Typed(val),
        }
    }

    #[inline]
    pub(crate) fn as_entity_row(&self) -> Option<&EntityRow> {
        match &self.payload {
            RowPayload::Fields { row, .. } => Some(row),
            RowPayload::Typed(_) => None,
        }
    }

    #[inline]
    pub(crate) fn as_entity_row_mut(&mut self) -> Option<&mut EntityRow> {
        match &mut self.payload {
            RowPayload::Fields { row, typed } => {
                *typed = None;
                Some(row)
            }
            RowPayload::Typed(_) => None,
        }
    }
}

pub(crate) enum TypedOverlayKind {
    Insert(TypedValue),
    Patch {
        type_id: TypeId,
        apply: TypedPatchFn,
    },
    Delete,
}

pub(crate) enum StoredOverlay {
    Field(OptimisticOverlay),
    Typed {
        mutation_id: MutationId,
        kind: TypedOverlayKind,
    },
}

impl StoredOverlay {
    #[inline]
    pub(crate) const fn mutation_id(&self) -> MutationId {
        match self {
            Self::Field(o) => o.mutation_id,
            Self::Typed { mutation_id, .. } => *mutation_id,
        }
    }

    #[inline]
    pub(crate) const fn as_field(&self) -> Option<&OptimisticOverlay> {
        match self {
            Self::Field(o) => Some(o),
            Self::Typed { .. } => None,
        }
    }

    #[inline]
    pub(crate) fn is_typed_patch(&self) -> bool {
        matches!(
            self,
            Self::Typed {
                kind: TypedOverlayKind::Patch { .. },
                ..
            }
        )
    }
}

pub(crate) enum EntityRecomputeStep {
    Insert(TypeId, SharedAny),
    Patch(TypeId, TypedPatchFn),
    InvalidateTyped(Option<EntityRow>),
    Delete,
}

/// Lock-free snapshot of a record's typed/relational baseline and ordered optimistic overlay
/// closures so [`super::EntityStore`] executes all user patch closures strictly outside its lock.
pub(crate) struct EntityRecomputeJob {
    pub(crate) key: RecordKey,
    pub(crate) rev: u16,
    pub(crate) base: Option<(TypeId, SharedAny)>,
    pub(crate) base_row: Option<EntityRow>,
    pub(crate) steps: Vec<EntityRecomputeStep>,
}

/// Inserts `job` into `jobs`, replacing any earlier entry for the same [`RecordKey`] so at most
/// one (latest-revision) recompute job per record is queued.
pub(crate) fn upsert_recompute_job(
    jobs: &mut Vec<EntityRecomputeJob>,
    job: EntityRecomputeJob,
) {
    if let Some(existing) = jobs.iter_mut().find(|j| j.key == job.key) {
        *existing = job;
    } else {
        jobs.push(job);
    }
}

/// Deduplicates `jobs` by [`RecordKey`], retaining only the last (latest-revision) job per record
/// while preserving deterministic order.
pub(crate) fn dedup_latest_recompute_jobs(
    jobs: Vec<EntityRecomputeJob>,
) -> Vec<EntityRecomputeJob> {
    if jobs.len() <= 1 {
        return jobs;
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(jobs.len());
    for job in jobs.into_iter().rev() {
        if seen.insert(job.key.clone()) {
            out.push(job);
        }
    }
    out.reverse();
    out
}

/// Folds all typed overlay steps in FIFO order outside the store lock.
pub(crate) fn fold_entity_recompute_job(job: &EntityRecomputeJob) -> Option<(TypeId, SharedAny)> {
    let mut cur = job.base.as_ref().map(|(tid, v)| (*tid, Shared::clone(v)));
    let mut cur_row = job.base_row.clone();
    for step in &job.steps {
        match step {
            EntityRecomputeStep::Insert(tid, val) => {
                cur = Some((*tid, Shared::clone(val)));
                cur_row = None;
            }
            EntityRecomputeStep::Patch(tid, apply) => {
                let typed_arg = cur
                    .as_ref()
                    .and_then(|(cur_tid, cur_val)| {
                        (*cur_tid == *tid).then_some(cur_val.as_ref() as &dyn Any)
                    });
                if let Some(next) = (apply)(typed_arg, cur_row.as_ref()) {
                    cur = Some((*tid, next));
                }
            }
            EntityRecomputeStep::InvalidateTyped(next_row) => {
                cur = None;
                cur_row = next_row.clone();
            }
            EntityRecomputeStep::Delete => {
                cur = None;
                cur_row = None;
            }
        }
    }
    cur
}

/// Unified per-record storage cell holding server truth, FIFO optimistic overlays, version counter,
/// and cached materialized typed value for zero-allocation warm reads.
pub(crate) struct RecordCell {
    pub(crate) server: Option<ServerRecord>,
    pub(crate) overlays: Vec<StoredOverlay>,
    pub(crate) materialized_typed: Option<(TypeId, SharedAny)>,
    pub(crate) record_version: u32,
    pub(crate) optimistic_rev: u16,
    pub(crate) dirty: bool,
}

impl Default for RecordCell {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordCell {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self {
            server: None,
            overlays: Vec::new(),
            materialized_typed: None,
            record_version: 1,
            optimistic_rev: 0,
            dirty: false,
        }
    }

    #[inline]
    pub(crate) fn bump_version(&mut self) {
        self.record_version = self.record_version.wrapping_add(1).max(1);
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.server.is_none() && self.overlays.is_empty()
    }

    #[inline]
    pub(crate) fn server_entity_row(&self) -> Option<&EntityRow> {
        self.server.as_ref()?.as_entity_row()
    }

    #[inline]
    pub(crate) fn server_version(&self) -> u64 {
        self.server.as_ref().map_or(0, |s| s.version)
    }

    /// Zero-allocation warm read of the live typed server baseline, ignoring active overlays.
    #[inline]
    pub(crate) fn get_server_typed_fast<E: Entity>(&self) -> Option<Shared<E>> {
        let srv = self.server.as_ref().filter(|s| !s.deleted)?;
        let tv = match &srv.payload {
            RowPayload::Typed(tv) => Some(tv),
            RowPayload::Fields { typed, .. } => typed.as_ref(),
        }?;
        (tv.type_id == TypeId::of::<E>())
            .then(|| downcast_shared::<E>(&tv.value))
            .flatten()
    }

    /// Zero-allocation warm read of a typed [`Entity`] if already materialized or directly backed
    /// by a typed server payload with no active overlays.
    #[inline]
    pub(crate) fn get_typed_fast<E: Entity>(&self) -> Option<Shared<E>> {
        if let Some((tid, ref any)) = self.materialized_typed
            && tid == TypeId::of::<E>()
        {
            return downcast_shared::<E>(any);
        }
        self.overlays
            .is_empty()
            .then(|| self.get_server_typed_fast::<E>())
            .flatten()
    }

    /// Computes the effective relational [`EntityRow`] by folding field overlays over server truth.
    pub(crate) fn effective_row(&self, id: &EntityId) -> Option<EntityRow> {
        let mut current = self.server_entity_row().cloned();
        for overlay in &self.overlays {
            match overlay {
                StoredOverlay::Field(ov) => match &ov.kind {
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
                },
                StoredOverlay::Typed {
                    kind: TypedOverlayKind::Delete,
                    ..
                } => {
                    let version = current.as_ref().map_or(0, |r| r.version);
                    current = Some(EntityRow::tombstone(id.clone(), version));
                }
                StoredOverlay::Typed { .. } => {}
            }
        }
        current.filter(|r| !r.deleted)
    }

    /// Prepares a lock-free [`EntityRecomputeJob`] if any typed patch closure needs folding, or
    /// updates `materialized_typed` immediately when no user closure runs.
    pub(crate) fn prepare_recompute_job(
        &mut self,
        table: &str,
        id: &EntityId,
    ) -> Option<EntityRecomputeJob> {
        self.optimistic_rev = self.optimistic_rev.wrapping_add(1);
        let base = self.server.as_ref().and_then(|srv| {
            if srv.deleted {
                return None;
            }
            match &srv.payload {
                RowPayload::Typed(tv) => Some((tv.type_id, Shared::clone(&tv.value))),
                RowPayload::Fields {
                    typed: Some(tv), ..
                } => Some((tv.type_id, Shared::clone(&tv.value))),
                RowPayload::Fields { typed: None, .. } => None,
            }
        });
        if self.overlays.is_empty() {
            self.materialized_typed = base;
            return None;
        }
        let has_typed_patch = self.overlays.iter().any(StoredOverlay::is_typed_patch);
        if !has_typed_patch {
            let mut cur = base;
            let mut invalidated_by_field = false;
            for ov in &self.overlays {
                match ov {
                    StoredOverlay::Typed {
                        kind: TypedOverlayKind::Insert(tv),
                        ..
                    } => {
                        cur = Some((tv.type_id, Shared::clone(&tv.value)));
                        invalidated_by_field = false;
                    }
                    StoredOverlay::Typed {
                        kind: TypedOverlayKind::Delete,
                        ..
                    }
                    | StoredOverlay::Field(OptimisticOverlay {
                        kind: OverlayKind::Delete,
                        ..
                    }) => {
                        cur = None;
                        invalidated_by_field = false;
                    }
                    StoredOverlay::Field(_) => {
                        cur = None;
                        invalidated_by_field = true;
                    }
                    StoredOverlay::Typed {
                        kind: TypedOverlayKind::Patch { .. },
                        ..
                    } => {}
                }
            }
            self.materialized_typed = if invalidated_by_field { None } else { cur };
            return None;
        }
        let base_row = self.server_entity_row().filter(|r| !r.deleted).cloned();
        let mut row_state = base_row.clone();
        let mut steps = Vec::with_capacity(self.overlays.len());
        for ov in &self.overlays {
            match ov {
                StoredOverlay::Typed {
                    kind: TypedOverlayKind::Insert(tv),
                    ..
                } => {
                    row_state = None;
                    steps.push(EntityRecomputeStep::Insert(
                        tv.type_id,
                        Shared::clone(&tv.value),
                    ));
                }
                StoredOverlay::Typed {
                    kind: TypedOverlayKind::Patch { type_id, apply },
                    ..
                } => steps.push(EntityRecomputeStep::Patch(*type_id, Shared::clone(apply))),
                StoredOverlay::Typed {
                    kind: TypedOverlayKind::Delete,
                    ..
                } => {
                    row_state = None;
                    steps.push(EntityRecomputeStep::Delete);
                }
                StoredOverlay::Field(field_ov) => match &field_ov.kind {
                    OverlayKind::Insert(fields) => {
                        let ver = row_state.as_ref().map_or(0, |r| r.version);
                        row_state = Some(EntityRow::new(id.clone(), fields.clone(), ver));
                        steps.push(EntityRecomputeStep::InvalidateTyped(row_state.clone()));
                    }
                    OverlayKind::Patch(patch) => {
                        if let Some(ref mut row) = row_state {
                            apply_field_patch(&mut row.fields, patch);
                        }
                        steps.push(EntityRecomputeStep::InvalidateTyped(row_state.clone()));
                    }
                    OverlayKind::Delete => {
                        row_state = None;
                        steps.push(EntityRecomputeStep::Delete);
                    }
                },
            }
        }
        Some(EntityRecomputeJob {
            key: RecordKey::new(table.to_owned(), id.clone()),
            rev: self.optimistic_rev,
            base,
            base_row,
            steps,
        })
    }

    /// Returns zero-allocation overlay status for `id`.
    #[inline]
    pub(crate) fn overlay_status(&self, id: &str) -> EntityRecordStatus {
        EntityRecordStatus {
            is_optimistic: !self.overlays.is_empty(),
            pending_mutations: 0,
            failed_mutations: 0,
            conflicted_mutations: 0,
            is_temp: id.starts_with(TEMP_ID_PREFIX),
        }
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

    #[inline]
    pub(crate) fn bump_version(&mut self) {
        self.table_version = self.table_version.wrapping_add(1).max(1);
        self.cached_typed_list = None;
    }
}
