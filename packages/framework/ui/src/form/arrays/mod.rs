//! Dynamic field arrays (`items[i].field`, `orders.items[i].field`) with stable [`ArrayRowId`]
//! identity and per-row dirty/touched/error/async-validation state preserved across `insert`,
//! `remove`, and `move`.

mod row;
mod snapshots;

use std::collections::{BTreeMap, BTreeSet};

pub use self::row::{ArrayRowState, ArrayValidationToken};
pub use crate::form::ref_key::ArrayRowId;
use crate::form::state::ValidationToken;
pub use crate::form::value::parse_array_path;
use crate::form::value::DraftValue;

type SubfieldValidator = Box<dyn Fn(&DraftValue) -> Result<(), String>>;

/// Dynamic field array keyed by name (e.g. `"items"` or `"orders.items"`), managing stable
/// [`ArrayRowId`] rows (deterministic baseline IDs `1..=N`, writer-qualified dynamic IDs for
/// independently appended rows) and per-subfield typed state, dirty tracking, and validators.
pub struct FieldArrayState {
    pub(super) name: String,
    pub(super) writer_prefix: u32,
    pub(super) next_dynamic_seq: u32,
    pub(super) rows: Vec<ArrayRowState>,
    pub(super) baseline_row_ids: Vec<ArrayRowId>,
    pub(super) baseline_rows: Vec<(ArrayRowId, BTreeMap<String, DraftValue>)>,
    pub(super) baseline_schema_defaults: BTreeMap<ArrayRowId, BTreeSet<String>>,
    pub(super) baseline_mount_owned: BTreeMap<ArrayRowId, BTreeSet<String>>,
    pub(super) validators: BTreeMap<String, Vec<SubfieldValidator>>,
    pub(super) submitted: bool,
}

fn alloc_dynamic_row_id(writer_prefix: u32, next_seq: &mut u32) -> ArrayRowId {
    let seq = (*next_seq).max(1);
    *next_seq = seq.wrapping_add(1).max(1);
    let hi = u64::from(writer_prefix.max(1)) << 32;
    ArrayRowId(hi | u64::from(seq))
}

impl FieldArrayState {
    /// Creates a new field array with `initial_rows` as its clean baseline.
    pub fn new(name: impl Into<String>, initial_rows: Vec<BTreeMap<String, DraftValue>>) -> Self {
        Self::new_with_writer(name, initial_rows, 1)
    }

    /// Creates a new field array with deterministic sequential baseline IDs (`1..=N`) and
    /// writer-qualified dynamic IDs derived from `writer_id` for appended/inserted rows.
    pub fn new_with_writer(
        name: impl Into<String>,
        initial_rows: Vec<BTreeMap<String, DraftValue>>,
        writer_id: u64,
    ) -> Self {
        let prefix = ((writer_id ^ (writer_id >> 32)) as u32).max(1);
        let mut state = Self {
            name: name.into(),
            writer_prefix: prefix,
            next_dynamic_seq: 1,
            rows: Vec::with_capacity(initial_rows.len()),
            baseline_row_ids: Vec::with_capacity(initial_rows.len()),
            baseline_rows: Vec::with_capacity(initial_rows.len()),
            baseline_schema_defaults: BTreeMap::new(),
            baseline_mount_owned: BTreeMap::new(),
            validators: BTreeMap::new(),
            submitted: false,
        };
        for (i, row_map) in initial_rows.into_iter().enumerate() {
            let id = ArrayRowId((i as u64) + 1);
            state.baseline_row_ids.push(id);
            state.baseline_rows.push((id, row_map.clone()));
            state.rows.push(ArrayRowState::new(id, row_map));
        }
        state
    }

    /// Allocates the next writer-qualified dynamic row ID, skipping any ID still live or in the
    /// baseline after the 32-bit sequence wraps (or after a restored snapshot advanced it).
    fn alloc_row_id(&mut self) -> ArrayRowId {
        loop {
            let id = alloc_dynamic_row_id(self.writer_prefix, &mut self.next_dynamic_seq);
            if !self.rows.iter().any(|r| r.id == id) && !self.baseline_row_ids.contains(&id) {
                return id;
            }
        }
    }

    pub(crate) fn reconcile_baseline_defaults(&mut self, concrete: &[(usize, String, DraftValue)]) {
        for (base_idx, (base_id, base_map)) in self.baseline_rows.iter_mut().enumerate() {
            let active: BTreeMap<&str, &DraftValue> = concrete
                .iter()
                .filter(|(c_idx, _, _)| *c_idx == base_idx)
                .map(|(_, sub, def)| (sub.as_str(), def))
                .collect();
            if let Some(gen_set) = self.baseline_schema_defaults.get_mut(base_id) {
                let stale: Vec<String> = gen_set
                    .iter()
                    .filter(|s| !active.contains_key(s.as_str()))
                    .cloned()
                    .collect();
                for sub in stale {
                    gen_set.remove(&sub);
                    base_map.remove(&sub);
                }
                if gen_set.is_empty() {
                    self.baseline_schema_defaults.remove(base_id);
                }
            }
            for (sub, def) in active {
                if !base_map.contains_key(sub) {
                    base_map.insert(sub.to_owned(), def.clone());
                    self.baseline_schema_defaults
                        .entry(*base_id)
                        .or_default()
                        .insert(sub.to_owned());
                } else if self
                    .baseline_schema_defaults
                    .get(base_id)
                    .is_some_and(|s| s.contains(sub))
                {
                    base_map.insert(sub.to_owned(), def.clone());
                }
            }
        }
    }

    /// Prunes obsolete untouched generated defaults on live row `row_idx` without touching baseline.
    pub(crate) fn prune_live_schema_defaults(
        &mut self,
        row_idx: usize,
        active_subs: &BTreeSet<&str>,
    ) -> Option<(ArrayRowId, Vec<String>)> {
        let row = self.rows.get_mut(row_idx)?;
        Some((row.id(), row.prune_obsolete_schema_defaults(active_subs)))
    }

    /// Applies or updates a live generated default on `row_idx` (revalidating sync validators
    /// immediately whenever the default value actually changes; exact no-op when unchanged).
    pub(crate) fn ensure_live_schema_default(
        &mut self,
        row_idx: usize,
        subfield: &str,
        default_val: DraftValue,
    ) -> Option<(ArrayRowId, bool)> {
        let (row_id, changed) = {
            let row = self.rows.get_mut(row_idx)?;
            (row.id(), row.ensure_schema_default(subfield, default_val))
        };
        if changed {
            self.validate_row_subfield(row_idx, subfield);
        }
        Some((row_id, changed))
    }

    /// Array name/prefix (e.g. `"items"`).
    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Number of currently mounted rows.
    #[inline]
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    /// Returns `true` when the array has zero rows.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    /// Current rows in display order.
    #[inline]
    pub fn rows(&self) -> &[ArrayRowState] {
        &self.rows
    }
    /// Ordered list of stable [`ArrayRowId`]s.
    pub fn row_ids(&self) -> Vec<ArrayRowId> {
        self.rows.iter().map(ArrayRowState::id).collect()
    }
    /// Looks up the current positional index of `row_id`.
    pub fn index_of(&self, row_id: ArrayRowId) -> Option<usize> {
        self.rows.iter().position(|r| r.id == row_id)
    }
    /// Looks up a row by positional index.
    #[inline]
    pub fn row_at(&self, index: usize) -> Option<&ArrayRowState> {
        self.rows.get(index)
    }
    /// Looks up a row by stable [`ArrayRowId`].
    pub fn row_by_id(&self, row_id: ArrayRowId) -> Option<&ArrayRowState> {
        self.rows.iter().find(|r| r.id == row_id)
    }
    /// Returns `true` when every subfield of every row is valid.
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.rows.iter().all(ArrayRowState::is_valid)
    }
    /// Returns `true` if any row has an in-flight async validation.
    #[inline]
    pub fn is_validating(&self) -> bool {
        self.rows.iter().any(ArrayRowState::is_validating)
    }

    /// Attaches a synchronous validator for `subfield` executed on every row.
    pub fn add_subfield_validator<F: Fn(&DraftValue) -> Result<(), String> + 'static>(
        &mut self,
        subfield: impl Into<String>,
        validator: F,
    ) {
        self.validators
            .entry(subfield.into())
            .or_default()
            .push(Box::new(validator));
    }
    /// Appends a new row at the end and returns its stable [`ArrayRowId`].
    pub fn push(&mut self, fields: BTreeMap<String, DraftValue>) -> ArrayRowId {
        let idx = self.rows.len();
        self.insert(idx, fields)
    }
    /// Inserts a new row at `index` (clamped to `len()`), returning its stable [`ArrayRowId`].
    pub fn insert(&mut self, index: usize, fields: BTreeMap<String, DraftValue>) -> ArrayRowId {
        let id = self.alloc_row_id();
        let pos = index.min(self.rows.len());
        self.rows.insert(pos, ArrayRowState::new(id, fields));
        id
    }
    /// Removes the row at `index`, returning its [`ArrayRowId`] if in bounds.
    pub fn remove(&mut self, index: usize) -> Option<ArrayRowId> {
        (index < self.rows.len()).then(|| self.rows.remove(index).id)
    }
    /// Removes the row matching `row_id`. Returns `true` if found and removed.
    pub fn remove_by_id(&mut self, row_id: ArrayRowId) -> bool {
        let Some(idx) = self.index_of(row_id) else {
            return false;
        };
        self.rows.remove(idx);
        true
    }
    fn remove_mount_owned_baseline(&mut self, row_id: ArrayRowId, subfield: &str) -> bool {
        let mut removed = false;
        if let Some(set) = self.baseline_mount_owned.get_mut(&row_id)
            && set.remove(subfield)
        {
            removed = true;
            if set.is_empty() {
                self.baseline_mount_owned.remove(&row_id);
            }
            if let Some((_, base_map)) = self.baseline_rows.iter_mut().find(|(id, _)| *id == row_id)
            {
                base_map.remove(subfield);
            }
        }
        removed
    }

    /// Removes `subfield` from row `row_id` (and prunes any mount-owned baseline entry added when
    /// that conditional subfield mounted), or removes the whole row if `subfield` is empty.
    pub fn unregister_subfield_by_id(&mut self, row_id: ArrayRowId, subfield: &str) -> bool {
        if subfield.is_empty() {
            return self.remove_by_id(row_id);
        }
        let removed_base = self.remove_mount_owned_baseline(row_id, subfield);
        let Some(idx) = self.index_of(row_id) else {
            return removed_base;
        };
        let removed_live = self
            .rows
            .get_mut(idx)
            .is_some_and(|r| r.unregister_subfield(subfield));
        removed_live || removed_base
    }

    /// Moves the row at `from` to `to`, preserving every row's [`ArrayRowId`], dirty state,
    /// touched state, errors, and in-flight async validation generation.
    pub fn move_row(&mut self, from: usize, to: usize) -> bool {
        if from >= self.rows.len() || to >= self.rows.len() {
            return false;
        }
        if from != to {
            let row = self.rows.remove(from);
            self.rows.insert(to, row);
        }
        true
    }

    /// Ensures `subfield` exists on row `row_id` with clean baseline `initial`, recording a
    /// mount-owned baseline entry for new or restored cells while leaving untouched generated
    /// schema defaults intact.
    pub fn ensure_by_id(
        &mut self,
        row_id: ArrayRowId,
        subfield: &str,
        initial: DraftValue,
    ) -> bool {
        let Some(idx) = self.index_of(row_id) else {
            return false;
        };
        let in_baseline = self.baseline_rows.iter().any(|(id, _)| *id == row_id);
        let Some(row) = self.rows.get_mut(idx) else {
            return false;
        };
        if row.is_untouched_schema_default(subfield) {
            if !in_baseline {
                self.baseline_mount_owned
                    .entry(row_id)
                    .or_default()
                    .insert(subfield.to_owned());
            }
            return true;
        }
        let _ = row.ensure_field(subfield, initial.clone());
        if let Some((_, base_map)) = self.baseline_rows.iter_mut().find(|(id, _)| *id == row_id) {
            if !base_map.contains_key(subfield) {
                base_map.insert(subfield.to_owned(), initial.clone());
                self.baseline_mount_owned
                    .entry(row_id)
                    .or_default()
                    .insert(subfield.to_owned());
                if let Some(slot) = row.field_mut(subfield) {
                    slot.set_initial_in_place(initial);
                }
            }
        } else {
            self.baseline_mount_owned
                .entry(row_id)
                .or_default()
                .insert(subfield.to_owned());
        }
        true
    }
    /// Sets a subfield value on the row identified by `row_id` and runs its sync validators.
    pub fn set_by_id(&mut self, row_id: ArrayRowId, subfield: &str, value: DraftValue) -> bool {
        self.index_of(row_id)
            .is_some_and(|idx| self.set_at(idx, subfield, value))
    }
    /// Sets a subfield value on row `index` and runs its sync validators (0 key allocs steady state).
    pub fn set_at(&mut self, index: usize, subfield: &str, value: DraftValue) -> bool {
        let Some(row) = self.rows.get_mut(index) else {
            return false;
        };
        row.set_existing_or_insert(subfield, value);
        if self.submitted
            && let Some(slot) = row.field_mut(subfield)
        {
            slot.mark_submitted();
        }
        self.validate_row_subfield(index, subfield);
        true
    }
    /// Marks `subfield` on row `index` as touched and runs its sync validators.
    pub fn touch_at(&mut self, index: usize, subfield: &str) -> bool {
        let Some(slot) = self.rows.get_mut(index).and_then(|r| r.field_mut(subfield)) else {
            return false;
        };
        slot.mark_touched();
        self.validate_row_subfield(index, subfield);
        true
    }
    /// Marks `subfield` on `row_id` as touched and runs its sync validators.
    pub fn touch_by_id(&mut self, row_id: ArrayRowId, subfield: &str) -> bool {
        self.index_of(row_id)
            .is_some_and(|idx| self.touch_at(idx, subfield))
    }
    /// Begins a single-use async validation bound to stable `row_id` + `subfield`.
    pub fn begin_async_validation(
        &mut self,
        row_id: ArrayRowId,
        subfield: &str,
    ) -> Option<ArrayValidationToken> {
        let idx = self.index_of(row_id)?;
        let tok = self
            .rows
            .get_mut(idx)?
            .field_mut(subfield)?
            .begin_async_validation();
        Some(ArrayValidationToken {
            array: self.name.clone(),
            row_id,
            subfield: subfield.to_owned(),
            generation: tok.generation,
            validation_id: tok.validation_id,
        })
    }
    /// Cancels any in-flight async validation on `(row_id, subfield)`.
    pub fn cancel_async_validation(&mut self, row_id: ArrayRowId, subfield: &str) -> bool {
        let Some(slot) = self
            .index_of(row_id)
            .and_then(|i| self.rows.get_mut(i))
            .and_then(|r| r.field_mut(subfield))
        else {
            return false;
        };
        slot.cancel_async_validation();
        true
    }
    /// Returns the active validation ID for `(row_id, subfield)` (`0` when idle).
    pub fn active_validation_id(&self, row_id: ArrayRowId, subfield: &str) -> Option<u64> {
        Some(
            self.row_by_id(row_id)?
                .field(subfield)?
                .active_validation_id(),
        )
    }
    /// Applies a single-use async validation outcome to `token.row_id` (even if moved).
    pub fn apply_async_result(
        &mut self,
        token: &ArrayValidationToken,
        result: Result<(), String>,
    ) -> bool {
        if token.array != self.name {
            return false;
        }
        let Some(slot) = self
            .index_of(token.row_id)
            .and_then(|i| self.rows.get_mut(i))
            .and_then(|r| r.field_mut(&token.subfield))
        else {
            return false;
        };
        slot.apply_async_result(
            &ValidationToken {
                field_id: token.subfield.clone(),
                generation: token.generation,
                validation_id: token.validation_id,
            },
            result,
        )
    }
    /// Sets or clears a server error on `row_id`/`subfield`.
    pub fn set_server_error_by_id(
        &mut self,
        row_id: ArrayRowId,
        subfield: &str,
        error: Option<String>,
    ) -> bool {
        let Some(slot) = self
            .index_of(row_id)
            .and_then(|i| self.rows.get_mut(i))
            .and_then(|r| r.field_mut(subfield))
        else {
            return false;
        };
        if error.is_some() {
            slot.mark_submitted();
        }
        slot.set_server_error(error);
        true
    }

    /// Clears all server errors across every row.
    pub fn clear_server_errors(&mut self) {
        for row in &mut self.rows {
            row.clear_server_errors();
        }
    }
    /// Clears all schema errors across every row.
    pub fn clear_all_schema_errors(&mut self) {
        for row in &mut self.rows {
            row.clear_schema_errors();
        }
    }
    /// Clears all length errors across every row.
    pub fn clear_all_length_errors(&mut self) {
        for row in &mut self.rows {
            row.clear_length_errors();
        }
    }

    /// Runs all registered sync validators on every row and subfield.
    pub fn validate_all(&mut self) -> bool {
        for idx in 0..self.rows.len() {
            for sub in self.rows[idx].field_order.clone() {
                self.validate_row_subfield(idx, &sub);
            }
        }
        self.is_valid()
    }
    /// Marks all rows submitted and runs all validators.
    pub fn submit(&mut self) -> bool {
        self.submitted = true;
        for row in &mut self.rows {
            row.mark_submitted();
        }
        self.validate_all()
    }
}
