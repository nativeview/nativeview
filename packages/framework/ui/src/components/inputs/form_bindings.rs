//! Internal controlled-value and draft-restoration hooks binding controls into [`super::form_view::Form`].

use std::borrow::Cow;

#[cfg(any(feature = "button", feature = "overlays"))]
use nativeview_reactive::Callback;
use nativeview_reactive::{create_effect, try_use_context, untrack, CopyProp, LocalSignal, StoredValue};
use nativeview_view::IntoTextProp;
#[cfg(any(feature = "button", feature = "overlays"))]
use nativeview_view::TextProp;

use super::form_view::FormSubmitContext;
use crate::form_draft::FormController;

/// Mirrors a controlled control's serialized `value` prop into the enclosing [`super::form_view::Form`]'s
/// [`FormController`] with the prop as the single source of truth
/// (`[INV:controls-form-draft-safe]`).
pub(crate) fn use_form_value<M>(
    name: Option<String>,
    value: impl IntoTextProp<M>,
    optional: bool,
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

    let draft = ctrl_init.with_mut(|c| {
        if optional {
            c.mark_optional(&field);
        }
        c.ensure_text_field(&field, init_val.as_ref());
        let d = c.take_restored_draft(&field).filter(|d| d != init_val.as_ref());
        if d.is_none() && c.text_ref(&field) != Some(init_val.as_ref()) {
            c.set_text(&field, init_val.as_ref());
        }
        d
    });

    let on_draft = std::rc::Rc::new(std::cell::RefCell::new(on_draft));
    if let Some(d) = draft {
        let cb = std::rc::Rc::clone(&on_draft);
        apply_restored_draft(d, move |val| (cb.borrow_mut())(val));
    }

    let bound_ctrl = StoredValue::new(ctrl_init);
    create_effect(move || {
        let ctrl = ctx.controller.get();
        let next = value_copy.get();
        let mut swapped_draft = None;
        if bound_ctrl.get() != ctrl {
            bound_ctrl.set(ctrl);
            swapped_draft = ctrl.with_mut(|c| {
                if optional {
                    c.mark_optional(&field);
                }
                c.ensure_text_field(&field, next.as_ref());
                c.take_restored_draft(&field).filter(|d| d != next.as_ref())
            });
        }
        let target = if let Some(d) = swapped_draft {
            untrack(|| (on_draft.borrow_mut())(d));
            untrack(|| value_copy.get())
        } else {
            next
        };
        let differs = ctrl.with_untracked(|c| c.text_ref(&field) != Some(target.as_ref()));
        if differs {
            ctrl.with_mut(|c| c.set_text(&field, target.as_ref()));
        }
    });
}

/// Coordinated two-field variant of [`use_form_value`] (used by [`crate::RangeSlider`]):
/// claims restored drafts for both optional field names in one step and delivers the combined
/// `(Option<String>, Option<String>)` pair once (both on mount and on controller swap).
pub(crate) fn use_form_value_pair(
    first_name: Option<String>,
    first_value: CopyProp<Cow<'static, str>>,
    second_name: Option<String>,
    second_value: CopyProp<Cow<'static, str>>,
    on_drafts: impl FnMut(Option<String>, Option<String>) + 'static,
) {
    if first_name.is_none() && second_name.is_none() {
        return;
    }
    let Some(ctx) = try_use_context::<FormSubmitContext>() else {
        return;
    };
    let ctrl_init = untrack(|| ctx.controller.get());
    let init_first = untrack(|| first_value.get());
    let init_second = untrack(|| second_value.get());

    fn claim_pair(
        ctrl: LocalSignal<FormController>,
        first_name: Option<&str>,
        f_val: &str,
        second_name: Option<&str>,
        s_val: &str,
    ) -> (Option<String>, Option<String>) {
        ctrl.with_mut(|c| {
            let d1 = first_name.and_then(|field| {
                c.ensure_text_field(field, f_val);
                c.take_restored_draft(field).filter(|d| d != f_val)
            });
            let d2 = second_name.and_then(|field| {
                c.ensure_text_field(field, s_val);
                c.take_restored_draft(field).filter(|d| d != s_val)
            });
            if d1.is_none() && d2.is_none() {
                if let Some(field) = first_name && c.text_ref(field) != Some(f_val) {
                    c.set_text(field, f_val);
                }
                if let Some(field) = second_name && c.text_ref(field) != Some(s_val) {
                    c.set_text(field, s_val);
                }
            }
            (d1, d2)
        })
    }

    let (d1, d2) = claim_pair(
        ctrl_init,
        first_name.as_deref(),
        init_first.as_ref(),
        second_name.as_deref(),
        init_second.as_ref(),
    );
    let on_drafts = std::rc::Rc::new(std::cell::RefCell::new(on_drafts));
    if d1.is_some() || d2.is_some() {
        let cb = std::rc::Rc::clone(&on_drafts);
        apply_restored_draft((d1, d2), move |(v1, v2)| (cb.borrow_mut())(v1, v2));
    }

    let bound_ctrl = StoredValue::new(ctrl_init);
    create_effect(move || {
        let ctrl = ctx.controller.get();
        let next_first = first_value.get();
        let next_second = second_value.get();
        let swapped = if bound_ctrl.get() != ctrl {
            bound_ctrl.set(ctrl);
            let pair = claim_pair(
                ctrl,
                first_name.as_deref(),
                next_first.as_ref(),
                second_name.as_deref(),
                next_second.as_ref(),
            );
            (pair.0.is_some() || pair.1.is_some()).then_some(pair)
        } else {
            None
        };
        let (target_first, target_second) = if let Some((v1, v2)) = swapped {
            untrack(|| (on_drafts.borrow_mut())(v1, v2));
            untrack(|| (first_value.get(), second_value.get()))
        } else {
            (next_first, next_second)
        };
        let (diff1, diff2) = ctrl.with_untracked(|c| {
            (
                first_name
                    .as_deref()
                    .is_some_and(|f| c.text_ref(f) != Some(target_first.as_ref())),
                second_name
                    .as_deref()
                    .is_some_and(|f| c.text_ref(f) != Some(target_second.as_ref())),
            )
        });
        if diff1 || diff2 {
            ctrl.with_mut(|c| {
                if diff1 && let Some(ref field) = first_name {
                    c.set_text(field, target_first.as_ref());
                }
                if diff2 && let Some(ref field) = second_name {
                    c.set_text(field, target_second.as_ref());
                }
            });
        }
    });
}

fn apply_restored_draft<T: 'static>(draft: T, on_draft: impl FnOnce(T) + 'static) {
    let pending = std::cell::RefCell::new(Some((draft, on_draft)));
    create_effect(move || {
        if let Some((draft_val, cb)) = pending.borrow_mut().take() {
            cb(draft_val);
        }
    });
}

/// [`use_form_value`] for a single-choice control (radio group, select): the field is omitted
/// while nothing is selected, and a restored draft is applied only when it names an enabled
/// option.
#[cfg(any(feature = "button", feature = "overlays"))]
pub(crate) fn use_choice_form_value(
    name: Option<String>,
    value: CopyProp<Option<Cow<'static, str>>>,
    options: CopyProp<Vec<crate::components::listbox::ListOption>>,
    on_change: Option<Callback<String>>,
) {
    use_form_value(
        name,
        TextProp::Derived(Box::new(move || value.get().unwrap_or(Cow::Borrowed("")))),
        true,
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
