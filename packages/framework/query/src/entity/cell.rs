//! Unified per-record [`RecordCell`] holding server truth, monotonic server-write generation
//! (`server_rev`), FIFO optimistic overlays, version counter, and cached materialized typed value
//! for zero-allocation warm reads.

use core::any::TypeId;

use crate::types::{downcast_shared, MutationId, Shared, SharedAny};

use super::payload::{RowPayload, ServerRecord, StoredOverlay, TypedOverlayKind, TypedValue};
use super::table::{EntityRecomputeJob, EntityRecomputeStep, EntityRecordStatus};
use super::types::{apply_field_patch, EntityRow, OptimisticOverlay, OverlayKind};
use super::value::{Entity, EntityId, EntityRecord, FieldMap, FieldPatch, RecordKey, TEMP_ID_PREFIX};

/// Unified per-record storage cell holding server truth, monotonic server-write generation
/// (`server_rev`), FIFO optimistic overlays, version counter, and cached materialized typed value
/// for zero-allocation warm reads.
pub(crate) struct RecordCell {
    server: Option<ServerRecord>,
    server_rev: u64,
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
            server_rev: 0,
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

    /// Returns `true` when this cell resolves to a live effective record after folding all
    /// optimistic overlays in FIFO order over server truth (zero heap allocations).
    #[inline]
    pub(crate) fn is_effectively_live(&self) -> bool {
        let mut live = self.server.as_ref().is_some_and(|srv| !srv.deleted);
        for overlay in &self.overlays {
            match overlay {
                StoredOverlay::Field(ov) => match ov.kind {
                    OverlayKind::Insert { .. } => live = true,
                    OverlayKind::Patch { .. } => {}
                    OverlayKind::Delete => live = false,
                },
                StoredOverlay::Typed { kind, .. } => match kind {
                    TypedOverlayKind::Insert(_) => live = true,
                    TypedOverlayKind::Patch { .. } => {}
                    TypedOverlayKind::Delete => live = false,
                },
            }
        }
        live
    }

    #[inline]
    pub(crate) fn server(&self) -> Option<&ServerRecord> {
        self.server.as_ref()
    }

    #[inline]
    pub(crate) const fn server_rev(&self) -> u64 {
        self.server_rev
    }

    #[inline]
    pub(crate) fn server_entity_row(&self) -> Option<&EntityRow> {
        self.server.as_ref()?.as_entity_row()
    }

    #[inline]
    pub(crate) fn server_version(&self) -> u64 {
        self.server.as_ref().map_or(0, |s| s.version)
    }

    /// Replaces the server baseline and updates `server_rev`, returning any replaced typed value
    /// so lock-free callers can drop it strictly outside `CacheLock`.
    #[inline]
    pub(crate) fn set_server(&mut self, record: ServerRecord, rev: u64) -> Option<SharedAny> {
        self.server_rev = rev;
        self.server
            .replace(record)
            .and_then(ServerRecord::into_typed_any)
    }

    /// Marks the existing server record as tombstoned, optionally advancing its server version,
    /// bumping `server_rev`, and returning `(previous_version, dropped_typed_any)`.
    pub(crate) fn tombstone_server(
        &mut self,
        rev: u64,
        next_version: Option<u64>,
    ) -> (u64, Option<SharedAny>) {
        let Some(srv) = self.server.as_mut() else {
            return (0, None);
        };
        let prev_ver = srv.version;
        srv.deleted = true;
        if let Some(v) = next_version {
            srv.version = v;
        }
        let dropped = match &mut srv.payload {
            RowPayload::Fields { row, typed } => {
                row.fields.clear();
                row.deleted = true;
                if let Some(v) = next_version {
                    row.version = v;
                }
                typed.take().map(TypedValue::into_value)
            }
            RowPayload::Typed(_) => None,
        };
        self.server_rev = rev;
        (prev_ver, dropped)
    }

    /// Applies a sparse relational [`FieldPatch`] to a live `RowPayload::Fields` server record if
    /// `sequence` is newer than its existing version, bumping `server_rev` and invalidating any
    /// cached typed companion (returned for lock-free drop).
    pub(crate) fn patch_server_fields(
        &mut self,
        rev: u64,
        patch: &FieldPatch,
        sequence: u64,
    ) -> Option<Option<SharedAny>> {
        let srv = self.server.as_mut()?;
        if srv.deleted || (sequence > 0 && sequence <= srv.version) {
            return None;
        }
        let RowPayload::Fields { row, typed } = &mut srv.payload else {
            return None;
        };
        apply_field_patch(&mut row.fields, patch);
        let old_typed = typed.take().map(TypedValue::into_value);
        row.version = row.version.max(sequence);
        srv.version = row.version;
        self.server_rev = rev;
        Some(old_typed)
    }

    /// Memoizes a decoded [`EntityRecord`] [`TypedValue`] onto an unchanged live
    /// `RowPayload::Fields` server record without bumping `server_rev`.
    ///
    /// Returns `Ok(replaced)` when cached or `Err(unused)` if the record is no longer compatible
    /// or already caches the same type, ensuring the caller drops any evicted value outside locks.
    pub(crate) fn cache_server_record_typed(
        &mut self,
        tv: TypedValue,
    ) -> Result<Option<SharedAny>, SharedAny> {
        let Some(srv) = self.server.as_mut().filter(|s| !s.deleted) else {
            return Err(tv.into_value());
        };
        let RowPayload::Fields { typed, .. } = &mut srv.payload else {
            return Err(tv.into_value());
        };
        debug_assert!(tv.to_fields_fn().is_some());
        if typed.as_ref().is_some_and(|cur| cur.type_id == tv.type_id) {
            return Err(tv.into_value());
        }
        Ok(typed.replace(tv).map(TypedValue::into_value))
    }

    /// Commits a patched typed [`Entity`] server baseline while preserving `srv.version` /
    /// `row.version` unchanged and bumping `server_rev`.
    pub(crate) fn commit_server_typed_patch<E: Entity>(
        &mut self,
        rev: u64,
        next: E,
        next_fields: Option<FieldMap>,
        expected_rev: Option<u64>,
    ) -> Result<Option<SharedAny>, (E, Option<FieldMap>)> {
        if let Some(exp) = expected_rev
            && self.server_rev != exp
        {
            return Err((next, next_fields));
        }
        let Some(srv) = self.server.as_mut().filter(|s| !s.deleted) else {
            return Err((next, next_fields));
        };
        match &mut srv.payload {
            RowPayload::Typed(tv) if tv.type_id == TypeId::of::<E>() => {
                let new_tv = TypedValue::new_preserving_fields_fn(next, tv.to_fields_fn());
                let old = core::mem::replace(tv, new_tv).into_value();
                self.server_rev = rev;
                Ok(Some(old))
            }
            RowPayload::Fields {
                row,
                typed: Some(tv),
            } if tv.type_id == TypeId::of::<E>() => {
                debug_assert!(tv.to_fields_fn().is_some());
                let new_tv = TypedValue::new_preserving_fields_fn(next, tv.to_fields_fn());
                let old = core::mem::replace(tv, new_tv).into_value();
                if let Some(fields) = next_fields {
                    row.fields = fields;
                }
                self.server_rev = rev;
                Ok(Some(old))
            }
            _ => Err((next, next_fields)),
        }
    }

    /// Commits a patched [`EntityRecord`] server baseline across typed, dual-payload, and
    /// undecoded field-backed rows while preserving `srv.version` / `row.version` unchanged and
    /// bumping `server_rev`.
    pub(crate) fn commit_server_record_patch<R: EntityRecord>(
        &mut self,
        rev: u64,
        next: R,
        next_fields: Option<FieldMap>,
        expected_rev: Option<u64>,
    ) -> Result<Option<SharedAny>, (R, Option<FieldMap>)> {
        if let Some(exp) = expected_rev
            && self.server_rev != exp
        {
            return Err((next, next_fields));
        }
        let Some(srv) = self.server.as_mut().filter(|s| !s.deleted) else {
            return Err((next, next_fields));
        };
        match &mut srv.payload {
            RowPayload::Typed(tv) if tv.type_id == TypeId::of::<R>() => {
                let old = core::mem::replace(tv, TypedValue::new_record(next)).into_value();
                self.server_rev = rev;
                Ok(Some(old))
            }
            RowPayload::Fields { row, typed } => {
                let Some(fields) = next_fields else {
                    return Err((next, None));
                };
                row.fields = fields;
                let old = typed
                    .replace(TypedValue::new_record(next))
                    .map(TypedValue::into_value);
                self.server_rev = rev;
                Ok(old)
            }
            RowPayload::Typed(_) => Err((next, next_fields)),
        }
    }

    /// Rewrites `tmp_id` -> `server_id` in this cell's server payload (either primary-key move or
    /// foreign-key rewrite), bumping `server_rev` when modified and returning any invalidated
    /// cached typed companion for lock-free drop.
    pub(crate) fn rewrite_server_temp_id(
        &mut self,
        rev: u64,
        tmp_id: &EntityId,
        server_id: &EntityId,
        is_primary: bool,
    ) -> (bool, Option<SharedAny>) {
        let Some(srv) = self.server.as_mut() else {
            return (false, None);
        };
        if is_primary {
            match &mut srv.payload {
                RowPayload::Fields { row, typed } => {
                    row.id = server_id.clone();
                    if let Some(tv) = typed.as_mut() {
                        let _ = tv.rewrite_temp_id(tmp_id, server_id);
                    }
                }
                RowPayload::Typed(tv) => {
                    let _ = tv.rewrite_temp_id(tmp_id, server_id);
                }
            }
            self.server_rev = rev;
            return (true, None);
        }
        let mut touched = false;
        let mut dropped = None;
        match &mut srv.payload {
            RowPayload::Fields { row, typed } => {
                let mut row_changed = false;
                for val in row.fields.values_mut() {
                    if val.rewrite_temp_id(tmp_id, server_id) {
                        row_changed = true;
                        touched = true;
                    }
                }
                if let Some(tv) = typed.as_mut() {
                    if tv.rewrite_temp_id(tmp_id, server_id) {
                        touched = true;
                    } else if row_changed {
                        dropped = typed.take().map(TypedValue::into_value);
                    }
                }
            }
            RowPayload::Typed(tv) => {
                if tv.rewrite_temp_id(tmp_id, server_id) {
                    touched = true;
                }
            }
        }
        if touched {
            self.server_rev = rev;
        }
        (touched, dropped)
    }

    /// Merges a promoted `tmp:` cell into an existing destination cell, bumping `server_rev` if
    /// server state was adopted and collecting all replaced typed values into `drops`.
    pub(crate) fn merge_moved_cell(
        &mut self,
        rev: u64,
        mut moved: Self,
        drops: &mut Vec<SharedAny>,
    ) {
        if let Some(moved_srv) = moved.server.take() {
            if self.server.is_none() {
                self.server = Some(moved_srv);
                self.server_rev = rev;
            } else if let Some(any) = moved_srv.into_typed_any() {
                drops.push(any);
            }
        }
        self.overlays.extend(moved.overlays);
        if let Some((_, any)) = self.materialized_typed.take() {
            drops.push(any);
        }
        if let Some((_, any)) = moved.materialized_typed.take() {
            drops.push(any);
        }
    }

    /// Removes all overlays owned by `mutation_id`, pushing any removed typed insert values into
    /// `drops` so lock-free callers never drop entities inside `CacheLock`.
    pub(crate) fn retain_overlays_for_mutation(
        &mut self,
        mutation_id: MutationId,
        drops: &mut Vec<SharedAny>,
    ) -> usize {
        let mut removed = 0usize;
        let mut kept = Vec::with_capacity(self.overlays.len());
        for ov in self.overlays.drain(..) {
            if ov.mutation_id() == mutation_id {
                removed += 1;
                if let Some(any) = ov.into_typed_any() {
                    drops.push(any);
                }
            } else {
                kept.push(ov);
            }
        }
        self.overlays = kept;
        removed
    }

    /// Clears all overlays on this cell, pushing any typed insert values into `drops`.
    pub(crate) fn clear_overlays_collecting(&mut self, drops: &mut Vec<SharedAny>) {
        for ov in self.overlays.drain(..) {
            if let Some(any) = ov.into_typed_any() {
                drops.push(any);
            }
        }
    }

    /// Extracts every owned typed [`SharedAny`] from this cell into `drops` before dropping it.
    pub(crate) fn drain_all_typed_any(mut self, drops: &mut Vec<SharedAny>) {
        if let Some(any) = self.server.take().and_then(ServerRecord::into_typed_any) {
            drops.push(any);
        }
        if let Some((_, any)) = self.materialized_typed.take() {
            drops.push(any);
        }
        self.clear_overlays_collecting(drops);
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
                    OverlayKind::Insert { fields } => {
                        let version = current.as_ref().map_or(0, |r| r.version);
                        current = Some(EntityRow::new(id.clone(), fields.clone(), version));
                    }
                    OverlayKind::Patch { patch } => {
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
    /// updates `materialized_typed` immediately when no user closure runs, returning any replaced
    /// `materialized_typed` [`SharedAny`] so callers drop it strictly outside `CacheLock`.
    pub(crate) fn prepare_recompute_job(
        &mut self,
        table: &str,
        id: &EntityId,
    ) -> (Option<EntityRecomputeJob>, Option<SharedAny>) {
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
            let replaced = core::mem::replace(&mut self.materialized_typed, base).map(|(_, v)| v);
            return (None, replaced);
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
            let next = if invalidated_by_field { None } else { cur };
            let replaced = core::mem::replace(&mut self.materialized_typed, next).map(|(_, v)| v);
            return (None, replaced);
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
                    OverlayKind::Insert { fields } => {
                        let ver = row_state.as_ref().map_or(0, |r| r.version);
                        row_state = Some(EntityRow::new(id.clone(), fields.clone(), ver));
                        steps.push(EntityRecomputeStep::InvalidateTyped(row_state.clone()));
                    }
                    OverlayKind::Patch { patch } => {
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
        (
            Some(EntityRecomputeJob {
                key: RecordKey::new(table.to_owned(), id.clone()),
                rev: self.optimistic_rev,
                base,
                base_row,
                steps,
            }),
            None,
        )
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
