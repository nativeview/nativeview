//! Headless type-safe [`FormState`] and [`FieldState<T>`] validation, dirty-tracking,
//! Android Predictive Back (`can_pop()`), cross-field validation, and generation-guarded
//! async validation state machine.

mod field;

use std::collections::BTreeMap;
use std::rc::Rc;

use field::{DynField, TypedFieldSlot};
pub use field::{FieldState, ValidationToken};

type CrossValidatorFn = Rc<dyn Fn(&FormState) -> Result<(), String>>;

struct CrossValidator {
    target_field: String,
    validator: CrossValidatorFn,
}

/// Fluent registration handle returned by [`FormState::register_field`] for attaching typed
/// synchronous validators.
pub struct FieldHandle<'a, T: Clone + PartialEq + 'static> {
    form: &'a mut FormState,
    id: String,
    _marker: std::marker::PhantomData<T>,
}

impl<'a, T: Clone + PartialEq + 'static> FieldHandle<'a, T> {
    /// Appends a synchronous field validator executed in registration order.
    pub fn with_validator<F>(self, validator: F) -> Self
    where
        F: Fn(&T) -> Result<(), String> + 'static,
    {
        let _ = self.form.add_field_validator(&self.id, validator);
        self
    }
}

/// Heterogeneous, type-safe headless form controller with deterministic registration ordering,
/// dirty-tracking, Android Predictive Back compatibility (`can_pop()`), cross-field validation,
/// and generation-guarded async validation.
///
/// # Examples
///
/// ```
/// use nativeview_ui::FormState;
///
/// let mut form = FormState::new();
/// form.register_field("email", String::new())
///     .with_validator(|v| (!v.is_empty()).then_some(()).ok_or_else(|| "Required".into()));
///
/// assert!(!form.submit());
/// assert_eq!(form.visible_error("email"), Some("Required"));
///
/// form.set_value("email", "ada@nativeview.org".to_string());
/// assert!(form.submit());
/// assert!(form.is_dirty());
/// ```
#[derive(Default)]
pub struct FormState {
    order: Vec<String>,
    fields: BTreeMap<String, Box<dyn DynField>>,
    cross_validators: Vec<CrossValidator>,
    submitted: bool,
}

impl FormState {
    /// Creates an empty, clean form state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers (or replaces) a typed field with its clean baseline value.
    pub fn register_field<T: Clone + PartialEq + 'static>(
        &mut self,
        id: impl Into<String>,
        initial: T,
    ) -> FieldHandle<'_, T> {
        let id = id.into();
        if !self.fields.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.fields.insert(
            id.clone(),
            Box::new(TypedFieldSlot {
                state: FieldState::new(id.clone(), initial),
                validators: Vec::new(),
            }),
        );
        FieldHandle {
            form: self,
            id,
            _marker: std::marker::PhantomData,
        }
    }

    /// Attaches a synchronous validator to an existing typed field. Returns `false` if the field
    /// is missing or has a different type `T`.
    pub fn add_field_validator<T, F>(&mut self, id: &str, validator: F) -> bool
    where
        T: Clone + PartialEq + 'static,
        F: Fn(&T) -> Result<(), String> + 'static,
    {
        let Some(slot) = self
            .fields
            .get_mut(id)
            .and_then(|f| f.as_any_mut().downcast_mut::<TypedFieldSlot<T>>())
        else {
            return false;
        };
        slot.validators.push(Box::new(validator));
        true
    }

    /// Registers a cross-field validator whose error attaches to `target_field`
    /// (for example `password == confirm_password`).
    pub fn add_cross_validator<F>(&mut self, target_field: impl Into<String>, validator: F)
    where
        F: Fn(&FormState) -> Result<(), String> + 'static,
    {
        self.cross_validators.push(CrossValidator {
            target_field: target_field.into(),
            validator: Rc::new(validator),
        });
    }

    /// Returns a typed reference to the [`FieldState<T>`] for `id`.
    #[expect(
        clippy::disallowed_methods,
        reason = "FormController heterogeneous typed field map"
    )]
    pub fn field<T: Clone + PartialEq + 'static>(&self, id: &str) -> Option<&FieldState<T>> {
        self.fields
            .get(id)
            .and_then(|f| f.as_any().downcast_ref::<TypedFieldSlot<T>>())
            .map(|slot| &slot.state)
    }

    /// Returns the current typed value for `id`.
    pub fn value<T: Clone + PartialEq + 'static>(&self, id: &str) -> Option<&T> {
        self.field::<T>(id).map(FieldState::value)
    }

    /// Updates a typed field's value, invalidates in-flight async checks for that field, and
    /// re-evaluates its sync validators and all cross-field validators.
    pub fn set_value<T: Clone + PartialEq + 'static>(&mut self, id: &str, value: T) -> bool {
        let Some(slot) = self
            .fields
            .get_mut(id)
            .and_then(|f| f.as_any_mut().downcast_mut::<TypedFieldSlot<T>>())
        else {
            return false;
        };
        slot.state.set_value(value);
        slot.run_sync_validators();
        self.run_cross_validators();
        true
    }

    /// Marks `id` as touched (on blur) and validates it plus cross-field rules.
    pub fn touch(&mut self, id: &str) -> bool {
        let Some(field) = self.fields.get_mut(id) else {
            return false;
        };
        field.mark_touched();
        field.run_sync_validators();
        self.run_cross_validators();
        true
    }

    /// Returns `true` if `id` is registered and has been touched.
    pub fn is_touched(&self, id: &str) -> bool {
        self.fields.get(id).is_some_and(|f| f.is_touched())
    }

    /// Returns `true` if `id` is registered and differs from its clean baseline.
    pub fn is_field_dirty(&self, id: &str) -> bool {
        self.fields.get(id).is_some_and(|f| f.is_dirty())
    }

    /// Returns `true` if any registered field differs from its clean baseline.
    pub fn is_dirty(&self) -> bool {
        self.fields.values().any(|f| f.is_dirty())
    }

    /// Unsaved-changes navigation guard compatible with Android Predictive Back: returns `true`
    /// when the form has no dirty fields and can safely pop without data loss.
    #[inline]
    pub fn can_pop(&self) -> bool {
        !self.is_dirty()
    }

    /// Returns all dirty field IDs in registration order.
    pub fn dirty_fields(&self) -> Vec<&str> {
        self.order
            .iter()
            .filter(|id| self.fields.get(*id).is_some_and(|f| f.is_dirty()))
            .map(String::as_str)
            .collect()
    }

    /// Returns all registered field IDs in registration order.
    #[inline]
    pub fn field_ids(&self) -> &[String] {
        &self.order
    }

    /// Begins an async validation cycle on `id` and returns a generation-stamped token.
    pub fn begin_async_validation(&mut self, id: &str) -> Option<ValidationToken> {
        self.fields
            .get_mut(id)
            .map(|f| f.begin_async_validation())
    }

    /// Applies an async validation result iff `token` matches the field's current generation.
    /// Returns `false` if the token is stale or the field no longer exists.
    pub fn apply_async_result(
        &mut self,
        token: ValidationToken,
        result: Result<(), String>,
    ) -> bool {
        self.fields
            .get_mut(&token.field_id)
            .is_some_and(|f| f.apply_async_result(&token, result))
    }

    /// Returns `true` while an asynchronous validation is in flight for `id`.
    pub fn is_field_validating(&self, id: &str) -> bool {
        self.fields.get(id).is_some_and(|f| f.is_validating())
    }

    /// Returns `true` while any registered field has an in-flight asynchronous validation.
    pub fn is_validating(&self) -> bool {
        self.fields.values().any(|f| f.is_validating())
    }

    /// Runs sync validators for one field plus all cross-field validators.
    pub fn validate_field(&mut self, id: &str) -> bool {
        let Some(field) = self.fields.get_mut(id) else {
            return false;
        };
        field.run_sync_validators();
        self.run_cross_validators();
        self.error(id).is_none()
    }

    /// Evaluates every registered sync field validator and every cross-field validator.
    pub fn validate_all(&mut self) -> bool {
        for field in self.fields.values_mut() {
            field.run_sync_validators();
        }
        self.run_cross_validators();
        self.is_valid()
    }

    /// Marks the form and all fields submitted (revealing all validation errors), runs full
    /// validation, and returns `true` iff every field is currently valid.
    pub fn submit(&mut self) -> bool {
        self.submitted = true;
        for field in self.fields.values_mut() {
            field.mark_submitted();
        }
        self.validate_all()
    }

    /// Returns `true` after [`Self::submit`] has been called since the last reset or commit.
    #[inline]
    pub fn is_submitted(&self) -> bool {
        self.submitted
    }

    /// Sets or clears a server validation error on field `id`, marking it submitted when `Some`.
    pub fn set_server_error(&mut self, id: &str, error: Option<String>) -> bool {
        let Some(field) = self.fields.get_mut(id) else {
            return false;
        };
        if error.is_some() {
            field.mark_submitted();
        }
        field.set_server_error(error);
        true
    }

    /// Clears all server-attached field errors across every registered field.
    pub fn clear_server_errors(&mut self) {
        for field in self.fields.values_mut() {
            field.set_server_error(None);
        }
    }

    /// Returns the active validation error for `id` regardless of touched/submitted state.
    pub fn error(&self, id: &str) -> Option<&str> {
        self.fields.get(id).and_then(|f| f.error())
    }

    /// Returns the active validation error for `id` once touched or submitted.
    pub fn visible_error(&self, id: &str) -> Option<&str> {
        self.fields.get(id).and_then(|f| f.visible_error())
    }

    /// Returns `true` when every registered field currently has no validation error.
    pub fn is_valid(&self) -> bool {
        self.fields.values().all(|f| f.error().is_none())
    }

    /// Returns the first invalid field ID in registration order (for scroll-to-error and
    /// screen-reader announcement).
    pub fn first_error_field(&self) -> Option<&str> {
        self.order
            .iter()
            .find(|id| self.fields.get(*id).is_some_and(|f| f.error().is_some()))
            .map(String::as_str)
    }

    /// Returns the first field ID in registration order that currently has a visible error.
    pub fn first_visible_error_field(&self) -> Option<&str> {
        self.order
            .iter()
            .find(|id| {
                self.fields
                    .get(*id)
                    .is_some_and(|f| f.visible_error().is_some())
            })
            .map(String::as_str)
    }

    /// Resets every field back to its clean baseline, clears errors and interaction flags, and
    /// invalidates any in-flight async validations.
    pub fn reset_to_clean(&mut self) {
        self.submitted = false;
        for field in self.fields.values_mut() {
            field.reset_to_clean();
        }
    }

    /// Commits every field's current value as its new clean baseline so `is_dirty()` becomes
    /// `false` and `can_pop()` becomes `true`.
    pub fn commit_clean_baseline(&mut self) {
        self.submitted = false;
        for field in self.fields.values_mut() {
            field.commit_clean_baseline();
        }
    }

    fn run_cross_validators(&mut self) {
        let validators: Vec<(String, CrossValidatorFn)> = self
            .cross_validators
            .iter()
            .map(|cv| (cv.target_field.clone(), Rc::clone(&cv.validator)))
            .collect();

        let mut errors_by_field: BTreeMap<String, Option<String>> = BTreeMap::new();
        for (target, _) in &validators {
            errors_by_field.entry(target.clone()).or_insert(None);
        }

        for (target, validator) in &validators {
            if let Some(slot) = errors_by_field.get_mut(target)
                && slot.is_none()
                && let Err(msg) = validator(self)
            {
                *slot = Some(msg);
            }
        }

        for (target, err) in errors_by_field {
            if let Some(field) = self.fields.get_mut(&target) {
                field.set_cross_error(err);
            }
        }
    }
}
