//! Submission pipelines (controlled, DOM/external pairs, optimistic rollback, and immutable
//! snapshot validation + RPC settlement) for [`super::UseActionForm`].

use std::rc::Rc;

use nativeview_query::{OptimisticDropGuard, OptimisticTx, Shared};
use nativeview_reactive::Callback;
use nativeview_rpc::{
    Action, CborCodec, DomainStatus, FormDecode, FormPairs, Procedure, RpcCodec, RpcError,
    DEFAULT_MAX_FORM_FIELDS,
};

use super::state::{ActionFormState, SubmittedSnapshot};
use super::UseActionForm;

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Submits raw `(name, value)` pairs supplied by an external `FormController`, enforcing
    /// `DEFAULT_MAX_FORM_FIELDS` and preserving array row-ID mappings.
    pub fn submit_external_pairs(
        &self,
        pairs: Vec<(String, String)>,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
        on_rejected: Option<Callback<Vec<(String, String)>>>,
    ) {
        if pairs.len() > DEFAULT_MAX_FORM_FIELDS {
            self.set_form_error(format!(
                "form exceeds maximum of {DEFAULT_MAX_FORM_FIELDS} fields"
            ));
            return;
        }
        let snap = self.state.with(|st| st.snapshot_from_pairs(pairs.clone()));
        submit_snapshot_inner(
            *self,
            FormPairs::from_pairs(pairs),
            snap,
            reset_on_success,
            None,
            on_success,
            on_error,
            on_rejected,
        );
    }

    /// Validates `pairs` as a single immutable snapshot (enforcing `DEFAULT_MAX_FORM_FIELDS`),
    /// submits CBOR RPC in provider scope, and settles on success.
    pub fn submit_pairs(
        &self,
        pairs: FormPairs,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        submit_dom_pairs(*self, pairs, reset_on_success, on_success, on_error, None);
    }

    /// Submits the current form state with an optimistic query patch sharing `UseAction`
    /// data/error settlement and automatic rollback on error or unmount.
    pub fn submit_optimistic<Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>) + 'static>(
        &self,
        reset_on_success: bool,
        optimistic: Opt,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        let snap = self.state.with(ActionFormState::snapshot_current);
        if snap.pairs.len() > DEFAULT_MAX_FORM_FIELDS {
            self.set_form_error(format!(
                "form exceeds maximum of {DEFAULT_MAX_FORM_FIELDS} fields"
            ));
            return;
        }
        submit_snapshot_inner(
            *self,
            FormPairs::from_pairs(snap.pairs.clone()),
            snap,
            reset_on_success,
            Some(Box::new(optimistic)),
            on_success,
            on_error,
            None,
        );
    }

    /// Submits the controller's currently stored controlled + array field values.
    pub fn submit(
        &self,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        submit_controlled(*self, reset_on_success, on_success, on_error, None);
    }
}

pub(super) fn submit_controlled<P>(
    ctrl: UseActionForm<P>,
    reset_on_success: bool,
    on_success: Option<Callback<P::Output>>,
    on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    on_rejected: Option<Callback<Vec<(String, String)>>>,
) where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let snap = ctrl.state.with(ActionFormState::snapshot_current);
    submit_snapshot_inner(
        ctrl,
        FormPairs::from_pairs(snap.pairs.clone()),
        snap,
        reset_on_success,
        None,
        on_success,
        on_error,
        on_rejected,
    );
}

pub(super) fn submit_dom_pairs<P>(
    ctrl: UseActionForm<P>,
    pairs: FormPairs,
    reset_on_success: bool,
    on_success: Option<Callback<P::Output>>,
    on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    on_rejected: Option<Callback<Vec<(String, String)>>>,
) where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let raw: Vec<(String, String)> = pairs.as_slice().to_vec();
    if raw.len() > DEFAULT_MAX_FORM_FIELDS {
        ctrl.set_form_error(format!(
            "form exceeds maximum of {DEFAULT_MAX_FORM_FIELDS} fields"
        ));
        return;
    }
    let snap = ctrl.state.with(|st| st.snapshot_from_pairs(raw));
    submit_snapshot_inner(
        ctrl,
        pairs,
        snap,
        reset_on_success,
        None,
        on_success,
        on_error,
        on_rejected,
    );
}

#[allow(clippy::too_many_arguments)]
fn submit_snapshot_inner<P>(
    ctrl: UseActionForm<P>,
    pairs: FormPairs,
    snap: SubmittedSnapshot,
    reset_on_success: bool,
    optimistic: Option<Box<dyn FnOnce(&mut OptimisticTx<'_, CborCodec>)>>,
    on_success: Option<Callback<P::Output>>,
    on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    on_rejected: Option<Callback<Vec<(String, String)>>>,
) where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    if ctrl.action.is_pending() || ctrl.is_validating() {
        return;
    }
    if snap.pairs.len() > DEFAULT_MAX_FORM_FIELDS {
        ctrl.set_form_error(format!(
            "form exceeds maximum of {DEFAULT_MAX_FORM_FIELDS} fields"
        ));
        return;
    }
    let validation = ctrl
        .state
        .try_with(|st| st.validate_snapshot(&snap))
        .unwrap_or(super::state::ValidationOutcome {
            sync_errors: Vec::new(),
            all_errors: Vec::new(),
        });
    if !validation.all_errors.is_empty() {
        let _ = ctrl.state.try_write(|st| {
            // Write ONLY synchronous errors into field_errors/row.errors; keep async errors
            // exclusively in `async_errors` so a subsequent passing async check clears cleanly!
            st.apply_validation_errors(&validation.sync_errors, &snap);
            st.form_error = None;
            st.record_rejection();
        });
        if let Some(cb) = on_rejected {
            let _ = cb.try_call(validation.all_errors);
        }
        return;
    }
    match P::Args::from_form(&pairs) {
        Err(field_errs) => {
            let list = field_errs.to_pairs();
            let _ = ctrl.state.try_write(|st| {
                st.apply_validation_errors(&list, &snap);
                st.form_error = None;
                st.record_rejection();
            });
            if let Some(cb) = on_rejected {
                let _ = cb.try_call(list);
            }
        }
        Ok(typed_args) => {
            let (client, pending_guard) = ctrl.action.begin_pending_guard();
            let req_seq = pending_guard.req_seq;
            let opt_guard = optimistic.map(|f| OptimisticDropGuard {
                client: client.clone(),
                handle: Some(client.apply_optimistic(f)),
            });
            let (state, action, mounted_cb) =
                (ctrl.state, ctrl.action, ctrl.mounted.with(Rc::clone));
            let _ = state.try_write(|st| {
                st.field_errors.clear();
                st.form_error = None;
                st.focus_error_target = None;
            });
            action.spawn_in_provider(async move {
                let result = action
                    .call_opt_with_pending_guard(client, typed_args, pending_guard, opt_guard)
                    .await;
                match result {
                    Ok(reply) if action.is_latest_seq(req_seq) => {
                        let _ = state.try_write(|st| {
                            st.submit_count = st.submit_count.saturating_add(1);
                            st.field_errors.clear();
                            st.form_error = None;
                            st.focus_error_target = None;
                            st.commit_pristine_baseline(&snap, reset_on_success);
                        });
                        if mounted_cb.get()
                            && let Some(cb) = on_success
                        {
                            let _ = cb.try_call(reply.value);
                        }
                    }
                    Err(err) if action.is_latest_seq(req_seq) => {
                        let mut rejected = Vec::new();
                        let _ = state.try_write(|st| {
                            match err.as_ref() {
                                RpcError::Domain { error, .. }
                                    if error.field_errors().is_some() =>
                                {
                                    if let Some(fe) = error.field_errors() {
                                        rejected = fe.to_pairs();
                                        st.apply_server_field_errors(&rejected, &snap);
                                    }
                                }
                                other => {
                                    st.field_errors.clear();
                                    st.form_error = Some(other.to_string());
                                }
                            }
                            st.record_rejection();
                        });
                        if mounted_cb.get() {
                            if !rejected.is_empty()
                                && let Some(cb) = on_rejected
                            {
                                let _ = cb.try_call(rejected);
                            }
                            if let Some(cb) = on_error {
                                let _ = cb.try_call(err);
                            }
                        }
                    }
                    _ => {}
                }
            });
        }
    }
}
