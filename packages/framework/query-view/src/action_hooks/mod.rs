//! `Copy` reactive mutation hooks ([`use_action`] / [`UseAction`] and
//! [`use_optimistic_action`] / [`UseOptimisticAction`]) with `clear_epoch` session isolation,
//! per-key [`ActionKey`] pending/error tracking, rebaseable optimistic updates, and
//! provider-scoped fire-and-forget execution.

mod optimistic;
pub(crate) mod state;

use core::future::Future;
use core::marker::PhantomData;

use nativeview_query::{ActionKey, OptimisticDropGuard, OptimisticTx, Shared};
use nativeview_reactive::{LocalSignal, StoredValue};
use nativeview_rpc::{Action, CallReply, CborCodec, Procedure, RpcCodec, RpcError};

use crate::bridge::{consume_bridge, ErasedQueryClient, QueryBridge};

pub use self::optimistic::{use_optimistic_action, UseOptimisticAction};
pub(crate) use self::state::{EntityOptimisticDropGuard, PendingGuard};
use self::state::ActionUiState;

pub(crate) type ActionOnSettledFn<A, O> = fn(&A, &O, &nativeview_query::EntityStore);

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
    #[inline]
    fn track_clear_epoch(&self) -> u64 {
        self.bridge.with(|b| {
            b.clear_trigger().track();
            b.client().clear_epoch()
        })
    }

    /// Returns `true` while one or more invocations of this action are in flight.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.pending_count() > 0
    }

    /// Returns the number of currently in-flight invocations of this action in the current session
    /// (zero heap allocations).
    #[inline]
    pub fn pending_count(&self) -> u32 {
        let cur_clear = self.track_clear_epoch();
        self.ui
            .with(|st| if st.last_clear_epoch == cur_clear { st.pending_count } else { 0 })
    }

    /// Returns `true` while one or more invocations scoped to `key` are in flight (zero heap
    /// allocations).
    #[inline]
    pub fn is_pending_key(&self, key: impl Into<ActionKey>) -> bool {
        let key = key.into();
        let cur_clear = self.track_clear_epoch();
        self.ui.with(|st| {
            if st.last_clear_epoch != cur_clear {
                return false;
            }
            st.keys
                .iter()
                .find(|e| e.key == key)
                .is_some_and(|e| e.pending_count > 0)
        })
    }

    /// Returns the most recent successful output of this action in the current session, if any.
    #[inline]
    pub fn data(&self) -> Option<Shared<P::Output>> {
        let cur_clear = self.track_clear_epoch();
        self.ui.with(|st| {
            if st.last_clear_epoch != cur_clear {
                return None;
            }
            st.data.as_ref().map(Shared::clone)
        })
    }

    /// Returns the most recent RPC or transport error from this action in the current session, if
    /// any.
    #[inline]
    pub fn error(&self) -> Option<Shared<RpcError<P::Error>>> {
        let cur_clear = self.track_clear_epoch();
        self.ui.with(|st| {
            if st.last_clear_epoch != cur_clear {
                return None;
            }
            st.error.as_ref().map(Shared::clone)
        })
    }

    /// Returns the most recent error recorded for `key` in the current session, if any (zero heap
    /// allocations when idle or none).
    #[inline]
    pub fn error_for_key(&self, key: impl Into<ActionKey>) -> Option<Shared<RpcError<P::Error>>> {
        let key = key.into();
        let cur_clear = self.track_clear_epoch();
        self.ui.with(|st| {
            if st.last_clear_epoch != cur_clear {
                return None;
            }
            st.keys
                .iter()
                .find(|e| e.key == key)
                .and_then(|e| e.error.as_ref().map(Shared::clone))
        })
    }

    /// Clears the recorded error for `key` without affecting other keys or in-flight requests.
    pub fn clear_error_for_key(&self, key: impl Into<ActionKey>) {
        let key = key.into();
        let cur_clear = self.bridge.with(|b| b.client().clear_epoch());
        let _ = self.ui.try_write(|w| {
            w.sync_clear_epoch(cur_clear);
            w.clear_error_for_key(key);
        });
    }

    /// Clears recorded `data`, `error`, and per-key errors and invalidates in-flight settlements
    /// from prior calls.
    pub fn reset(&self) {
        let cur_clear = self.bridge.with(|b| b.client().clear_epoch());
        let _ = self.ui.try_write(|w| {
            w.sync_clear_epoch(cur_clear);
            w.latest_seq = w.latest_seq.wrapping_add(1);
            w.data = None;
            w.error = None;
            for entry in &mut w.keys {
                entry.latest_seq = entry.latest_seq.wrapping_add(1);
                entry.error = None;
            }
            w.keys.retain(|e| e.pending_count > 0);
        });
    }

    #[inline]
    pub(crate) fn is_latest_seq_in_epoch(&self, req_seq: u64, start_clear_epoch: u64) -> bool {
        let cur_clear = self.bridge.with(|b| b.client().clear_epoch());
        if cur_clear != start_clear_epoch {
            return false;
        }
        self.ui
            .try_with(|st| st.last_clear_epoch == start_clear_epoch && st.latest_seq == req_seq)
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
        self.call_optimistic_inner(None, args, |_| {}).await
    }

    /// Awaits action `P` scoped to concurrency/error key `key`.
    pub async fn call_keyed(
        &self,
        key: impl Into<ActionKey>,
        args: P::Args,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
    {
        self.call_optimistic_inner(Some(key.into()), args, |_| {})
            .await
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
        self.call_optimistic_inner(None, args, optimistic).await
    }

    /// Scoped variant of [`Self::call_optimistic`] tracking pending and error state under `key`.
    pub async fn call_optimistic_keyed<Opt>(
        &self,
        key: impl Into<ActionKey>,
        args: P::Args,
        optimistic: Opt,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        self.call_optimistic_inner(Some(key.into()), args, optimistic)
            .await
    }

    async fn call_optimistic_inner<Opt>(
        &self,
        key: Option<ActionKey>,
        args: P::Args,
        optimistic: Opt,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        let bridge = self.bridge.with(Clone::clone);
        let (client, pending_guard) = self.begin_pending_guard_for(key);
        let req_seq = pending_guard.req_seq;
        let start_clear_epoch = pending_guard.start_clear_epoch;
        let opt_handle = client.apply_optimistic(optimistic);
        if opt_handle.touched_count() > 0 {
            let _ = bridge.flush_dirty_slots();
        }
        let ui = self.ui;

        match client.execute_action_with_handle::<P>(&args, opt_handle).await {
            Ok((reply, _refetch)) => {
                if client.clear_epoch() == start_clear_epoch {
                    let _ = ui.try_write(|w| {
                        w.record_ok(
                            start_clear_epoch,
                            req_seq,
                            key,
                            Shared::new(reply.value.clone()),
                        );
                    });
                }
                Ok(reply)
            }
            Err(err) => {
                let shared = Shared::new(err);
                if client.clear_epoch() == start_clear_epoch {
                    let _ = ui.try_write(|w| {
                        w.record_err(start_clear_epoch, req_seq, key, Shared::clone(&shared));
                    });
                }
                Err(shared)
            }
        }
    }

    /// Synchronously resolves the provider-owned [`ErasedQueryClient`], synchronizes `clear_epoch`,
    /// increments `pending_count` and `latest_seq`, and returns an RAII guard BEFORE spawning.
    pub(crate) fn begin_pending_guard_for(
        &self,
        key: Option<ActionKey>,
    ) -> (ErasedQueryClient, PendingGuard<P::Output, P::Error>) {
        let client = self.bridge.with(|b| b.client().clone());
        let start_clear_epoch = client.clear_epoch();
        let ui = self.ui;
        let mut req_seq = 0u64;
        let _ = ui.try_write(|w| {
            w.sync_clear_epoch(start_clear_epoch);
            w.pending_count = w.pending_count.saturating_add(1);
            w.latest_seq = w.latest_seq.wrapping_add(1);
            req_seq = w.latest_seq;
            w.error = None;
            if let Some(k) = key {
                w.begin_key(k, req_seq);
            }
        });
        (
            client.clone(),
            PendingGuard {
                client,
                sig: Some(ui),
                req_seq,
                start_clear_epoch,
                key,
            },
        )
    }

    pub(crate) fn bridge(&self) -> QueryBridge {
        self.bridge.with(Clone::clone)
    }

    pub(crate) async fn call_opt_with_pending_guard(
        &self,
        client: ErasedQueryClient,
        args: P::Args,
        pending_guard: PendingGuard<P::Output, P::Error>,
        mut opt_guard: Option<OptimisticDropGuard>,
        mut entity_guard: Option<EntityOptimisticDropGuard>,
        on_settled: Option<ActionOnSettledFn<P::Args, P::Output>>,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
    {
        let req_seq = pending_guard.req_seq;
        let start_clear_epoch = pending_guard.start_clear_epoch;
        let key = pending_guard.key;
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
                if let Some(mut eg) = entity_guard.take() {
                    let h = eg.handle.take();
                    if eg.entities.clear_epoch() == eg.start_clear_epoch {
                        if let Some(settled_fn) = on_settled {
                            settled_fn(&args, &reply.value, &eg.entities);
                        }
                        if let Some(h) = h {
                            eg.entities.settle_optimistic(&h);
                        }
                    }
                } else if let Some(settled_fn) = on_settled {
                    let entities = self.bridge.with(|b| b.entity_store().clone());
                    if client.clear_epoch() == start_clear_epoch {
                        settled_fn(&args, &reply.value, &entities);
                    }
                }
                if client.clear_epoch() == start_clear_epoch {
                    let _ = ui.try_write(|w| {
                        w.record_ok(
                            start_clear_epoch,
                            req_seq,
                            key,
                            Shared::new(reply.value.clone()),
                        );
                    });
                }
                Ok(reply)
            }
            Err(err) => {
                drop(entity_guard);
                let shared = Shared::new(err);
                if client.clear_epoch() == start_clear_epoch {
                    let _ = ui.try_write(|w| {
                        w.record_err(start_clear_epoch, req_seq, key, Shared::clone(&shared));
                    });
                }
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
        self.run_optimistic_inner(None, args, |_| {});
    }

    /// Scoped fire-and-forget action trigger tracking pending and error state under `key`.
    pub fn run_keyed(&self, key: impl Into<ActionKey>, args: P::Args)
    where
        P::Output: Clone,
    {
        self.run_optimistic_inner(Some(key.into()), args, |_| {});
    }

    /// Fire-and-forget optimistic action trigger: applies optimistic patches synchronously on
    /// the current frame BEFORE spawning inside [`crate::QueryClientProvider`]'s scope.
    pub fn run_optimistic<Opt>(&self, args: P::Args, optimistic: Opt)
    where
        P::Output: Clone,
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        self.run_optimistic_inner(None, args, optimistic);
    }

    /// Scoped variant of [`Self::run_optimistic`] tracking pending and error state under `key`.
    pub fn run_optimistic_keyed<Opt>(&self, key: impl Into<ActionKey>, args: P::Args, optimistic: Opt)
    where
        P::Output: Clone,
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        self.run_optimistic_inner(Some(key.into()), args, optimistic);
    }

    fn run_optimistic_inner<Opt>(&self, key: Option<ActionKey>, args: P::Args, optimistic: Opt)
    where
        Opt: FnOnce(&mut OptimisticTx<'_, CborCodec>),
    {
        let bridge = self.bridge.with(Clone::clone);
        let (client, pending_guard) = self.begin_pending_guard_for(key);
        let req_seq = pending_guard.req_seq;
        let start_clear_epoch = pending_guard.start_clear_epoch;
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
                    if client.clear_epoch() == start_clear_epoch {
                        let _ = ui.try_write(|w| {
                            w.record_ok(start_clear_epoch, req_seq, key, Shared::new(reply.value));
                        });
                    }
                }
                Err(err) => {
                    if client.clear_epoch() == start_clear_epoch {
                        let _ = ui.try_write(|w| {
                            w.record_err(start_clear_epoch, req_seq, key, Shared::new(err));
                        });
                    }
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
    let bridge_val = consume_bridge();
    let initial_clear_epoch = bridge_val.client().clear_epoch();
    let bridge = StoredValue::new(bridge_val);
    let ui = LocalSignal::new(ActionUiState::new(initial_clear_epoch));
    UseAction {
        bridge,
        ui,
        _marker: PhantomData,
    }
}
