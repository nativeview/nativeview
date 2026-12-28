//! Default-optimistic [`OptimisticAction`] integration (`UseAction::run_default`,
//! `UseAction::call_default`, [`UseOptimisticAction`], and [`use_optimistic_action`]).

use nativeview_query::{ActionKey, OptimisticAction, OptimisticDropGuard, Shared};
use nativeview_rpc::{CallReply, CborCodec, RpcCodec, RpcError};

use super::state::EntityOptimisticDropGuard;
use super::{use_action, UseAction};

impl<P> UseAction<P>
where
    P: OptimisticAction<CborCodec> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Fire-and-forget optimistic trigger driven by `P: OptimisticAction`: computes
    /// `P::action_key(&args)`, applies `P::apply_entity_optimistic` FIRST and then
    /// `P::apply_optimistic` synchronously on the current frame (matching
    /// [`nativeview_query::QueryClient::execute_optimistic_action_with_entities`]), flushes dirty
    /// UI slots immediately, guards BOTH stores with symmetrical rollback against error or
    /// cancellation/unmount, and invokes `P::on_settled` BEFORE retiring entity overlays on
    /// success (zero flicker).
    pub fn run_default(&self, args: P::Args) {
        let key = P::action_key(&args);
        let bridge = self.bridge.with(Clone::clone);
        let (client, mut pending_guard) = self.begin_pending_guard_for(Some(key));

        let entities = bridge.entity_store().clone();
        let start_entity_epoch = entities.clear_epoch();

        let entity_opt = entities.apply_optimistic(|tx| P::apply_entity_optimistic(&args, tx));
        let entity_touched = entity_opt.touched_count() > 0;
        let mut entity_guard = EntityOptimisticDropGuard {
            entities: entities.clone(),
            start_clear_epoch: start_entity_epoch,
            handle: entity_touched.then_some(entity_opt),
        };
        let query_opt = client.apply_optimistic(|tx| P::apply_optimistic(&args, tx));
        let query_touched = query_opt.touched_count() > 0;
        let mut query_guard = OptimisticDropGuard {
            client: client.clone(),
            handle: Some(query_opt),
        };
        if entity_touched || query_touched {
            let _ = bridge.flush_dirty_slots();
        }

        let _ = bridge.spawn_in_provider(async move {
            let Some(query_handle) = query_guard.handle.take() else {
                return;
            };
            match client.execute_action_with_handle::<P>(&args, query_handle).await {
                Ok((reply, _refetch)) => {
                    let entity_handle = entity_guard.handle.take();
                    if entities.clear_epoch() == start_entity_epoch {
                        P::on_settled(&args, &reply.value, &entities);
                        if let Some(h) = entity_handle {
                            entities.settle_optimistic(&h);
                        }
                    }
                    pending_guard.finish_ok(Shared::new(reply.value));
                }
                Err(err) => {
                    drop(entity_guard);
                    pending_guard.finish_err(Shared::new(err));
                }
            }
        });
    }

    /// Awaits an [`OptimisticAction`] procedure, applying [`nativeview_query::EntityStore`]
    /// optimistic patches FIRST and query-cache patches SECOND synchronously before sending the
    /// RPC (matching [`nativeview_query::QueryClient::execute_optimistic_action_with_entities`]),
    /// guarding both with symmetrical rollback against error or future drop, and calling
    /// `P::on_settled` BEFORE retiring entity overlays on success.
    pub async fn call_default(
        &self,
        args: P::Args,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
    {
        let key = P::action_key(&args);
        let bridge = self.bridge.with(Clone::clone);
        let (client, mut pending_guard) = self.begin_pending_guard_for(Some(key));

        let entities = bridge.entity_store().clone();
        let start_entity_epoch = entities.clear_epoch();

        let entity_opt = entities.apply_optimistic(|tx| P::apply_entity_optimistic(&args, tx));
        let entity_touched = entity_opt.touched_count() > 0;
        let mut entity_guard = EntityOptimisticDropGuard {
            entities: entities.clone(),
            start_clear_epoch: start_entity_epoch,
            handle: entity_touched.then_some(entity_opt),
        };
        let query_opt = client.apply_optimistic(|tx| P::apply_optimistic(&args, tx));
        let query_touched = query_opt.touched_count() > 0;
        let mut query_guard = OptimisticDropGuard {
            client: client.clone(),
            handle: Some(query_opt),
        };
        if entity_touched || query_touched {
            let _ = bridge.flush_dirty_slots();
        }

        let query_opt = query_guard.handle.take().expect("query optimistic handle");
        match client.execute_action_with_handle::<P>(&args, query_opt).await {
            Ok((reply, _refetch)) => {
                let entity_handle = entity_guard.handle.take();
                if entities.clear_epoch() == start_entity_epoch {
                    P::on_settled(&args, &reply.value, &entities);
                    if let Some(h) = entity_handle {
                        entities.settle_optimistic(&h);
                    }
                }
                pending_guard.finish_ok(Shared::new(reply.value.clone()));
                Ok(reply)
            }
            Err(err) => {
                drop(entity_guard);
                let shared = Shared::new(err);
                pending_guard.finish_err(Shared::clone(&shared));
                Err(shared)
            }
        }
    }
}

/// `Copy` ergonomic handle returned by [`use_optimistic_action`] where `.run(args)` and
/// `.call(args)` automatically apply `P: OptimisticAction`'s declared query + entity patches,
/// concurrency [`ActionKey`], zero-flicker `on_settled`, and rollback guarantees.
pub struct UseOptimisticAction<P: OptimisticAction<CborCodec> + 'static>(UseAction<P>);

impl<P: OptimisticAction<CborCodec> + 'static> Clone for UseOptimisticAction<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: OptimisticAction<CborCodec> + 'static> Copy for UseOptimisticAction<P> {}

impl<P> UseOptimisticAction<P>
where
    P: OptimisticAction<CborCodec> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Triggers `P` optimistically in provider scope using `P`'s [`OptimisticAction`] impl.
    #[inline]
    pub fn run(&self, args: P::Args) {
        self.0.run_default(args);
    }

    /// Awaits `P` optimistically using `P`'s [`OptimisticAction`] impl.
    #[inline]
    pub async fn call(
        &self,
        args: P::Args,
    ) -> Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>
    where
        P::Output: Clone,
    {
        self.0.call_default(args).await
    }

    /// Returns `true` while one or more invocations of this action are in flight.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.0.is_pending()
    }

    /// Returns the count of currently in-flight invocations of this action.
    #[inline]
    pub fn pending_count(&self) -> u32 {
        self.0.pending_count()
    }

    /// Returns `true` while one or more invocations targeting `key` are in flight (0 allocs).
    #[inline]
    pub fn is_pending_key(&self, key: impl Into<ActionKey>) -> bool {
        self.0.is_pending_key(key)
    }

    /// Returns the most recent successful output of this action, if any.
    #[inline]
    pub fn data(&self) -> Option<Shared<P::Output>> {
        self.0.data()
    }

    /// Returns the most recent RPC or transport error from this action, if any.
    #[inline]
    pub fn error(&self) -> Option<Shared<RpcError<P::Error>>> {
        self.0.error()
    }

    /// Returns the most recent error recorded for `key`, if any (0 allocs when none).
    #[inline]
    pub fn error_for_key(&self, key: impl Into<ActionKey>) -> Option<Shared<RpcError<P::Error>>> {
        self.0.error_for_key(key)
    }

    /// Clears the stored error for `key` without disturbing other keys or in-flight calls.
    #[inline]
    pub fn clear_error_for_key(&self, key: impl Into<ActionKey>) {
        self.0.clear_error_for_key(key);
    }

    /// Clears recorded `data`, `error`, and per-key errors, ignoring late in-flight settlements.
    #[inline]
    pub fn reset(&self) {
        self.0.reset();
    }

    /// Returns the underlying [`UseAction<P>`] handle.
    #[inline]
    pub fn as_action(&self) -> UseAction<P> {
        self.0
    }
}

/// Creates a `Copy` optimistic-by-default action handle for any `P: OptimisticAction`.
#[inline]
pub fn use_optimistic_action<P>() -> UseOptimisticAction<P>
where
    P: OptimisticAction<CborCodec> + 'static,
{
    UseOptimisticAction(use_action::<P>())
}
