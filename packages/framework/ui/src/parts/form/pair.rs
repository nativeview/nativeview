//! Coordinated two-field form binding hook ([`use_form_value_pair`]) shared by paired controls
//! such as [`crate::RangeSlider`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{CopyProp, LocalSignal, create_effect, try_use_context, untrack};

use super::bindings::{FormFieldMountGuard, apply_disabled, apply_restored_draft, disabled_differs};
use crate::components::inputs::form_view::FormSubmitContext;
use crate::form_draft::FormController;

/// Coordinated two-field variant of [`super::use_form_value`] (used by [`crate::RangeSlider`]):
/// shares the exact same [`FormFieldMountGuard`] registration/swap/unmount lifecycle for both
/// optional field names (including partial pairs and remounts), and one `disabled` state.
pub fn use_form_value_pair(
    first_name: Option<String>,
    first_value: CopyProp<Cow<'static, str>>,
    second_name: Option<String>,
    second_value: CopyProp<Cow<'static, str>>,
    disabled: CopyProp<bool>,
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
    let init_disabled = untrack(|| disabled.get());

    fn claim_pair_initial(
        ctrl: LocalSignal<FormController>,
        first_name: Option<&str>,
        f_val: &str,
        second_name: Option<&str>,
        s_val: &str,
    ) -> (Option<String>, Option<String>) {
        ctrl.with_mut(|c| {
            let d1 = first_name.and_then(|field| {
                let d = c
                    .take_restored_draft(field)
                    .filter(|d| !c.control_values_equivalent(field, d, f_val));
                c.ensure_text_field(field, f_val);
                d
            });
            let d2 = second_name.and_then(|field| {
                let d = c
                    .take_restored_draft(field)
                    .filter(|d| !c.control_values_equivalent(field, d, s_val));
                c.ensure_text_field(field, s_val);
                d
            });
            if d1.is_none() && d2.is_none() {
                if let Some(field) = first_name
                    && !c.control_text_matches(field, f_val)
                {
                    c.set_text(field, f_val);
                }
                if let Some(field) = second_name
                    && !c.control_text_matches(field, s_val)
                {
                    c.set_text(field, s_val);
                }
            }
            (d1, d2)
        })
    }

    fn reconcile_pair_on_swap(
        ctrl: LocalSignal<FormController>,
        first_name: Option<&str>,
        f_val: &str,
        second_name: Option<&str>,
        s_val: &str,
    ) -> (Option<String>, Option<String>) {
        ctrl.with_mut(|c| {
            let mut pull = |name: Option<&str>, prop_val: &str| -> Option<String> {
                let field = name?;
                let existed = c.typed_value(field).is_some();
                if !existed {
                    c.ensure_text_field(field, prop_val);
                }
                if let Some(d) = c
                    .take_restored_draft(field)
                    .filter(|d| !c.control_values_equivalent(field, d, prop_val))
                {
                    return Some(d);
                }
                if existed && !c.control_text_matches(field, prop_val) {
                    return Some(c.text_value(field));
                }
                None
            };
            (pull(first_name, f_val), pull(second_name, s_val))
        })
    }

    let (d1, d2) = claim_pair_initial(
        ctrl_init,
        first_name.as_deref(),
        init_first.as_ref(),
        second_name.as_deref(),
        init_second.as_ref(),
    );
    if init_disabled {
        ctrl_init.with_mut(|c| {
            if let Some(f) = first_name.as_deref() {
                c.set_disabled(f, true);
            }
            if let Some(f) = second_name.as_deref() {
                c.set_disabled(f, true);
            }
        });
    }
    let guard_first = first_name
        .as_deref()
        .map(|f| FormFieldMountGuard::mount(ctx, ctrl_init, f, CopyProp::from_static(true)));
    let guard_second = second_name
        .as_deref()
        .map(|f| FormFieldMountGuard::mount(ctx, ctrl_init, f, CopyProp::from_static(true)));

    let on_drafts = Rc::new(RefCell::new(on_drafts));
    if d1.is_some() || d2.is_some() {
        let cb = Rc::clone(&on_drafts);
        apply_restored_draft((d1, d2), move |(v1, v2)| (cb.borrow_mut())(v1, v2));
    }

    create_effect(move || {
        let ctrl = ctx.controller.get();
        let next_first = first_value.get();
        let next_second = second_value.get();
        let next_disabled = disabled.get();
        let mut did_swap = false;
        if let (Some(g), Some(f)) = (guard_first, first_name.as_deref())
            && g.swap_controller(ctrl, f)
        {
            did_swap = true;
        }
        if let (Some(g), Some(f)) = (guard_second, second_name.as_deref())
            && g.swap_controller(ctrl, f)
        {
            did_swap = true;
        }
        let ref1 = guard_first.and_then(|g| g.field_ref());
        let ref2 = guard_second.and_then(|g| g.field_ref());
        let named = [
            (first_name.as_deref(), ref1.as_ref()),
            (second_name.as_deref(), ref2.as_ref()),
        ];
        let dis_diff = ctrl.with_untracked(|c| {
            named
                .iter()
                .any(|&(n, r)| n.is_some_and(|n| disabled_differs(c, r, n, next_disabled)))
        });
        if dis_diff {
            ctrl.with_mut(|c| {
                for (n, r) in named {
                    if let Some(n) = n {
                        apply_disabled(c, r, n, next_disabled);
                    }
                }
            });
        }
        if did_swap {
            let (v1, v2) = reconcile_pair_on_swap(
                ctrl,
                first_name.as_deref(),
                next_first.as_ref(),
                second_name.as_deref(),
                next_second.as_ref(),
            );
            if v1.is_some() || v2.is_some() {
                untrack(|| (on_drafts.borrow_mut())(v1, v2));
            }
            return;
        }
        let (diff1, diff2) = ctrl.with_untracked(|c| {
            let d1 = match (&ref1, first_name.as_deref()) {
                (Some(fref), _) => !c.control_text_matches_by_ref(fref, next_first.as_ref()),
                (None, Some(f)) => !c.control_text_matches(f, next_first.as_ref()),
                (None, None) => false,
            };
            let d2 = match (&ref2, second_name.as_deref()) {
                (Some(fref), _) => !c.control_text_matches_by_ref(fref, next_second.as_ref()),
                (None, Some(f)) => !c.control_text_matches(f, next_second.as_ref()),
                (None, None) => false,
            };
            (d1, d2)
        });
        if diff1 || diff2 {
            ctrl.with_mut(|c| {
                if diff1 {
                    if let Some(fref) = ref1.as_ref() {
                        c.set_text_by_ref(fref, next_first.as_ref());
                    } else if let Some(field) = first_name.as_deref() {
                        c.set_text(field, next_first.as_ref());
                    }
                }
                if diff2 {
                    if let Some(fref) = ref2.as_ref() {
                        c.set_text_by_ref(fref, next_second.as_ref());
                    } else if let Some(field) = second_name.as_deref() {
                        c.set_text(field, next_second.as_ref());
                    }
                }
            });
        }
    });
}
