//! [`FormController`] dynamic field array operations: registration, row insert/remove/move with
//! metadata cleanup and schema reconciliation, and stable-row-ID cell edits.

use std::collections::BTreeMap;

use crate::form::arrays::{ArrayRowId, ArrayValidationToken, FieldArrayState};
use crate::form::controller::FormController;
use crate::form::ref_key::FieldRef;
use crate::form::value::DraftValue;

impl FormController {
    /// Registers a dynamic field array with clean baseline `initial_rows` and reconciles any
    /// deferred concrete indexed schema rules directly into the clean baseline (pristine!).
    /// Re-registering an existing array first cancels the async tasks and drops the metadata of
    /// every replaced row.
    pub fn register_array(
        &mut self,
        name: impl Into<String>,
        initial_rows: Vec<BTreeMap<String, DraftValue>>,
    ) -> &mut Self {
        let name = name.into();
        match self.arrays.get(&name).map(FieldArrayState::row_ids) {
            Some(old_ids) => {
                for id in old_ids {
                    self.cleanup_removed_array_row(&name, id);
                }
            }
            None => self.array_order.push(name.clone()),
        }
        self.arrays.insert(
            name.clone(),
            FieldArrayState::new_with_writer(name.clone(), initial_rows, self.writer_id),
        );
        if self.schema.is_some() {
            self.reconcile_schema_for_array(&name, true);
        }
        self
    }
    /// Borrows a registered dynamic field array.
    #[inline]
    pub fn array(&self, name: &str) -> Option<&FieldArrayState> {
        self.arrays.get(name)
    }
    /// Mutably borrows a registered dynamic field array.
    #[inline]
    pub fn array_mut(&mut self, name: &str) -> Option<&mut FieldArrayState> {
        self.arrays.get_mut(name)
    }
    /// Appends a row to array `name` and returns its stable writer-qualified [`ArrayRowId`].
    pub fn push_array_row(
        &mut self,
        name: &str,
        fields: BTreeMap<String, DraftValue>,
    ) -> Option<ArrayRowId> {
        let id = self.arrays.get_mut(name)?.push(fields);
        if self.schema.is_some() {
            self.reconcile_schema_for_array(name, false);
        }
        self.sync_draft_persistence();
        Some(id)
    }
    /// Inserts a row at `index` in array `name`, returning its stable writer-qualified [`ArrayRowId`].
    pub fn insert_array_row(
        &mut self,
        name: &str,
        index: usize,
        fields: BTreeMap<String, DraftValue>,
    ) -> Option<ArrayRowId> {
        let id = self.arrays.get_mut(name)?.insert(index, fields);
        if self.schema.is_some() {
            self.reconcile_schema_for_array(name, false);
        }
        self.sync_draft_persistence();
        Some(id)
    }
    /// Removes the row at `index` from array `name`, cleans up metadata, and reconciles schema.
    pub fn remove_array_row(&mut self, name: &str, index: usize) -> Option<ArrayRowId> {
        let id = self.arrays.get_mut(name)?.remove(index)?;
        self.cleanup_removed_array_row(name, id);
        if self.schema.is_some() {
            self.reconcile_schema_for_array(name, false);
        }
        self.sync_draft_persistence();
        Some(id)
    }
    /// Removes the row identified by `row_id` from array `name` and reconciles schema.
    pub fn remove_array_row_by_id(&mut self, name: &str, row_id: ArrayRowId) -> bool {
        if !self
            .arrays
            .get_mut(name)
            .is_some_and(|a| a.remove_by_id(row_id))
        {
            return false;
        }
        self.cleanup_removed_array_row(name, row_id);
        if self.schema.is_some() {
            self.reconcile_schema_for_array(name, false);
        }
        self.sync_draft_persistence();
        true
    }
    /// Moves a row from `from` to `to`, reconciling positional schema defaults & errors.
    pub fn move_array_row(&mut self, name: &str, from: usize, to: usize) -> bool {
        if !self
            .arrays
            .get_mut(name)
            .is_some_and(|a| a.move_row(from, to))
        {
            return false;
        }
        if self.schema.is_some() {
            self.reconcile_schema_for_array(name, false);
        }
        self.sync_draft_persistence();
        true
    }
    /// Sets `subfield` on the row identified by stable `row_id` (safe across row reorders).
    pub fn set_array_field_by_id(
        &mut self,
        array_name: &str,
        row_id: ArrayRowId,
        subfield: &str,
        value: DraftValue,
    ) -> bool {
        if !value.is_well_formed() {
            return false;
        }
        let fref = FieldRef::array_cell(array_name, row_id, subfield);
        self.clear_form_errors();
        self.raw_editing_text.remove(&fref);
        self.cancel_async_task_for(&fref);
        let ok = self
            .arrays
            .get_mut(array_name)
            .is_some_and(|a| a.set_by_id(row_id, subfield, value.clone()));
        if ok {
            self.validate_schema_for_ref(&fref, &value, false);
            self.validate_max_length_for_ref(&fref, &value, false);
            self.sync_draft_persistence();
        }
        ok
    }
    /// Marks `subfield` on `row_id` as touched, ends any IME composition left open by the blur,
    /// clears raw editing text, and validates it.
    pub fn touch_array_field_by_id(
        &mut self,
        array_name: &str,
        row_id: ArrayRowId,
        subfield: &str,
    ) -> bool {
        let fref = FieldRef::array_cell(array_name, row_id, subfield);
        self.raw_editing_text.remove(&fref);
        self.composing_fields.remove(&fref);
        let ok = self
            .arrays
            .get_mut(array_name)
            .is_some_and(|a| a.touch_by_id(row_id, subfield));
        if ok && let Some(val) = self.typed_value_by_ref(&fref) {
            self.validate_schema_for_ref(&fref, &val, false);
            self.validate_max_length_for_ref(&fref, &val, false);
        }
        ok
    }
    /// Begins a single-use async validation on a dynamic array row bound to stable [`ArrayRowId`].
    pub fn begin_array_async_validation(
        &mut self,
        array_name: &str,
        row_id: ArrayRowId,
        subfield: &str,
    ) -> Option<ArrayValidationToken> {
        self.arrays
            .get_mut(array_name)?
            .begin_async_validation(row_id, subfield)
    }
    /// Applies an async validation result to `token.row_id` (even if moved).
    pub fn apply_array_async_result(
        &mut self,
        token: &ArrayValidationToken,
        result: Result<(), String>,
    ) -> bool {
        self.arrays
            .get_mut(&token.array)
            .is_some_and(|a| a.apply_async_result(token, result))
    }
}
