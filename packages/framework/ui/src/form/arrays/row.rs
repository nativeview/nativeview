//! Per-row state ([`ArrayRowState`]) and async validation tokens ([`ArrayValidationToken`])
//! for dynamic field arrays.

use std::collections::{BTreeMap, BTreeSet};

use crate::form::ref_key::ArrayRowId;
use crate::form::state::FieldState;
use crate::form::value::DraftValue;

/// Single-use validation token binding an in-flight async validation to a specific array row by
/// stable [`ArrayRowId`] and non-reusable `validation_id`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArrayValidationToken {
    /// Array name/prefix (e.g. `"items"`).
    pub array: String,
    /// Stable row identifier.
    pub row_id: ArrayRowId,
    /// Subfield key within the row (e.g. `"sku"` or `"address.city"`).
    pub subfield: String,
    /// Monotonic async generation captured when validation began.
    pub generation: u64,
    pub(crate) validation_id: u64,
}

impl ArrayValidationToken {
    /// Returns the non-reusable validation ID issued when this check began.
    #[inline]
    pub const fn validation_id(&self) -> u64 {
        self.validation_id
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct ValidationOnlyCell {
    pub(super) schema_error: Option<String>,
    pub(super) length_error: Option<String>,
    pub(super) submitted: bool,
}

impl ValidationOnlyCell {
    #[inline]
    pub(super) fn error(&self) -> Option<&str> {
        self.length_error
            .as_deref()
            .or(self.schema_error.as_deref())
    }
    #[inline]
    pub(super) fn visible_error(&self) -> Option<&str> {
        self.submitted.then(|| self.error()).flatten()
    }
    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.schema_error.is_none() && self.length_error.is_none()
    }
}

/// Per-row state inside a [`super::FieldArrayState`].
#[derive(Debug, Clone)]
pub struct ArrayRowState {
    pub(super) id: ArrayRowId,
    pub(super) field_order: Vec<String>,
    pub(super) fields: BTreeMap<String, FieldState<DraftValue>>,
    pub(super) validation_only: BTreeMap<String, ValidationOnlyCell>,
    pub(super) schema_defaults: BTreeSet<String>,
}

impl ArrayRowState {
    pub(super) fn new(id: ArrayRowId, initial: BTreeMap<String, DraftValue>) -> Self {
        let mut field_order = Vec::with_capacity(initial.len());
        let mut fields = BTreeMap::new();
        for (k, v) in initial {
            field_order.push(k.clone());
            fields.insert(k.clone(), FieldState::new(k, v));
        }
        Self {
            id,
            field_order,
            fields,
            validation_only: BTreeMap::new(),
            schema_defaults: BTreeSet::new(),
        }
    }
    /// Stable row identifier.
    #[inline]
    pub const fn id(&self) -> ArrayRowId {
        self.id
    }
    /// Subfield keys in deterministic registration order.
    #[inline]
    pub fn subfield_names(&self) -> &[String] {
        &self.field_order
    }
    /// Borrows a subfield's [`FieldState<DraftValue>`].
    #[inline]
    pub fn field(&self, subfield: &str) -> Option<&FieldState<DraftValue>> {
        self.fields.get(subfield)
    }
    /// Mutably borrows a subfield's [`FieldState<DraftValue>`].
    #[inline]
    pub fn field_mut(&mut self, subfield: &str) -> Option<&mut FieldState<DraftValue>> {
        self.fields.get_mut(subfield)
    }
    /// Active error on `subfield` (including validation-only missing cells without polluting membership).
    #[inline]
    pub fn error(&self, subfield: &str) -> Option<&str> {
        self.fields.get(subfield).map_or_else(
            || {
                self.validation_only
                    .get(subfield)
                    .and_then(ValidationOnlyCell::error)
            },
            FieldState::error,
        )
    }
    /// Visible error on `subfield` (after touch or submit).
    #[inline]
    pub fn visible_error(&self, subfield: &str) -> Option<&str> {
        self.fields.get(subfield).map_or_else(
            || {
                self.validation_only
                    .get(subfield)
                    .and_then(ValidationOnlyCell::visible_error)
            },
            FieldState::visible_error,
        )
    }
    /// Returns `true` if any subfield in this row has been touched.
    #[inline]
    pub fn is_touched(&self) -> bool {
        self.fields.values().any(FieldState::is_touched)
    }
    /// Returns `true` when every subfield (and validation-only cell) in this row has no error.
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.fields.values().all(FieldState::is_valid)
            && self.validation_only.values().all(|v| v.error().is_none())
    }
    /// Returns `true` while any subfield in this row has an in-flight async validation.
    #[inline]
    pub fn is_validating(&self) -> bool {
        self.fields.values().any(FieldState::is_validating)
    }
    /// Marks all subfields and validation-only cells in this row submitted.
    pub fn mark_submitted(&mut self) {
        for f in self.fields.values_mut() {
            f.mark_submitted();
        }
        for v in self.validation_only.values_mut() {
            v.submitted = true;
        }
    }
    /// Clears all server errors on this row.
    pub fn clear_server_errors(&mut self) {
        for f in self.fields.values_mut() {
            f.set_server_error(None);
        }
    }
    /// Clears all schema errors on this row.
    pub fn clear_schema_errors(&mut self) {
        for f in self.fields.values_mut() {
            f.set_schema_error(None);
        }
        self.validation_only.retain(|_, v| {
            v.schema_error = None;
            !v.is_empty()
        });
    }
    /// Clears all length errors on this row.
    pub fn clear_length_errors(&mut self) {
        for f in self.fields.values_mut() {
            f.set_length_error(None);
        }
        self.validation_only.retain(|_, v| {
            v.length_error = None;
            !v.is_empty()
        });
    }
    /// Commits every subfield's current value as its new clean baseline.
    pub fn commit_clean_baseline(&mut self) {
        for f in self.fields.values_mut() {
            f.commit_clean_baseline();
        }
        for v in self.validation_only.values_mut() {
            v.submitted = false;
        }
        self.schema_defaults.clear();
    }
    /// Resets every subfield back to its clean baseline.
    pub fn reset_to_clean(&mut self) {
        for f in self.fields.values_mut() {
            f.reset_to_clean();
        }
        self.validation_only.clear();
        self.schema_defaults.clear();
    }
    /// Ensures `subfield` exists with clean baseline `initial`, returning a mutable reference.
    /// Preserves untouched `schema_defaults` tracking when merely mounting/ensuring an existing cell.
    pub fn ensure_field(
        &mut self,
        subfield: &str,
        initial: DraftValue,
    ) -> &mut FieldState<DraftValue> {
        self.validation_only.remove(subfield);
        if !self.fields.contains_key(subfield) {
            self.schema_defaults.remove(subfield);
            self.field_order.push(subfield.to_owned());
        }
        self.fields
            .entry(subfield.to_owned())
            .or_insert_with(|| FieldState::new(subfield.to_owned(), initial))
    }
    #[inline]
    pub(crate) fn is_untouched_schema_default(&self, subfield: &str) -> bool {
        self.schema_defaults.contains(subfield)
            && self.fields.get(subfield).is_some_and(|f| !f.is_dirty())
    }
    pub(crate) fn ensure_schema_default(
        &mut self,
        subfield: &str,
        default_val: DraftValue,
    ) -> bool {
        if self.is_untouched_schema_default(subfield) {
            return self
                .fields
                .get_mut(subfield)
                .is_some_and(|slot| slot.update_default_in_place(default_val));
        }
        if self.fields.contains_key(subfield) {
            return false;
        }
        self.validation_only.remove(subfield);
        let owned = subfield.to_owned();
        self.field_order.push(owned.clone());
        self.fields
            .insert(owned.clone(), FieldState::new(owned.clone(), default_val));
        self.schema_defaults.insert(owned);
        true
    }
    pub(crate) fn prune_obsolete_schema_defaults(
        &mut self,
        active_subs: &BTreeSet<&str>,
    ) -> Vec<String> {
        if self.schema_defaults.is_empty() {
            return Vec::new();
        }
        let stale: Vec<String> = self
            .schema_defaults
            .iter()
            .filter(|sub| {
                !active_subs.contains(sub.as_str())
                    && self.fields.get(sub.as_str()).is_some_and(|f| !f.is_dirty())
            })
            .cloned()
            .collect();
        for sub in &stale {
            self.schema_defaults.remove(sub);
            self.fields.remove(sub);
            self.field_order.retain(|k| k != sub);
        }
        stale
    }
    pub(super) fn set_existing_or_insert(&mut self, subfield: &str, value: DraftValue) {
        self.schema_defaults.remove(subfield);
        if let Some(slot) = self.fields.get_mut(subfield) {
            slot.set_value(value);
            return;
        }
        self.validation_only.remove(subfield);
        let owned = subfield.to_owned();
        self.field_order.push(owned.clone());
        let mut slot = FieldState::new(owned.clone(), DraftValue::Null);
        slot.set_value(value);
        self.fields.insert(owned, slot);
    }
    /// Removes `subfield` from this row (for conditional subfields inside array rows).
    pub fn unregister_subfield(&mut self, subfield: &str) -> bool {
        self.validation_only.remove(subfield);
        self.schema_defaults.remove(subfield);
        if self.fields.remove(subfield).is_some() {
            self.field_order.retain(|k| k != subfield);
            true
        } else {
            false
        }
    }
    pub(super) fn snapshot_map(&self) -> BTreeMap<String, DraftValue> {
        let mut snap = BTreeMap::new();
        for sub in &self.field_order {
            if !self.is_untouched_schema_default(sub)
                && let Some(f) = self.fields.get(sub)
            {
                snap.insert(sub.clone(), f.value().clone());
            }
        }
        snap
    }
}
