//! Submission pipelines (controlled, DOM/external pairs, optimistic rollback with `&P::Args` and
//! `OptimisticAction`, and immutable snapshot validation + RPC settlement) for
//! [`super::UseActionForm`].

use std::rc::Rc;

use nativeview_query::{
    ActionKey, EntityOptimisticTx, EntityStore, OptimisticDropGuard, OptimisticTx, Shared,
};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_rpc::{
    Action, CborCodec, DEFAULT_MAX_FORM_FIELDS, DomainStatus, FormDecode, FormPairs, Procedure,
    RpcCodec, RpcError,
};

use crate::action_hooks::EntityOptimisticDropGuard;

use super::UseActionForm;
use super::controller::{FormControllerBridge, FormSettlement, Prepare, Settle, prepare};
use super::snapshot::ValidationOutcome;
use super::state::ActionFormState;

type FormOptimisticFn<A> = Rc<dyn Fn(&A, &mut OptimisticTx<'_, CborCodec>)>;
type FormOptimisticOnceFn<A> = Box<dyn FnOnce(&A, &mut OptimisticTx<'_, CborCodec>)>;

/// Optimistic submission strategy configured on [`super::ActionForm`].
pub(super) enum FormOptimisticMode<P: Procedure<Effect = Action> + 'static> {
    Custom(FormOptimisticFn<P::Args>),
    DefaultOptimistic {
        action_key: fn(&P::Args) -> ActionKey,
        apply_query: fn(&P::Args, &mut OptimisticTx<'_, CborCodec>),
        apply_entity: fn(&P::Args, &mut EntityOptimisticTx<'_>),
        on_settled: fn(&P::Args, &P::Output, &EntityStore),
    },
}

impl<P: Procedure<Effect = Action> + 'static> Clone for FormOptimisticMode<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Custom(f) => Self::Custom(Rc::clone(f)),
            Self::DefaultOptimistic {
                action_key,
                apply_query,
                apply_entity,
                on_settled,
            } => Self::DefaultOptimistic {
                action_key: *action_key,
                apply_query: *apply_query,
                apply_entity: *apply_entity,
                on_settled: *on_settled,
            },
        }
    }
}

pub(super) enum OnceOptimistic<P: Procedure<Effect = Action> + 'static> {
    FnOnce(FormOptimisticOnceFn<P::Args>),
    Mode(FormOptimisticMode<P>),
}

pub(super) enum Source<'a> {
    Controlled,
    Pairs(FormPairs),
    Browser(&'a str),
    Controller(Prepare),
}

pub(super) struct Submission<P: Procedure<Effect = Action> + 'static> {
    pub ctrl: UseActionForm<P>,
    pub reset: bool,
    pub optimistic: Option<OnceOptimistic<P>>,
    pub success: Option<Callback<P::Output>>,
    pub error: Option<Callback<Shared<RpcError<P::Error>>>>,
    pub rejected: Option<Callback<Vec<(String, String)>>>,
}

struct Submitting(LocalSignal<ActionFormState>);

impl Drop for Submitting {
    fn drop(&mut self) {
        let _ = self.0.try_with_untracked(|st| st.submitting.set(false));
    }
}

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    pub(super) fn submission(
        &self,
        reset: bool,
        success: Option<Callback<P::Output>>,
        error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) -> Submission<P> {
        Submission {
            ctrl: *self,
            reset,
            success,
            error,
            optimistic: None,
            rejected: None,
        }
    }

    /// Submits one immutable snapshot from an external typed form, delivering validation and RPC
    /// settlement to that same controller. Duplicate attempts do not run its validation again.
    pub fn submit_controller<C: FormControllerBridge>(
        &self,
        controller: LocalSignal<C>,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        self.submission(reset_on_success, on_success, on_error)
            .run(Source::Controller(Rc::new(move || prepare(controller))));
    }

    /// Submits external pairs in wire order, preserving repeated names.
    pub fn submit_external_pairs(
        &self,
        pairs: Vec<(String, String)>,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
        on_rejected: Option<Callback<Vec<(String, String)>>>,
    ) {
        let mut submit = self.submission(reset_on_success, on_success, on_error);
        submit.rejected = on_rejected;
        submit.run(Source::Pairs(FormPairs::from_pairs(pairs)));
    }

    /// Validates and submits one immutable snapshot.
    pub fn submit_pairs(
        &self,
        pairs: FormPairs,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        self.submission(reset_on_success, on_success, on_error)
            .run(Source::Pairs(pairs));
    }

    /// Submits with an optimistic patch that automatically rolls back on error or cancellation.
    pub fn submit_optimistic<Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>) + 'static>(
        &self,
        reset_on_success: bool,
        optimistic: Opt,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        self.submit_optimistic_with_args(
            reset_on_success,
            move |_, tx| optimistic(tx),
            on_success,
            on_error,
        );
    }

    /// Submits with an optimistic patch that receives the decoded and validated arguments.
    pub fn submit_optimistic_with_args<
        Opt: FnOnce(&P::Args, &mut OptimisticTx<'_, CborCodec>) + 'static,
    >(
        &self,
        reset_on_success: bool,
        optimistic: Opt,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        let mut submit = self.submission(reset_on_success, on_success, on_error);
        submit.optimistic = Some(OnceOptimistic::FnOnce(Box::new(optimistic)));
        submit.run(Source::Controlled);
    }

    /// Submits the controller's current scalar and array values.
    pub fn submit(
        &self,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        self.submission(reset_on_success, on_success, on_error)
            .run(Source::Controlled);
    }
}

impl<P> Submission<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    fn reject(&self, settle: Option<Settle>, outcome: ValidationOutcome, message: Option<String>) {
        if let Some(cb) = settle {
            cb(FormSettlement::Rejected {
                fields: &outcome.all_errors,
                message: message.as_deref(),
            });
        } else {
            let _ = self.ctrl.state.try_write(|st| {
                st.apply_validation_errors(&outcome.sync_errors);
                if let Some(msg) = &message {
                    st.form_error = Some(msg.clone());
                }
                st.record_rejection();
            });
        }
        if let Some(cb) = self.rejected {
            let _ = cb.try_call(outcome.all_errors);
        }
    }

    pub fn run(self, source: Source<'_>) {
        let ctrl = self.ctrl;
        let state = ctrl.state;
        if !state.is_alive()
            || ctrl.is_pending()
            || ctrl.is_validating()
            || !matches!(
                state.try_with_untracked(|st| st.submitting.replace(true)),
                Ok(false)
            )
        {
            return;
        }
        let _guard = Submitting(state);
        let mut settle = None;
        let pairs = match source {
            Source::Controlled => None,
            Source::Browser("") if ctrl.has_authoritative_controlled_values() => None,
            Source::Browser(text) => {
                ctrl.mark_dom_input_source();
                match FormPairs::from_urlencoded_limited(text, DEFAULT_MAX_FORM_FIELDS) {
                    Ok(pairs) => Some(pairs),
                    Err(msg) => {
                        self.reject(None, ValidationOutcome::default(), Some(msg.into()));
                        return;
                    }
                }
            }
            Source::Pairs(pairs) => Some(pairs),
            Source::Controller(prepare) => {
                let Some((pairs, finish)) = prepare() else {
                    return;
                };
                settle = Some(finish);
                Some(pairs)
            }
        };
        let Ok(snap) = state.try_with(|st| match pairs {
            Some(pairs) => st.snapshot_from_pairs(pairs),
            None => st.snapshot_current(),
        }) else {
            return;
        };
        if snap.pairs.as_slice().len() > DEFAULT_MAX_FORM_FIELDS {
            self.reject(
                settle,
                ValidationOutcome::default(),
                Some(format!(
                    "form exceeds maximum of {DEFAULT_MAX_FORM_FIELDS} fields"
                )),
            );
            return;
        }
        let Ok(checks) = state.try_with(|st| st.validation(&snap)) else {
            return;
        };
        let validation = checks.run();
        if !state.try_with(|st| st.is_current(&snap)).unwrap_or(false) || ctrl.is_validating() {
            return;
        }
        if !validation.all_errors.is_empty() {
            self.reject(settle, validation, None);
            return;
        }
        let typed_args = match P::Args::from_form(&snap.pairs) {
            Ok(args) => args,
            Err(errors) => {
                let all_errors = errors.to_pairs();
                let sync_errors = all_errors.clone();
                self.reject(
                    settle,
                    ValidationOutcome {
                        all_errors,
                        sync_errors,
                    },
                    None,
                );
                return;
            }
        };
        let optimistic = self.optimistic;
        let reset = self.reset;
        let on_success = self.success;
        let on_error = self.error;
        let on_rejected = self.rejected;
        let action = ctrl.action;
        let Some(bridge) = ctrl.action.try_bridge() else {
            return;
        };
        if !bridge.is_alive() {
            return;
        }
        if state.try_write(ActionFormState::clear_errors).is_err() {
            return;
        }
        let key = match &optimistic {
            Some(OnceOptimistic::Mode(FormOptimisticMode::DefaultOptimistic {
                action_key,
                ..
            })) => Some(action_key(&typed_args)),
            _ => None,
        };
        let entities = bridge.entity_store().clone();
        let (client, pending_guard) = ctrl.action.begin_pending_guard_for(&bridge, key);
        let req_seq = pending_guard.req_seq;
        let start_clear_epoch = pending_guard.start_clear_epoch;

        let custom_guard = |h: nativeview_query::OptimisticHandle| {
            if h.touched_count() > 0 {
                let _ = bridge.flush_dirty_slots();
            }
            (
                Some(OptimisticDropGuard {
                    client: client.clone(),
                    handle: Some(h),
                }),
                None,
                None,
            )
        };
        let (opt_guard, entity_guard, on_settled_fn) = match optimistic {
            None => (None, None, None),
            Some(OnceOptimistic::FnOnce(f)) => {
                custom_guard(client.apply_optimistic(|tx| f(&typed_args, tx)))
            }
            Some(OnceOptimistic::Mode(FormOptimisticMode::Custom(f))) => {
                custom_guard(client.apply_optimistic(|tx| f(&typed_args, tx)))
            }
            Some(OnceOptimistic::Mode(FormOptimisticMode::DefaultOptimistic {
                apply_query,
                apply_entity,
                on_settled,
                ..
            })) => {
                let start_entity_epoch = entities.clear_epoch();
                let eh = entities.apply_optimistic(|tx| apply_entity(&typed_args, tx));
                let entity_touched = eh.touched_count() > 0;
                let entity_guard = EntityOptimisticDropGuard {
                    entities: entities.clone(),
                    start_clear_epoch: start_entity_epoch,
                    handle: entity_touched.then_some(eh),
                };
                let qh = client.apply_optimistic(|tx| apply_query(&typed_args, tx));
                let query_touched = qh.touched_count() > 0;
                let query_guard = OptimisticDropGuard {
                    client: client.clone(),
                    handle: Some(qh),
                };
                if entity_touched || query_touched {
                    let _ = bridge.flush_dirty_slots();
                }
                (Some(query_guard), Some(entity_guard), Some(on_settled))
            }
        };

        let _ = bridge.spawn_in_provider(async move {
            let result = action
                .call_opt_with_pending_guard(
                    client,
                    entities,
                    typed_args,
                    pending_guard,
                    opt_guard,
                    entity_guard,
                    on_settled_fn,
                )
                .await;
            if !action.is_latest_seq_in_epoch(req_seq, start_clear_epoch) {
                return;
            }
            match result {
                Ok(reply) => {
                    let Ok(tasks) = state.try_write(|st| {
                        st.submit_count = st.submit_count.saturating_add(1);
                        st.commit_pristine_baseline(&snap, reset)
                    }) else {
                        return;
                    };
                    for task in tasks {
                        task.cancel();
                    }
                    if let Some(cb) = settle {
                        cb(FormSettlement::Succeeded { reset });
                    }
                    if let Some(cb) = on_success {
                        let _ = cb.try_call(reply.value);
                    }
                }
                Err(err) => {
                    if !state.is_alive() {
                        return;
                    }
                    let errors = match err.as_ref() {
                        RpcError::Domain { error, .. } => {
                            error.field_errors().map(|e| e.to_pairs())
                        }
                        _ => None,
                    }
                    .filter(|list| !list.is_empty());
                    let message = errors.is_none().then(|| err.to_string());
                    let rejected = if let Some(cb) = settle {
                        let fields = errors.unwrap_or_default();
                        cb(FormSettlement::Rejected {
                            fields: &fields,
                            message: message.as_deref(),
                        });
                        fields
                    } else {
                        let Ok(rejected) = state.try_write(|st| {
                            let rejected = if let Some(list) = errors {
                                st.apply_server_field_errors(list, &snap)
                            } else {
                                st.form_error.clone_from(&message);
                                Vec::new()
                            };
                            if message.is_some() || !rejected.is_empty() {
                                st.record_rejection();
                            }
                            rejected
                        }) else {
                            return;
                        };
                        rejected
                    };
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
        });
    }
}
