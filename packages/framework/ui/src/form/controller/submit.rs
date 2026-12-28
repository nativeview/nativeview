//! Field touch/error inspection, server errors, value collection, submission, and reset on
//! [`FormController`].

use std::collections::BTreeMap;

use nativeview_primitives::craft::StructuredError;

use super::FormController;
use crate::form::ref_key::FieldRef;
use crate::form::value::{DraftValue, NestedValue, build_nested_values, parse_array_path};

impl FormController {
    /// Marks `name` as touched (on blur), ends any IME composition left open by the blur, clears
    /// any raw editing text buffer, and re-runs validators.
    pub fn touch(&mut self, name: &str) -> bool {
        let Some(fref) = self.resolve_field_ref(name) else {
            return false;
        };
        self.raw_editing_text.remove(&fref);
        self.composing_fields.remove(&fref);
        let ok = match &fref {
            FieldRef::Scalar(k) => self.state.touch(k),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get_mut(array)
                .is_some_and(|a| a.touch_by_id(*row_id, subfield)),
        };
        if ok && let Some(v) = self.typed_value_by_ref(&fref) {
            self.validate_schema_for_ref(&fref, &v, false);
            self.validate_max_length_for_ref(&fref, &v, false);
        }
        ok
    }

    /// Returns the active validation error for `name`.
    pub fn error(&self, name: &str) -> Option<&str> {
        if let Some((arr, idx, sub)) = parse_array_path(name)
            && let Some(array) = self.arrays.get(arr)
        {
            return array.row_at(idx)?.error(sub);
        }
        self.state.error(name)
    }

    /// Returns the active error for `name` only after touched or submitted (`None` while disabled).
    pub fn visible_error(&self, name: &str) -> Option<&str> {
        if !self.disabled_fields.is_empty() && self.is_disabled(name) {
            return None;
        }
        if let Some((arr, idx, sub)) = parse_array_path(name)
            && let Some(array) = self.arrays.get(arr)
        {
            return array.row_at(idx)?.visible_error(sub);
        }
        self.state.visible_error(name)
    }

    /// Sets or clears a structured form-level error, syncing its announcement into `form_error`.
    pub fn set_form_structured_error(&mut self, error: Option<StructuredError>) {
        self.form_error = error.as_ref().map(StructuredError::announcement);
        self.form_structured_error = error;
    }

    /// Attaches or clears a server error on `name` (falling back to `form_error` if unknown).
    pub fn set_field_server_error(&mut self, name: &str, error: Option<String>) {
        if let Some(FieldRef::ArrayCell {
            array,
            row_id,
            subfield,
        }) = self.resolve_field_ref(name)
        {
            if !self
                .arrays
                .get_mut(&array)
                .is_some_and(|a| a.set_server_error_by_id(row_id, &subfield, error.clone()))
            {
                self.form_error = error;
            }
            return;
        }
        if name.is_empty() || !self.state.set_server_error(name, error.clone()) {
            self.form_error = error;
        }
    }

    /// Clears prior server errors and applies a batch of `(field_name, message)` server errors.
    pub fn apply_server_errors(&mut self, errors: &[(String, String)]) {
        self.clear_server_errors();
        let mut form_msgs = Vec::new();
        for (field, msg) in errors {
            let applied = match self.resolve_field_ref(field) {
                Some(FieldRef::ArrayCell {
                    array,
                    row_id,
                    subfield,
                }) => self.arrays.get_mut(&array).is_some_and(|a| {
                    a.set_server_error_by_id(row_id, &subfield, Some(msg.clone()))
                }),
                _ => !field.is_empty() && self.state.set_server_error(field, Some(msg.clone())),
            };
            if !applied {
                form_msgs.push(msg.as_str());
            }
        }
        if !form_msgs.is_empty() {
            self.form_error = Some(form_msgs.join("; "));
        }
    }

    /// Clears all field-level and form-level server errors.
    pub fn clear_server_errors(&mut self) {
        self.form_error = None;
        self.form_structured_error = None;
        self.state.clear_server_errors();
        for array in self.arrays.values_mut() {
            array.clear_server_errors();
        }
    }

    /// Returns all currently invalid enabled field paths in registration/display order.
    pub fn error_fields_in_order(&self) -> Vec<String> {
        let enabled = |r: &FieldRef| !self.disabled_fields.contains(r);
        let mut out: Vec<String> = self
            .state
            .error_fields_in_order()
            .into_iter()
            .filter(|id| self.disabled_fields.is_empty() || enabled(&FieldRef::scalar(*id)))
            .map(str::to_owned)
            .collect();
        for name in &self.array_order {
            if let Some(arr) = self.arrays.get(name) {
                out.extend(
                    arr.error_refs_in_order()
                        .into_iter()
                        .filter(enabled)
                        .filter_map(|r| self.format_field_ref(&r)),
                );
            }
        }
        out
    }

    /// Returns stable [`FieldRef::focus_target_key`] identifiers for all currently invalid enabled fields.
    pub fn error_focus_target_keys_in_order(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .state
            .error_fields_in_order()
            .into_iter()
            .map(FieldRef::scalar)
            .filter(|r| !self.disabled_fields.contains(r))
            .map(|r| r.focus_target_key())
            .collect();
        for name in &self.array_order {
            if let Some(arr) = self.arrays.get(name) {
                out.extend(
                    arr.error_refs_in_order()
                        .into_iter()
                        .filter(|r| !self.disabled_fields.contains(r))
                        .map(|r| r.focus_target_key()),
                );
            }
        }
        out
    }
    /// Returns the first invalid enabled field path in registration order.
    pub fn first_error_field(&self) -> Option<String> {
        self.first_enabled_error_ref()
            .and_then(|r| self.format_field_ref(&r))
    }
    pub(super) fn first_enabled_error_ref(&self) -> Option<FieldRef> {
        for id in self.state.error_fields_in_order() {
            let fref = FieldRef::scalar(id);
            if !self.disabled_fields.contains(&fref) {
                return Some(fref);
            }
        }
        for name in &self.array_order {
            if let Some(arr) = self.arrays.get(name) {
                for r in arr.error_refs_in_order() {
                    if !self.disabled_fields.contains(&r) {
                        return Some(r);
                    }
                }
            }
        }
        None
    }
    pub(super) fn has_enabled_validating(&self) -> bool {
        if self.state.field_ids().iter().any(|id| {
            !self.disabled_fields.contains(&FieldRef::scalar(id))
                && self
                    .state
                    .field_active_validation_id(id)
                    .is_some_and(|v| v != 0)
        }) {
            return true;
        }
        self.array_order
            .iter()
            .filter_map(|n| self.arrays.get(n).map(|a| (n, a)))
            .any(|(n, arr)| {
                arr.rows().iter().any(|row| {
                    row.subfield_names().iter().any(|sub| {
                        row.field(sub).is_some_and(|f| f.is_validating())
                            && !self.disabled_fields.contains(&FieldRef::array_cell(
                                n,
                                row.id(),
                                sub,
                            ))
                    })
                })
            })
    }

    /// Collects submitted string values as a deterministic map (omitting empty optional fields).
    pub fn field_values(&self) -> BTreeMap<String, String> {
        self.collect_all_typed_values(true)
            .into_iter()
            .map(|(k, v)| (k, v.to_wire_string()))
            .collect()
    }

    /// Collects submitted typed [`DraftValue`]s across flat, nested, and dynamic array fields.
    pub fn typed_values(&self) -> BTreeMap<String, DraftValue> {
        self.collect_all_typed_values(true)
    }
    /// Returns deterministic `(name, wire_value)` pairs matching `nativeview-query-view::ActionForm`.
    pub fn submitted_pairs(&self) -> Vec<(String, String)> {
        self.field_values().into_iter().collect()
    }
    /// Projects all submitted typed values into a structured nested [`NestedValue::Object`] tree.
    pub fn nested_values(&self) -> NestedValue {
        let flat = self.collect_all_typed_values(true);
        build_nested_values(flat.iter().map(|(k, v)| (k.as_str(), v.clone())))
    }

    pub(crate) fn collect_scalar_typed_values(
        &self,
        omit_empty_optional: bool,
    ) -> BTreeMap<String, DraftValue> {
        let mut map = BTreeMap::new();
        for id in self.state.field_ids() {
            let fref = FieldRef::scalar(id);
            if omit_empty_optional && self.disabled_fields.contains(&fref) {
                continue;
            }
            let val = self.state.value::<DraftValue>(id).cloned().or_else(|| {
                self.state
                    .value::<String>(id)
                    .map(|s| DraftValue::Text(s.clone()))
            });
            if let Some(v) = val
                && !(omit_empty_optional && v.is_empty() && self.optional.contains(&fref))
            {
                map.insert(id.clone(), v);
            }
        }
        map
    }

    fn collect_all_typed_values(&self, omit_empty_optional: bool) -> BTreeMap<String, DraftValue> {
        let mut map = self.collect_scalar_typed_values(omit_empty_optional);
        for arr_name in &self.array_order {
            if let Some(array) = self.arrays.get(arr_name) {
                for (idx, row) in array.rows().iter().enumerate() {
                    for sub in row.subfield_names() {
                        if let Some(f) = row.field(sub) {
                            let val = f.value();
                            let fref = FieldRef::array_cell(arr_name, row.id(), sub);
                            if omit_empty_optional && self.disabled_fields.contains(&fref) {
                                continue;
                            }
                            if !(omit_empty_optional
                                && val.is_empty()
                                && self.optional.contains(&fref))
                            {
                                map.insert(
                                    crate::form::value::format_array_field_path(arr_name, idx, sub),
                                    val.clone(),
                                );
                            }
                        }
                    }
                }
            }
        }
        map
    }

    /// Runs ALL validation passes unconditionally for their effects, then computes final validity
    /// ONCE ignoring currently disabled fields (re-checked automatically once re-enabled).
    pub fn validate_for_submit(&mut self) -> Option<BTreeMap<String, String>> {
        self.clear_server_errors();
        let _ = self.state.submit();
        for arr_name in self.array_order.clone() {
            if let Some(array) = self.arrays.get_mut(&arr_name) {
                let _ = array.submit();
            }
        }
        let _ = self.validate_all_schema(true);
        for fref in self.field_max_lengths.keys().cloned().collect::<Vec<_>>() {
            if let Some(val) = self.typed_value_by_ref(&fref) {
                let _ = self.validate_max_length_for_ref(&fref, &val, true);
            }
        }
        let first_enabled = self.first_enabled_error_ref();
        if self.has_enabled_validating() || first_enabled.is_some() {
            self.reject_count = self.reject_count.wrapping_add(1);
            if let Some(first_ref) = first_enabled {
                self.focus_error_seq = self.focus_error_seq.wrapping_add(1).max(1);
                self.focus_error_target = Some((first_ref, self.focus_error_seq));
            } else {
                self.focus_error_target = None;
            }
            return None;
        }
        self.focus_error_target = None;
        Some(self.field_values())
    }

    /// Commits current field and array values as the clean baseline, cancels outstanding async
    /// tasks, and clears drafts.
    pub fn mark_submit_succeeded(&mut self) {
        for (_, task) in core::mem::take(&mut self.async_tasks).into_values() {
            task.cancel();
        }
        self.raw_editing_text.clear();
        self.restored_synthetic_baselines.clear();
        self.unclaimed_restored.clear();
        self.clear_server_errors();
        self.state.commit_clean_baseline();
        for array in self.arrays.values_mut() {
            array.commit_clean_baseline();
        }
        self.focus_error_target = None;
        self.clear_draft();
    }

    /// Validates, invokes `on_valid`, and commits clean baseline + clears draft only on `Ok(())`.
    pub fn submit_with<F>(
        &mut self,
        on_valid: F,
    ) -> Result<BTreeMap<String, String>, Option<String>>
    where
        F: FnOnce(&BTreeMap<String, String>) -> Result<(), String>,
    {
        let Some(values) = self.validate_for_submit() else {
            return Err(None);
        };
        match on_valid(&values) {
            Ok(()) => {
                self.mark_submit_succeeded();
                Ok(values)
            }
            Err(err) => Err(Some(err)),
        }
    }

    /// Resets all fields and dynamic arrays back to their clean baseline and clears drafts.
    pub fn reset(&mut self) {
        self.reset_without_broadcast();
        self.clear_draft();
    }

    pub(crate) fn reset_without_broadcast(&mut self) {
        for (_, task) in core::mem::take(&mut self.async_tasks).into_values() {
            task.cancel();
        }
        self.form_error = None;
        self.form_structured_error = None;
        self.structured_errors.clear();
        self.length_structured_errors.clear();
        self.focus_error_target = None;
        self.composing_fields.clear();
        self.raw_editing_text.clear();
        self.restored_draft = false;
        self.unclaimed_restored.clear();
        // Scalars that exist only because a draft restored them before any control mounted are
        // dropped so a later mount registers them with its real baseline.
        for name in core::mem::take(&mut self.restored_synthetic_baselines) {
            self.typed_fields.remove(&name);
            let _ = self.state.unregister_field(&name);
        }
        self.state.reset_to_clean();
        for array in self.arrays.values_mut() {
            array.reset_to_clean();
        }
    }
}
