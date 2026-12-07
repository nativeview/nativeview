//! Reusable headless [`FormController`] combining [`FormState`] validation/dirty tracking with
//! automatic draft saving, restoration, and post-submit clearing via [`FormDraftStorage`].

use std::collections::{BTreeMap, BTreeSet};

use crate::form::FormState;
use crate::form_draft::{
    decode_form_draft, default_draft_storage, encode_form_draft, FormDraftStorage,
    DEFAULT_MAX_FORM_DRAFT_BYTES,
};

/// Reusable headless controller combining [`FormState`] validation/dirty tracking with automatic
/// draft saving and restoration via [`FormDraftStorage`].
pub struct FormController {
    state: FormState,
    persist_key: Option<String>,
    storage: Box<dyn FormDraftStorage>,
    restored_draft: bool,
    /// Restored draft fields no control has claimed yet ([`Self::take_restored_draft`]).
    unclaimed_restored: BTreeSet<String>,
    /// Fields omitted from submissions while empty (unchecked checkbox, unselected radio).
    optional: BTreeSet<String>,
    max_draft_bytes: usize,
    form_error: Option<String>,
}

impl Default for FormController {
    fn default() -> Self {
        Self::new()
    }
}

impl FormController {
    /// Creates an ephemeral form controller without draft persistence.
    pub fn new() -> Self {
        Self {
            state: FormState::new(),
            persist_key: None,
            storage: default_draft_storage(),
            restored_draft: false,
            unclaimed_restored: BTreeSet::new(),
            optional: BTreeSet::new(),
            max_draft_bytes: DEFAULT_MAX_FORM_DRAFT_BYTES,
            form_error: None,
        }
    }

    /// Creates a form controller persisting dirty drafts under `persist_key` in `storage`.
    pub fn with_persistence<S: FormDraftStorage + 'static>(
        persist_key: impl Into<String>,
        storage: S,
    ) -> Self {
        Self {
            persist_key: Some(persist_key.into()),
            storage: Box::new(storage),
            ..Self::new()
        }
    }

    /// Creates a form controller persisting drafts under `persist_key` with the platform default storage.
    pub fn with_default_persistence(persist_key: impl Into<String>) -> Self {
        Self {
            persist_key: Some(persist_key.into()),
            ..Self::new()
        }
    }

    /// Returns the configured draft persistence key, if any.
    #[inline]
    pub fn persist_key(&self) -> Option<&str> {
        self.persist_key.as_deref()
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

    /// Registers a text field with its clean baseline value.
    pub fn register_text_field(
        &mut self,
        name: impl Into<String>,
        initial: impl Into<String>,
    ) -> &mut Self {
        self.state.register_field(name, initial.into());
        self
    }

    /// Registers a text field with `initial` only if not yet registered (preserves user edits
    /// and restored drafts across re-renders).
    pub fn ensure_text_field(&mut self, name: &str, initial: &str) {
        if self.state.field::<String>(name).is_none() {
            self.state.register_field(name, initial.to_owned());
        }
    }

    /// Attaches a synchronous validator to a registered text field.
    pub fn add_text_validator<F>(&mut self, name: &str, validator: F) -> bool
    where
        F: Fn(&String) -> Result<(), String> + 'static,
    {
        self.state.add_field_validator::<String, F>(name, validator)
    }

    /// Borrows the current text value of `name` without allocating (`None` if unregistered).
    #[inline]
    pub fn text_ref(&self, name: &str) -> Option<&str> {
        self.state.value::<String>(name).map(String::as_str)
    }

    /// Marks `name` as omitted from submissions while its value is empty, like a native unchecked
    /// checkbox or an unselected radio group (drafts still record the empty value).
    pub fn mark_optional(&mut self, name: &str) {
        if !self.optional.contains(name) {
            self.optional.insert(name.to_owned());
        }
    }

    /// Claims the restored draft value of `name` exactly once: the first control mounting under
    /// that name applies it through its own `on_change`; later mounts never re-apply it.
    pub fn take_restored_draft(&mut self, name: &str) -> Option<String> {
        self.unclaimed_restored
            .remove(name)
            .then(|| self.text_value(name))
    }

    /// Returns the current text value of `name` (or empty string if unregistered).
    pub fn text_value(&self, name: &str) -> String {
        self.state
            .value::<String>(name)
            .cloned()
            .unwrap_or_default()
    }

    /// Updates a text field (auto-registering with empty baseline if absent), runs validators,
    /// and automatically saves the dirty draft when `persist_key` is configured.
    pub fn set_text(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if self.state.field::<String>(name).is_none() {
            self.state.register_field(name, String::new());
        }
        self.form_error = None;
        let _ = self.state.set_value(name, value);
        self.sync_draft_persistence();
    }

    /// Marks `name` as touched (on blur) and re-runs validators.
    pub fn touch(&mut self, name: &str) -> bool {
        self.state.touch(name)
    }

    /// Restores any previously saved draft for `persist_key` into registered (or new) fields,
    /// preserving each field's clean baseline so [`Self::is_dirty`] reflects unsaved changes.
    pub fn restore_draft(&mut self) -> bool {
        let Some(key) = self.persist_key.clone() else {
            return false;
        };
        let Some(raw) = self.storage.load_draft(&key) else {
            return false;
        };
        let Some(fields) = decode_form_draft(&raw) else {
            return false;
        };
        let mut applied_any = false;
        for (name, val) in fields {
            if self.state.field::<String>(&name).is_none() {
                self.state.register_field(name.clone(), String::new());
            }
            if self.state.set_value(&name, val) {
                applied_any = true;
            }
            self.unclaimed_restored.insert(name);
        }
        if applied_any {
            self.restored_draft = true;
        }
        applied_any
    }

    /// Returns `true` when any field differs from its clean baseline.
    #[inline]
    pub fn is_dirty(&self) -> bool {
        self.state.is_dirty()
    }

    /// Returns `true` when the form has no unsaved edits and can safely navigate away.
    #[inline]
    pub fn can_pop(&self) -> bool {
        self.state.can_pop()
    }

    /// Returns `true` when a persisted draft was restored and has not yet been cleared.
    #[inline]
    pub fn has_restored_draft(&self) -> bool {
        self.restored_draft
    }

    /// Explicitly removes any saved draft and clears the restored-draft flag.
    pub fn clear_draft(&mut self) {
        if let Some(ref key) = self.persist_key {
            self.storage.clear_draft(key);
        }
        self.restored_draft = false;
    }

    /// Returns the active validation error for `name`, regardless of touched/submitted state.
    pub fn error(&self, name: &str) -> Option<&str> {
        self.state.error(name)
    }

    /// Returns the active error for `name` only after the field was touched or the form submitted.
    pub fn visible_error(&self, name: &str) -> Option<&str> {
        self.state.visible_error(name)
    }

    /// Returns any form-level error (e.g. non-field server/transport errors).
    #[inline]
    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    /// Sets or clears the form-level error message.
    #[inline]
    pub fn set_form_error(&mut self, error: Option<String>) {
        self.form_error = error;
    }

    /// Attaches or clears a server error on `name` (falling back to `form_error` if `name` is
    /// empty or does not match a registered field).
    pub fn set_field_server_error(&mut self, name: &str, error: Option<String>) {
        if name.is_empty() || !self.state.set_server_error(name, error.clone()) {
            self.form_error = error;
        }
    }

    /// Clears prior server errors and applies a batch of `(field_name, message)` server errors.
    /// Matching fields receive visible inline errors; empty or unknown field names aggregate into
    /// [`Self::form_error`].
    pub fn apply_server_errors(&mut self, errors: &[(String, String)]) {
        self.clear_server_errors();
        let mut form_msgs = Vec::new();
        for (field, msg) in errors {
            if field.is_empty() || !self.state.set_server_error(field, Some(msg.clone())) {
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
        self.state.clear_server_errors();
    }

    /// Returns `true` when every registered field currently has no validation error.
    pub fn is_valid(&self) -> bool {
        self.state.is_valid()
    }

    /// Returns `true` after a submission attempt has been made since the last reset or commit.
    pub fn is_submitted(&self) -> bool {
        self.state.is_submitted()
    }

    /// Collects the submitted field values as a deterministic map: empty optional fields
    /// ([`Self::mark_optional`]) are omitted like native unchecked checkboxes.
    pub fn field_values(&self) -> BTreeMap<String, String> {
        self.collect_values(true)
    }

    /// Every registered value (drafts keep empty optional fields so an unchecked box restores).
    fn collect_values(&self, omit_empty_optional: bool) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for id in self.state.field_ids() {
            if let Some(val) = self.state.value::<String>(id)
                && !(omit_empty_optional && val.is_empty() && self.optional.contains(id))
            {
                map.insert(id.clone(), val.clone());
            }
        }
        map
    }

    /// Runs full client validation for an asynchronous submit WITHOUT clearing persisted drafts or
    /// committing the clean baseline. Call [`Self::mark_submit_succeeded`] only once the async
    /// server action resolves `Ok`, or [`Self::apply_server_errors`] / [`Self::set_form_error`] on
    /// rejection so user edits and drafts remain intact.
    pub fn validate_for_submit(&mut self) -> Option<BTreeMap<String, String>> {
        self.clear_server_errors();
        if !self.state.submit() {
            return None;
        }
        Some(self.field_values())
    }

    /// Commits the current field values as the clean baseline, clears server errors, and removes
    /// any persisted draft after a verified asynchronous submission succeeds.
    pub fn mark_submit_succeeded(&mut self) {
        self.clear_server_errors();
        self.state.commit_clean_baseline();
        self.clear_draft();
    }

    /// Runs full validation; if valid, invokes `on_valid` and clears the saved draft + commits the
    /// clean baseline ONLY when `on_valid` returns `Ok(())`.
    pub fn submit_with<F>(&mut self, on_valid: F) -> Result<BTreeMap<String, String>, Option<String>>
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

    /// Resets all fields back to their clean baseline and clears any persisted draft.
    pub fn reset(&mut self) {
        self.form_error = None;
        self.state.reset_to_clean();
        self.clear_draft();
    }

    fn sync_draft_persistence(&mut self) {
        let Some(key) = self.persist_key.clone() else {
            return;
        };
        if !self.state.is_dirty() {
            self.storage.clear_draft(&key);
            self.restored_draft = false;
            return;
        }
        match encode_form_draft(&self.collect_values(false)) {
            Ok(encoded) if encoded.len() <= self.max_draft_bytes => {
                if let Err(err) = self.storage.save_draft(&key, &encoded) {
                    #[cfg(not(target_arch = "wasm32"))]
                    eprintln!("[nativeview-ui] failed to persist form draft `{key}`: {err}");
                    #[cfg(target_arch = "wasm32")]
                    let _ = err;
                }
            }
            Ok(_) => {}
            Err(err) => {
                #[cfg(not(target_arch = "wasm32"))]
                eprintln!("[nativeview-ui] failed to encode form draft `{key}`: {err}");
                #[cfg(target_arch = "wasm32")]
                let _ = err;
            }
        }
    }
}
