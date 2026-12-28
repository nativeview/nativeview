//! [`FormController`] runtime schema binding: installing/replacing a [`FormSchema`], reconciling
//! generated array defaults, and validating scalars and array cells into structured errors.

use std::collections::BTreeSet;

use nativeview_primitives::craft::StructuredError;

use crate::form::controller::FormController;
use crate::form::ref_key::FieldRef;
use crate::form::schema::{FieldKindSchema, FieldSchema, FormSchema};
use crate::form::value::{DraftValue, parse_array_path};

impl FormController {
    /// Attaches a dynamic runtime [`FormSchema`] and registers any missing schema fields with
    /// their clean baseline defaults.
    pub fn with_schema(mut self, schema: FormSchema) -> Self {
        self.set_schema(Some(schema));
        self
    }

    /// Replaces or clears the dynamic runtime [`FormSchema`], cleaning up stale schema errors and
    /// raw editing buffers and pruning obsolete untouched generated defaults from both live and
    /// baseline rows before installing, reconciling, and validating the new schema exactly once.
    pub fn set_schema(&mut self, schema: Option<FormSchema>) {
        self.structured_errors.clear();
        self.raw_editing_text.clear();
        self.state.clear_all_schema_errors();
        for array in self.arrays.values_mut() {
            array.clear_all_schema_errors();
        }
        if let Some(ref s) = schema {
            for field in s.fields() {
                if field.name.contains("[]")
                    || parse_array_path(&field.name).is_some()
                    || self.state.has_field(&field.name)
                {
                    continue;
                }
                let def = crate::form::coerce::coerce_value_to_kind(
                    field.kind,
                    field.default_value.clone(),
                );
                if matches!(field.kind, FieldKindSchema::Text | FieldKindSchema::Any)
                    && matches!(def, DraftValue::Text(_))
                {
                    self.state
                        .register_field(field.name.clone(), def.to_wire_string());
                } else {
                    self.register_typed_field(field.name.clone(), def);
                }
            }
        }
        self.schema = schema;
        self.reconcile_existing_scalars_to_schema();
        let arr_names = self.array_order.clone();
        for arr_name in &arr_names {
            self.reconcile_array_schema_defaults(arr_name, true);
        }
        if self.schema.is_some() {
            let _ = self.validate_all_schema(false);
        }
    }

    pub(crate) fn reconcile_schema_for_array(&mut self, array_name: &str, update_baseline: bool) {
        self.reconcile_array_schema_defaults(array_name, update_baseline);
        if self.schema.is_some() {
            let _ = self.validate_all_schema(false);
        }
    }

    fn reconcile_array_schema_defaults(&mut self, array_name: &str, update_baseline: bool) {
        if self.schema.is_some() {
            self.reconcile_array_types_to_schema(array_name, update_baseline);
        }
        let concrete: Vec<(usize, String, DraftValue)> = self
            .schema
            .as_ref()
            .map(|s| {
                s.concrete_indexed_fields_for(array_name)
                    .into_iter()
                    .map(|(idx, sub, fs)| {
                        (
                            idx,
                            sub.to_owned(),
                            crate::form::coerce::coerce_value_to_kind(
                                fs.kind,
                                fs.default_value.clone(),
                            ),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (mut pruned_refs, mut changed_cells): (Vec<FieldRef>, Vec<(FieldRef, DraftValue)>) =
            (Vec::new(), Vec::new());
        if let Some(arr) = self.arrays.get_mut(array_name) {
            if update_baseline {
                arr.reconcile_baseline_defaults(&concrete);
            }
            for row_idx in 0..arr.len() {
                let active: BTreeSet<&str> = concrete
                    .iter()
                    .filter(|(c_idx, _, _)| *c_idx == row_idx)
                    .map(|(_, sub, _)| sub.as_str())
                    .collect();
                if let Some((row_id, pruned)) = arr.prune_live_schema_defaults(row_idx, &active) {
                    for sub in pruned {
                        pruned_refs.push(FieldRef::array_cell(array_name, row_id, sub));
                    }
                }
            }
            for (idx, sub, def) in &concrete {
                if let Some((row_id, true)) = arr.ensure_live_schema_default(*idx, sub, def.clone())
                {
                    changed_cells
                        .push((FieldRef::array_cell(array_name, row_id, sub), def.clone()));
                }
            }
        }
        for fref in pruned_refs {
            self.cancel_async_task_for(&fref);
            self.length_structured_errors.remove(&fref);
        }
        for (fref, val) in changed_cells {
            self.cancel_async_task_for(&fref);
            self.validate_max_length_for_ref(&fref, &val, false);
        }
    }

    /// Returns the structured (*what*, *why*, *next action*) error for `name` (resolving array
    /// positions to stable [`crate::form::ArrayRowId`]s and combining schema + length errors).
    pub fn structured_error(&self, name: &str) -> Option<&StructuredError> {
        let fref = self.resolve_field_ref(name)?;
        self.structured_error_by_ref(&fref)
    }

    /// Returns the structured error for `name` only while its error is visible.
    pub fn visible_structured_error(&self, name: &str) -> Option<&StructuredError> {
        self.visible_error(name)?;
        self.structured_error(name)
    }

    /// Looks up the active [`FieldSchema`] matching canonical `fref` (exact concrete path first,
    /// falling back to wildcard array pattern `array[].subfield`).
    pub(crate) fn schema_for_ref(&self, fref: &FieldRef) -> Option<&FieldSchema> {
        let schema = self.schema.as_ref()?;
        match fref {
            FieldRef::Scalar(name) => schema.get(name),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => {
                let concrete = self
                    .arrays
                    .get(array)
                    .and_then(|a| a.index_of(*row_id))
                    .and_then(|idx| {
                        schema
                            .fields
                            .get(&crate::form::value::format_array_field_path(
                                array, idx, subfield,
                            ))
                    });
                concrete.or_else(|| schema.get_array_subfield(array, subfield))
            }
        }
    }

    pub(crate) fn validate_schema_for_ref(
        &mut self,
        fref: &FieldRef,
        value: &DraftValue,
        force_committed: bool,
    ) -> bool {
        let composing = !force_committed && self.composing_fields.contains(fref);
        let outcome = match self.schema_for_ref(fref) {
            Some(fs) => fs.validate_with_composition(value, composing),
            None => Ok(()),
        };
        match outcome {
            Ok(()) => {
                self.structured_errors.remove(fref);
                self.set_schema_error_for_ref(fref, None);
                true
            }
            Err(se) => {
                let msg = se.announcement();
                self.structured_errors.insert(fref.clone(), se);
                self.set_schema_error_for_ref(fref, Some(msg));
                false
            }
        }
    }

    pub(crate) fn validate_all_schema(&mut self, force_committed: bool) -> bool {
        if self.schema.is_none() {
            return true;
        }
        let mut all_ok = true;
        let ids: Vec<String> = self.state.field_ids().to_vec();
        for id in ids {
            let fref = FieldRef::scalar(id);
            if let Some(val) = self.typed_value_by_ref(&fref)
                && !self.validate_schema_for_ref(&fref, &val, force_committed)
            {
                all_ok = false;
            }
        }
        for arr_name in self.array_order.clone() {
            // Clear stale positional/validation-only schema errors for this array before
            // re-evaluating so rows moved OUT of concrete-required indices submit cleanly!
            if let Some(arr) = self.arrays.get_mut(&arr_name) {
                arr.clear_all_schema_errors();
            }
            self.structured_errors.retain(
                |k, _| !matches!(k, FieldRef::ArrayCell { array, .. } if array == &arr_name),
            );
            let wildcard_subs: Vec<String> = self
                .schema
                .as_ref()
                .map(|s| {
                    s.wildcard_subfields_for(&arr_name)
                        .into_iter()
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let concrete_subs: Vec<(usize, String)> = self
                .schema
                .as_ref()
                .map(|s| {
                    s.concrete_indexed_fields_for(&arr_name)
                        .into_iter()
                        .map(|(idx, sub, _)| (idx, sub.to_owned()))
                        .collect()
                })
                .unwrap_or_default();
            let row_checks: Vec<(FieldRef, DraftValue)> = self
                .arrays
                .get(&arr_name)
                .map(|a| {
                    let mut checks = Vec::new();
                    for (idx, row) in a.rows().iter().enumerate() {
                        let mut seen = std::collections::BTreeSet::new();
                        for sub in row.subfield_names() {
                            if let Some(f) = row.field(sub) {
                                seen.insert(sub.as_str());
                                checks.push((
                                    FieldRef::array_cell(&arr_name, row.id(), sub),
                                    f.value().clone(),
                                ));
                            }
                        }
                        for req_sub in &wildcard_subs {
                            if seen.insert(req_sub.as_str()) {
                                checks.push((
                                    FieldRef::array_cell(&arr_name, row.id(), req_sub),
                                    DraftValue::Null,
                                ));
                            }
                        }
                        for (c_idx, c_sub) in &concrete_subs {
                            if *c_idx == idx && seen.insert(c_sub.as_str()) {
                                checks.push((
                                    FieldRef::array_cell(&arr_name, row.id(), c_sub),
                                    DraftValue::Null,
                                ));
                            }
                        }
                    }
                    checks
                })
                .unwrap_or_default();
            for (fref, val) in row_checks {
                if !self.validate_schema_for_ref(&fref, &val, force_committed) {
                    all_ok = false;
                }
            }
        }
        all_ok
    }

    fn set_schema_error_for_ref(&mut self, fref: &FieldRef, err: Option<String>) {
        match fref {
            FieldRef::Scalar(name) => {
                let _ = self.state.set_schema_error(name, err);
            }
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => {
                if let Some(arr) = self.arrays.get_mut(array) {
                    arr.set_schema_error_by_id(*row_id, subfield, err);
                }
            }
        }
    }
}
