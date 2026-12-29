//! Async fetch helpers, prefetching, and action execution with automatic invalidation and
//! centralized `401 Unauthorized` notification on [`QueryClient`].

use core::future::{poll_fn, Future};
use core::task::Poll;

use nativeview_rpc::{
    call_with_codec, decode_reply, encode_args, Action, CallReply, MaybeSend, MaybeSync, Procedure,
    Query, ReplyKind, RpcCodec, RpcError, RpcStatus, TagSink, Transport,
};

use crate::auth::UnauthorizedSource;
use crate::engine::QueryClient;
use crate::fetch::FetchStart;
use crate::optimistic::{OptimisticHandle, OptimisticTx};
use crate::slab::{pack_invalidation_version, RawErrorWire};
use crate::types::{FetchTicket, MutationId, QueryHandle, Shared};

struct FetchCancelGuard<'a, T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> {
    client: &'a QueryClient<T, C>,
    ticket: Option<FetchTicket>,
}

impl<T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> Drop for FetchCancelGuard<'_, T, C> {
    fn drop(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            self.client.cancel_fetch_ticket(ticket);
        }
    }
}

struct SubCancelGuard<'a, T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> {
    client: &'a QueryClient<T, C>,
    handle: Option<QueryHandle>,
}

impl<T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> Drop for SubCancelGuard<'_, T, C> {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.unsubscribe(handle);
        }
    }
}

struct OptimisticCancelGuard<'a, T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> {
    client: &'a QueryClient<T, C>,
    handle: Option<OptimisticHandle>,
    static_tags_on_cancel: Option<TagSink>,
}

impl<T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> Drop
    for OptimisticCancelGuard<'_, T, C>
{
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.rollback_optimistic(&handle);
        }
        if let Some(tags) = self.static_tags_on_cancel.take() {
            if tags.is_overflow_all() {
                let _ = self.client.invalidate_all();
            } else if !tags.is_empty() {
                let _ = self.client.invalidate_tags(tags.as_slice());
            }
        }
    }
}

impl<T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> QueryClient<T, C> {
    /// Suspends via `in_flight_waiters` while `handle` is live and either `IS_FETCHING` or
    /// `STREAM_PENDING` (zero polling, cancellation-safe).
    pub async fn wait_for_settled(&self, handle: QueryHandle) {
        poll_fn(|cx| {
            self.inner.state.with(|s| {
                if !s.is_live(handle) {
                    return Poll::Ready(());
                }
                let idx = handle.slot.index();
                let meta = s.metas[idx];
                if !meta.is_fetching() && !meta.is_stream_pending() {
                    return Poll::Ready(());
                }
                let waiters = &mut s.payloads[idx].in_flight_waiters;
                if !waiters.iter().any(|w| w.will_wake(cx.waker())) {
                    waiters.push(cx.waker().clone());
                }
                Poll::Pending
            })
        })
        .await;
    }

    /// Executes one network fetch attempt for `handle` without holding the cache lock across
    /// `.await`. Cancellation-safe: dropping the future mid-`.await` clears `FLAG_IS_FETCHING`
    /// and wakes deduplicated waiters automatically so waiting callers can take over cleanly.
    pub async fn fetch_handle<P>(
        &self,
        handle: QueryHandle,
    ) -> Result<Option<Shared<P::Output>>, Shared<RpcError<P::Error>>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        self.fetch_handle_outcome::<P>(handle).await.map(|o| o.data)
    }

    /// Executes one network fetch attempt for `handle` and returns [`crate::FetchHandleOutcome`]
    /// including the exact `committed_version` iff this completion actually committed the slot.
    pub async fn fetch_handle_outcome<P>(
        &self,
        handle: QueryHandle,
    ) -> Result<crate::FetchHandleOutcome<P::Output>, Shared<RpcError<P::Error>>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        const MAX_TAKEOVERS: usize = 8;
        let mut ticket_and_call = None;
        for _ in 0..MAX_TAKEOVERS {
            let (pre_completed_seq, pre_inv_ver) =
                match self.begin_fetch_or_wait_snapshot::<P>(handle) {
                    FetchStart::Started(ticket, call) => {
                        ticket_and_call = Some((ticket, call));
                        break;
                    }
                    FetchStart::Wait { completed_seq, inv_ver } => (completed_seq, inv_ver),
                    FetchStart::Unavailable => {
                        let snap = self.read::<P>(handle);
                        if let Some(err) = snap.error { return Err(err); }
                        return Ok(crate::FetchHandleOutcome { data: snap.data, committed_version: None });
                    }
                };
            self.wait_for_settled(handle).await;
            let settled_by_leader = self.inner.state.with(|s| {
                if !s.is_live(handle) { return true; }
                let idx = handle.slot.index();
                let meta = s.metas[idx];
                if meta.proc_id != P::ID { return true; }
                if s.payloads[idx].completed_seq == pre_completed_seq { return false; }
                let cur_inv_ver = pack_invalidation_version(s.wildcard_epoch, meta.fetch_gen);
                cur_inv_ver == pre_inv_ver
                    || (!meta.is_invalidated(s.wildcard_epoch) && (meta.has_data() || meta.has_error()))
            });
            if settled_by_leader {
                let snap = self.read::<P>(handle);
                if let Some(err) = snap.error { return Err(err); }
                return Ok(crate::FetchHandleOutcome { data: snap.data, committed_version: None });
            }
        }
        let Some((ticket, raw_call)) = ticket_and_call else {
            let snap = self.read::<P>(handle);
            if let Some(err) = snap.error { return Err(err); }
            return Ok(crate::FetchHandleOutcome { data: snap.data, committed_version: None });
        };
        let mut cancel_guard = FetchCancelGuard {
            client: self,
            ticket: Some(ticket),
        };
        let raw_res = self.inner.transport.call_raw(raw_call).await;
        let (decoded, raw_err) = match raw_res {
            Ok(raw_reply) => {
                let domain_body =
                    (raw_reply.kind == ReplyKind::Domain).then(|| raw_reply.body.clone());
                let res = decode_reply::<P, C>(&self.inner.codec, raw_reply);
                let raw_err = match &res {
                    Ok(_) => None,
                    Err(RpcError::Domain { status, .. }) => domain_body.map(|body| {
                        RawErrorWire::Domain {
                            status: *status as u8,
                            body,
                        }
                    }),
                    Err(other) => RawErrorWire::from_non_domain_error(other),
                };
                (res, raw_err)
            }
            Err(terr) => {
                let raw_err = RawErrorWire::from_transport(&terr);
                (Err(RpcError::Transport(terr)), raw_err)
            }
        };
        cancel_guard.ticket = None;
        match decoded {
            Ok(reply) => {
                let (_, committed_version) =
                    self.complete_fetch_shared_with_version::<P>(ticket, Ok(reply), None);
                Ok(crate::FetchHandleOutcome {
                    data: self.read::<P>(handle).data,
                    committed_version,
                })
            }
            Err(err) => {
                let shared_err = Shared::new(err);
                self.complete_fetch_shared::<P>(ticket, Err(Shared::clone(&shared_err)), raw_err);
                Err(shared_err)
            }
        }
    }

    /// Executes a query with exponential backoff retries on retryable errors (`Network`,
    /// `Timeout`, `429`, `503`, `408`) using the caller-provided platform sleep function.
    pub async fn fetch_handle_with_retry<P, SleepFn, SleepFut>(
        &self,
        handle: QueryHandle,
        sleep_ms: SleepFn,
    ) -> Result<Option<Shared<P::Output>>, Shared<RpcError<P::Error>>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Output> + RpcCodec<P::Error>,
        SleepFn: FnMut(u32) -> SleepFut,
        SleepFut: Future<Output = ()>,
    {
        self.fetch_handle_outcome_with_retry::<P, _, _>(handle, sleep_ms)
            .await
            .map(|o| o.data)
    }

    /// Executes a query with retries and returns [`crate::FetchHandleOutcome`] carrying the exact
    /// `committed_version` iff this fetch completion actually committed to the slot.
    pub async fn fetch_handle_outcome_with_retry<P, SleepFn, SleepFut>(
        &self,
        handle: QueryHandle,
        mut sleep_ms: SleepFn,
    ) -> Result<crate::FetchHandleOutcome<P::Output>, Shared<RpcError<P::Error>>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Output> + RpcCodec<P::Error>,
        SleepFn: FnMut(u32) -> SleepFut,
        SleepFut: Future<Output = ()>,
    {
        let options = self.inner.state.with(|s| {
            if s.is_live(handle) { s.payloads[handle.slot.index()].options }
            else { self.inner.config.default_options }
        });
        let mut attempt = 0u8;
        loop {
            match self.fetch_handle_outcome::<P>(handle).await {
                Ok(outcome) => return Ok(outcome),
                Err(err) if err.is_retryable() && attempt < options.max_retries => {
                    let delay = options.retry_delay_ms(attempt);
                    attempt = attempt.saturating_add(1);
                    sleep_ms(delay).await;
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// Build a handler for `Link::prefetch` or another source of user intent.
    /// The destination supplies typed arguments. Cancelling the handler releases
    /// its subscription, and the next reader sees any completed result.
    pub fn prefetch_on_intent<P, R>(
        self,
        arguments: impl Fn(R) -> P::Args + 'static,
    ) -> impl AsyncFn(R) + 'static
    where
        P: Procedure<Effect = Query> + 'static,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
        R: 'static,
    {
        async move |route| {
            let _ = self.prefetch::<P>(&arguments(route)).await;
        }
    }

    /// Returns `true` when `(P, args)` is absent from the cache or its cached entry is stale
    /// (and neither fetching nor streaming), without inserting a slot, mutating slot options,
    /// running GC eviction, or firing tag-interest callbacks.
    pub fn needs_prefetch<P>(&self, args: &P::Args) -> bool
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args>,
    {
        let Ok(encoded_args) = encode_args::<P, C>(&self.inner.codec, args) else {
            return false;
        };
        let key_hash = crate::engine::query_key_hash(P::ID, &encoded_args);
        let now_ms = self.inner.clock.now_ms();
        let grace = self.inner.config.hydration_grace_ms;
        self.inner.state.with(|s| {
            let Some(slot) = s.lookup_slot(P::ID, key_hash, &encoded_args) else {
                return true;
            };
            let meta = s.metas[slot.index()];
            !meta.is_fetching()
                && !meta.is_stream_pending()
                && meta.is_stale(now_ms, s.wildcard_epoch, grace)
        })
    }

    /// Prefetches query `(P, args)` into the cache (usable in SSR loaders or hover prefetchers)
    /// without needing an active UI subscriber.
    pub async fn prefetch<P>(
        &self,
        args: &P::Args,
    ) -> Result<Shared<P::Output>, Shared<RpcError<P::Error>>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        let handle = self
            .subscribe::<P>(args, self.inner.config.default_options)
            .map_err(|e| Shared::new(RpcError::Codec(e)))?;
        let mut sub_guard = SubCancelGuard {
            client: self,
            handle: Some(handle),
        };
        let res = self.fetch_handle::<P>(handle).await;
        if let Some(h) = sub_guard.handle.take() {
            self.unsubscribe(h);
        }
        match res {
            Ok(Some(val)) => Ok(val),
            Ok(None) => Err(Shared::new(RpcError::Transport(
                nativeview_rpc::TransportError::new("prefetched query completed without data"),
            ))),
            Err(err) => Err(err),
        }
    }

    /// Executes action `P`, applying server `Nv-Invalidate` + static `P::invalidates(args)` on
    /// success and invalidating static tags on ambiguous transport errors.
    pub async fn execute_action<P>(
        &self,
        args: &P::Args,
    ) -> Result<(CallReply<P::Output>, Vec<QueryHandle>), RpcError<P::Error>>
    where
        P: Procedure<Effect = Action>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        self.execute_action_optimistic::<P, _>(args, |_| {}).await
    }

    /// Executes action `P` with an optimistic patch builder `optimistic` applied immediately
    /// before sending the RPC request.
    pub async fn execute_action_optimistic<P, Opt>(
        &self,
        args: &P::Args,
        optimistic: Opt,
    ) -> Result<(CallReply<P::Output>, Vec<QueryHandle>), RpcError<P::Error>>
    where
        P: Procedure<Effect = Action>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
        Opt: FnOnce(&mut OptimisticTx<'_, C>),
    {
        let opt_handle = self.apply_optimistic(optimistic);
        self.execute_action_with_handle::<P>(args, opt_handle).await
    }

    /// Executes action `P` for an already-applied [`OptimisticHandle`], atomically settling
    /// invalidations and optimistic layers in one lock acquisition on `Ok`, or rolling back on
    /// `Err` / future drop.
    pub async fn execute_action_with_handle<P>(
        &self,
        args: &P::Args,
        opt_handle: OptimisticHandle,
    ) -> Result<(CallReply<P::Output>, Vec<QueryHandle>), RpcError<P::Error>>
    where
        P: Procedure<Effect = Action>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        let start_clear_epoch = self.clear_epoch();
        let mut static_tags_init = TagSink::new();
        P::invalidates(args, &mut static_tags_init);
        let mut cancel_guard = OptimisticCancelGuard {
            client: self,
            handle: (opt_handle.touched_count() > 0).then_some(opt_handle),
            static_tags_on_cancel: Some(static_tags_init),
        };
        let res = call_with_codec::<P, C>(&self.inner.transport, &self.inner.codec, args).await;
        let opt_handle = cancel_guard.handle.take().unwrap_or(OptimisticHandle {
            mutation_id: MutationId(0),
            touched: Vec::new(),
        });
        let static_tags = cancel_guard
            .static_tags_on_cancel
            .take()
            .unwrap_or_default();

        match res {
            Ok(reply) => {
                let inv_all = reply.invalidate_all || static_tags.is_overflow_all();
                let mut all_tags = if inv_all {
                    Vec::new()
                } else {
                    let mut v =
                        Vec::with_capacity(reply.invalidated_tags.len() + static_tags.len());
                    v.extend_from_slice(&reply.invalidated_tags);
                    for &t in static_tags.as_slice() {
                        if !v.contains(&t) {
                            v.push(t);
                        }
                    }
                    v
                };
                let to_refetch = self.settle_action_atomically(&opt_handle, &all_tags, inv_all);
                all_tags.clear();
                Ok((reply, to_refetch))
            }
            Err(err @ RpcError::Transport(_)) => {
                if opt_handle.touched_count() > 0 {
                    self.rollback_optimistic(&opt_handle);
                }
                if static_tags.is_overflow_all() {
                    let _ = self.invalidate_all();
                } else if !static_tags.is_empty() {
                    let _ = self.invalidate_tags(static_tags.as_slice());
                }
                Err(err)
            }
            Err(err) => {
                let is_unauth = matches!(
                    &err,
                    RpcError::Protocol {
                        status: RpcStatus::Unauthenticated,
                        ..
                    }
                );
                if opt_handle.touched_count() > 0 {
                    self.rollback_optimistic(&opt_handle);
                }
                if is_unauth {
                    let _ = self.notify_unauthorized(
                        UnauthorizedSource::Action(P::ID),
                        start_clear_epoch,
                    );
                }
                Err(err)
            }
        }
    }

}
