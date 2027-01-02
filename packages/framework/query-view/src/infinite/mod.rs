//! Reactive keyset/cursor infinite and windowed query hooks (`use_infinite_query`,
//! `use_infinite_query_with`, `use_infinite_query_enabled`, `UseInfiniteQuery`) backed by
//! [`nativeview_query::InfinitePageStore`] and integrated with [`QueryBridge`](crate::QueryBridge) slot triggers,
//! dependent `enabled` gating, `QueryClient::clear` reset synchronization, retry backoff,
//! invalidation/reconnect refresh, sequential multi-page refetch window rebuilds, and cleanup.

mod state;

use core::marker::PhantomData;
use std::collections::VecDeque;
use std::rc::Rc;

use nativeview_query::{
    InfinitePage, InfinitePageStore, InfiniteQueryOptions, InfiniteQuerySnapshot, PageDirection,
    QueryHandle, QueryMode, Shared,
};
use nativeview_reactive::{
    create_effect, current_scope_id, on_cleanup, spawn_in_scope, untrack, StoredValue, Trigger,
};
use nativeview_rpc::{CborCodec, Procedure, Query, RpcCodec, RpcError};
use nativeview_view::IntoProp;

use self::state::{
    reconcile_infinite_poll_task, release_retained_slots, run_edge_fetch, run_refetch_window,
    sync_clear_if_needed, ExtractPageFn, InfiniteHookState, MakeArgsFn, RetainedSlot,
};
use crate::bridge::consume_bridge;

type InfiniteMarker<P, Item, C> = PhantomData<fn() -> (P, Item, C)>;

/// `Copy` reactive handle returned by [`use_infinite_query`], [`use_infinite_query_with`], and
/// [`use_infinite_query_enabled`].
pub struct UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
{
    state: StoredValue<InfiniteHookState<P, Item, C>>,
    _marker: InfiniteMarker<P, Item, C>,
}

impl<P, Item, C> Clone for UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P, Item, C> Copy for UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
{
}

impl<P, Item, C> UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Subscribes the current reactive scope to an infinite query gated by a reactive `enabled`
    /// flag (`bool`, `Signal<bool>`, `Memo<bool>`, or closure `move || ...`).
    pub fn with_enabled<M>(
        options: InfiniteQueryOptions<C>,
        item_key: Option<fn(&Item) -> u64>,
        enabled: impl IntoProp<bool, M>,
        make_args: impl Fn(Option<C>) -> P::Args + 'static,
        extract_page: impl Fn(&P::Output) -> InfinitePage<Item, C> + 'static,
    ) -> Self {
        let enabled_prop = enabled.into_prop();
        let base_enabled = options.query_options.enabled;
        let initial_enabled = base_enabled && untrack(|| enabled_prop.get());
        create_infinite_query_inner(
            options.enabled(initial_enabled),
            item_key,
            make_args,
            extract_page,
            |handle| {
                // Register the reactive `enabled` sync effect BEFORE the internal clear/fetch
                // driver effect in the same scope so `creation_order` guarantees `enabled` flips
                // `false` before the driver evaluates `clear_trigger` in `FlushMode::Manual` waves.
                if enabled_prop.is_reactive() {
                    create_effect(move || {
                        let next = base_enabled && enabled_prop.get();
                        untrack(|| handle.set_enabled(next));
                    });
                }
            },
        )
    }

    fn track(&self) {
        let (trig, clear_trig) = self
            .state
            .with(|st| (st.trigger, st.bridge.clear_trigger()));
        trig.track();
        clear_trig.track();
        sync_clear_if_needed(self.state);
    }

    /// Reads the current [`InfiniteQuerySnapshot`] and tracks reactive updates.
    pub fn snapshot(&self) -> InfiniteQuerySnapshot<Item, C, P::Error> {
        self.track();
        self.state.with(|st| st.store.snapshot())
    }

    /// Zero-allocation borrowed read over the retained pages deque.
    pub fn with_pages<R>(
        &self,
        f: impl FnOnce(&VecDeque<Shared<InfinitePage<Item, C>>>) -> R,
    ) -> R {
        self.track();
        self.state.with(|st| f(st.store.retained_pages()))
    }

    /// Returns currently retained pages in display order (zero item clones via [`Shared`]).
    pub fn pages(&self) -> Vec<Shared<InfinitePage<Item, C>>> {
        self.snapshot().pages
    }
    /// Returns the number of currently retained pages without allocating.
    #[inline]
    pub fn page_count(&self) -> usize {
        self.track();
        self.state.with(|st| st.store.page_count())
    }
    /// Returns the number of live retained-page `QueryClient` subscriptions (zero allocations).
    #[inline]
    pub fn retained_subscription_count(&self) -> usize {
        sync_clear_if_needed(self.state);
        self.state.with(|st| st.retained.len())
    }
    /// Returns deduplicated flattened items across all currently retained pages.
    pub fn items(&self) -> Vec<Item>
    where
        Item: Clone,
    {
        self.snapshot().flattened_items()
    }
    /// Returns the latest server-reported total count across all pages without allocating.
    #[inline]
    pub fn total_count(&self) -> Option<u64> {
        self.track();
        self.state.with(|st| st.store.total_count())
    }
    /// Returns `true` when another forward page can be fetched (zero allocations).
    #[inline]
    pub fn has_next_page(&self) -> bool {
        self.track();
        self.state.with(|st| st.store.has_next_page())
    }
    /// Returns `true` when another backward page can be fetched (zero allocations).
    #[inline]
    pub fn has_previous_page(&self) -> bool {
        self.track();
        self.state.with(|st| st.store.has_previous_page())
    }
    /// Returns `true` while any page fetch is in flight (zero allocations).
    #[inline]
    pub fn is_fetching(&self) -> bool {
        self.track();
        self.state.with(|st| st.store.is_fetching())
    }
    /// Returns `true` while a forward `fetch_next_page` request is in flight (zero allocations).
    #[inline]
    pub fn is_fetching_next_page(&self) -> bool {
        self.track();
        self.state.with(|st| st.store.is_fetching_next_page())
    }
    /// Returns `true` while a backward `fetch_previous_page` request is in flight (zero allocs).
    #[inline]
    pub fn is_fetching_previous_page(&self) -> bool {
        self.track();
        self.state.with(|st| st.store.is_fetching_previous_page())
    }
    /// Returns the most recent page fetch error, if any (zero allocations on `None`).
    #[inline]
    pub fn error(&self) -> Option<Shared<RpcError<P::Error>>> {
        self.track();
        self.state
            .with(|st| st.store.error_ref().map(Shared::clone))
    }

    /// Returns `true` when automatic fetching and invalidation refreshes are enabled.
    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.track();
        self.state.with(|st| st.enabled)
    }

    /// Enables or disables automatic fetching for this infinite query.
    ///
    /// - Transitioning `false -> true` fetches the initial page immediately when no pages are
    ///   retained yet, and resumes invalidation refreshes on retained pages.
    /// - Transitioning `true -> false` cancels all in-flight page fetches and pauses automatic
    ///   invalidation refreshes.
    pub fn set_enabled(&self, enabled: bool) {
        sync_clear_if_needed(self.state);
        let Ok((changed, bridge, retained_handles, tasks, should_fetch_initial, trig)) =
            self.state.try_write(|st| {
                if st.enabled == enabled {
                    return (
                        false,
                        st.bridge.clone(),
                        Vec::new(),
                        Vec::new(),
                        false,
                        st.trigger,
                    );
                }
                st.enabled = enabled;
                let handles: Vec<QueryHandle> = st.retained.iter().map(|r| r.handle).collect();
                if enabled {
                    st.needs_clear_reload = false;
                    let fetch_init = st.bridge.client().mode() == QueryMode::Client
                        && st.store.page_count() == 0
                        && !st.store.is_fetching();
                    (
                        true,
                        st.bridge.clone(),
                        handles,
                        Vec::new(),
                        fetch_init,
                        st.trigger,
                    )
                } else {
                    st.needs_clear_reload = false;
                    st.store.cancel_in_flight();
                    (
                        true,
                        st.bridge.clone(),
                        handles,
                        st.take_all_tasks(),
                        false,
                        st.trigger,
                    )
                }
            })
        else {
            return;
        };
        if !changed {
            return;
        }
        for h in retained_handles {
            bridge.client().adjust_slot_enabled(h, !enabled, enabled);
        }
        for task in tasks {
            task.cancel();
        }
        trig.notify();
        if should_fetch_initial {
            self.fetch_next_page();
        }
    }

    /// Fetches the next forward page using the trailing page's `next_cursor` (imperative manual
    /// calls work even when `enabled == false`, matching TanStack Query).
    pub fn fetch_next_page(&self) {
        run_edge_fetch(self.state, PageDirection::Next);
    }
    /// Fetches the previous backward page using `previous_cursor` or evicted cursor history
    /// (imperative manual calls work even when `enabled == false`).
    pub fn fetch_previous_page(&self) {
        run_edge_fetch(self.state, PageDirection::Previous);
    }
    /// Sequentially rebuilds the retained window from `initial_cursor` (preserving page count;
    /// imperative manual calls work even when `enabled == false`).
    pub fn refetch(&self) {
        run_refetch_window(self.state);
    }

    /// Cancels all in-flight fetches, releases all retained slot triggers/subscriptions, and clears
    /// accumulated pages, cursors, and errors.
    pub fn reset(&self) {
        let Ok((bridge, tasks, retained, was_enabled, trig)) = self.state.try_write(|st| {
            st.last_clear_epoch = st.bridge.client().clear_epoch();
            st.needs_clear_reload = false;
            let _ = st.store.reset();
            let retained: Vec<RetainedSlot<C>> = core::mem::take(&mut st.retained);
            (
                st.bridge.clone(),
                st.take_all_tasks(),
                retained,
                st.enabled,
                st.trigger,
            )
        }) else {
            return;
        };
        for task in tasks {
            task.cancel();
        }
        release_retained_slots(&bridge, retained, was_enabled);
        trig.notify();
    }
}

/// Subscribes the current reactive scope to a keyset/cursor infinite query using default options.
pub fn use_infinite_query<P, Item, C>(
    make_args: impl Fn(Option<C>) -> P::Args + 'static,
    extract_page: impl Fn(&P::Output) -> InfinitePage<Item, C> + 'static,
) -> UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    use_infinite_query_with(
        InfiniteQueryOptions::default(),
        None,
        make_args,
        extract_page,
    )
}

/// Subscribes the current reactive scope to an infinite query gated by a reactive `enabled` prop
/// (`bool`, `Signal<bool>`, `Memo<bool>`, or closure `move || ...`).
pub fn use_infinite_query_enabled<P, Item, C, M>(
    options: InfiniteQueryOptions<C>,
    item_key: Option<fn(&Item) -> u64>,
    enabled: impl IntoProp<bool, M>,
    make_args: impl Fn(Option<C>) -> P::Args + 'static,
    extract_page: impl Fn(&P::Output) -> InfinitePage<Item, C> + 'static,
) -> UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    UseInfiniteQuery::<P, Item, C>::with_enabled(
        options,
        item_key,
        enabled,
        make_args,
        extract_page,
    )
}

/// Subscribes the current reactive scope to a keyset/cursor infinite/windowed query integrated
/// with [`QueryBridge`](crate::QueryBridge) slot triggers, dependent `enabled` gating, retry backoff,
/// invalidation/reconnect refresh, and SSR.
pub fn use_infinite_query_with<P, Item, C>(
    options: InfiniteQueryOptions<C>,
    item_key: Option<fn(&Item) -> u64>,
    make_args: impl Fn(Option<C>) -> P::Args + 'static,
    extract_page: impl Fn(&P::Output) -> InfinitePage<Item, C> + 'static,
) -> UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    create_infinite_query_inner(options, item_key, make_args, extract_page, |_| {})
}

fn create_infinite_query_inner<P, Item, C>(
    options: InfiniteQueryOptions<C>,
    item_key: Option<fn(&Item) -> u64>,
    make_args: impl Fn(Option<C>) -> P::Args + 'static,
    extract_page: impl Fn(&P::Output) -> InfinitePage<Item, C> + 'static,
    before_driver: impl FnOnce(UseInfiniteQuery<P, Item, C>),
) -> UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let bridge = consume_bridge();
    let owner_scope = current_scope_id();
    let trigger = Trigger::new();
    let initial_cursor = options.initial_cursor.clone();
    let query_opts = options.query_options;
    let initial_enabled = query_opts.enabled;
    let initial_clear_epoch = bridge.client().clear_epoch();
    let mut store = InfinitePageStore::new(options);
    if let Some(key_fn) = item_key {
        store = store.with_item_key(key_fn);
    }

    let make_args: MakeArgsFn<C, P::Args> = Rc::new(make_args);
    let extract_page: ExtractPageFn<P::Output, Item, C> = Rc::new(extract_page);
    let mut retained = Vec::new();

    if bridge.client().mode() == QueryMode::Ssr && initial_enabled {
        let args = (make_args)(initial_cursor.clone());
        if let Ok(handle) = bridge.client().subscribe::<P>(&args, query_opts) {
            let snap = bridge.client().read::<P>(handle);
            if let Some(data) = snap.data {
                store.seed_initial_page((extract_page)(data.as_ref()));
                let slot_trigger = bridge.acquire_slot_trigger(handle.slot, snap.data_version);
                retained.push(RetainedSlot {
                    cursor: initial_cursor,
                    handle,
                    slot_trigger,
                    last_data_ver: snap.data_version,
                    last_inv_ver: snap.invalidation_version,
                    refresh_task: None,
                });
            } else {
                bridge.client().unsubscribe(handle);
            }
        }
    }

    let state = StoredValue::new(InfiniteHookState::<P, Item, C> {
        bridge: bridge.clone(),
        owner_scope,
        trigger,
        enabled: initial_enabled,
        last_clear_epoch: initial_clear_epoch,
        needs_clear_reload: false,
        store,
        make_args,
        extract_page,
        retained,
        next_task: None,
        prev_task: None,
        refetch_task: None,
        poll_task: None,
    });

    on_cleanup(move || {
        if let Ok((bridge, tasks, retained, was_enabled, trig)) = state.try_write(|st| {
            st.store.cancel_in_flight();
            let retained: Vec<RetainedSlot<C>> = core::mem::take(&mut st.retained);
            (
                st.bridge.clone(),
                st.take_all_tasks(),
                retained,
                st.enabled,
                st.trigger,
            )
        }) {
            for task in tasks {
                task.cancel();
            }
            release_retained_slots(&bridge, retained, was_enabled);
            trig.dispose();
        }
    });

    let handle = UseInfiniteQuery {
        state,
        _marker: PhantomData,
    };
    before_driver(handle);

    if bridge.client().mode() == QueryMode::Client {
        create_effect(move || {
            let Ok((bridge, owner_scope, trig, slot_trigs)) = state.try_with(|st| {
                let trigs: Vec<Trigger> = st.retained.iter().map(|r| r.slot_trigger).collect();
                (st.bridge.clone(), st.owner_scope, st.trigger, trigs)
            }) else {
                return;
            };
            trig.track();
            bridge.clear_trigger().track();
            for st_trig in slot_trigs {
                st_trig.track();
            }

            untrack(|| {
                let cur_clear = bridge.client().clear_epoch();
                let mut cleared_tasks = Vec::new();
                let mut cleared_retained = Vec::new();
                let mut did_clear = false;
                let mut reload_after_clear = false;
                let mut release_was_enabled = false;
                let mut changed_data = false;
                let mut to_refresh: Vec<(Option<C>, QueryHandle)> = Vec::new();
                let _ = state.try_write(|st| {
                    if st.last_clear_epoch != cur_clear {
                        st.last_clear_epoch = cur_clear;
                        st.needs_clear_reload = false;
                        let _ = st.store.reset();
                        cleared_tasks = st.take_all_tasks();
                        cleared_retained = core::mem::take(&mut st.retained);
                        release_was_enabled = st.enabled;
                        reload_after_clear = st.enabled;
                        did_clear = true;
                        return;
                    }
                    if st.needs_clear_reload {
                        st.needs_clear_reload = false;
                        reload_after_clear =
                            st.enabled && st.store.page_count() == 0 && !st.store.is_fetching();
                        return;
                    }
                    if st.refetch_task.is_some() {
                        return;
                    }
                    let client = st.bridge.client();
                    let extract = Rc::clone(&st.extract_page);
                    let enabled = st.enabled;
                    for slot in &mut st.retained {
                        let snap = client.read::<P>(slot.handle);
                        if snap.data_version != slot.last_data_ver {
                            slot.last_data_ver = snap.data_version;
                            if let Some(data) = snap.data {
                                let page = (extract)(data.as_ref());
                                if st.store.replace_page_in_place(&slot.cursor, page) {
                                    changed_data = true;
                                }
                            }
                        }
                        if enabled
                            && snap.is_invalidated
                            && !snap.is_fetching
                            && slot.last_inv_ver != snap.invalidation_version
                            && snap.completed_invalidation_version != snap.invalidation_version
                        {
                            slot.last_inv_ver = snap.invalidation_version;
                            to_refresh.push((slot.cursor.clone(), slot.handle));
                        }
                    }
                });
                if did_clear {
                    for task in cleared_tasks {
                        task.cancel();
                    }
                    release_retained_slots(&bridge, cleared_retained, release_was_enabled);
                    trig.notify();
                    if reload_after_clear {
                        run_edge_fetch(state, PageDirection::Next);
                    }
                    reconcile_infinite_poll_task(state);
                    return;
                }
                if reload_after_clear {
                    run_edge_fetch(state, PageDirection::Next);
                    reconcile_infinite_poll_task(state);
                    return;
                }
                if changed_data {
                    trig.notify();
                }
                for (cur, handle) in to_refresh {
                    let client = bridge.client().clone();
                    let sleep = bridge.sleep_handle();
                    let task = spawn_in_scope(owner_scope, async move {
                        let _ = client
                            .fetch_handle_with_retry::<P, _, _>(handle, |ms| sleep.sleep_ms(ms))
                            .await;
                    });
                    let prev = state
                        .try_write(|st| {
                            st.retained
                                .iter_mut()
                                .find(|r| r.cursor == cur)
                                .and_then(|r| task.and_then(|t| r.refresh_task.replace(t)))
                        })
                        .ok()
                        .flatten();
                    if let Some(p) = prev {
                        p.cancel();
                    }
                }
                reconcile_infinite_poll_task(state);
            });
        });
    }

    if bridge.client().mode() == QueryMode::Client && initial_enabled {
        handle.fetch_next_page();
    }
    handle
}
