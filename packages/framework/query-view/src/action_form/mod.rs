//! Progressive [`ActionForm`], [`ActionFormFieldModifier`], and [`use_action_form`] controller
//! uniting 0-JS HTML `<form method="post" novalidate>` PRG fallback with hydrated
//! immutable-snapshot validation, stable-row-ID dynamic field arrays, debounced async validation,
//! `FormController`-compatible lifecycle, real focus transfer + Enter handling + ARIA bindings,
//! and unified optimistic rollback.

mod arrays;
mod state;
mod submit;
mod view;

use core::cell::Cell;
use core::marker::PhantomData;
use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{on_cleanup, LocalSignal, StoredValue};
use nativeview_rpc::{Action, CborCodec, DomainStatus, FormDecode, Procedure, RpcCodec};
use nativeview_view::AriaProps;

use crate::action_hooks::{use_action, UseAction};

use self::state::{ActionFormState, InputSource};
pub use self::view::{ActionForm, ActionFormFieldModifier};

/// `Copy` reactive controller handle returned by [`use_action_form`].
pub struct UseActionForm<P: Procedure<Effect = Action> + 'static> {
    action: UseAction<P>,
    state: LocalSignal<ActionFormState>,
    mounted: StoredValue<Rc<Cell<bool>>>,
    _marker: PhantomData<fn() -> P>,
}

impl<P: Procedure<Effect = Action> + 'static> Clone for UseActionForm<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Procedure<Effect = Action> + 'static> Copy for UseActionForm<P> {}

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Returns the underlying [`UseAction<P>`] mutation handle.
    #[inline]
    pub fn action(&self) -> UseAction<P> {
        self.action
    }

    /// Returns `true` while a form submission RPC is in flight.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.action.is_pending()
    }

    /// Returns `true` while any debounced async validator is pending or in flight.
    pub fn is_validating(&self) -> bool {
        self.state.with(|st| !st.async_tasks.is_empty())
    }

    /// Returns `true` if `Enter` should submit a field (`false` for multiline or Shift+Enter).
    #[inline]
    pub const fn should_submit_on_enter(multiline: bool, shift: bool) -> bool {
        !multiline && !shift
    }

    /// Creates an [`ActionFormFieldModifier`] that wires repeatable `Interaction::autofocus`
    /// focus transfer on error, reactive ARIA (`aria-invalid`/`aria-busy`/`aria-describedby`),
    /// and `KeyDown("Enter")` submission onto a field control node.
    pub fn bind_field_control(
        &self,
        name: impl Into<String>,
        error_id: impl Into<String>,
        multiline: bool,
        reset_on_success: bool,
    ) -> ActionFormFieldModifier<P> {
        ActionFormFieldModifier::new(*self, name, error_id, multiline, reset_on_success)
    }

    /// Registers a field with an initial baseline value (idempotent if already set).
    pub fn register_field(&self, name: impl Into<String>, initial: impl Into<String>) {
        let (name, initial) = (name.into(), initial.into());
        let _ = self.state.try_write(|st| {
            if !st.values.iter().any(|(k, _)| *k == name) {
                st.bump_reg_gen(&name);
                st.values.push((name.clone(), initial.clone()));
                st.initials.insert(name, initial);
                st.input_source = InputSource::Controlled;
            }
        });
    }

    /// Removes `name` and its value, dirty, touched, validator, async-task, and error state,
    /// bumping its registration generation so in-flight server errors can never resurrect.
    pub fn unregister_field(&self, name: &str) -> bool {
        let mut cancelled = None;
        let removed = self
            .state
            .try_write(|st| {
                let akey = st.stable_key_for(name);
                let before = st.values.len();
                st.values.retain(|(k, _)| k != name);
                st.initials.remove(name);
                st.field_revs.remove(name);
                st.bump_reg_gen(name);
                st.touched.remove(name);
                st.field_errors.retain(|(k, _)| k != name);
                st.async_errors.remove(name);
                st.validators.remove(&akey);
                st.validators.remove(name);
                st.async_gen.remove(&akey);
                cancelled = st.async_tasks.remove(&akey);
                before != st.values.len()
            })
            .unwrap_or(false);
        if let Some(task) = cancelled {
            task.cancel();
        }
        removed
    }

    /// Registers `name` in the current reactive scope and auto-unregisters via `on_cleanup`.
    pub fn use_field_registration(&self, name: impl Into<String>, initial: impl Into<String>) {
        let name = name.into();
        self.register_field(name.clone(), initial);
        let this = *self;
        on_cleanup(move || {
            let _ = this.unregister_field(&name);
        });
    }

    /// Updates controlled field `name`, bumping its value revision and cancelling any in-flight
    /// async check via stable row identity.
    pub fn set_field(&self, name: impl Into<String>, value: impl Into<String>) {
        let (name, value) = (name.into(), value.into());
        let mut cancelled = None;
        let _ = self.state.try_write(|st| {
            let akey = st.stable_key_for(&name);
            let generation = st.async_gen.entry(akey.clone()).or_insert(0);
            *generation = generation.wrapping_add(1).max(1);
            cancelled = st.async_tasks.remove(&akey);

            if let Some((row, sub)) = st.array_row_mut(&name) {
                row.fields
                    .entry(sub.to_owned())
                    .and_modify(|(_, v)| *v = value.clone())
                    .or_insert_with(|| (String::new(), value.clone()));
                let rev = row.revisions.entry(sub.to_owned()).or_insert(0);
                *rev = rev.wrapping_add(1).max(1);
                row.errors.remove(sub);
                row.async_errors.remove(sub);
                st.input_source = InputSource::Controlled;
                st.controlled_dirty = true;
                st.field_errors.retain(|(k, _)| *k != name);
                st.form_error = None;
                return;
            }
            if let Some((_, existing)) = st.values.iter_mut().find(|(k, _)| *k == name) {
                *existing = value;
            } else {
                st.bump_reg_gen(&name);
                st.initials.entry(name.clone()).or_default();
                st.values.push((name.clone(), value));
            }
            st.bump_field_rev(&name);
            st.input_source = InputSource::Controlled;
            st.controlled_dirty = true;
            st.field_errors.retain(|(k, _)| *k != name);
            st.async_errors.remove(&name);
            st.form_error = None;
        });
        if let Some(task) = cancelled {
            task.cancel();
        }
    }

    /// Sets a typed boolean field.
    pub fn set_bool(&self, name: impl Into<String>, v: bool) {
        self.set_field(name, if v { "true" } else { "false" });
    }
    /// Sets a typed integer field.
    pub fn set_int(&self, name: impl Into<String>, v: i64) {
        self.set_field(name, v.to_string());
    }
    /// Sets a typed floating-point field.
    pub fn set_float(&self, name: impl Into<String>, v: f64) {
        self.set_field(name, v.to_string());
    }
    /// Sets a typed ISO-8601 date field (`YYYY-MM-DD`).
    pub fn set_date(&self, name: impl Into<String>, y: i32, m: u8, d: u8) {
        self.set_field(name, format!("{y:04}-{m:02}-{d:02}"));
    }
    /// Sets a typed enum variant name.
    pub fn set_enum(&self, name: impl Into<String>, variant: impl Into<String>) {
        self.set_field(name, variant);
    }

    /// Marks `name` as touched (on blur).
    pub fn touch(&self, name: &str) {
        let _ = self.state.try_write(|st| {
            if let Some((row, sub)) = st.array_row_mut(name) {
                row.touched.insert(sub.to_owned(), true);
            } else {
                st.touched.insert(name.to_owned(), true);
            }
        });
    }

    /// Returns `true` when `name` has been touched.
    pub fn is_touched(&self, name: &str) -> bool {
        self.state.with(|st| {
            if let Some((row, sub)) = st.array_row(name) {
                return row.touched.get(sub).copied().unwrap_or(false);
            }
            st.touched.get(name).copied().unwrap_or(false)
        })
    }

    /// Returns `true` when `name` differs from its registered baseline value.
    pub fn is_field_dirty(&self, name: &str) -> bool {
        self.state.with(|st| {
            if let Some((row, sub)) = st.array_row(name) {
                return row.fields.get(sub).is_some_and(|(i, v)| i != v);
            }
            let init = st.initials.get(name).map(String::as_str).unwrap_or("");
            st.values
                .iter()
                .find(|(k, _)| k == name)
                .is_some_and(|(_, v)| v != init)
        })
    }

    /// Sets or clears an inline error on `name` (clearing both sync/manual AND async errors when
    /// `message` is `None` so cleared fields never retain hidden async blockers).
    pub fn set_field_error(&self, name: &str, message: Option<String>) {
        let _ = self.state.try_write(|st| {
            if let Some((row, sub)) = st.array_row_mut(name) {
                if let Some(msg) = message {
                    row.errors.insert(sub.to_owned(), msg);
                } else {
                    row.errors.remove(sub);
                    row.async_errors.remove(sub);
                }
                return;
            }
            st.field_errors.retain(|(k, _)| k != name);
            if let Some(msg) = message {
                st.field_errors.push((name.to_owned(), msg));
            } else {
                st.async_errors.remove(name);
            }
        });
    }

    /// Registers a dynamic runtime synchronous validator keyed by stable identity (resolving
    /// array paths to their stable row ID so reordering preserves validator attachment).
    pub fn add_field_validator<F: Fn(&str) -> Result<(), String> + 'static>(
        &self,
        name: impl Into<String>,
        validator: F,
    ) {
        let name = name.into();
        let _ = self.state.try_write(|st| {
            let key = st.stable_key_for(&name);
            st.validators.entry(key).or_default().push(Rc::new(validator));
        });
    }

    /// Returns reactive [`AriaProps`] (`aria-invalid`, `aria-busy`, `aria-describedby`) for `name`.
    pub fn field_aria_props(
        &self,
        name: impl Into<String>,
        error_id: impl Into<String>,
    ) -> AriaProps {
        let (this, f1, err_id) = (*self, name.into(), error_id.into());
        let (f2, f3) = (f1.clone(), f1.clone());
        AriaProps::new()
            .invalid(move || this.field_error(&f1).is_some())
            .busy(move || {
                this.state
                    .with(|st| st.async_tasks.contains_key(&st.stable_key_for(&f2)))
            })
            .described_by(move || this.field_error(&f3).map(|_| Cow::Owned(err_id.clone())))
    }

    /// Returns `true` when the latest rejected-submit focus target is `name`.
    pub fn is_focus_error_target(&self, name: &str) -> bool {
        self.state
            .with(|st| st.focus_error_target.as_ref().is_some_and(|(f, _)| f == name))
    }

    pub(super) fn clear_focus_error_target_if(&self, name: &str) {
        let _ = self.state.try_write(|st| {
            if st.focus_error_target.as_ref().is_some_and(|(f, _)| f == name) {
                st.focus_error_target = None;
            }
        });
    }

    pub(super) fn set_form_error(&self, message: impl Into<String>) {
        let msg = message.into();
        let _ = self.state.try_write(|st| {
            st.field_errors.clear();
            st.form_error = Some(msg);
            st.record_rejection();
        });
    }

    pub(super) fn mark_dom_input_source(&self) {
        let _ = self.state.try_write(|st| {
            st.input_source = InputSource::Dom;
            st.controlled_dirty = false;
        });
    }

    pub(super) fn has_authoritative_controlled_values(&self) -> bool {
        self.state
            .with(|st| st.input_source == InputSource::Controlled)
    }

    /// Returns the current controlled value stored for field `name`.
    pub fn field_value(&self, name: &str) -> String {
        self.state.with(|st| {
            if let Some((row, sub)) = st.array_row(name) {
                return row
                    .fields
                    .get(sub)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default();
            }
            st.values
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        })
    }

    /// Returns the active validation error (sync, server, or revision-matched async) for `name`.
    pub fn field_error(&self, name: &str) -> Option<String> {
        self.state.with(|st| {
            if let Some((row, sub)) = st.array_row(name) {
                if let Some(err) = row.errors.get(sub) {
                    return Some(err.clone());
                }
                if let Some((rev, err)) = row.async_errors.get(sub)
                    && row.revisions.get(sub).copied().unwrap_or(0) == *rev
                {
                    return Some(err.clone());
                }
            }
            if let Some((_, msg)) = st.field_errors.iter().find(|(k, _)| k == name) {
                return Some(msg.clone());
            }
            if let Some((rev, msg)) = st.async_errors.get(name)
                && st.field_revs.get(name).copied().unwrap_or(0) == *rev
            {
                return Some(msg.clone());
            }
            None
        })
    }

    /// Returns all active `(field, message)` validation error pairs (including array rows & async).
    pub fn field_errors(&self) -> Vec<(String, String)> {
        self.state.with(|st| {
            let mut out = st.field_errors.clone();
            for (name, (rev, msg)) in &st.async_errors {
                if st.field_revs.get(name).copied().unwrap_or(0) == *rev
                    && !out.iter().any(|(k, _)| k == name)
                {
                    out.push((name.clone(), msg.clone()));
                }
            }
            for (arr, rows) in &st.arrays {
                for (i, row) in rows.iter().enumerate() {
                    for (sub, msg) in &row.errors {
                        out.push((format!("{arr}[{i}].{sub}"), msg.clone()));
                    }
                    for (sub, (rev, msg)) in &row.async_errors {
                        if row.revisions.get(sub).copied().unwrap_or(0) == *rev
                            && !row.errors.contains_key(sub)
                        {
                            out.push((format!("{arr}[{i}].{sub}"), msg.clone()));
                        }
                    }
                }
            }
            out
        })
    }

    /// Returns all active errors whose field path starts with `prefix`.
    pub fn nested_errors(&self, prefix: &str) -> Vec<(String, String)> {
        let (dot, br) = (format!("{prefix}."), format!("{prefix}["));
        self.field_errors()
            .into_iter()
            .filter(|(k, _)| k == prefix || k.starts_with(&dot) || k.starts_with(&br))
            .collect()
    }

    /// Returns the first invalid field path for scroll+focus-to-first-error handling.
    pub fn first_error_field(&self) -> Option<String> {
        self.state.with(ActionFormState::first_error_field_inner)
    }

    /// Returns the latest `(field_name, seq)` focus target produced by a rejected submit.
    pub fn focus_error_target(&self) -> Option<(String, u32)> {
        self.state.with(|st| st.focus_error_target.clone())
    }

    /// Returns the monotonic rejected-submit counter driving shake feedback animations.
    pub fn reject_seq(&self) -> u32 {
        self.state.with(|st| st.reject_seq)
    }

    /// Returns the top-level non-field form error message, if any.
    pub fn form_error(&self) -> Option<String> {
        self.state.with(|st| st.form_error.clone())
    }

    /// Returns the number of successful submissions completed by this controller.
    pub fn submit_count(&self) -> u32 {
        self.state.with(|st| st.submit_count)
    }

    /// Restores registered fields to their clean baseline values (preserving registrations).
    pub fn reset(&self) {
        let mut tasks = Vec::new();
        let _ = self.state.try_write(|st| {
            for (k, v) in &mut st.values {
                *v = st.initials.get(k).cloned().unwrap_or_default();
            }
            for rows in st.arrays.values_mut() {
                for row in rows {
                    for (init, cur) in row.fields.values_mut() {
                        *cur = init.clone();
                    }
                    row.touched.clear();
                    row.errors.clear();
                    row.async_errors.clear();
                }
            }
            st.touched.clear();
            st.controlled_dirty = false;
            if !st.values.is_empty() || !st.arrays.is_empty() {
                st.input_source = InputSource::Controlled;
            }
            st.field_errors.clear();
            st.async_errors.clear();
            st.form_error = None;
            st.focus_error_target = None;
            for generation in st.async_gen.values_mut() {
                *generation = generation.wrapping_add(1).max(1);
            }
            tasks.extend(core::mem::take(&mut st.async_tasks).into_values());
        });
        for task in tasks {
            task.cancel();
        }
        self.action.reset();
    }
}

/// Creates a `Copy` progressive form controller bound to RPC [`Action`] procedure `P`.
pub fn use_action_form<P: Procedure<Effect = Action> + 'static>() -> UseActionForm<P> {
    let action = use_action::<P>();
    let state = LocalSignal::new(ActionFormState::default());
    let mounted_flag = Rc::new(Cell::new(true));
    let mounted_drop = Rc::clone(&mounted_flag);
    on_cleanup(move || {
        mounted_drop.set(false);
        let mut tasks = Vec::new();
        let _ = state.try_write(|st| {
            tasks.extend(core::mem::take(&mut st.async_tasks).into_values());
        });
        for task in tasks {
            task.cancel();
        }
    });
    UseActionForm {
        action,
        state,
        mounted: StoredValue::new(mounted_flag),
        _marker: PhantomData,
    }
}
