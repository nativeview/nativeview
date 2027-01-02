//! Ergonomic `Copy` `nativeview-reactive` query hooks (`use_query`, `use_query_with`,
//! `use_query_option`, `use_dependent_query`, `use_query_enabled`, `use_query_client`,
//! `UseQuery::suspend`, `UseQuery::suspend_result`) with dependent queries (`enabled` /
//! `Option<Args>`), `QueryClient::clear` synchronization, and RAII `SuspendGuard`s.

mod poll;
mod prefetch;
mod state;

pub use self::prefetch::{use_query_prefetch, use_route_prefetch, QueryPrefetch, RoutePrefetch};

use core::marker::PhantomData;

use nativeview_query::{QueryMode, QueryOptions, QuerySnapshot, Shared};
use nativeview_reactive::{
    create_effect, current_scope_id, on_cleanup_in_scope, throw_error, try_use_context, untrack,
    ScopeId, StoredValue, SuspenseContext, UiError,
};
use nativeview_rpc::{CborCodec, Procedure, Query, RpcCodec, RpcError};
use nativeview_view::{BranchUpdate, IntoOptProp, IntoProp, MatchSwitch, View};

use self::state::{
    create_query_hook_state, create_query_hook_state_detached, empty_snapshot,
    install_client_driver_if_needed, rebind_option_ref_inner, set_enabled_inner, spawn_ssr_fetch,
    QueryHookState,
};
use crate::bridge::{ErasedQueryClient, QueryBridge};
use crate::suspense::BoundaryQuerySet;

/// Settled typed outcome returned inside `Some(...)` by [`UseQuery::suspend_result`].
pub type QueryOutcome<T, E> = Result<Shared<T>, Shared<RpcError<E>>>;

/// Returns the ambient [`ErasedQueryClient`] from the nearest [`crate::QueryClientProvider`].
#[inline]
pub fn use_query_client() -> ErasedQueryClient {
    QueryBridge::current().client().clone()
}

/// `Copy` reactive handle returned by [`use_query`], [`use_query_with`], [`use_query_option`],
/// [`use_dependent_query`], and [`use_query_enabled`].
pub struct UseQuery<P: Procedure<Effect = Query> + 'static> {
    state: StoredValue<QueryHookState<P::Output, P::Error>>,
    _marker: PhantomData<fn() -> P>,
}

impl<P: Procedure<Effect = Query> + 'static> Clone for UseQuery<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Procedure<Effect = Query> + 'static> Copy for UseQuery<P> {}

impl<P> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Subscribes the current scope to query `P` with reactive arguments (any [`IntoOptProp`]:
    /// value `Args`, `Option<Args>`, `Signal<Args>`, `Signal<Option<Args>>`, `Memo`, or closure)
    /// using the client's default [`QueryOptions`].
    #[inline]
    pub fn reactive<M>(args: impl IntoOptProp<P::Args, M>) -> Self {
        let opts = QueryBridge::current().client().config().default_options;
        Self::reactive_with(args, opts)
    }

    /// Subscribes the current scope to query `P` with reactive arguments and custom
    /// [`QueryOptions`].
    #[inline]
    pub fn reactive_with<M>(args: impl IntoOptProp<P::Args, M>, options: QueryOptions) -> Self {
        Self::dependent(args, options)
    }

    /// Subscribes the current scope to a dependent query driven by any reactive `Option<P::Args>`
    /// prop (`Option<Args>`, `Signal<Option<Args>>`, `Memo<Option<Args>>`, or closure
    /// `move || parent.data().map(|p| p.id)`).
    ///
    /// Keeps the hook completely idle (0 slots, 0 fetches) while `args` resolves to `None`,
    /// rebinds without fetching while `options.enabled == false`, and fetches immediately once
    /// arguments arrive and the query is enabled.
    pub fn dependent<M>(args: impl IntoOptProp<P::Args, M>, options: QueryOptions) -> Self {
        Self::dependent_with_enabled(args, options.enabled, options)
    }

    /// Subscribes the current scope to query `(P, args)` controlled by a reactive `enabled` flag
    /// (`bool`, `Signal<bool>`, `Memo<bool>`, or closure `move || ...`).
    pub fn with_enabled<M>(
        args: P::Args,
        enabled: impl IntoProp<bool, M>,
        options: QueryOptions,
    ) -> Self {
        Self::dependent_with_enabled(Some(args), enabled, options)
    }

    /// Subscribes the current scope to a dependent query combining reactive `Option<P::Args>` and
    /// reactive `enabled: impl IntoProp<bool, M2>` without requiring `P::Args: Clone`.
    pub fn dependent_with_enabled<M1, M2>(
        args: impl IntoOptProp<P::Args, M1>,
        enabled: impl IntoProp<bool, M2>,
        options: QueryOptions,
    ) -> Self {
        let args_prop = args.into_opt_prop();
        let enabled_prop = enabled.into_prop();
        let base_enabled = options.enabled;

        let initial_enabled = base_enabled && untrack(|| enabled_prop.get());
        let initial_opts = options.enabled(initial_enabled);
        let state = untrack(|| {
            args_prop.with(|opt| create_query_hook_state_detached::<P>(opt, initial_opts))
        });
        let query = Self {
            state,
            _marker: PhantomData,
        };

        // Register the reactive `enabled`/`args` sync effect BEFORE installing the internal
        // clear/fetch driver effect in the same scope so `creation_order` guarantees `enabled`
        // flips `false` (or `args` flips `None`) before the driver evaluates `clear_trigger` in
        // `FlushMode::Manual` waves.
        if args_prop.is_reactive() || enabled_prop.is_reactive() {
            create_effect(move || {
                let eff_enabled = base_enabled && enabled_prop.get();
                let next_opts = options.enabled(eff_enabled);
                args_prop.with(|opt| {
                    untrack(|| query.rebind_option_ref(opt, next_opts));
                });
            });
        }
        install_client_driver_if_needed::<P>(state);
        query
    }

    fn register_reader_cleanup(&self, reader_scope: ScopeId) {
        let state = self.state;
        on_cleanup_in_scope(reader_scope, move || {
            let dropped_guard = state
                .try_write(|st| {
                    let pos = st.readers.iter().position(|r| r.scope == reader_scope)?;
                    st.readers.swap_remove(pos).release()
                })
                .ok()
                .flatten();
            drop(dropped_guard);
        });
    }

    fn release_suspend_guard(&self, reader_scope: ScopeId) {
        let guard = self.state.with_mut(|st| {
            st.readers
                .iter_mut()
                .find(|r| r.scope == reader_scope)
                .and_then(|r| r.suspend_guard.take())
        });
        drop(guard);
    }

    fn sync_clear_if_needed(&self) -> bool {
        let cur_clear = self.state.with(|st| st.bridge.client().clear_epoch());
        let stale = self.state.with(|st| st.last_clear_epoch != cur_clear);
        if stale {
            self.state.with_mut(|st| {
                st.last_clear_epoch = cur_clear;
                st.previous_data = None;
                st.external_wait_seq = None;
                st.fetched_for_key = false;
            });
        }
        stale
    }

    /// Reads a typed [`QuerySnapshot`] and tracks this query slot's detached [`Trigger`](nativeview_reactive::Trigger).
    pub fn snapshot(&self) -> QuerySnapshot<P::Output, P::Error> {
        let (bridge, bound, bind_err, rebind_trig) = self.state.with(|st| {
            (
                st.bridge.clone(),
                st.bound.as_ref().map(|b| (b.handle, b.slot_trigger)),
                st.bind_error.as_ref().map(Shared::clone),
                st.rebind_trigger,
            )
        });
        rebind_trig.track();
        bridge.clear_trigger().track();
        if let Some((handle, slot_trig)) = bound {
            slot_trig.track();
            bridge.client().read::<P>(handle)
        } else {
            let mut snap = empty_snapshot();
            snap.error = bind_err;
            snap
        }
    }

    /// Returns cached (or optimistic) data, falling back to the previous key's data when
    /// `QueryOptions::keep_previous_data(true)` is enabled and the new key is still loading.
    pub fn data(&self) -> Option<Shared<P::Output>> {
        let snap = self.snapshot();
        if snap.data.is_some() {
            return snap.data;
        }
        if self.sync_clear_if_needed() {
            return None;
        }
        self.state.with(|st| {
            if st.options.keep_previous_data {
                st.previous_data.as_ref().map(Shared::clone)
            } else {
                None
            }
        })
    }

    /// Returns the last committed RPC/transport error, if any.
    #[inline]
    pub fn error(&self) -> Option<Shared<RpcError<P::Error>>> {
        self.snapshot().error
    }

    /// Returns `true` during initial load before any data or error has arrived.
    #[inline]
    pub fn is_loading(&self) -> bool {
        let snap = self.snapshot();
        snap.data.is_none() && snap.is_fetching
    }

    /// Returns `true` whenever a network request is currently in flight (initial or background).
    #[inline]
    pub fn is_fetching(&self) -> bool {
        self.snapshot().is_fetching
    }

    /// Returns `true` when cached data is stale or invalidated.
    #[inline]
    pub fn is_stale(&self) -> bool {
        self.snapshot().is_stale
    }

    /// Returns `true` while one or more optimistic patch layers are active on this query slot
    /// (zero heap allocations).
    #[inline]
    pub fn is_optimistic(&self) -> bool {
        self.optimistic_count() > 0
    }

    /// Returns the number of active optimistic patch layers on this query slot (zero heap
    /// allocations).
    #[inline]
    pub fn optimistic_count(&self) -> u32 {
        self.snapshot().optimistic_count
    }

    /// Returns `true` when this hook is currently enabled AND bound to query arguments.
    pub fn is_enabled(&self) -> bool {
        let (rebind_trig, active) = self
            .state
            .with(|st| (st.rebind_trigger, st.enabled && st.bound.is_some()));
        rebind_trig.track();
        active
    }

    /// Returns `true` when [`Self::data`] is currently displaying `keep_previous_data` placeholder
    /// content from the preceding key while the new key fetches.
    pub fn is_placeholder_data(&self) -> bool {
        let snap = self.snapshot();
        if snap.data.is_some() || self.sync_clear_if_needed() {
            return false;
        }
        self.state
            .with(|st| st.options.keep_previous_data && st.previous_data.is_some())
    }

    /// Enables or disables automatic fetching for this hook.
    ///
    /// - Transitioning `false -> true` triggers an immediate fetch when bound to stale/unfetched
    ///   arguments.
    /// - Transitioning `true -> false` pauses automatic invalidation refetches, releases any
    ///   active `SuspendGuard`s so `<QuerySuspense>` never stalls, and cancels any in-flight
    ///   fetch task if no other enabled UI subscriber shares the slot.
    pub fn set_enabled(&self, enabled: bool) {
        set_enabled_inner(self.state, enabled);
    }

    /// Forces a fresh background fetch for the current key regardless of `stale_time_ms` or
    /// `enabled` (matching TanStack Query's imperative "fetch on click" pattern; no-op in SSR mode
    /// or when unbound with `None` arguments). Does not flip `is_enabled()` to `true`.
    pub fn refetch(&self) {
        let (bridge, handle) = self
            .state
            .with(|st| (st.bridge.clone(), st.bound.as_ref().map(|b| b.handle)));
        let Some(handle) = handle else {
            return;
        };
        if bridge.client().mode() == QueryMode::Ssr {
            return;
        }
        let inv_ver = bridge.client().read::<P>(handle).invalidation_version;
        bridge.spawn_query_fetch::<P>(handle, inv_ver);
    }

    /// Rebinds this hook in-place to new `(args, options)`, cleanly releasing the prior query
    /// handle, detached [`Trigger`](nativeview_reactive::Trigger), boundary attribution, and any active `SuspendGuard`.
    ///
    /// While `options.enabled` is `false`, rebinding switches slots cleanly with zero fetches.
    pub fn rebind(&self, args: P::Args, options: QueryOptions) {
        self.rebind_option_ref(Some(&args), options);
    }

    /// Rebinds this hook in-place to `Option<P::Args>` and `options`. Passing `None` unsubscribes
    /// any active slot (cancelling sole-subscriber in-flight fetches) and keeps the hook idle.
    pub fn rebind_option(&self, args: Option<P::Args>, options: QueryOptions) {
        self.rebind_option_ref(args.as_ref(), options);
    }

    pub(crate) fn rebind_option_ref(&self, args: Option<&P::Args>, options: QueryOptions) {
        rebind_option_ref_inner::<P>(self.state, args, options);
    }

    /// Suspends the nearest [`crate::QuerySuspense`] (or `SuspenseBoundary`) using an RAII
    /// `SuspendGuard` until data resolves, throwing settled errors into the nearest
    /// `ErrorBoundary` via [`nativeview_reactive::throw_error`].
    pub fn suspend(&self) -> Option<Shared<P::Output>>
    where
        P::Error: core::fmt::Debug,
    {
        let reader_scope = current_scope_id();
        match self.suspend_result()? {
            Ok(data) => {
                self.state.with(|st| {
                    if let Some(entry) = st.readers.iter().find(|r| r.scope == reader_scope) {
                        entry.boundary_record.clear_errored();
                    }
                });
                Some(data)
            }
            Err(err) => {
                self.state.with(|st| {
                    if let Some(entry) = st.readers.iter().find(|r| r.scope == reader_scope) {
                        entry.boundary_record.retain_errored();
                    }
                });
                throw_error(UiError::new(err.to_string()));
                None
            }
        }
    }

    /// Like [`Self::suspend`], but returns settled errors as `Some(Err(err))` instead of throwing
    /// into an enclosing `ErrorBoundary` so components can render inline error UI.
    ///
    /// When disabled or unbound (`None` arguments), releases any active `SuspendGuard` and
    /// returns `None` without spawning a fetch or stalling `<QuerySuspense>`.
    pub fn suspend_result(&self) -> Option<QueryOutcome<P::Output, P::Error>> {
        let (bridge, bound, bind_err, rebind_trig, opts, enabled) = self.state.with(|st| {
            (
                st.bridge.clone(),
                st.bound.as_ref().map(|b| (b.handle, b.slot_trigger)),
                st.bind_error.as_ref().map(Shared::clone),
                st.rebind_trigger,
                st.options,
                st.enabled,
            )
        });

        let reader_scope = current_scope_id();
        rebind_trig.track();
        bridge.clear_trigger().track();

        let Some((handle, slot_trig)) = bound else {
            self.release_suspend_guard(reader_scope);
            return bind_err.map(Err);
        };

        let boundary_set = try_use_context::<BoundaryQuerySet>();
        if let Some(ref boundary_set) = boundary_set {
            let is_new = self
                .state
                .with_mut(|st| st.record_in_boundary(reader_scope, boundary_set.clone(), handle));
            if is_new {
                self.register_reader_cleanup(reader_scope);
            }
        }

        slot_trig.track();
        let snap = bridge.client().read::<P>(handle);

        let maybe_unmark_if_boundary_still_suspended = |boundary_set: &Option<BoundaryQuerySet>| {
            if let Some(boundary_set) = boundary_set
                && try_use_context::<SuspenseContext>().is_some_and(|c| c.is_suspended())
            {
                boundary_set.unmark_suspended(handle);
            }
        };

        if let Some(data) = snap.data {
            self.release_suspend_guard(reader_scope);
            maybe_unmark_if_boundary_still_suspended(&boundary_set);
            return Some(Ok(data));
        }
        if !enabled {
            self.release_suspend_guard(reader_scope);
            maybe_unmark_if_boundary_still_suspended(&boundary_set);
            return None;
        }

        let mode = bridge.client().mode();
        let inv_ver = snap.invalidation_version;
        let retry_pending = mode == QueryMode::Client
            && (snap.is_fetching || bridge.has_active_slot_task_for(handle, inv_ver));
        let has_current_error = snap.error.is_some()
            && !retry_pending
            && (!snap.is_invalidated
                || snap.completed_invalidation_version == snap.invalidation_version);

        if mode == QueryMode::Client
            && opts.keep_previous_data
            && (!has_current_error || snap.is_fetching)
            && !self.sync_clear_if_needed()
        {
            let prev = self
                .state
                .with(|st| st.previous_data.as_ref().map(Shared::clone));
            if let Some(prev) = prev {
                self.release_suspend_guard(reader_scope);
                maybe_unmark_if_boundary_still_suspended(&boundary_set);
                return Some(Ok(prev));
            }
        }
        if has_current_error && let Some(err) = snap.error {
            self.release_suspend_guard(reader_scope);
            maybe_unmark_if_boundary_still_suspended(&boundary_set);
            return Some(Err(err));
        }

        match mode {
            QueryMode::Client => {
                if !snap.is_fetching
                    && !snap.is_stream_pending
                    && !bridge.has_active_slot_task_for(handle, inv_ver)
                {
                    bridge.spawn_query_fetch::<P>(handle, inv_ver);
                }
            }
            QueryMode::Ssr => {
                if !snap.is_fetching && !bridge.has_active_slot_task_for(handle, inv_ver) {
                    spawn_ssr_fetch::<P>(bridge.clone(), handle, inv_ver);
                }
            }
        }

        if let Some(ref boundary_set) = boundary_set {
            boundary_set.mark_suspended(handle);
        }

        let needs_guard = self.state.with(|st| {
            st.readers
                .iter()
                .find(|r| r.scope == reader_scope)
                .is_none_or(|r| r.suspend_guard.is_none())
        });
        if needs_guard && let Some(suspense_ctx) = try_use_context::<SuspenseContext>() {
            let guard = suspense_ctx.suspend();
            let is_new = self.state.with_mut(|st| {
                let (entry, is_new) = st.ensure_reader(reader_scope);
                entry.suspend_guard = Some(guard);
                is_new
            });
            if is_new {
                self.register_reader_cleanup(reader_scope);
            }
        }

        None
    }

    /// Convenience reactive view builder mounting `render(data)` once [`Self::suspend`] resolves
    /// (updating cleanly if a new `Shared<P::Output>` arrives).
    pub fn render_suspended<V: View + 'static>(
        self,
        render: impl Fn(Shared<P::Output>) -> V + 'static,
    ) -> impl View
    where
        P::Error: core::fmt::Debug,
    {
        let mut last_ptr: Option<Shared<P::Output>> = None;
        MatchSwitch::new(move || match self.suspend() {
            Some(data) => {
                if last_ptr
                    .as_ref()
                    .is_some_and(|prev| Shared::ptr_eq(prev, &data))
                {
                    return BranchUpdate::Keep;
                }
                last_ptr = Some(Shared::clone(&data));
                BranchUpdate::Replace(render(data))
            }
            None => BranchUpdate::Keep,
        })
    }

    /// Convenience reactive view builder mounting `render(outcome)` once [`Self::suspend_result`]
    /// settles (either `Ok(data)` or `Err(err)`).
    pub fn render_suspended_result<V: View + 'static>(
        self,
        render: impl Fn(QueryOutcome<P::Output, P::Error>) -> V + 'static,
    ) -> impl View {
        let mut last_ok: Option<Shared<P::Output>> = None;
        let mut last_err: Option<Shared<RpcError<P::Error>>> = None;
        MatchSwitch::new(move || match self.suspend_result() {
            Some(Ok(data)) => {
                if last_err.is_none()
                    && last_ok
                        .as_ref()
                        .is_some_and(|prev| Shared::ptr_eq(prev, &data))
                {
                    return BranchUpdate::Keep;
                }
                last_err = None;
                last_ok = Some(Shared::clone(&data));
                BranchUpdate::Replace(render(Ok(data)))
            }
            Some(Err(err)) => {
                if last_ok.is_none()
                    && last_err
                        .as_ref()
                        .is_some_and(|prev| Shared::ptr_eq(prev, &err))
                {
                    return BranchUpdate::Keep;
                }
                last_ok = None;
                last_err = Some(Shared::clone(&err));
                BranchUpdate::Replace(render(Err(err)))
            }
            None => BranchUpdate::Keep,
        })
    }
}

/// Subscribes the current scope to query `(P, args)` using the client's default options.
pub fn use_query<P>(args: P::Args) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let opts = QueryBridge::current().client().config().default_options;
    use_query_with::<P>(args, opts)
}

/// Subscribes the current scope to query `(P, args)` with custom [`QueryOptions`].
pub fn use_query_with<P>(args: P::Args, options: QueryOptions) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    use_query_option_ref::<P>(Some(&args), options)
}

/// Subscribes the current scope to an optional dependent query `(P, Option<P::Args>)`.
pub fn use_query_option<P>(args: Option<P::Args>, options: QueryOptions) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    use_query_option_ref::<P>(args.as_ref(), options)
}

/// Zero-turbofish reactive query hook accepting procedure unit struct `_proc` and any reactive
/// argument shape (`Args`, `Option<Args>`, `Signal`, `Memo`, or closure) using client defaults.
#[inline]
pub fn use_query_of<P, M>(_proc: P, args: impl IntoOptProp<P::Args, M>) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    UseQuery::<P>::reactive(args)
}

/// Zero-turbofish reactive query hook accepting procedure unit struct `_proc`, reactive arguments,
/// and custom [`QueryOptions`].
#[inline]
pub fn use_query_of_with<P, M>(
    _proc: P,
    args: impl IntoOptProp<P::Args, M>,
    options: QueryOptions,
) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    UseQuery::<P>::reactive_with(args, options)
}

/// Subscribes the current scope to a reactive dependent query driven by any
/// [`IntoOptProp<P::Args, M>`].
pub fn use_dependent_query<P, M>(
    args: impl IntoOptProp<P::Args, M>,
    options: QueryOptions,
) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    UseQuery::<P>::dependent(args, options)
}

/// Subscribes the current scope to query `(P, args)` gated by a reactive `enabled` prop.
pub fn use_query_enabled<P, M>(
    args: P::Args,
    enabled: impl IntoProp<bool, M>,
    options: QueryOptions,
) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    UseQuery::<P>::with_enabled(args, enabled, options)
}

fn use_query_option_ref<P>(args: Option<&P::Args>, options: QueryOptions) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    UseQuery {
        state: create_query_hook_state::<P>(args, options),
        _marker: PhantomData,
    }
}
