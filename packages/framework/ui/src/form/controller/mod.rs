//! Reusable headless [`FormController`] combining [`FormState`], dynamic field arrays,
//! canonical [`FieldRef`] keys, typed [`DraftValue`]s, runtime [`FormSchema`], debounced async
//! validation, IME-aware max-length validation, and hardened drafts.

mod submit;

use std::collections::{BTreeMap, BTreeSet};

use nativeview_primitives::craft::{CivilDate, StructuredError};
use nativeview_reactive::Task;

use crate::form::FormState;
use crate::form::arrays::FieldArrayState;
use crate::form::draft_scope::{
    DraftPolicy, DraftScope, FormDraftSyncHub, alloc_writer_id, current_epoch_ms,
};
use crate::form::ref_key::{FieldRef, FormClock};
use crate::form::schema::FormSchema;
use crate::form::value::{DraftValue, parse_array_path};
use crate::form_draft::{DEFAULT_MAX_FORM_DRAFT_BYTES, FormDraftStorage, default_draft_storage};

/// Reusable headless controller combining [`FormState`] validation/dirty tracking, dynamic field
/// arrays, typed values, runtime schemas, debounced async validation, and hardened draft saving
/// and restoration via [`FormDraftStorage`].
pub struct FormController {
    pub(crate) state: FormState,
    pub(crate) arrays: BTreeMap<String, FieldArrayState>,
    pub(crate) array_order: Vec<String>,
    pub(crate) typed_fields: BTreeSet<String>,
    pub(crate) schema: Option<FormSchema>,
    pub(crate) structured_errors: BTreeMap<FieldRef, StructuredError>,
    pub(crate) length_structured_errors: BTreeMap<FieldRef, StructuredError>,
    pub(super) form_structured_error: Option<StructuredError>,
    pub(crate) persist_key: Option<String>,
    pub(crate) storage: Box<dyn FormDraftStorage>,
    pub(crate) draft_policy: DraftPolicy,
    pub(crate) writer_id: u64,
    pub(crate) last_synced_writer_id: u64,
    pub(crate) draft_revision: u64,
    pub(crate) sync_hub: Option<FormDraftSyncHub>,
    clock: Option<FormClock>,
    pub(crate) restored_draft: bool,
    pub(crate) unclaimed_restored: BTreeSet<FieldRef>,
    pub(crate) restored_synthetic_baselines: BTreeSet<String>,
    pub(crate) optional: BTreeSet<FieldRef>,
    pub(crate) disabled_fields: BTreeSet<FieldRef>,
    pub(crate) sensitive_fields: BTreeSet<FieldRef>,
    pub(crate) max_draft_bytes: usize,
    pub(super) form_error: Option<String>,
    pub(crate) focus_error_target: Option<(FieldRef, u32)>,
    pub(super) focus_error_seq: u32,
    pub(super) reject_count: u32,
    pub(crate) mount_owners: BTreeMap<FieldRef, u64>,
    pub(crate) next_mount_owner: u64,
    pub(crate) composing_fields: BTreeSet<FieldRef>,
    pub(crate) field_max_lengths: BTreeMap<FieldRef, (usize, String)>,
    pub(crate) async_tasks: BTreeMap<FieldRef, (u64, Task)>,
    pub(crate) raw_editing_text: BTreeMap<FieldRef, String>,
}

impl Default for FormController {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for FormController {
    fn drop(&mut self) {
        for (_, task) in core::mem::take(&mut self.async_tasks).into_values() {
            task.cancel();
        }
    }
}

impl FormController {
    fn from_parts(
        persist_key: Option<String>,
        storage: Box<dyn FormDraftStorage>,
        draft_policy: DraftPolicy,
    ) -> Self {
        Self {
            state: FormState::new(),
            arrays: BTreeMap::new(),
            array_order: Vec::new(),
            typed_fields: BTreeSet::new(),
            schema: None,
            structured_errors: BTreeMap::new(),
            length_structured_errors: BTreeMap::new(),
            form_structured_error: None,
            persist_key,
            storage,
            draft_policy,
            writer_id: alloc_writer_id(),
            last_synced_writer_id: 0,
            draft_revision: 0,
            sync_hub: None,
            clock: None,
            restored_draft: false,
            unclaimed_restored: BTreeSet::new(),
            restored_synthetic_baselines: BTreeSet::new(),
            optional: BTreeSet::new(),
            disabled_fields: BTreeSet::new(),
            sensitive_fields: BTreeSet::new(),
            max_draft_bytes: DEFAULT_MAX_FORM_DRAFT_BYTES,
            form_error: None,
            focus_error_target: None,
            focus_error_seq: 0,
            reject_count: 0,
            mount_owners: BTreeMap::new(),
            next_mount_owner: 1,
            composing_fields: BTreeSet::new(),
            field_max_lengths: BTreeMap::new(),
            async_tasks: BTreeMap::new(),
            raw_editing_text: BTreeMap::new(),
        }
    }
    /// Creates an ephemeral form controller without draft persistence.
    pub fn new() -> Self {
        Self::from_parts(None, default_draft_storage(), DraftPolicy::default())
    }
    /// Creates a form controller persisting dirty drafts under `persist_key` in `storage` (without opening default storage).
    pub fn with_persistence<S: FormDraftStorage + 'static>(
        persist_key: impl Into<String>,
        storage: S,
    ) -> Self {
        Self::from_parts(
            Some(persist_key.into()),
            Box::new(storage),
            DraftPolicy::default(),
        )
    }
    /// Creates a form controller persisting dirty drafts under a multi-tenant [`DraftScope`].
    pub fn with_scoped_persistence<S: FormDraftStorage + 'static>(
        scope: DraftScope,
        storage: S,
        policy: DraftPolicy,
    ) -> Self {
        Self::from_parts(Some(scope.storage_key()), Box::new(storage), policy)
    }
    /// Creates a form controller persisting drafts under `persist_key` with platform default storage.
    pub fn with_default_persistence(persist_key: impl Into<String>) -> Self {
        Self::from_parts(
            Some(persist_key.into()),
            default_draft_storage(),
            DraftPolicy::default(),
        )
    }

    /// Overrides the [`DraftPolicy`] (TTL, secret-key stripping, extra redacted keys).
    pub fn with_draft_policy(mut self, policy: DraftPolicy) -> Self {
        self.draft_policy = policy;
        self
    }
    /// Attaches a cross-tab [`FormDraftSyncHub`] used to broadcast and adopt external draft edits.
    pub fn with_sync_hub(mut self, hub: FormDraftSyncHub) -> Self {
        self.sync_hub = Some(hub);
        self
    }
    /// Injects a deterministic wall clock (`Option<u64>` epoch ms) for TTL expiry on all targets.
    pub fn with_clock(mut self, clock: FormClock) -> Self {
        self.clock = Some(clock);
        self
    }

    pub(crate) fn now_ms(&self) -> Option<u64> {
        if let Some(ref clk) = self.clock {
            clk()
        } else {
            current_epoch_ms()
        }
    }

    /// Returns the configured draft persistence key, if any.
    #[inline]
    pub fn persist_key(&self) -> Option<&str> {
        self.persist_key.as_deref()
    }
    /// Returns this controller's unique writer identity.
    #[inline]
    pub const fn writer_id(&self) -> u64 {
        self.writer_id
    }
    /// Returns the latest persisted or adopted draft revision.
    #[inline]
    pub const fn draft_revision(&self) -> u64 {
        self.draft_revision
    }
    /// Returns the attached cross-tab sync hub, if any.
    #[inline]
    pub fn sync_hub(&self) -> Option<&FormDraftSyncHub> {
        self.sync_hub.as_ref()
    }
    /// Returns a shared reference to the underlying [`FormState`].
    #[inline]
    pub fn state(&self) -> &FormState {
        &self.state
    }
    /// Returns a mutable reference to the underlying [`FormState`].
    #[inline]
    pub fn state_mut(&mut self) -> &mut FormState {
        &mut self.state
    }
    /// Returns `true` when any field or dynamic array differs from its clean baseline.
    #[inline]
    pub fn is_dirty(&self) -> bool {
        self.state.is_dirty() || self.arrays.values().any(FieldArrayState::is_dirty)
    }
    /// Returns `true` when the form has no unsaved edits and can safely navigate away.
    #[inline]
    pub fn can_pop(&self) -> bool {
        !self.is_dirty()
    }
    /// Returns `true` when a persisted draft was restored and has not yet been cleared.
    #[inline]
    pub fn has_restored_draft(&self) -> bool {
        self.restored_draft
    }
    /// Returns any form-level error.
    #[inline]
    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }
    /// Returns any structured form-level error (*what*, *why*, *next action*).
    #[inline]
    pub fn form_structured_error(&self) -> Option<&StructuredError> {
        self.form_structured_error.as_ref()
    }
    /// Sets or clears the form-level error message.
    #[inline]
    pub fn set_form_error(&mut self, error: Option<String>) {
        self.form_structured_error = None;
        self.form_error = error;
    }
    /// Returns `true` when every registered enabled field and array cell currently has no error
    /// (disabled fields are re-checked automatically once re-enabled).
    #[inline]
    pub fn is_valid(&self) -> bool {
        if self.disabled_fields.is_empty() {
            self.state.is_valid() && self.arrays.values().all(FieldArrayState::is_valid)
        } else {
            self.first_enabled_error_ref().is_none()
        }
    }
    /// Returns `true` while any enabled field or array row has an in-flight async validation.
    #[inline]
    pub fn is_validating(&self) -> bool {
        if self.disabled_fields.is_empty() {
            self.state.is_validating() || self.arrays.values().any(FieldArrayState::is_validating)
        } else {
            self.has_enabled_validating()
        }
    }
    /// Returns `true` after a submission attempt since the last reset or commit.
    #[inline]
    pub fn is_submitted(&self) -> bool {
        self.state.is_submitted()
    }
    /// Monotonic count of rejected submissions (used to trigger shake feedback).
    #[inline]
    pub const fn reject_count(&self) -> u32 {
        self.reject_count
    }

    fn array_ensure_if_registered(&mut self, name: &str, initial: DraftValue) -> bool {
        let Some((arr_name, idx, sub)) = parse_array_path(name) else {
            return false;
        };
        let Some(arr) = self.arrays.get_mut(arr_name) else {
            return false;
        };
        if let Some(row_id) = arr.row_at(idx).map(|r| r.id()) {
            let _ = arr.ensure_by_id(row_id, sub, initial);
        }
        true
    }

    /// Registers a text field with its clean baseline value (routing registered array paths
    /// through canonical array cells without creating flat scalar shadows). Re-registering an
    /// existing scalar cancels its async task and drops its stale transient metadata.
    pub fn register_text_field(
        &mut self,
        name: impl Into<String>,
        initial: impl Into<String>,
    ) -> &mut Self {
        let (name, initial) = (name.into(), initial.into());
        if self.array_ensure_if_registered(&name, DraftValue::Text(initial.clone())) {
            return self;
        }
        self.forget_scalar_meta(&name);
        self.typed_fields.remove(&name);
        self.state.register_field(name.clone(), initial);
        self.revalidate_max_length(&name);
        self
    }

    fn forget_scalar_meta(&mut self, name: &str) {
        if !self.state.has_field(name) {
            return;
        }
        let fref = FieldRef::scalar(name);
        self.purge_transient_meta(&|r: &FieldRef| *r == fref);
        self.unclaimed_restored.remove(&fref);
        self.restored_synthetic_baselines.remove(name);
    }

    fn revalidate_max_length(&mut self, name: &str) {
        if self.field_max_lengths.is_empty() {
            return;
        }
        let fref = FieldRef::scalar(name);
        if let Some(v) = self.typed_value_by_ref(&fref) {
            self.validate_max_length_for_ref(&fref, &v, false);
        }
    }

    /// Adopts the first mounting control's `initial` as the clean baseline of a scalar that a
    /// pre-mount draft restore auto-registered with a synthetic (`""` / `Null`) baseline.
    pub(crate) fn claim_synthetic_baseline(&mut self, name: &str, initial: DraftValue) -> bool {
        if !self.restored_synthetic_baselines.remove(name) {
            return false;
        }
        if let Some(f) = self.state.field_mut::<String>(name) {
            f.set_initial_in_place(initial.to_wire_string());
        } else if let Some(f) = self.state.field_mut::<DraftValue>(name) {
            f.set_initial_in_place(initial);
        }
        true
    }

    /// Ensures a text field (or registered array cell) exists with `initial` coerced to any
    /// active typed schema expectation.
    pub fn ensure_text_field(&mut self, name: &str, initial: &str) {
        self.ensure_control_text_field(name, initial);
    }

    /// Registers a typed non-string field (`Bool`, `Int`, `Float`, `Date`, `Enum`, `Text`, `Null`).
    pub fn register_typed_field(
        &mut self,
        name: impl Into<String>,
        initial: DraftValue,
    ) -> &mut Self {
        let name = name.into();
        if self.array_ensure_if_registered(&name, initial.clone()) {
            return self;
        }
        self.forget_scalar_meta(&name);
        self.typed_fields.insert(name.clone());
        self.state.register_field(name.clone(), initial);
        self.revalidate_max_length(&name);
        self
    }

    /// Ensures a typed field (or registered array cell) exists with clean baseline `initial`.
    pub fn ensure_typed_field(&mut self, name: &str, initial: DraftValue) {
        if self.array_ensure_if_registered(name, initial.clone()) {
            return;
        }
        if !self.state.has_field(name) {
            self.register_typed_field(name, initial);
        } else {
            self.claim_synthetic_baseline(name, initial);
        }
    }

    /// Attaches a synchronous validator to a registered text field.
    pub fn add_text_validator<F: Fn(&String) -> Result<(), String> + 'static>(
        &mut self,
        name: &str,
        validator: F,
    ) -> bool {
        self.state.add_field_validator::<String, F>(name, validator)
    }

    /// Attaches a synchronous validator to a registered typed [`DraftValue`] field.
    pub fn add_typed_validator<F: Fn(&DraftValue) -> Result<(), String> + 'static>(
        &mut self,
        name: &str,
        validator: F,
    ) -> bool {
        self.state
            .add_field_validator::<DraftValue, F>(name, validator)
    }

    /// Borrows the current text value of `name` without allocating.
    #[inline]
    pub fn text_ref(&self, name: &str) -> Option<&str> {
        if let Some(s) = self.state.value::<String>(name) {
            return Some(s.as_str());
        }
        if let Some(v) = self.state.value::<DraftValue>(name) {
            return v.as_str();
        }
        let (arr, idx, sub) = parse_array_path(name)?;
        self.arrays
            .get(arr)?
            .row_at(idx)?
            .field(sub)?
            .value()
            .as_str()
    }

    /// Marks `name` as omitted from submissions while its value is empty.
    pub fn mark_optional(&mut self, name: &str) {
        if let Some(fref) = self.resolve_field_ref(name) {
            self.optional.insert(fref);
        }
    }

    pub(crate) fn set_disabled_by_ref(&mut self, fref: &FieldRef, disabled: bool) {
        if disabled {
            self.disabled_fields.insert(fref.clone());
        } else if self.disabled_fields.remove(fref)
            && let Some(val) = self.typed_value_by_ref(fref)
        {
            self.validate_schema_for_ref(fref, &val, false);
            self.validate_max_length_for_ref(fref, &val, false);
        }
    }
    pub(crate) fn set_disabled(&mut self, name: &str, disabled: bool) {
        if let Some(fref) = self.resolve_field_ref(name) {
            self.set_disabled_by_ref(&fref, disabled);
        }
    }
    #[inline]
    pub(crate) fn is_disabled_by_ref(&self, fref: &FieldRef) -> bool {
        self.disabled_fields.contains(fref)
    }
    pub(crate) fn is_disabled(&self, name: &str) -> bool {
        self.resolve_field_ref(name)
            .is_some_and(|r| self.disabled_fields.contains(&r))
    }
    #[cfg(feature = "text-input")]
    pub(crate) fn field_max_length_matches_by_ref(
        &self,
        fref: &FieldRef,
        max_chars: Option<usize>,
        label: &str,
    ) -> bool {
        match (self.field_max_lengths.get(fref), max_chars) {
            (Some((m, l)), Some(max)) => *m == max && l == label,
            (None, None) => true,
            _ => false,
        }
    }
    #[cfg(feature = "text-input")]
    pub(crate) fn field_max_length_matches(
        &self,
        name: &str,
        max_chars: Option<usize>,
        label: &str,
    ) -> bool {
        self.resolve_field_ref(name)
            .map_or(max_chars.is_none(), |r| {
                self.field_max_length_matches_by_ref(&r, max_chars, label)
            })
    }

    /// Claims the restored draft value of `name` (scalar OR array cell) exactly once.
    pub fn take_restored_draft(&mut self, name: &str) -> Option<String> {
        let fref = self.resolve_field_ref(name)?;
        self.take_restored_draft_by_ref(&fref)
    }

    /// Returns the current text/wire representation of `name` (or empty string if unregistered).
    pub fn text_value(&self, name: &str) -> String {
        if let Some(s) = self.text_ref(name) {
            return s.to_owned();
        }
        self.typed_value(name)
            .map_or_else(String::new, |v| v.to_wire_string())
    }

    /// Returns the current typed [`DraftValue`] of `name`.
    pub fn typed_value(&self, name: &str) -> Option<DraftValue> {
        let fref = self.resolve_field_ref(name)?;
        self.typed_value_by_ref(&fref)
    }

    pub(crate) fn typed_value_by_ref(&self, fref: &FieldRef) -> Option<DraftValue> {
        match fref {
            FieldRef::Scalar(name) => self.state.value::<DraftValue>(name).cloned().or_else(|| {
                self.state
                    .value::<String>(name)
                    .map(|s| DraftValue::Text(s.clone()))
            }),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)?
                .row_by_id(*row_id)?
                .field(subfield)
                .map(|f| f.value().clone()),
        }
    }

    pub(crate) fn clear_form_errors(&mut self) {
        self.form_error = None;
        self.form_structured_error = None;
    }

    /// Updates a text field (or registered array cell) with typed schema coercion and zero extra
    /// heap allocations on steady-state plain-text scalar edits when no schema/max-length/async
    /// rules apply.
    pub fn set_text(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        self.clear_form_errors();
        if !name.contains('[')
            && !self.typed_fields.contains(name)
            && self.state.field::<String>(name).is_some()
            && !self.schema_expects_non_text_scalar(name)
        {
            if !self.async_tasks.is_empty() {
                let fref = FieldRef::scalar(name);
                self.cancel_async_task_for(&fref);
            }
            if self.schema.is_some() || !self.field_max_lengths.is_empty() {
                let (fref, dv) = (FieldRef::scalar(name), DraftValue::Text(value.clone()));
                let _ = self.state.set_value(name, value);
                self.validate_schema_for_ref(&fref, &dv, false);
                self.validate_max_length_for_ref(&fref, &dv, false);
            } else {
                let _ = self.state.set_value(name, value);
            }
            if self.persist_key.is_some() {
                self.sync_draft_persistence();
            }
            return;
        }
        let Some(fref) = self.resolve_field_ref(name) else {
            return;
        };
        self.set_control_text_by_ref(&fref, value);
    }

    /// Updates a typed field (or registered array cell), cancels stale async checks, runs
    /// validators, and saves the dirty draft.
    pub fn set_typed(&mut self, name: &str, value: DraftValue) {
        let Some(fref) = self.resolve_field_ref(name) else {
            return;
        };
        self.set_typed_by_ref(&fref, value);
    }

    /// Convenience typed boolean setter.
    #[inline]
    pub fn set_bool(&mut self, name: &str, value: bool) {
        self.set_typed(name, DraftValue::Bool(value));
    }
    /// Convenience typed boolean getter.
    #[inline]
    pub fn bool_value(&self, name: &str) -> Option<bool> {
        self.typed_value(name).and_then(|v| v.as_bool())
    }
    /// Convenience typed integer setter.
    #[inline]
    pub fn set_int(&mut self, name: &str, value: i64) {
        self.set_typed(name, DraftValue::Int(value));
    }
    /// Convenience typed integer getter.
    #[inline]
    pub fn int_value(&self, name: &str) -> Option<i64> {
        self.typed_value(name).and_then(|v| v.as_i64())
    }
    /// Convenience typed finite floating-point setter (rejects non-finite values).
    pub fn set_float(&mut self, name: &str, value: f64) -> bool {
        let Some(v) = DraftValue::finite_float(value) else {
            return false;
        };
        self.set_typed(name, v);
        true
    }
    /// Convenience typed floating-point getter.
    #[inline]
    pub fn float_value(&self, name: &str) -> Option<f64> {
        self.typed_value(name).and_then(|v| v.as_f64())
    }
    /// Convenience typed calendar date setter.
    #[inline]
    pub fn set_date(&mut self, name: &str, date: CivilDate) {
        self.set_typed(name, DraftValue::from_civil_date(date));
    }
    /// Convenience typed calendar date getter.
    #[inline]
    pub fn date_value(&self, name: &str) -> Option<CivilDate> {
        self.typed_value(name).and_then(|v| v.as_date())
    }
    /// Convenience typed enum variant setter.
    #[inline]
    pub fn set_enum(&mut self, name: &str, variant: impl Into<String>) {
        self.set_typed(name, DraftValue::enum_variant(variant));
    }
    /// Convenience typed enum variant getter.
    #[inline]
    pub fn enum_value(&self, name: &str) -> Option<String> {
        self.typed_value(name).and_then(|v| match v {
            DraftValue::Enum(s) => Some(s),
            _ => None,
        })
    }
}
