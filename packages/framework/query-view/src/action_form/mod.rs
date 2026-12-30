//! Progressive [`ActionForm`], [`ActionFormFieldModifier`], and [`use_action_form`] controller
//! uniting 0-JS HTML `<form method="post" novalidate>` PRG fallback with hydrated
//! immutable-snapshot validation, stable-row-ID dynamic field arrays, debounced async validation,
//! `FormController`-compatible lifecycle, real focus transfer + Enter handling + ARIA bindings,
//! and unified optimistic rollback.

mod arrays;
mod controller;
mod field;
mod focus;
mod snapshot;
mod state;
mod submit;
mod validation;
mod view;

use core::marker::PhantomData;
use core::sync::atomic::{AtomicU64, Ordering};
use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{LocalSignal, on_cleanup};
use nativeview_rpc::{Action, CborCodec, DomainStatus, FormDecode, Procedure, RpcCodec};
use nativeview_view::AriaProps;

use crate::action_hooks::{UseAction, use_action};

pub use self::controller::{FormControllerBridge, FormSettlement};
pub use self::field::{ActionField, ActionFormFieldModifier};
use self::state::{ActionFormState, Field, InputSource};
pub use self::view::ActionForm;

/// `Copy` reactive controller handle returned by [`use_action_form`].
pub struct UseActionForm<P: Procedure<Effect = Action> + 'static> {
    action: UseAction<P>,
    state: LocalSignal<ActionFormState>,
    instance: u64,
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
        self.state.is_alive() && self.action.is_pending()
    }

    /// Returns `true` while any debounced async validator is pending or in flight.
    pub fn is_validating(&self) -> bool {
        self.state
            .try_with(|st| st.iter().any(|f| f.validation.is_some()))
            .unwrap_or(false)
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
        self.field(&name.into())
            .control()
            .standalone(error_id.into(), multiline, reset_on_success)
    }

    /// Registers a field with its initial baseline. Repeating registration is idempotent.
    pub fn register_field(&self, name: impl Into<String>, initial: impl Into<String>) {
        self.register(&name.into(), initial.into(), false);
    }

    fn register(&self, name: &str, initial: String, scoped: bool) -> Option<(u64, u64)> {
        let ((id, owner), task) = self
            .state
            .try_write(|st| {
                let f = st.ensure(name)?;
                let id = f.id;
                let fill = f.value.is_none();
                let mut task = None;
                if fill {
                    f.value = Some((initial.clone(), initial));
                    f.revision = f.revision.wrapping_add(1);
                    f.async_error = None;
                    task = f.cancel();
                }
                let owner = if scoped || fill { st.token() } else { 0 };
                if scoped && let Some(f) = st.by_id_mut(id) {
                    f.owner = Some(owner);
                }
                if fill {
                    st.input_source = InputSource::Controlled;
                }
                Some(((id, owner), task))
            })
            .ok()??;
        if let Some(task) = task {
            task.cancel();
        }
        Some((id, owner))
    }

    fn unregister(&self, find: impl FnOnce(&ActionFormState) -> Option<u64>) -> bool {
        let Ok(Some(mut f)) = self.state.try_write(|st| {
            let id = find(st)?;
            st.remove(id)
        }) else {
            return false;
        };
        if let Some(task) = f.cancel() {
            task.cancel();
        }
        f.value.is_some()
    }

    /// Removes the registration and all associated state, even for an array cell.
    pub fn unregister_field(&self, name: &str) -> bool {
        self.unregister(|st| Some(st.field(name)?.id))
    }

    /// Registers in this reactive scope. Cleanup follows moves and cannot detach a newer mount.
    pub fn use_field_registration(&self, name: impl Into<String>, initial: impl Into<String>) {
        let Some((id, owner)) = self.register(&name.into(), initial.into(), true) else {
            return;
        };
        let this = *self;
        on_cleanup(move || {
            this.unregister(|st| (st.by_id(id)?.owner == Some(owner)).then_some(id));
        });
    }

    /// Edits a controlled value, invalidating earlier requests even on an A → B → A edit.
    pub fn set_field(&self, name: impl Into<String>, value: impl Into<String>) {
        let (name, value) = (name.into(), value.into());
        self.edit_value(value, |st| st.ensure(&name));
    }

    fn edit_value(
        &self,
        value: String,
        resolve: impl FnOnce(&mut ActionFormState) -> Option<&mut Field>,
    ) {
        let task = self.state.try_write(|st| {
            let f = resolve(st)?;
            let id = f.id;
            let task = f.edit(value);
            st.token();
            st.clear_focus(id);
            st.form_error = None;
            st.input_source = InputSource::Controlled;
            task
        });
        if let Ok(Some(task)) = task {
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

    /// Marks a field as touched (on blur).
    pub fn touch(&self, name: &str) {
        let _ = self.state.try_write(|st| {
            if let Some(f) = st.ensure(name) {
                f.touched = true;
            }
        });
    }

    fn read_field<R: Default>(&self, name: &str, read: impl FnOnce(&Field) -> R) -> R {
        self.state
            .try_with(|st| st.field(name).map(read))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Returns whether the field has been touched.
    pub fn is_touched(&self, name: &str) -> bool {
        self.read_field(name, |f| f.touched)
    }

    /// Returns whether the value differs from its clean baseline.
    pub fn is_field_dirty(&self, name: &str) -> bool {
        self.read_field(name, |f| {
            f.value
                .as_ref()
                .is_some_and(|(initial, current)| initial != current)
        })
    }

    /// Excludes hidden fields from focus requests while preserving their submitted values.
    pub fn set_field_hidden(&self, name: &str, hidden: bool) {
        let _ = self.state.try_write(|st| {
            if let Some(f) = st.ensure(name) {
                f.hidden = hidden;
                let id = f.id;
                if hidden {
                    st.clear_focus(id);
                }
            }
        });
    }

    /// Sets or clears an inline error. Clearing also cancels a pending check.
    pub fn set_field_error(&self, name: &str, message: Option<String>) {
        let task = self.state.try_write(|st| {
            let f = st.ensure(name)?;
            f.error = message;
            if f.error.is_some() {
                return None;
            }
            f.async_error = None;
            let task = f.cancel();
            let id = f.id;
            st.clear_focus(id);
            task
        });
        if let Ok(Some(task)) = task {
            task.cancel();
        }
    }

    /// Registers a synchronous validator on this field, following row moves.
    pub fn add_field_validator<F: Fn(&str) -> Result<(), String> + 'static>(
        &self,
        name: impl Into<String>,
        validator: F,
    ) {
        let name = name.into();
        let _ = self.state.try_write(|st| {
            if let Some(f) = st.ensure(&name) {
                f.validators.push(Rc::new(validator));
            }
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
            .invalid(move || this.read_field(&f1, |f| f.message().is_some()))
            .busy(move || this.read_field(&f2, |f| f.validation.is_some()))
            .described_by(move || {
                this.read_field(&f3, |f| f.message().map(|_| Cow::Owned(err_id.clone())))
            })
    }

    /// Returns `true` when the latest rejected-submit focus target is `name`.
    pub fn is_focus_error_target(&self, name: &str) -> bool {
        self.state
            .try_with(|st| {
                st.focus_error_target
                    .is_some_and(|(id, _)| st.field(name).is_some_and(|f| f.id == id))
            })
            .unwrap_or(false)
    }

    pub(super) fn mark_dom_input_source(&self) {
        let _ = self
            .state
            .try_write(|st| st.input_source = InputSource::Dom);
    }

    pub(super) fn has_authoritative_controlled_values(&self) -> bool {
        self.state
            .try_with(|st| st.input_source == InputSource::Controlled)
            .unwrap_or(false)
    }

    /// Returns the current controlled value of a scalar or array cell.
    pub fn field_value(&self, name: &str) -> String {
        self.read_field(name, |f| f.current().to_owned())
    }

    /// Returns the current error, preferring a manual, server or sync error over an async one.
    pub fn field_error(&self, name: &str) -> Option<String> {
        self.read_field(name, |f| f.message().map(str::to_owned))
    }

    /// Returns one message per field in registration and current array order.
    pub fn field_errors(&self) -> Vec<(String, String)> {
        self.state
            .try_with(|st| {
                st.named()
                    .filter_map(|(name, f)| {
                        f.message()
                            .map(|message| (name.into_owned(), message.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default()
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
        self.state
            .try_with(|st| {
                st.name(
                    st.focus_error_target
                        .map(|t| t.0)
                        .or_else(|| st.first_error())?,
                )
            })
            .ok()
            .flatten()
    }

    /// Returns the latest `(field_name, seq)` focus target produced by a rejected submit.
    pub fn focus_error_target(&self) -> Option<(String, u32)> {
        self.state
            .try_with(|st| {
                let (id, seq) = st.focus_error_target?;
                Some((st.name(id)?, seq))
            })
            .ok()
            .flatten()
    }

    /// Returns the monotonic rejected-submit counter driving shake feedback animations.
    pub fn reject_seq(&self) -> u32 {
        self.state.try_with(|st| st.reject_seq).unwrap_or_default()
    }

    /// Returns the top-level non-field form error message, if any.
    pub fn form_error(&self) -> Option<String> {
        self.state
            .try_with(|st| st.form_error.clone())
            .ok()
            .flatten()
    }

    /// Returns the number of successful submissions completed by this controller.
    pub fn submit_count(&self) -> u32 {
        self.state
            .try_with(|st| st.submit_count)
            .unwrap_or_default()
    }

    /// Restores registered fields to their clean baseline values (preserving registrations).
    pub fn reset(&self) {
        let mut tasks = Vec::new();
        let _ = self.state.try_write(|st| {
            st.token();
            for f in st.iter_mut() {
                if let Some((initial, current)) = &mut f.value {
                    current.clone_from(initial);
                }
                f.revision = f.revision.wrapping_add(1);
                f.touched = false;
                f.async_error = None;
                tasks.extend(f.cancel());
            }
            st.input_source = if st.iter().any(|f| f.value.is_some()) {
                InputSource::Controlled
            } else {
                InputSource::Unset
            };
            st.clear_errors();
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
    static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);
    on_cleanup(move || {
        let mut tasks = Vec::new();
        let _ = state.try_write(|st| {
            tasks.extend(st.iter_mut().filter_map(Field::cancel));
        });
        for task in tasks {
            task.cancel();
        }
    });
    UseActionForm {
        action,
        state,
        instance: NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed),
        _marker: PhantomData,
    }
}
