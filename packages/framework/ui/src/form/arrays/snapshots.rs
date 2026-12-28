//! Dirty queries, error queries, snapshot/restore, clean baseline, type reconciliation, and
//! auxiliary validation helpers for [`FieldArrayState`].

use std::collections::{BTreeMap, BTreeSet};

use super::{ArrayRowId, ArrayRowState, FieldArrayState};
use crate::form::ref_key::{DraftArraySnapshot, FieldRef};
use crate::form::state::FieldState;
use crate::form::value::{DraftValue, format_array_field_path, is_valid_field_path};

impl FieldArrayState {
    /// Returns `true` when `row_id` is a newly inserted row or its live subfield key-set/values
    /// differ from its reconciled baseline row (consistent with [`Self::is_dirty`]).
    pub fn is_row_dirty(&self, row_id: ArrayRowId) -> bool {
        let Some(row) = self.row_by_id(row_id) else {
            return false;
        };
        let Some((_, base_map)) = self.baseline_rows.iter().find(|(id, _)| *id == row_id) else {
            return true;
        };
        row.fields.len() != base_map.len()
            || row
                .fields
                .iter()
                .any(|(k, f)| base_map.get(k) != Some(f.value()))
    }

    /// Returns `true` when row order, subfield key-set, or any live cell value differs from the
    /// independently reconciled `baseline_rows`.
    pub fn is_dirty(&self) -> bool {
        if self.rows.len() != self.baseline_row_ids.len() {
            return true;
        }
        self.rows
            .iter()
            .zip(&self.baseline_rows)
            .any(|(row, (base_id, base_map))| {
                row.id != *base_id
                    || row.fields.len() != base_map.len()
                    || row
                        .fields
                        .iter()
                        .any(|(k, f)| base_map.get(k) != Some(f.value()))
            })
    }

    /// Returns the first invalid positional path (e.g. `"items[1].sku"`), if any.
    pub fn first_error_path(&self) -> Option<String> {
        self.error_paths_in_order().into_iter().next()
    }

    /// Returns all invalid cell [`FieldRef`]s in display/subfield order.
    pub fn error_refs_in_order(&self) -> Vec<FieldRef> {
        let mut out = Vec::new();
        for row in &self.rows {
            for sub in &row.field_order {
                if row.field(sub).is_some_and(|f| f.error().is_some()) {
                    out.push(FieldRef::array_cell(&self.name, row.id, sub));
                }
            }
            for (sub, v) in &row.validation_only {
                if v.error().is_some() {
                    out.push(FieldRef::array_cell(&self.name, row.id, sub));
                }
            }
        }
        out
    }

    /// Returns all invalid positional paths in display/subfield order.
    pub fn error_paths_in_order(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (idx, row) in self.rows.iter().enumerate() {
            for sub in &row.field_order {
                if row.field(sub).is_some_and(|f| f.error().is_some()) {
                    out.push(format_array_field_path(&self.name, idx, sub));
                }
            }
            for (sub, v) in &row.validation_only {
                if v.error().is_some() {
                    out.push(format_array_field_path(&self.name, idx, sub));
                }
            }
        }
        out
    }

    /// Captures exact stable row IDs, row count, order, and typed cell values (including empty rows).
    pub fn snapshot_rows(&self) -> DraftArraySnapshot {
        DraftArraySnapshot {
            row_ids: self.rows.iter().map(ArrayRowState::id).collect(),
            rows: self.rows.iter().map(ArrayRowState::snapshot_map).collect(),
        }
    }
    /// Validates `snap` (strict unique nonzero `row_ids` + valid subfield paths) BEFORE mutating.
    pub fn restore_snapshot(&mut self, snap: &DraftArraySnapshot) -> Option<Vec<ArrayRowId>> {
        if snap.row_ids.len() != snap.rows.len() {
            return None;
        }
        let mut seen = BTreeSet::new();
        for (idx, row_map) in snap.rows.iter().enumerate() {
            let id = snap.row_ids[idx];
            if id.0 == 0
                || !seen.insert(id)
                || row_map
                    .keys()
                    .any(|s| !s.is_empty() && !is_valid_field_path(s))
            {
                return None;
            }
        }
        let old_ids: Vec<ArrayRowId> = self.rows.iter().map(ArrayRowState::id).collect();
        let base_idx: BTreeMap<ArrayRowId, usize> = self
            .baseline_rows
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (*id, i))
            .collect();
        self.rows.clear();
        self.submitted = false;
        let writer_prefix = self.writer_prefix;
        for (idx, row_map) in snap.rows.iter().enumerate() {
            let id = snap.row_ids[idx];
            if (id.0 >> 32) as u32 == writer_prefix {
                self.next_dynamic_seq = self
                    .next_dynamic_seq
                    .max((id.0 as u32).wrapping_add(1).max(1));
            }
            let base_map = base_idx
                .get(&id)
                .and_then(|&bi| self.baseline_rows.get(bi))
                .map(|(_, m)| m);
            let (mut field_order, mut fields) =
                (Vec::with_capacity(row_map.len()), BTreeMap::new());
            for (k, v) in row_map {
                let mut slot = FieldState::new(
                    k.clone(),
                    base_map
                        .and_then(|bm| bm.get(k))
                        .cloned()
                        .unwrap_or(DraftValue::Null),
                );
                if slot.value() != v {
                    slot.set_value(v.clone());
                }
                field_order.push(k.clone());
                fields.insert(k.clone(), slot);
            }
            self.rows.push(ArrayRowState {
                id,
                field_order,
                fields,
                validation_only: BTreeMap::new(),
                schema_defaults: BTreeSet::new(),
            });
        }
        let _ = self.validate_all();
        Some(old_ids)
    }

    /// Commits current rows & subfield values as the new clean baseline, carrying mount-owned
    /// subfield tracking forward for cells still mounted so subsequent conditional unmounts stay
    /// pristine without saving a draft.
    pub fn commit_clean_baseline(&mut self) {
        self.submitted = false;
        self.baseline_row_ids.clear();
        self.baseline_rows.clear();
        self.baseline_schema_defaults.clear();
        let live_presence: BTreeMap<ArrayRowId, BTreeSet<String>> = self
            .rows
            .iter()
            .map(|r| (r.id, r.fields.keys().cloned().collect()))
            .collect();
        self.baseline_mount_owned.retain(|row_id, subs| {
            let Some(keys) = live_presence.get(row_id) else {
                return false;
            };
            subs.retain(|s| keys.contains(s));
            !subs.is_empty()
        });
        for row in &mut self.rows {
            row.commit_clean_baseline();
            self.baseline_row_ids.push(row.id);
            self.baseline_rows.push((row.id, row.snapshot_map()));
        }
    }

    pub(crate) fn cell_baseline_is_null(&self, row_id: ArrayRowId, subfield: &str) -> bool {
        if let Some((_, bm)) = self.baseline_rows.iter().find(|(id, _)| *id == row_id) {
            return matches!(bm.get(subfield), Some(DraftValue::Null));
        }
        self.row_by_id(row_id)
            .and_then(|r| r.field(subfield))
            .is_some_and(|f| matches!(f.initial(), DraftValue::Null))
    }
    pub(crate) fn reconcile_types(
        &mut self,
        update_baseline: bool,
        coerce: impl Fn(usize, &str, DraftValue) -> DraftValue,
    ) {
        if update_baseline {
            for (bi, (_, bm)) in self.baseline_rows.iter_mut().enumerate() {
                for (s, v) in bm.iter_mut() {
                    *v = coerce(bi, s, v.clone());
                }
            }
        }
        for (ri, row) in self.rows.iter_mut().enumerate() {
            for (s, slot) in row.fields.iter_mut() {
                let (dirty, new_init) = (slot.is_dirty(), coerce(ri, s, slot.initial().clone()));
                let new_val = if dirty {
                    coerce(ri, s, slot.value().clone())
                } else {
                    new_init.clone()
                };
                if slot.initial() != &new_init || slot.value() != &new_val {
                    slot.coerce_in_place(new_init, new_val);
                }
            }
        }
    }
    /// Restores rows and subfield values back to the committed clean baseline.
    pub fn reset_to_clean(&mut self) {
        self.submitted = false;
        self.rows.clear();
        for (id, snap) in &self.baseline_rows {
            let mut row = ArrayRowState::new(*id, snap.clone());
            if let Some(gen_set) = self.baseline_schema_defaults.get(id) {
                row.schema_defaults.extend(gen_set.iter().cloned());
            }
            self.rows.push(row);
        }
    }
    /// Iterates every `(positional_path, DraftValue)` entry across all rows.
    pub fn iter_typed_entries(&self) -> Vec<(String, DraftValue)> {
        let mut out = Vec::new();
        for (idx, row) in self.rows.iter().enumerate() {
            for sub in &row.field_order {
                if let Some(f) = row.field(sub) {
                    out.push((
                        format_array_field_path(&self.name, idx, sub),
                        f.value().clone(),
                    ));
                }
            }
        }
        out
    }

    fn set_aux_error_by_id(
        &mut self,
        row_id: ArrayRowId,
        subfield: &str,
        err: Option<String>,
        is_length: bool,
    ) {
        let Some(idx) = self.index_of(row_id) else {
            return;
        };
        let Some(row) = self.rows.get_mut(idx) else {
            return;
        };
        if let Some(slot) = row.field_mut(subfield) {
            if err.is_some() && self.submitted {
                slot.mark_submitted();
            }
            if is_length {
                slot.set_length_error(err);
            } else {
                slot.set_schema_error(err);
            }
        } else if let Some(msg) = err {
            let entry = row.validation_only.entry(subfield.to_owned()).or_default();
            if is_length {
                entry.length_error = Some(msg);
            } else {
                entry.schema_error = Some(msg);
            }
            if self.submitted {
                entry.submitted = true;
            }
        } else if let Some(entry) = row.validation_only.get_mut(subfield) {
            if is_length {
                entry.length_error = None;
            } else {
                entry.schema_error = None;
            }
            if entry.is_empty() {
                row.validation_only.remove(subfield);
            }
        }
    }

    pub(crate) fn set_schema_error_by_id(
        &mut self,
        row_id: ArrayRowId,
        subfield: &str,
        err: Option<String>,
    ) {
        self.set_aux_error_by_id(row_id, subfield, err, false);
    }
    pub(crate) fn set_length_error_by_id(
        &mut self,
        row_id: ArrayRowId,
        subfield: &str,
        err: Option<String>,
    ) {
        self.set_aux_error_by_id(row_id, subfield, err, true);
    }

    pub(super) fn validate_row_subfield(&mut self, index: usize, subfield: &str) {
        let Some(slot) = self.rows.get_mut(index).and_then(|r| r.field_mut(subfield)) else {
            return;
        };
        if let Some(validators) = self.validators.get(subfield) {
            for v in validators {
                if let Err(msg) = v(slot.value()) {
                    slot.set_sync_error(Some(msg));
                    return;
                }
            }
        }
        slot.set_sync_error(None);
    }
}
