//! Progressive `<UiActionForm<P>>` uniting `nativeview_ui::Form` (draft persistence,
//! `FormField`, `FormHiddenField`, `FormSubmitButton`, 0-JS `<form method="post">`) with
//! `nativeview_query_view::use_action_form::<P>()` (0ms local `FormDecode` validation + CBOR RPC).

use core::marker::PhantomData;

use nativeview_query::Shared;
use nativeview_query_view::use_action_form;
use nativeview_reactive::{create_effect, Callback, LocalSignal, StoredValue};
use nativeview_rpc::{
    Action, CborCodec, DomainStatus, FormDecode, FormPairs, Procedure, RpcCodec, RpcError,
};
use nativeview_style::TypedStyle;
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, AnyView, OptProp, OptTextProp, View};

#[component]
#[allow(clippy::too_many_arguments)]
pub(crate) fn UiActionForm<P>(
    #[prop(into)] action: String,
    #[prop(optional, strip_option, into)] persist_key: Option<String>,
    #[prop(default = false)] reset_on_success: bool,
    #[prop(optional, strip_option, into)] on_success: Option<Callback<P::Output>>,
    #[prop(optional, strip_option, into)] on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: AnyView,
    #[prop(default)] _marker: PhantomData<fn() -> P>,
) -> impl View
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let action_form = use_action_form::<P>();
    let persist_for_ctrl = persist_key.clone();
    let ctrl = LocalSignal::new(if let Some(key) = persist_for_ctrl {
        let mut c = FormController::with_default_persistence(key);
        let _ = c.restore_draft();
        c
    } else {
        FormController::new()
    });

    // Mirror validation / server errors from `UseActionForm` into `FormController`.
    create_effect(move || {
        let field_errs = action_form.field_errors();
        let form_err = action_form.form_error();
        if !field_errs.is_empty() {
            ctrl.with_mut(|c| c.apply_server_errors(&field_errs));
        } else if let Some(err) = form_err {
            ctrl.with_mut(|c| c.set_form_error(Some(err)));
        }
    });

    // Reset or mark submitted once `UseActionForm` records a successful submission.
    let last_submit_count = StoredValue::new(0u32);
    create_effect(move || {
        let next = action_form.submit_count();
        if next != last_submit_count.get() {
            last_submit_count.set(next);
            ctrl.with_mut(|c| {
                if reset_on_success {
                    c.reset();
                } else {
                    c.mark_submit_succeeded();
                }
            });
        }
    });

    let mut form = Form::builder()
        .id(id)
        .test_id(test_id)
        .method(FormSubmitMethod::Post)
        .action(action)
        .novalidate(true)
        .controller(ctrl)
        .clear_draft_on_submit(false)
        .nv_style(nv_style)
        .on_submit(move |payload: FormSubmitPayload| {
            let pairs = FormPairs::from_pairs(payload.values.into_iter().collect());
            action_form.submit_pairs(pairs, reset_on_success, on_success, on_error);
        })
        .children(children);
    if let Some(key) = persist_key {
        form = form.persist_key(key);
    }

    view! { {form.build()} }
}
