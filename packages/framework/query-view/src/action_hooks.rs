//! `Copy` reactive mutation hook ([`use_action`] / [`UseAction`]) with rebaseable optimistic
//! updates and provider-scoped fire-and-forget execution.

use core::future::Future;
use core::marker::PhantomData;

use nativeview_query::{OptimisticDropGuard, OptimisticTx, Shared};
use nativeview_reactive::{LocalSignal, StoredValue};
use nativeview_rpc::{Action, CallReply, CborCodec, Procedure, RpcCodec, RpcError};

use crate::bridge::{consume_bridge, ErasedQueryClient, QueryBridge};

struct ActionUiState<O, E> {
    pending_count: u32,
    latest_seq: u64,
    data: Option<Shared<O>>,
    error: Option<Shared<RpcError<E>>>,
}

impl<O, E> Default for ActionUiState<O, E> {
    fn default() -> Self {
        Self {
            pending_count: 0,
            latest_seq: 0,
            data: None,
            error: None,
        }
    }
}

pub(crate) struct PendingGuard<O: 'static, E: 'static> {
    sig: Option<LocalSignal<ActionUiState<O, E>>>,
    pub(crate) req_seq: u64,
}

impl<O: 'static, E: 'static> Drop for PendingGuard<O, E> {
    fn drop(&mut self) {
        if let Some(sig) = self.sig.take() {
            let _ = sig.try_write(|w| {
                w.pending_count = w.pending_count.saturating_sub(1);
            });
        }
    }
}

/// `Copy` reactive mutation handle returned by [`use_action`].
pub struct UseAction<P: Procedure<Effect = Action> + 'static> {
    bridge: StoredValue<QueryBridge>,
    ui: LocalSignal<ActionUiState<P::Output, P::Error>>,
    _marker: PhantomData<fn() -> P>,
}

impl<P: Procedure<Effect = Action> + 'static> Clone for UseAction<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Procedure<Effect = Action> + 'static> Copy for UseAction<P> {}

impl<P> UseAction<P>
where
    P: Procedure<Effect = Action> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Returns `true` while one or more invocations of this action are in flight.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.ui.with(|st| st.pending_count > 0)
    }

    /// Returns the most recent successful output of this action, if any.
    #[inline]
    pub fn data(&self) -> Option<Shared<P::Output>> {
        self.ui.with(|st| st.data.as_ref().map(Shared::clone))
    }

    /// Returns the most recent RPC or transport error from this action, if any.
    #[inline]
    pub fn error(&self) -> Option<Shared<RpcError<P::Error>>> {
        self.ui.with(|st| st.error.as_ref().map(Shared::clone))
    }

    /// Clears recorded `data` and `error` and invalidates in-flight settlements from prior calls.
    pub fn reset(&self) {
        let _ = self.ui.try_write(|w| {
            w.latest_seq = w.latest_seq.wrapping_add(1);
            w.data = None;
            w.error = None;
        });
    }

    #[inline]
    pub(crate) fn is_latest_seq(&self, req_seq: u64) -> bool {
        self.ui
            .try_with(|st| st.latest_seq == req_seq)
            .unwrap_or(false)
    }

    /// Awaits action `P` directly (useful inside async handlers and [`crate::ActionForm`]).
    pub async fn call(
        &self,
        args: P::Args,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
    {
        self.call_optimistic(args, |_| {}).await
    }

    /// Applies `optimistic` patches synchronously BEFORE awaiting the network call, then settles
    /// atomically on `Ok` or rolls back on `Err` (and automatically on future drop).
    pub async fn call_optimistic<Opt>(
        &self,
        args: P::Args,
        optimistic: Opt,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        let (client, pending_guard) = self.begin_pending_guard();
        let req_seq = pending_guard.req_seq;
        let ui = self.ui;

        match client
            .execute_action_optimistic::<P, _>(&args, optimistic)
            .await
        {
            Ok((reply, _refetch)) => {
                let _ = ui.try_write(|w| {
                    if w.latest_seq == req_seq {
                        w.data = Some(Shared::new(reply.value.clone()));
                        w.error = None;
                    }
                });
                Ok(reply)
            }
            Err(err) => {
                let shared = Shared::new(err);
                let _ = ui.try_write(|w| {
                    if w.latest_seq == req_seq {
                        w.error = Some(Shared::clone(&shared));
                    }
                });
                Err(shared)
            }
        }
    }

    /// Synchronously resolves the provider-owned [`ErasedQueryClient`], increments `pending_count`
    /// and `latest_seq`, and returns an RAII guard BEFORE spawning so same-frame unmount never
    /// panics, double submits in [`crate::ActionForm`] are blocked immediately, and stale
    /// out-of-order responses or post-`reset()` settlements never clobber newer UI state.
    pub(crate) fn begin_pending_guard(
        &self,
    ) -> (ErasedQueryClient, PendingGuard<P::Output, P::Error>) {
        let client = self.bridge.with(|b| b.client().clone());
        let ui = self.ui;
        let mut req_seq = 0u64;
        let _ = ui.try_write(|w| {
            w.pending_count = w.pending_count.saturating_add(1);
            w.latest_seq = w.latest_seq.wrapping_add(1);
            req_seq = w.latest_seq;
            w.error = None;
        });
        (
            client,
            PendingGuard {
                sig: Some(ui),
                req_seq,
            },
        )
    }

    pub(crate) async fn call_with_pending_guard(
        &self,
        client: ErasedQueryClient,
        args: P::Args,
        pending_guard: PendingGuard<P::Output, P::Error>,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
    {
        self.call_opt_with_pending_guard(client, args, pending_guard, None)
            .await
    }

    pub(crate) async fn call_opt_with_pending_guard(
        &self,
        client: ErasedQueryClient,
        args: P::Args,
        pending_guard: PendingGuard<P::Output, P::Error>,
        mut opt_guard: Option<OptimisticDropGuard>,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
    {
        let req_seq = pending_guard.req_seq;
        let _pending_guard = pending_guard;
        let ui = self.ui;
        let res = if let Some(guard) = opt_guard.as_mut()
            && let Some(opt_handle) = guard.handle.take()
        {
            client.execute_action_with_handle::<P>(&args, opt_handle).await
        } else {
            client.execute_action::<P>(&args).await
        };
        match res {
            Ok((reply, _refetch)) => {
                let _ = ui.try_write(|w| {
                    if w.latest_seq == req_seq {
                        w.data = Some(Shared::new(reply.value.clone()));
                        w.error = None;
                    }
                });
                Ok(reply)
            }
            Err(err) => {
                let shared = Shared::new(err);
                let _ = ui.try_write(|w| {
                    if w.latest_seq == req_seq {
                        w.error = Some(Shared::clone(&shared));
                    }
                });
                Err(shared)
            }
        }
    }

    pub(crate) fn spawn_in_provider(&self, fut: impl Future<Output = ()> + 'static) {
        let bridge = self.bridge.with(Clone::clone);
        let _ = bridge.spawn_in_provider(fut);
    }

    /// Fire-and-forget action trigger spawning inside [`crate::QueryClientProvider`]'s scope so
    /// unmounting the triggering row/modal never cancels the in-flight mutation.
    pub fn run(&self, args: P::Args)
    where
        P::Output: Clone,
    {
        let this = *self;
        let (client, pending_guard) = self.begin_pending_guard();
        self.spawn_in_provider(async move {
            let _ = this
                .call_with_pending_guard(client, args, pending_guard)
                .await;
        });
    }

    /// Fire-and-forget optimistic action trigger: applies optimistic patches synchronously on
    /// the current frame BEFORE spawning inside [`crate::QueryClientProvider`]'s scope.
    pub fn run_optimistic<Opt>(&self, args: P::Args, optimistic: Opt)
    where
        P::Output: Clone,
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        let bridge = self.bridge.with(Clone::clone);
        let (client, pending_guard) = self.begin_pending_guard();
        let req_seq = pending_guard.req_seq;
        let opt_handle = client.apply_optimistic(optimistic);
        if opt_handle.touched_count() > 0 {
            let _ = bridge.flush_dirty_slots();
        }
        let mut opt_guard = OptimisticDropGuard {
            client: client.clone(),
            handle: Some(opt_handle),
        };
        let ui = self.ui;
        let _ = bridge.spawn_in_provider(async move {
            let _pending_guard = pending_guard;
            let Some(handle) = opt_guard.handle.take() else {
                return;
            };
            match client.execute_action_with_handle::<P>(&args, handle).await {
                Ok((reply, _refetch)) => {
                    let _ = ui.try_write(|w| {
                        if w.latest_seq == req_seq {
                            w.data = Some(Shared::new(reply.value));
                            w.error = None;
                        }
                    });
                }
                Err(err) => {
                    let _ = ui.try_write(|w| {
                        if w.latest_seq == req_seq {
                            w.error = Some(Shared::new(err));
                        }
                    });
                }
            }
        });
    }
}

/// Creates a `Copy` reactive handle for invoking RPC [`Action`] procedure `P`.
pub fn use_action<P>() -> UseAction<P>
where
    P: Procedure<Effect = Action> + 'static,
{
    let bridge = StoredValue::new(consume_bridge());
    let ui = LocalSignal::new(ActionUiState::default());
    UseAction {
        bridge,
        ui,
        _marker: PhantomData,
    }
}
