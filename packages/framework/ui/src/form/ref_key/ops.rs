//! Canonical [`FieldRef`] resolution, mount ownership, sensitivity, IME composition, and
//! max-length operations on [`FormController`].

use nativeview_primitives::craft::{MaxLengthGuard, StructuredError};

use super::{ArrayRowId, FieldRef};
use crate::form::controller::FormController;
use crate::form::value::{DraftValue, parse_array_path};

impl FormController {
    /// Resolves `name` to its canonical [`FieldRef`], translating registered array paths
    /// (`items[i].sub` / `orders.items[i].sub`) into stable [`ArrayRowId`] references. Returns
    /// `None` when `name` addresses an out-of-bounds index of a registered array.
    pub fn resolve_field_ref(&self, name: &str) -> Option<FieldRef> {
        if let Some((arr, idx, sub)) = parse_array_path(name)
            && let Some(array) = self.arrays.get(arr)
        {
            let row = array.row_at(idx)?;
            return Some(FieldRef::array_cell(arr, row.id(), sub));
        }
        Some(FieldRef::scalar(name))
    }

    /// Formats a canonical [`FieldRef`] back to its current positional path (`None` if removed).
    pub fn format_field_ref(&self, fref: &FieldRef) -> Option<String> {
        match fref {
            FieldRef::Scalar(s) => Some(s.clone()),
            FieldRef::ArrayCell { array, row_id, .. } => {
                let idx = self.arrays.get(array)?.index_of(*row_id)?;
                fref.format_with_index(Some(idx))
            }
        }
    }

    /// Returns the most recent rejected-submit focus target `(current_path, monotonic_seq)`.
    pub fn focus_error_target(&self) -> Option<(String, u32)> {
        let (fref, seq) = self.focus_error_target.as_ref()?;
        Some((self.format_field_ref(fref)?, *seq))
    }

    /// Borrows the current text value of a canonical [`FieldRef`] without allocating.
    #[inline]
    pub fn text_ref_by_ref(&self, fref: &FieldRef) -> Option<&str> {
        match fref {
            FieldRef::Scalar(name) => self.text_ref(name),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)?
                .row_by_id(*row_id)?
                .field(subfield)?
                .value()
                .as_str(),
        }
    }

    /// Returns the current text/wire representation for a canonical [`FieldRef`].
    pub fn text_value_by_ref(&self, fref: &FieldRef) -> String {
        match fref {
            FieldRef::Scalar(name) => self.text_value(name),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)
                .and_then(|a| a.row_by_id(*row_id))
                .and_then(|r| r.field(subfield))
                .map_or_else(String::new, |f| f.value().to_wire_string()),
        }
    }

    /// Claims the restored draft value for canonical `fref` (scalar OR array cell) exactly once.
    pub fn take_restored_draft_by_ref(&mut self, fref: &FieldRef) -> Option<String> {
        self.unclaimed_restored
            .remove(fref)
            .then(|| self.text_value_by_ref(fref))
    }

    /// Returns the visible validation error for a canonical [`FieldRef`] (`None` while disabled).
    pub fn visible_error_by_ref(&self, fref: &FieldRef) -> Option<&str> {
        if self.disabled_fields.contains(fref) {
            return None;
        }
        match fref {
            FieldRef::Scalar(name) => self.state.visible_error(name),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get(array)?
                .row_by_id(*row_id)?
                .visible_error(subfield),
        }
    }

    /// Updates a text value by canonical [`FieldRef`] using shared typed coercion (safe across
    /// dynamic array row reorders!).
    pub fn set_text_by_ref(&mut self, fref: &FieldRef, value: impl Into<String>) {
        self.set_control_text_by_ref(fref, value.into());
    }

    /// Marks a field touched by canonical [`FieldRef`].
    pub fn touch_by_ref(&mut self, fref: &FieldRef) -> bool {
        match fref {
            FieldRef::Scalar(name) => self.touch(name),
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self.touch_array_field_by_id(array, *row_id, subfield),
        }
    }

    pub(crate) fn claim_field_mount(&mut self, name: &str) -> Option<(FieldRef, u64)> {
        let fref = self.resolve_field_ref(name)?;
        let token = self.next_mount_owner.max(1);
        self.next_mount_owner = token.wrapping_add(1).max(1);
        self.mount_owners.insert(fref.clone(), token);
        Some((fref, token))
    }

    pub(crate) fn detach_field_mount(&mut self, fref: &FieldRef, token: u64) {
        if self.mount_owners.get(fref).copied() == Some(token) {
            self.mount_owners.remove(fref);
            self.disabled_fields.remove(fref);
        }
    }

    pub(crate) fn unregister_field_if_owner(&mut self, fref: &FieldRef, token: u64) -> bool {
        if self.mount_owners.get(fref).copied() != Some(token) {
            return false;
        }
        self.mount_owners.remove(fref);
        self.unregister_field_ref(fref)
    }

    pub(crate) fn cleanup_removed_array_row(&mut self, array_name: &str, row_id: ArrayRowId) {
        self.purge_field_meta(&|r: &FieldRef| {
            matches!(r, FieldRef::ArrayCell { array, row_id: rid, .. } if array == array_name && *rid == row_id)
        });
    }

    /// Cancels async tasks and drops the transient per-field state (structured/length errors, IME
    /// composition, raw editing text) of every field matching `doomed`.
    pub(crate) fn purge_transient_meta(&mut self, doomed: &dyn Fn(&FieldRef) -> bool) {
        let tasks: Vec<FieldRef> = self
            .async_tasks
            .keys()
            .filter(|k| doomed(k))
            .cloned()
            .collect();
        for k in tasks {
            self.cancel_async_task_for(&k);
        }
        self.structured_errors.retain(|k, _| !doomed(k));
        self.length_structured_errors.retain(|k, _| !doomed(k));
        self.composing_fields.retain(|k| !doomed(k));
        self.raw_editing_text.retain(|k, _| !doomed(k));
    }

    /// [`Self::purge_transient_meta`] plus every mount-bound flag (optional, disabled, sensitive,
    /// unclaimed restore, mount owner, max length, focus target) of fields matching `doomed`.
    pub(crate) fn purge_field_meta(&mut self, doomed: &dyn Fn(&FieldRef) -> bool) {
        self.purge_transient_meta(doomed);
        self.optional.retain(|k| !doomed(k));
        self.disabled_fields.retain(|k| !doomed(k));
        self.sensitive_fields.retain(|k| !doomed(k));
        self.unclaimed_restored.retain(|k| !doomed(k));
        self.mount_owners.retain(|k, _| !doomed(k));
        self.field_max_lengths.retain(|k, _| !doomed(k));
        if self
            .focus_error_target
            .as_ref()
            .is_some_and(|(r, _)| doomed(r))
        {
            self.focus_error_target = None;
        }
    }

    /// Marks canonical `fref` as sensitive (never persisted in drafts nor restored from them),
    /// re-saving the draft when this controller has active edits/revisions so previously persisted
    /// plaintext is dropped immediately without wiping an unrestored draft on initial mount.
    pub fn set_sensitive_by_ref(&mut self, fref: &FieldRef, sensitive: bool) {
        let changed = if sensitive {
            self.sensitive_fields.insert(fref.clone())
        } else {
            self.sensitive_fields.remove(fref)
        };
        if changed
            && sensitive
            && self.persist_key.is_some()
            && (self.is_dirty() || self.draft_revision > 0)
        {
            self.sync_draft_persistence();
        }
    }

    /// Marks `name` (scalar or registered array cell) as sensitive; see [`Self::set_sensitive_by_ref`].
    pub fn set_sensitive(&mut self, name: &str, sensitive: bool) {
        if let Some(fref) = self.resolve_field_ref(name) {
            self.set_sensitive_by_ref(&fref, sensitive);
        }
    }

    /// Returns `true` when `fref` is marked sensitive by its mounted control or the caller.
    #[inline]
    pub fn is_sensitive_by_ref(&self, fref: &FieldRef) -> bool {
        self.sensitive_fields.contains(fref)
    }

    /// Zero-allocation sensitivity lookup for scalar `name` (draft encode hot path).
    #[inline]
    pub(crate) fn is_sensitive_scalar(&self, name: &str) -> bool {
        !self.sensitive_fields.is_empty()
            && self
                .sensitive_fields
                .iter()
                .any(|r| matches!(r, FieldRef::Scalar(s) if s == name))
    }

    /// Zero-allocation sensitivity lookup for one array cell (draft encode hot path).
    #[inline]
    pub(crate) fn is_sensitive_cell(&self, arr: &str, rid: ArrayRowId, sub: &str) -> bool {
        !self.sensitive_fields.is_empty()
            && self.sensitive_fields.iter().any(|r| {
                matches!(r, FieldRef::ArrayCell { array, row_id, subfield } if array == arr && *row_id == rid && subfield == sub)
            })
    }

    /// Unregisters a mounted field by path (resolving array cells to stable row IDs).
    pub fn unregister_field(&mut self, name: &str) -> bool {
        let Some(fref) = self.resolve_field_ref(name) else {
            return false;
        };
        self.unregister_field_ref(&fref)
    }

    /// Unregisters a mounted field by canonical [`FieldRef`].
    pub fn unregister_field_ref(&mut self, fref: &FieldRef) -> bool {
        self.purge_field_meta(&|r: &FieldRef| r == fref);
        let removed = match fref {
            FieldRef::Scalar(name) => {
                self.typed_fields.remove(name);
                self.restored_synthetic_baselines.remove(name);
                self.state.unregister_field(name)
            }
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => self
                .arrays
                .get_mut(array)
                .is_some_and(|a| a.unregister_subfield_by_id(*row_id, subfield)),
        };
        if removed {
            self.sync_draft_persistence();
        }
        removed
    }

    /// Registers or clears an overflow-tolerant max-length constraint bound to `name`.
    pub fn set_field_max_length(&mut self, name: &str, max_chars: Option<usize>, label: &str) {
        if let Some(fref) = self.resolve_field_ref(name) {
            self.set_field_max_length_by_ref(&fref, max_chars, label);
        }
    }

    /// Registers or clears an overflow-tolerant max-length constraint bound to `fref`.
    pub fn set_field_max_length_by_ref(
        &mut self,
        fref: &FieldRef,
        max_chars: Option<usize>,
        label: &str,
    ) {
        if let Some(max) = max_chars {
            self.field_max_lengths
                .insert(fref.clone(), (max, label.to_owned()));
            if let Some(val) = self.typed_value_by_ref(fref) {
                self.validate_max_length_for_ref(fref, &val, false);
            }
        } else {
            self.field_max_lengths.remove(fref);
            self.length_structured_errors.remove(fref);
            self.set_length_error_for_ref(fref, None);
        }
    }

    /// Updates active IME composition state for `name`.
    pub fn set_field_composing(&mut self, name: &str, composing: bool) {
        if let Some(fref) = self.resolve_field_ref(name) {
            self.set_field_composing_by_ref(&fref, composing);
        }
    }

    /// Updates active IME composition state for canonical `fref`.
    pub fn set_field_composing_by_ref(&mut self, fref: &FieldRef, composing: bool) {
        if composing {
            self.composing_fields.insert(fref.clone());
        } else {
            self.composing_fields.remove(fref);
        }
        if let Some(val) = self.typed_value_by_ref(fref) {
            self.validate_schema_for_ref(fref, &val, false);
            self.validate_max_length_for_ref(fref, &val, false);
        }
    }

    /// Returns the length or schema structured error for `fref`, prioritizing length errors when
    /// present without erasing underlying schema errors.
    pub fn structured_error_by_ref(&self, fref: &FieldRef) -> Option<&StructuredError> {
        self.length_structured_errors
            .get(fref)
            .or_else(|| self.structured_errors.get(fref))
    }

    pub(crate) fn validate_max_length_for_ref(
        &mut self,
        fref: &FieldRef,
        value: &DraftValue,
        force_committed: bool,
    ) -> bool {
        let Some((max, label)) = self.field_max_lengths.get(fref).cloned() else {
            return true;
        };
        let Some(text) = value.as_str() else {
            self.length_structured_errors.remove(fref);
            self.set_length_error_for_ref(fref, None);
            return true;
        };
        let mut guard = MaxLengthGuard::new();
        if !force_committed && self.composing_fields.contains(fref) {
            guard.begin_composition();
        }
        let outcome = guard.evaluate_chars(text, max);
        if let Some(se) = outcome.to_structured_error(&label) {
            let msg = se.announcement();
            self.length_structured_errors.insert(fref.clone(), se);
            self.set_length_error_for_ref(fref, Some(msg));
            false
        } else {
            self.length_structured_errors.remove(fref);
            self.set_length_error_for_ref(fref, None);
            true
        }
    }

    fn set_length_error_for_ref(&mut self, fref: &FieldRef, err: Option<String>) {
        match fref {
            FieldRef::Scalar(n) => {
                let _ = self.state.set_length_error(n, err);
            }
            FieldRef::ArrayCell {
                array,
                row_id,
                subfield,
            } => {
                if let Some(a) = self.arrays.get_mut(array) {
                    a.set_length_error_by_id(*row_id, subfield, err);
                }
            }
        }
    }
}
