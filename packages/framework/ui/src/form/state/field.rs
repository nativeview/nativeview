//! Single-field validation state (`FieldState`), async generation tokens (`ValidationToken`),
//! and internal type-erased field storage for [`super::FormState`].

use std::any::Any;

/// Monotonic token tying an in-flight asynchronous validation to a specific field and value
/// revision so stale out-of-order async results are dropped cleanly.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ValidationToken {
    /// Identifier of the field being validated asynchronously.
    pub field_id: String,
    /// Monotonic generation counter captured when validation started.
    pub generation: u64,
}

/// Strongly typed single-field state tracking clean baseline vs current value, touched/submitted
/// visibility, sync/cross-field/async errors, and async validation generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldState<T> {
    id: String,
    initial: T,
    value: T,
    touched: bool,
    submitted: bool,
    pub(super) sync_error: Option<String>,
    cross_error: Option<String>,
    async_error: Option<String>,
    server_error: Option<String>,
    async_generation: u64,
    validating: bool,
}

impl<T: Clone + PartialEq> FieldState<T> {
    /// Creates a clean, untouched field with `initial` as both its baseline and current value.
    pub fn new(id: impl Into<String>, initial: T) -> Self {
        Self {
            id: id.into(),
            value: initial.clone(),
            initial,
            touched: false,
            submitted: false,
            sync_error: None,
            cross_error: None,
            async_error: None,
            server_error: None,
            async_generation: 0,
            validating: false,
        }
    }

    /// Returns this field's registered identifier.
    #[inline]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the field's current value.
    #[inline]
    pub fn value(&self) -> &T {
        &self.value
    }

    /// Returns the field's clean baseline value.
    #[inline]
    pub fn initial(&self) -> &T {
        &self.initial
    }

    /// Updates the current field value, bumps the async generation counter (invalidating any
    /// in-flight async checks), and clears any stale async error.
    pub fn set_value(&mut self, value: T) {
        self.value = value;
        self.async_generation = self.async_generation.wrapping_add(1);
        self.async_error = None;
        self.server_error = None;
        self.validating = false;
    }

    /// Returns `true` when the current value differs from the clean baseline.
    #[inline]
    pub fn is_dirty(&self) -> bool {
        self.value != self.initial
    }

    /// Returns `true` after the field has been blurred or explicitly touched.
    #[inline]
    pub fn is_touched(&self) -> bool {
        self.touched
    }

    /// Returns `true` after the enclosing form has been submitted.
    #[inline]
    pub fn is_submitted(&self) -> bool {
        self.submitted
    }

    /// Marks the field as touched (typically on blur), allowing errors to become visible.
    #[inline]
    pub fn mark_touched(&mut self) {
        self.touched = true;
    }

    /// Marks the field as submitted, allowing errors to become visible even if untouched.
    #[inline]
    pub fn mark_submitted(&mut self) {
        self.submitted = true;
    }

    /// Runs a synchronous validator against the current value and stores its result.
    pub fn validate_sync<F>(&mut self, validator: F) -> bool
    where
        F: Fn(&T) -> Result<(), String>,
    {
        match validator(&self.value) {
            Ok(()) => {
                self.sync_error = None;
                true
            }
            Err(msg) => {
                self.sync_error = Some(msg);
                false
            }
        }
    }

    /// Explicitly sets or clears the cross-field validation error attached to this field.
    #[inline]
    pub fn set_cross_error(&mut self, error: Option<String>) {
        self.cross_error = error;
    }

    /// Explicitly sets or clears a server-returned field error (auto-cleared on edit).
    #[inline]
    pub fn set_server_error(&mut self, error: Option<String>) {
        self.server_error = error;
    }

    /// Starts an asynchronous validation cycle and returns a [`ValidationToken`] stamped with the
    /// field's current generation. Any earlier tokens become stale immediately.
    pub fn begin_async_validation(&mut self) -> ValidationToken {
        self.async_generation = self.async_generation.wrapping_add(1);
        self.validating = true;
        ValidationToken {
            field_id: self.id.clone(),
            generation: self.async_generation,
        }
    }

    /// Applies an asynchronous validation outcome only if `token` matches both `field_id` and the
    /// active `generation`. Returns `true` if applied, or `false` if dropped as stale.
    pub fn apply_async_result(
        &mut self,
        token: &ValidationToken,
        result: Result<(), String>,
    ) -> bool {
        if token.field_id != self.id || token.generation != self.async_generation {
            return false;
        }
        self.validating = false;
        self.async_error = result.err();
        true
    }

    /// Returns `true` while an asynchronous validation check is in flight.
    #[inline]
    pub fn is_validating(&self) -> bool {
        self.validating
    }

    /// Returns the monotonic generation counter used to guard async validation callbacks.
    #[inline]
    pub fn async_generation(&self) -> u64 {
        self.async_generation
    }

    /// Returns the highest-priority active error regardless of `touched`/`submitted` state.
    #[inline]
    pub fn error(&self) -> Option<&str> {
        self.sync_error
            .as_deref()
            .or(self.cross_error.as_deref())
            .or(self.async_error.as_deref())
            .or(self.server_error.as_deref())
    }

    /// Returns the active error only once the field has been blurred (`touched`) or the form has
    /// been submitted (`submitted`), preventing aggressive error banners on the first keystroke.
    #[inline]
    pub fn visible_error(&self) -> Option<&str> {
        if self.touched || self.submitted {
            self.error()
        } else {
            None
        }
    }

    /// Returns `true` when this field currently has no validation error.
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.error().is_none()
    }

    /// Restores the field to its clean baseline, clears errors and interaction flags, and
    /// increments the async generation to discard any in-flight async checks.
    pub fn reset_to_clean(&mut self) {
        self.value = self.initial.clone();
        self.touched = false;
        self.submitted = false;
        self.sync_error = None;
        self.cross_error = None;
        self.async_error = None;
        self.server_error = None;
        self.validating = false;
        self.async_generation = self.async_generation.wrapping_add(1);
    }

    /// Commits the current value as the new clean baseline (e.g. after a successful save) and
    /// clears `touched` and `submitted` flags.
    pub fn commit_clean_baseline(&mut self) {
        self.initial = self.value.clone();
        self.touched = false;
        self.submitted = false;
        self.server_error = None;
    }
}

pub(super) type SyncValidator<T> = Box<dyn Fn(&T) -> Result<(), String>>;

pub(super) struct TypedFieldSlot<T> {
    pub(super) state: FieldState<T>,
    pub(super) validators: Vec<SyncValidator<T>>,
}

pub(super) trait DynField {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn is_dirty(&self) -> bool;
    fn is_touched(&self) -> bool;
    fn mark_touched(&mut self);
    fn mark_submitted(&mut self);
    fn run_sync_validators(&mut self) -> bool;
    fn set_cross_error(&mut self, error: Option<String>);
    fn set_server_error(&mut self, error: Option<String>);
    fn begin_async_validation(&mut self) -> ValidationToken;
    fn apply_async_result(&mut self, token: &ValidationToken, result: Result<(), String>) -> bool;
    fn is_validating(&self) -> bool;
    fn error(&self) -> Option<&str>;
    fn visible_error(&self) -> Option<&str>;
    fn reset_to_clean(&mut self);
    fn commit_clean_baseline(&mut self);
}

impl<T: Clone + PartialEq + 'static> DynField for TypedFieldSlot<T> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.state.is_dirty()
    }

    fn is_touched(&self) -> bool {
        self.state.is_touched()
    }

    fn mark_touched(&mut self) {
        self.state.mark_touched();
    }

    fn mark_submitted(&mut self) {
        self.state.mark_submitted();
    }

    fn run_sync_validators(&mut self) -> bool {
        for validator in &self.validators {
            if let Err(msg) = validator(self.state.value()) {
                self.state.sync_error = Some(msg);
                return false;
            }
        }
        self.state.sync_error = None;
        true
    }

    fn set_cross_error(&mut self, error: Option<String>) {
        self.state.set_cross_error(error);
    }

    fn set_server_error(&mut self, error: Option<String>) {
        self.state.set_server_error(error);
    }

    fn begin_async_validation(&mut self) -> ValidationToken {
        self.state.begin_async_validation()
    }

    fn apply_async_result(&mut self, token: &ValidationToken, result: Result<(), String>) -> bool {
        self.state.apply_async_result(token, result)
    }

    fn is_validating(&self) -> bool {
        self.state.is_validating()
    }

    fn error(&self) -> Option<&str> {
        self.state.error()
    }

    fn visible_error(&self) -> Option<&str> {
        self.state.visible_error()
    }

    fn reset_to_clean(&mut self) {
        self.state.reset_to_clean();
    }

    fn commit_clean_baseline(&mut self) {
        self.state.commit_clean_baseline();
    }
}
