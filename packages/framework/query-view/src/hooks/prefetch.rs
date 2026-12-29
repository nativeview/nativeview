//! Cancel-safe, deduplicated route and procedure prefetch hooks backed by [`QueryBridge`] and
//! [`ErasedQueryClient`].

use core::future::Future;
use core::marker::PhantomData;
use core::pin::Pin;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{StoredValue, Task};
use nativeview_rpc::{CborCodec, Procedure, Query, RpcCodec};

use crate::bridge::{ErasedQueryClient, QueryBridge};

type BoxPrefetchFut = Pin<Box<dyn Future<Output = ()> + 'static>>;
type RouteLoader<R> = Rc<dyn Fn(ErasedQueryClient, R) -> BoxPrefetchFut>;
type InFlightList<R> = Rc<RefCell<Vec<InFlightEntry<R>>>>;
type ReservedPrefetch<R> = (QueryBridge, RouteLoader<R>, InFlightList<R>, u64);

struct InFlightEntry<R> {
    route: R,
    seq: u64,
    task: Option<Task>,
}

fn retain_live_entries<R>(list: &mut Vec<InFlightEntry<R>>) {
    list.retain(|entry| entry.task.is_none_or(|t| t.is_alive()));
}

struct RoutePrefetchState<R> {
    bridge: QueryBridge,
    loader: RouteLoader<R>,
    in_flight: InFlightList<R>,
    next_seq: Cell<u64>,
}

struct InFlightGuard<R: 'static> {
    in_flight: InFlightList<R>,
    seq: u64,
}

impl<R: 'static> Drop for InFlightGuard<R> {
    fn drop(&mut self) {
        if let Ok(mut list) = self.in_flight.try_borrow_mut() {
            list.retain(|entry| entry.seq != self.seq);
        }
    }
}

/// `Copy` handle returned by [`use_route_prefetch`] that deduplicates in-flight prefetches per
/// route and runs them inside [`crate::QueryClientProvider`]'s scope so leaf link unmounts never
/// abort a warming fetch, while releasing caller-owned state with zero `provider_scope` leakage.
pub struct RoutePrefetch<R: 'static> {
    state: StoredValue<Rc<RoutePrefetchState<R>>>,
}

impl<R: 'static> Clone for RoutePrefetch<R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: 'static> Copy for RoutePrefetch<R> {}

impl<R: Clone + PartialEq + 'static> RoutePrefetch<R> {
    fn reserve_in_flight(&self, route: &R) -> Option<ReservedPrefetch<R>> {
        self.state
            .try_with(|st| {
                let mut list = st.in_flight.borrow_mut();
                retain_live_entries(&mut list);
                if list.iter().any(|entry| &entry.route == route) {
                    return None;
                }
                let seq = st.next_seq.get().wrapping_add(1).max(1);
                st.next_seq.set(seq);
                list.push(InFlightEntry {
                    route: route.clone(),
                    seq,
                    task: None,
                });
                Some((
                    st.bridge.clone(),
                    Rc::clone(&st.loader),
                    Rc::clone(&st.in_flight),
                    seq,
                ))
            })
            .ok()
            .flatten()
    }

    /// Triggers a deduplicated background prefetch for `route` inside the enclosing
    /// [`crate::QueryClientProvider`]'s scope. Returns `true` if a new prefetch task was spawned,
    /// or `false` if an identical route prefetch is already in flight or the caller/provider disposed.
    pub fn trigger(&self, route: R) -> bool {
        let Some((bridge, loader, in_flight, seq)) = self.reserve_in_flight(&route) else {
            return false;
        };
        let client = bridge.client().clone();
        let fut = loader(client, route);
        let guard_list = Rc::clone(&in_flight);
        let Some(task) = bridge.spawn_in_provider(async move {
            let _guard = InFlightGuard {
                in_flight: guard_list,
                seq,
            };
            fut.await;
        }) else {
            in_flight.borrow_mut().retain(|e| e.seq != seq);
            return false;
        };
        if let Ok(mut list) = in_flight.try_borrow_mut()
            && let Some(entry) = list.iter_mut().find(|e| e.seq == seq)
        {
            if task.is_alive() {
                entry.task = Some(task);
            } else {
                list.retain(|e| e.seq != seq);
            }
        }
        true
    }

    /// Awaits the configured prefetch loader for `route` directly (compatible with
    /// `Link::prefetch(async move |r| prefetch.run(r).await)`), deduplicating against both
    /// concurrent [`Self::run`] calls and live in-flight tasks spawned via [`Self::trigger`].
    pub async fn run(&self, route: R) {
        let Some((bridge, loader, in_flight, seq)) = self.reserve_in_flight(&route) else {
            return;
        };
        let _guard = InFlightGuard { in_flight, seq };
        loader(bridge.client().clone(), route).await;
    }

    /// Returns the number of currently active in-flight route prefetch tasks.
    pub fn in_flight_count(&self) -> usize {
        self.state
            .try_with(|st| {
                let mut list = st.in_flight.borrow_mut();
                retain_live_entries(&mut list);
                list.len()
            })
            .unwrap_or(0)
    }

    /// Cancels all active in-flight route prefetch tasks tracked by this handle.
    pub fn cancel_all(&self) {
        let tasks: Vec<Task> = self
            .state
            .try_with(|st| {
                st.in_flight
                    .borrow_mut()
                    .drain(..)
                    .filter_map(|e| e.task)
                    .collect()
            })
            .unwrap_or_default();
        for task in tasks {
            task.cancel();
        }
    }
}

/// Creates a deduplicated, cancel-safe [`RoutePrefetch<R>`] bound to the ambient
/// [`ErasedQueryClient`] from [`crate::QueryClientProvider`].
///
/// The handle's reactive slot lives in the caller's scope (zero `provider_scope` accumulation when
/// mounted inside leaf `<Link>` views), while spawned tasks run in `provider_scope` so navigating
/// away from a clicked link lets warming fetches finish and provider unmount cancels them all.
pub fn use_route_prefetch<R, F, Fut>(loader: F) -> RoutePrefetch<R>
where
    R: Clone + PartialEq + 'static,
    F: Fn(ErasedQueryClient, R) -> Fut + 'static,
    Fut: Future<Output = ()> + 'static,
{
    let bridge = QueryBridge::current();
    let state = StoredValue::new(Rc::new(RoutePrefetchState {
        bridge,
        loader: Rc::new(move |client, route| Box::pin(loader(client, route))),
        in_flight: Rc::new(RefCell::new(Vec::new())),
        next_seq: Cell::new(0),
    }));
    RoutePrefetch { state }
}

/// `Copy` handle returned by [`use_query_prefetch`] for warming a single query procedure `P`
/// inside [`crate::QueryClientProvider`]'s scope (zero per-call `provider_scope` allocations).
pub struct QueryPrefetch<P: Procedure<Effect = Query> + 'static> {
    bridge: StoredValue<Option<QueryBridge>>,
    _marker: PhantomData<fn() -> P>,
}

impl<P: Procedure<Effect = Query> + 'static> Clone for QueryPrefetch<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Procedure<Effect = Query> + 'static> Copy for QueryPrefetch<P> {}

impl<P> QueryPrefetch<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Spawns a provider-scoped background prefetch for `(P, args)` if the cached entry is
    /// missing or stale (zero network calls and zero slot side effects when fresh data is cached).
    pub fn trigger(&self, args: P::Args) -> bool {
        let Ok(Some(bridge)) = self.bridge.try_with(Clone::clone) else {
            return false;
        };
        let client = bridge.client().clone();
        if !client.needs_prefetch::<P>(&args) {
            return false;
        }
        bridge
            .spawn_in_provider(async move {
                let _ = client.prefetch::<P>(&args).await;
            })
            .is_some()
    }

    /// Awaits `ErasedQueryClient::prefetch::<P>(&args)` when the cached entry is missing or stale
    /// (zero network calls and zero slot side effects when fresh data is already cached).
    pub async fn run(&self, args: P::Args) {
        let Ok(Some(bridge)) = self.bridge.try_with(Clone::clone) else {
            return;
        };
        let client = bridge.client().clone();
        if !client.needs_prefetch::<P>(&args) {
            return;
        }
        let _ = client.prefetch::<P>(&args).await;
    }
}

/// Returns a `Copy` [`QueryPrefetch<P>`] handle bound to the ambient [`ErasedQueryClient`] for
/// warming query procedure `P` on pointer-down, hover, or focus intent.
pub fn use_query_prefetch<P>() -> QueryPrefetch<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    QueryPrefetch {
        bridge: QueryBridge::current().stored_value(),
        _marker: PhantomData,
    }
}
