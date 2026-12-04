//! Ergonomic `Copy` `nativeview-reactive` query hooks (`use_query`, `use_query_with`,
//! `use_query_client`, `UseQuery::suspend`, `UseQuery::suspend_result`) with RAII
//! [`SuspendGuard`] (zero `SuspendWaiter` tasks, zero deadlocks across sibling `QuerySuspense`
//! and `ErrorBoundary` scopes).

use core::marker::PhantomData;

use bytes::Bytes;
use nativeview_query::{QueryHandle, QueryMode, QueryOptions, QuerySnapshot, Shared};
use nativeview_reactive::{
    create_effect, current_scope_id, on_cleanup, on_cleanup_in_scope, throw_error, try_use_context,
    untrack, ScopeId, StoredValue, SuspendGuard, SuspenseContext, Trigger, UiError,
};
use nativeview_rpc::{encode_args, CborCodec, Procedure, Query, RpcCodec, RpcError};
use nativeview_view::{BranchUpdate, MatchSwitch, View};

use crate::bridge::{consume_bridge, ErasedQueryClient, QueryBridge};
use crate::suspense::BoundaryQuerySet;

/// Settled typed outcome returned inside `Some(...)` by [`UseQuery::suspend_result`].
pub type QueryOutcome<T, E> = Result<Shared<T>, Shared<RpcError<E>>>;

/// Returns the ambient [`ErasedQueryClient`] from the nearest [`crate::QueryClientProvider`].
#[inline]
pub fn use_query_client() -> ErasedQueryClient {
    consume_bridge().client().clone()
}

/// Per-reader-scope suspense & boundary tracking entry so a hoisted `UseQuery` handle can be read
/// across sibling `QuerySuspense` boundaries or inside shorter-lived `ErrorBoundary` / `Show`
/// scopes without colliding or deadlocking when a reader scope unmounts.
struct ReaderSuspenseEntry {
    scope: ScopeId,
    suspend_guard: Option<SuspendGuard>,
    boundary_record: Option<(BoundaryQuerySet, QueryHandle)>,
}

impl ReaderSuspenseEntry {
    fn release(&mut self) -> Option<SuspendGuard> {
        if let Some((set, handle)) = self.boundary_record.take() {
            set.forget(handle);
        }
        self.suspend_guard.take()
    }
}

struct QueryHookState<T> {
    bridge: QueryBridge,
    handle: QueryHandle,
    slot_trigger: Trigger,
    rebind_trigger: Trigger,
    encoded_args: Bytes,
    options: QueryOptions,
    last_invalidation_ver: u64,
    fetched_for_key: bool,
    external_wait_seq: Option<u32>,
    previous_data: Option<Shared<T>>,
    readers: Vec<ReaderSuspenseEntry>,
}

impl<T> QueryHookState<T> {
    fn ensure_reader(&mut self, scope: ScopeId) -> (&mut ReaderSuspenseEntry, bool) {
        if let Some(pos) = self.readers.iter().position(|r| r.scope == scope) {
            (&mut self.readers[pos], false)
        } else {
            self.readers.push(ReaderSuspenseEntry {
                scope,
                suspend_guard: None,
                boundary_record: None,
            });
            (self.readers.last_mut().expect("just pushed"), true)
        }
    }

    fn record_in_boundary(
        &mut self,
        scope: ScopeId,
        set: BoundaryQuerySet,
        handle: QueryHandle,
    ) -> bool {
        let (entry, is_new) = self.ensure_reader(scope);
        if entry
            .boundary_record
            .as_ref()
            .is_some_and(|(s, h)| *h == handle && s.ptr_eq(&set))
        {
            return is_new;
        }
        if let Some((old_set, old_handle)) = entry.boundary_record.take() {
            old_set.forget(old_handle);
        }
        set.record(handle);
        entry.boundary_record = Some((set, handle));
        is_new
    }

    fn clear_readers_for_rebind(&mut self) -> Vec<SuspendGuard> {
        self.readers
            .iter_mut()
            .filter_map(ReaderSuspenseEntry::release)
            .collect()
    }

    fn drain_all_readers(&mut self) -> Vec<SuspendGuard> {
        self.readers
            .drain(..)
            .filter_map(|mut e| e.release())
            .collect()
    }
}

/// `Copy` reactive handle returned by [`use_query`] / [`use_query_with`].
pub struct UseQuery<P: Procedure<Effect = Query> + 'static> {
    state: StoredValue<QueryHookState<P::Output>>,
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

    /// Reads a typed [`QuerySnapshot`] and tracks this query slot's detached [`Trigger`].
    pub fn snapshot(&self) -> QuerySnapshot<P::Output, P::Error> {
        let (bridge, handle, slot_trig, rebind_trig) = self.state.with(|st| {
            (
                st.bridge.clone(),
                st.handle,
                st.slot_trigger,
                st.rebind_trigger,
            )
        });
        rebind_trig.track();
        slot_trig.track();
        bridge.client().read::<P>(handle)
    }

    /// Returns cached (or optimistic) data, falling back to the previous key's data when
    /// `QueryOptions::keep_previous_data(true)` is enabled and the new key is still loading.
    pub fn data(&self) -> Option<Shared<P::Output>> {
        let snap = self.snapshot();
        if snap.data.is_some() {
            return snap.data;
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

    /// Returns `true` when [`Self::data`] is currently displaying `keep_previous_data` placeholder
    /// content from the preceding key while the new key fetches.
    pub fn is_placeholder_data(&self) -> bool {
        let snap = self.snapshot();
        if snap.data.is_some() {
            return false;
        }
        self.state
            .with(|st| st.options.keep_previous_data && st.previous_data.is_some())
    }

    /// Forces a fresh background fetch for the current key regardless of `stale_time_ms`.
    pub fn refetch(&self) {
        let (bridge, handle) = self.state.with(|st| (st.bridge.clone(), st.handle));
        if bridge.client().mode() == QueryMode::Ssr {
            return;
        }
        let inv_ver = bridge.client().read::<P>(handle).invalidation_version;
        spawn_query_fetch::<P>(bridge, handle, inv_ver);
    }

    /// Rebinds this hook in-place to new `(args, options)`, cleanly releasing the prior query
    /// handle, detached [`Trigger`], boundary attribution, and any active [`SuspendGuard`].
    pub fn rebind(&self, args: P::Args, options: QueryOptions) {
        let (bridge, old_encoded) = self
            .state
            .with(|st| (st.bridge.clone(), st.encoded_args.clone()));
        let encoded_args = encode_args::<P, CborCodec>(bridge.client().codec(), &args)
            .expect("query arguments must encode cleanly with CborCodec");

        if old_encoded == encoded_args {
            self.state.with_mut(|st| {
                st.options = options;
            });
            return;
        }

        let (old_handle, old_data, old_guards, rebind_trig) = self.state.with_mut(|st| {
            let prev = if options.keep_previous_data {
                st.bridge
                    .client()
                    .read::<P>(st.handle)
                    .data
                    .or_else(|| st.previous_data.as_ref().map(Shared::clone))
            } else {
                None
            };
            let guards = st.clear_readers_for_rebind();
            (st.handle, prev, guards, st.rebind_trigger)
        });
        drop(old_guards);

        let new_handle = bridge
            .client()
            .subscribe::<P>(&args, options)
            .expect("subscribe failed on key rebind");
        let new_snap = bridge.client().read::<P>(new_handle);
        let new_trig = bridge.acquire_slot_trigger(new_handle.slot, new_snap.data_version);
        bridge.client().unsubscribe(old_handle);
        bridge.release_slot_trigger(old_handle.slot);

        self.state.with_mut(|st| {
            st.handle = new_handle;
            st.slot_trigger = new_trig;
            st.encoded_args = encoded_args;
            st.options = options;
            st.last_invalidation_ver = new_snap.invalidation_version;
            st.fetched_for_key = false;
            st.external_wait_seq = None;
            st.previous_data = old_data;
        });
        rebind_trig.notify();
    }

    /// Suspends the nearest [`crate::QuerySuspense`] (or `SuspenseBoundary`) using an RAII
    /// [`SuspendGuard`] until data resolves, throwing settled errors into the nearest
    /// `ErrorBoundary` via [`nativeview_reactive::throw_error`].
    ///
    /// Returns `Some(data)` when ready, or `None` while suspended or after throwing into the
    /// enclosing `ErrorBoundary`.
    pub fn suspend(&self) -> Option<Shared<P::Output>>
    where
        P::Error: core::fmt::Debug,
    {
        let reader_scope = current_scope_id();
        match self.suspend_result()? {
            Ok(data) => {
                self.state.with(|st| {
                    if let Some(entry) = st.readers.iter().find(|r| r.scope == reader_scope)
                        && let Some((ref set, handle)) = entry.boundary_record
                    {
                        set.clear_errored_handle(handle);
                    }
                });
                Some(data)
            }
            Err(err) => {
                self.state.with(|st| {
                    if let Some(entry) = st.readers.iter().find(|r| r.scope == reader_scope)
                        && let Some((ref set, handle)) = entry.boundary_record
                    {
                        set.retain_errored(handle);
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
    /// Uses descendant-owned RAII [`SuspendGuard`] on [`SuspenseContext`] — zero `SuspendWaiter`
    /// tasks, zero deadlocks on sibling `ErrorBoundary` unmount, and many boundaries can wait on
    /// one shared provider fetch.
    pub fn suspend_result(&self) -> Option<QueryOutcome<P::Output, P::Error>> {
        let (bridge, handle, slot_trig, rebind_trig, opts) = self.state.with(|st| {
            (
                st.bridge.clone(),
                st.handle,
                st.slot_trigger,
                st.rebind_trigger,
                st.options,
            )
        });

        let reader_scope = current_scope_id();

        // Attribute `handle` to the nearest `QuerySuspense` boundary for this reader scope.
        if let Some(boundary_set) = try_use_context::<BoundaryQuerySet>() {
            let is_new = self
                .state
                .with_mut(|st| st.record_in_boundary(reader_scope, boundary_set, handle));
            if is_new {
                self.register_reader_cleanup(reader_scope);
            }
        }

        rebind_trig.track();
        slot_trig.track();
        let snap = bridge.client().read::<P>(handle);

        if let Some(data) = snap.data {
            self.release_suspend_guard(reader_scope);
            return Some(Ok(data));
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
        {
            let prev = self
                .state
                .with(|st| st.previous_data.as_ref().map(Shared::clone));
            if let Some(prev) = prev {
                self.release_suspend_guard(reader_scope);
                return Some(Ok(prev));
            }
        }

        if has_current_error && let Some(err) = snap.error {
            self.release_suspend_guard(reader_scope);
            return Some(Err(err));
        }

        // Pending / fetching / `is_stream_pending` / retrying after invalidation.
        match mode {
            QueryMode::Client => {
                if !snap.is_fetching
                    && !snap.is_stream_pending
                    && !bridge.has_active_slot_task_for(handle, inv_ver)
                {
                    spawn_query_fetch::<P>(bridge.clone(), handle, inv_ver);
                }
            }
            QueryMode::Ssr => {
                if !snap.is_fetching && !bridge.has_active_slot_task_for(handle, inv_ver) {
                    spawn_ssr_fetch::<P>(bridge.clone(), handle, inv_ver);
                }
            }
        }

        // Acquire RAII `SuspendGuard` on this reader scope's enclosing `SuspenseContext` (idempotent).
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

fn spawn_query_fetch<P>(bridge: QueryBridge, handle: QueryHandle, inv_ver: u64)
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let client = bridge.client().clone();
    let bridge_for_task = bridge.clone();
    bridge.spawn_slot_fetch(handle, inv_ver, async move {
        let _ = client
            .fetch_handle_with_retry::<P, _, _>(handle, |ms| bridge_for_task.sleep_ms(ms))
            .await;
    });
}

fn spawn_ssr_fetch<P>(bridge: QueryBridge, handle: QueryHandle, inv_ver: u64)
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let client = bridge.client().clone();
    bridge.spawn_slot_fetch(handle, inv_ver, async move {
        let _ = client.fetch_handle::<P>(handle).await;
    });
}

/// Subscribes the current scope to query `(P, args)` using the client's default options.
pub fn use_query<P>(args: P::Args) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let opts = consume_bridge().client().config().default_options;
    use_query_with::<P>(args, opts)
}

/// Subscribes the current scope to query `(P, args)` with custom [`QueryOptions`].
pub fn use_query_with<P>(args: P::Args, options: QueryOptions) -> UseQuery<P>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let bridge = consume_bridge();
    let encoded_args = encode_args::<P, CborCodec>(bridge.client().codec(), &args)
        .expect("query arguments must encode cleanly with CborCodec");

    let handle = bridge
        .client()
        .subscribe::<P>(&args, options)
        .expect("subscribe failed after encode_args succeeded");
    let snap = bridge.client().read::<P>(handle);
    let slot_trigger = bridge.acquire_slot_trigger(handle.slot, snap.data_version);
    let rebind_trigger = Trigger::new();

    let state = StoredValue::new(QueryHookState {
        bridge: bridge.clone(),
        handle,
        slot_trigger,
        rebind_trigger,
        encoded_args,
        options,
        last_invalidation_ver: snap.invalidation_version,
        fetched_for_key: false,
        external_wait_seq: None,
        previous_data: None,
        readers: Vec::new(),
    });

    on_cleanup(move || {
        if let Ok((bridge, handle, guards)) = state.try_write(|st| {
            let guards = st.drain_all_readers();
            (st.bridge.clone(), st.handle, guards)
        }) {
            drop(guards);
            bridge.client().unsubscribe(handle);
            bridge.release_slot_trigger(handle.slot);
        }
    });

    // Client-mode reactive driver effect handling initial stale fetch, external in-flight
    // settlement latching, and automatic refetch on tag/key invalidations.
    if bridge.client().mode() == QueryMode::Client {
        create_effect(move || {
            let Ok((bridge, handle, slot_trig, rebind_trig, mut fetched_for_key, last_inv_ver, external_wait_seq)) =
                state.try_with(|st| {
                    (
                        st.bridge.clone(),
                        st.handle,
                        st.slot_trigger,
                        st.rebind_trigger,
                        st.fetched_for_key,
                        st.last_invalidation_ver,
                        st.external_wait_seq,
                    )
                })
            else {
                return;
            };
            rebind_trig.track();
            slot_trig.track();

            untrack(|| {
                let snap = bridge.client().read::<P>(handle);
                let active_for_ver =
                    bridge.has_active_slot_task_for(handle, snap.invalidation_version);
                if let Some(wait_seq) = external_wait_seq
                    && !snap.is_fetching
                {
                    let _ = state.try_write(|st| {
                        st.external_wait_seq = None;
                        if snap.completed_seq != wait_seq {
                            st.fetched_for_key = true;
                            fetched_for_key = true;
                        }
                    });
                }
                let should_initial = !fetched_for_key && !snap.is_fetching && snap.is_stale;
                let should_refetch_invalidated = snap.is_invalidated
                    && !snap.is_fetching
                    && last_inv_ver != snap.invalidation_version
                    && snap.completed_invalidation_version != snap.invalidation_version;
                if should_initial || should_refetch_invalidated {
                    let _ = state.try_write(|st| {
                        st.fetched_for_key = true;
                        st.last_invalidation_ver = snap.invalidation_version;
                        st.external_wait_seq = None;
                    });
                    if !active_for_ver {
                        spawn_query_fetch::<P>(bridge, handle, snap.invalidation_version);
                    }
                } else if !fetched_for_key {
                    let _ = state.try_write(|st| {
                        if !snap.is_fetching || active_for_ver {
                            st.fetched_for_key = true;
                            st.last_invalidation_ver = snap.invalidation_version;
                            st.external_wait_seq = None;
                        } else if st.external_wait_seq.is_none() {
                            st.external_wait_seq = Some(snap.completed_seq);
                        }
                    });
                } else if active_for_ver && last_inv_ver != snap.invalidation_version {
                    let _ = state.try_write(|st| {
                        st.last_invalidation_ver = snap.invalidation_version;
                    });
                }
            });
        });
    }

    UseQuery {
        state,
        _marker: PhantomData,
    }
}
