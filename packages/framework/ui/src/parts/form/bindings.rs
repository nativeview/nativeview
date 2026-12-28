//! Shared owner-aware form field lifecycle, controlled-value, and draft-restoration hooks binding
//! single-field, paired (`RangeSlider`), and text controls into
//! [`crate::components::inputs::form_view::Form`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(any(feature = "button", feature = "overlays"))]
use nativeview_reactive::Callback;
use nativeview_reactive::{
    CopyProp, LocalSignal, StoredValue, create_effect, is_scope_alive, on_cleanup, try_use_context,
    untrack,
};
use nativeview_view::IntoTextProp;
#[cfg(any(feature = "button", feature = "overlays"))]
use nativeview_view::TextProp;

use crate::components::inputs::form_view::FormSubmitContext;
use crate::form::{DraftValue, FieldRef};
use crate::form_draft::FormController;
#[cfg(any(
    feature = "checkbox",
    feature = "toggle",
    feature = "select",
    feature = "overlays"
))]
use crate::parts::ReactiveFocusTargetRegistration;

/// Returns `true` when `name`'s controller-side disabled flag differs from `disabled`.
pub(crate) fn disabled_differs(
    c: &FormController,
    fref: Option<&FieldRef>,
    name: &str,
    disabled: bool,
) -> bool {
    fref.map_or_else(|| c.is_disabled(name), |r| c.is_disabled_by_ref(r)) != disabled
}

/// Writes `name`'s controller-side disabled flag (by stable ref once mounted).
pub(crate) fn apply_disabled(
    c: &mut FormController,
    fref: Option<&FieldRef>,
    name: &str,
    disabled: bool,
) {
    match fref {
        Some(r) => c.set_disabled_by_ref(r, disabled),
        None => c.set_disabled(name, disabled),
    }
}

/// Registers a form control's interactive node as the rejected-submit focus + scroll target of
/// field `name` in the enclosing [`crate::components::inputs::form_view::Form`] (rebinding on
/// controller swap), so checkables and selects receive first-invalid focus exactly like text fields.
#[cfg(any(
    feature = "checkbox",
    feature = "toggle",
    feature = "select",
    feature = "overlays"
))]
pub fn form_focus_target(name: Option<&str>) -> Option<ReactiveFocusTargetRegistration> {
    let field = name?.to_owned();
    let ctx = try_use_context::<FormSubmitContext>()?;
    let init_key = untrack(|| {
        ctx.controller
            .get()
            .with_untracked(|c| c.resolve_field_ref(&field))
            .map(|r| r.focus_target_key())
    });
    let key = LocalSignal::new(init_key);
    create_effect(move || {
        let next = ctx
            .controller
            .get()
            .with_untracked(|c| c.resolve_field_ref(&field))
            .map(|r| r.focus_target_key());
        key.set_if_changed(next);
    });
    Some(ctx.focus_scroll.register_target_reactive(key))
}

/// Shared owner-aware mount/swap/unmount handle for any control bound to [`FormSubmitContext`].
///
/// - On controller swap (`A -> B -> A`): detaches ownership from `A` WITHOUT unregistering `A`'s
///   field or erasing `A`'s saved draft.
/// - On whole-form disposal (`!is_scope_alive(form_scope)`): detaches without erasing drafts so
///   navigating away preserves dirty drafts for reload.
/// - On conditional child unmount inside a live `<Form>` (`is_scope_alive(form_scope)`): cleanly
///   unregisters the field if this mount is still its active owner.
#[derive(Clone, Copy)]
pub struct FormFieldMountGuard {
    bound_ctrl: StoredValue<LocalSignal<FormController>>,
    owner: StoredValue<Option<(FieldRef, u64)>>,
    #[cfg(feature = "text-input")]
    focus_key: LocalSignal<Option<String>>,
}

impl FormFieldMountGuard {
    /// Claims ownership of `field` inside `ctrl` and detaches or unregisters on scope cleanup.
    pub fn mount(
        ctx: FormSubmitContext,
        ctrl: LocalSignal<FormController>,
        field: &str,
        unregister_on_unmount: CopyProp<bool>,
    ) -> Self {
        let claim = ctrl.with_mut(|c| c.claim_field_mount(field));
        #[cfg(feature = "text-input")]
        let init_key = claim.as_ref().map(|(fref, _)| fref.focus_target_key());
        let bound_ctrl = StoredValue::new(ctrl);
        let owner = StoredValue::new(claim);
        #[cfg(feature = "text-input")]
        let focus_key = LocalSignal::new(init_key);
        let form_scope = ctx.form_scope;
        let guard = Self {
            bound_ctrl,
            owner,
            #[cfg(feature = "text-input")]
            focus_key,
        };
        on_cleanup(move || {
            let active_ctrl = bound_ctrl.get();
            if !active_ctrl.is_alive() {
                return;
            }
            let Some((fref, tok)) = owner.get() else {
                return;
            };
            if is_scope_alive(form_scope) && untrack(|| unregister_on_unmount.get()) {
                active_ctrl.with_mut(|c| {
                    let _ = c.unregister_field_if_owner(&fref, tok);
                });
            } else {
                active_ctrl.with_mut(|c| c.detach_field_mount(&fref, tok));
            }
        });
        guard
    }

    /// Returns the currently claimed [`FieldRef`], if registered.
    pub fn field_ref(self) -> Option<FieldRef> {
        self.owner.get().map(|(fref, _)| fref)
    }

    /// Reactive focus-target key for first-invalid focus routing.
    #[cfg(feature = "text-input")]
    pub fn focus_key(self) -> LocalSignal<Option<String>> {
        self.focus_key
    }

    /// Rebinds ownership when the enclosing form swaps controllers without discarding drafts.
    pub fn swap_controller(self, next_ctrl: LocalSignal<FormController>, field: &str) -> bool {
        let prev = self.bound_ctrl.get();
        if prev == next_ctrl {
            return false;
        }
        if prev.is_alive()
            && let Some((fref, tok)) = self.owner.get()
        {
            prev.with_mut(|c| c.detach_field_mount(&fref, tok));
        }
        self.bound_ctrl.set(next_ctrl);
        let next_claim = next_ctrl.with_mut(|c| c.claim_field_mount(field));
        #[cfg(feature = "text-input")]
        let next_key = next_claim.as_ref().map(|(fref, _)| fref.focus_target_key());
        self.owner.set(next_claim);
        #[cfg(feature = "text-input")]
        self.focus_key.set_if_changed(next_key);
        true
    }
}

/// Mirrors a controlled control's serialized `value` prop and `disabled` state into the enclosing
/// [`crate::components::inputs::form_view::Form`]'s [`FormController`] with owner-aware conditional unmount cleanup
/// and draft-safe controller swapping (`[INV:controls-form-draft-safe]`). Disabled fields are
/// excluded from submission, validity, and first-error focus until re-enabled.
pub fn use_form_value<M>(
    name: Option<String>,
    value: impl IntoTextProp<M>,
    optional: bool,
    disabled: CopyProp<bool>,
    on_draft: impl FnMut(String) + 'static,
) {
    let Some(field) = name else {
        return;
    };
    let Some(ctx) = try_use_context::<FormSubmitContext>() else {
        return;
    };
    let value_copy = value.into_text_prop().into_copy();
    let ctrl_init = untrack(|| ctx.controller.get());
    let init_val = untrack(|| value_copy.get());
    let init_disabled = untrack(|| disabled.get());

    let draft = ctrl_init.with_mut(|c| {
        if optional {
            c.mark_optional(&field);
        }
        let d = c
            .take_restored_draft(&field)
            .filter(|d| !c.control_values_equivalent(&field, d, init_val.as_ref()));
        c.ensure_text_field(&field, init_val.as_ref());
        if d.is_none() && !c.control_text_matches(&field, init_val.as_ref()) {
            c.set_text(&field, init_val.as_ref());
        }
        if init_disabled {
            c.set_disabled(&field, true);
        }
        d
    });

    let mount_guard =
        FormFieldMountGuard::mount(ctx, ctrl_init, &field, CopyProp::from_static(true));
    let on_draft = Rc::new(RefCell::new(on_draft));
    if let Some(d) = draft {
        let cb = Rc::clone(&on_draft);
        apply_restored_draft(d, move |val| (cb.borrow_mut())(val));
    }

    create_effect(move || {
        let ctrl = ctx.controller.get();
        let next = value_copy.get();
        let next_disabled = disabled.get();
        let did_swap = mount_guard.swap_controller(ctrl, &field);
        if did_swap {
            // Reconcile existing controller-owned value on controller swap (e.g. A -> B -> A)
            // BEFORE comparing props so switching back to A never overwrites A's dirty values
            // with B's prop!
            let reconcile = ctrl.with_mut(|c| {
                if optional {
                    c.mark_optional(&field);
                }
                let existed = c.typed_value(&field).is_some();
                if !existed {
                    c.ensure_text_field(&field, next.as_ref());
                }
                c.set_disabled(&field, next_disabled);
                if let Some(d) = c
                    .take_restored_draft(&field)
                    .filter(|d| !c.control_values_equivalent(&field, d, next.as_ref()))
                {
                    return Some(d);
                }
                if existed && !c.control_text_matches(&field, next.as_ref()) {
                    return Some(c.text_value(&field));
                }
                None
            });
            if let Some(val) = reconcile {
                untrack(|| (on_draft.borrow_mut())(val));
            }
            return;
        }
        let fref = mount_guard.field_ref();
        let (differs, dis_diff) = ctrl.with_untracked(|c| {
            let differs = match fref.as_ref() {
                Some(r) => !c.control_text_matches_by_ref(r, next.as_ref()),
                None => !c.control_text_matches(&field, next.as_ref()),
            };
            (
                differs,
                disabled_differs(c, fref.as_ref(), &field, next_disabled),
            )
        });
        if differs || dis_diff {
            ctrl.with_mut(|c| {
                if dis_diff {
                    apply_disabled(c, fref.as_ref(), &field, next_disabled);
                }
                if differs {
                    match fref.as_ref() {
                        Some(r) => c.set_text_by_ref(r, next.as_ref()),
                        None => c.set_text(&field, next.as_ref()),
                    }
                }
            });
        }
    });
}

/// Typed-aware checkable control hook used by [`crate::parts::CheckedFormField`] (`Checkbox`
/// and `Switch`): writes [`DraftValue::Bool`] directly whenever the field expects a boolean
/// (schema or typed registration, preserving pristine mount state even with custom `.value(...)`),
/// and preserves standard HTML checkbox wire submission (`""` / `"on"` / custom `value`) for
/// untyped forms.
pub fn use_form_checked_value(
    name: String,
    checked: CopyProp<bool>,
    disabled: CopyProp<bool>,
    value: CopyProp<Option<Cow<'static, str>>>,
    on_restore: impl FnMut(bool) + 'static,
) {
    let Some(ctx) = try_use_context::<FormSubmitContext>() else {
        return;
    };
    let ctrl_init = untrack(|| ctx.controller.get());
    let init_checked = untrack(|| checked.get());
    let init_disabled = untrack(|| disabled.get());
    let init_wire = untrack(|| {
        if init_checked {
            value.get().unwrap_or(Cow::Borrowed("on"))
        } else {
            Cow::Borrowed("")
        }
    });

    let draft = ctrl_init.with_mut(|c| {
        c.mark_optional(&name);
        let is_bool = c.expects_bool_for_name(&name);
        let d = c
            .take_restored_draft(&name)
            .map(|raw| crate::form::coerce::decode_checked_draft(&raw, is_bool))
            .filter(|&b| b != init_checked);
        if is_bool {
            c.ensure_typed_field(&name, DraftValue::Bool(init_checked));
            let matches_init = match c.typed_value(&name) {
                Some(DraftValue::Bool(b)) => b == init_checked,
                Some(DraftValue::Null) => !init_checked,
                _ => false,
            };
            if d.is_none() && !matches_init {
                c.set_bool(&name, init_checked);
            }
        } else {
            c.ensure_text_field(&name, init_wire.as_ref());
            if d.is_none() && !c.control_text_matches(&name, init_wire.as_ref()) {
                c.set_text(&name, init_wire.as_ref());
            }
        }
        if init_disabled {
            c.set_disabled(&name, true);
        }
        d
    });

    let mount_guard =
        FormFieldMountGuard::mount(ctx, ctrl_init, &name, CopyProp::from_static(true));
    let on_restore = Rc::new(RefCell::new(on_restore));
    if let Some(restored) = draft {
        let cb = Rc::clone(&on_restore);
        apply_restored_draft(restored, move |b| (cb.borrow_mut())(b));
    }

    create_effect(move || {
        let ctrl = ctx.controller.get();
        let next_checked = checked.get();
        let next_disabled = disabled.get();
        let next_wire = if next_checked {
            value.get().unwrap_or(Cow::Borrowed("on"))
        } else {
            Cow::Borrowed("")
        };
        let did_swap = mount_guard.swap_controller(ctrl, &name);
        if did_swap {
            let reconcile = ctrl.with_mut(|c| {
                c.mark_optional(&name);
                c.set_disabled(&name, next_disabled);
                let existed = c.typed_value(&name).is_some();
                let is_bool = c.expects_bool_for_name(&name);
                if !existed {
                    if is_bool {
                        c.ensure_typed_field(&name, DraftValue::Bool(next_checked));
                    } else {
                        c.ensure_text_field(&name, next_wire.as_ref());
                    }
                }
                if let Some(raw) = c.take_restored_draft(&name) {
                    let b = crate::form::coerce::decode_checked_draft(&raw, is_bool);
                    if b != next_checked {
                        return Some(b);
                    }
                }
                if existed {
                    let cur_bool = c.bool_value(&name).unwrap_or_else(|| {
                        crate::form::coerce::decode_checked_draft(&c.text_value(&name), is_bool)
                    });
                    if cur_bool != next_checked {
                        return Some(cur_bool);
                    }
                }
                None
            });
            if let Some(b) = reconcile {
                untrack(|| (on_restore.borrow_mut())(b));
            }
            return;
        }
        let fref = mount_guard.field_ref();
        let bool_matches = |cur: Option<DraftValue>| match cur {
            Some(DraftValue::Bool(b)) => b == next_checked,
            Some(DraftValue::Null) => !next_checked,
            _ => false,
        };
        let (is_bool, differs, dis_differs) = ctrl.with_untracked(|c| {
            let dis_diff = disabled_differs(c, fref.as_ref(), &name, next_disabled);
            let (ib, vd) = match fref.as_ref() {
                Some(r) if c.expects_bool_for_ref(r) => {
                    (true, !bool_matches(c.typed_value_by_ref(r)))
                }
                Some(r) => (false, !c.control_text_matches_by_ref(r, next_wire.as_ref())),
                None if c.expects_bool_for_name(&name) => {
                    (true, !bool_matches(c.typed_value(&name)))
                }
                None => (false, !c.control_text_matches(&name, next_wire.as_ref())),
            };
            (ib, vd, dis_diff)
        });
        if differs || dis_differs {
            ctrl.with_mut(|c| {
                if dis_differs {
                    apply_disabled(c, fref.as_ref(), &name, next_disabled);
                }
                if differs {
                    match (is_bool, fref.as_ref()) {
                        (true, Some(r)) => c.set_bool_or_null_by_ref(r, next_checked),
                        (true, None) => {
                            if let Some(r) = c.resolve_field_ref(&name) {
                                c.set_bool_or_null_by_ref(&r, next_checked);
                            } else {
                                c.set_bool(&name, next_checked);
                            }
                        }
                        (false, Some(r)) => c.set_text_by_ref(r, next_wire.as_ref()),
                        (false, None) => c.set_text(&name, next_wire.as_ref()),
                    }
                }
            });
        }
    });
}

pub use super::pair::use_form_value_pair;

pub(super) fn apply_restored_draft<T: 'static>(draft: T, on_draft: impl FnOnce(T) + 'static) {
    let pending = RefCell::new(Some((draft, on_draft)));
    create_effect(move || {
        if let Some((draft_val, cb)) = pending.borrow_mut().take() {
            cb(draft_val);
        }
    });
}

/// [`use_form_value`] for a single-choice control (radio group, select).
#[cfg(any(feature = "button", feature = "overlays"))]
pub fn use_choice_form_value(
    name: Option<String>,
    value: CopyProp<Option<Cow<'static, str>>>,
    options: CopyProp<Vec<crate::components::listbox::ListOption>>,
    disabled: CopyProp<bool>,
    on_change: Option<Callback<String>>,
) {
    use_form_value(
        name,
        TextProp::Derived(Box::new(move || value.get().unwrap_or(Cow::Borrowed("")))),
        true,
        disabled,
        move |draft| {
            let valid = untrack(|| {
                options.with(|opts| opts.iter().any(|o| !o.disabled && o.value == draft))
            });
            if valid && let Some(handler) = on_change {
                let _ = handler.try_call(draft);
            }
        },
    );
}
