//! Reactive keyset/cursor infinite and windowed query hooks (`use_infinite_query`,
//! `use_infinite_query_with`, `UseInfiniteQuery`) backed by [`nativeview_query::InfinitePageStore`]
//! and integrated with [`QueryBridge`] slot triggers, retry backoff, invalidation/reconnect
//! refresh, sequential multi-page refetch window rebuilds, and deterministic cleanup.

use core::marker::PhantomData;
use std::collections::VecDeque;
use std::rc::Rc;

use nativeview_query::{
    InfinitePage, InfinitePageStore, InfiniteQueryOptions, InfiniteQuerySnapshot, PageDirection,
    QueryHandle, QueryMode, Shared,
};
use nativeview_reactive::{
    create_effect, current_scope_id, on_cleanup, spawn_in_scope, untrack, ScopeId, StoredValue,
    Task, Trigger,
};
use nativeview_rpc::{CborCodec, Procedure, Query, RpcCodec, RpcError, TransportError};

use crate::bridge::{consume_bridge, ErasedQueryClient, QueryBridge};

type MakeArgsFn<C, A> = Rc<dyn Fn(Option<C>) -> A>;
type ExtractPageFn<O, Item, C> = Rc<dyn Fn(&O) -> InfinitePage<Item, C>>;

/// RAII subscription guard ensuring cancelled futures never leak active `QueryClient` slots.
struct SubDropGuard {
    client: ErasedQueryClient,
    handle: Option<QueryHandle>,
}

impl SubDropGuard {
    fn new(client: ErasedQueryClient, handle: QueryHandle) -> Self {
        Self {
            client,
            handle: Some(handle),
        }
    }

    fn disarm(&mut self) -> Option<QueryHandle> {
        self.handle.take()
    }
}

impl Drop for SubDropGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.unsubscribe(handle);
        }
    }
}

struct RetainedSlot<C> {
    cursor: Option<C>,
    handle: QueryHandle,
    slot_trigger: Trigger,
    last_data_ver: u32,
    last_inv_ver: u64,
    refresh_task: Option<Task>,
}

struct InfiniteHookState<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    C: Clone + PartialEq + 'static,
{
    bridge: QueryBridge,
    owner_scope: ScopeId,
    trigger: Trigger,
    store: InfinitePageStore<Item, C, P::Error>,
    make_args: MakeArgsFn<C, P::Args>,
    extract_page: ExtractPageFn<P::Output, Item, C>,
    retained: Vec<RetainedSlot<C>>,
    next_task: Option<Task>,
    prev_task: Option<Task>,
    refetch_task: Option<Task>,
}

impl<P, Item, C> InfiniteHookState<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    C: Clone + PartialEq + 'static,
{
    fn take_all_tasks(&mut self) -> Vec<Task> {
        let mut out = Vec::new();
        if let Some(t) = self.next_task.take() { out.push(t); }
        if let Some(t) = self.prev_task.take() { out.push(t); }
        if let Some(t) = self.refetch_task.take() { out.push(t); }
        for slot in &mut self.retained {
            if let Some(t) = slot.refresh_task.take() { out.push(t); }
        }
        out
    }

    fn take_retained_for_cursors(&mut self, cursors: &[Option<C>]) -> Vec<RetainedSlot<C>> {
        let mut out = Vec::new();
        for c in cursors {
            if let Some(pos) = self.retained.iter().position(|r| r.cursor == *c) {
                out.push(self.retained.swap_remove(pos));
            }
        }
        out
    }

    fn install_retained(&mut self, slot: RetainedSlot<C>) -> Option<RetainedSlot<C>> {
        if let Some(pos) = self.retained.iter().position(|r| r.cursor == slot.cursor) {
            Some(core::mem::replace(&mut self.retained[pos], slot))
        } else {
            self.retained.push(slot);
            None
        }
    }
}

fn release_retained_slots<C>(bridge: &QueryBridge, slots: Vec<RetainedSlot<C>>) {
    for mut s in slots {
        if let Some(task) = s.refresh_task.take() {
            task.cancel();
        }
        bridge.client().unsubscribe(s.handle);
        bridge.release_slot_trigger(s.handle.slot);
    }
}

/// `Copy` reactive handle returned by [`use_infinite_query`] and [`use_infinite_query_with`].
pub struct UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
{
    state: StoredValue<InfiniteHookState<P, Item, C>>,
    _marker: PhantomData<fn() -> (P, Item, C)>,
}

impl<P, Item, C> Clone for UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
{
    #[inline]
    fn clone(&self) -> Self { *self }
}

impl<P, Item, C> Copy for UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
{}

impl<P, Item, C> UseInfiniteQuery<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    fn track(&self) {
        let trig = self.state.with(|st| st.trigger);
        trig.track();
    }

    /// Reads the current [`InfiniteQuerySnapshot`] and tracks reactive updates.
    pub fn snapshot(&self) -> InfiniteQuerySnapshot<Item, C, P::Error> {
        self.track();
        self.state.with(|st| st.store.snapshot())
    }

    /// Zero-allocation borrowed read over the retained pages deque.
    pub fn with_pages<R>(&self, f: impl FnOnce(&VecDeque<Shared<InfinitePage<Item, C>>>) -> R) -> R {
        self.track();
        self.state.with(|st| f(st.store.retained_pages()))
    }

    /// Returns currently retained pages in display order (zero item clones via [`Shared`]).
    pub fn pages(&self) -> Vec<Shared<InfinitePage<Item, C>>> { self.snapshot().pages }
    /// Returns the number of currently retained pages without allocating.
    #[inline] pub fn page_count(&self) -> usize { self.track(); self.state.with(|st| st.store.page_count()) }
    /// Returns the number of live retained-page `QueryClient` subscriptions (zero allocations).
    #[inline] pub fn retained_subscription_count(&self) -> usize { self.state.with(|st| st.retained.len()) }
    /// Returns deduplicated flattened items across all currently retained pages.
    pub fn items(&self) -> Vec<Item> where Item: Clone { self.snapshot().flattened_items() }
    /// Returns the latest server-reported total count across all pages without allocating.
    #[inline] pub fn total_count(&self) -> Option<u64> { self.track(); self.state.with(|st| st.store.total_count()) }
    /// Returns `true` when another forward page can be fetched (zero allocations).
    #[inline] pub fn has_next_page(&self) -> bool { self.track(); self.state.with(|st| st.store.has_next_page()) }
    /// Returns `true` when another backward page can be fetched (zero allocations).
    #[inline] pub fn has_previous_page(&self) -> bool { self.track(); self.state.with(|st| st.store.has_previous_page()) }
    /// Returns `true` while any page fetch is in flight (zero allocations).
    #[inline] pub fn is_fetching(&self) -> bool { self.track(); self.state.with(|st| st.store.is_fetching()) }
    /// Returns `true` while a forward `fetch_next_page` request is in flight (zero allocations).
    #[inline] pub fn is_fetching_next_page(&self) -> bool { self.track(); self.state.with(|st| st.store.is_fetching_next_page()) }
    /// Returns `true` while a backward `fetch_previous_page` request is in flight (zero allocs).
    #[inline] pub fn is_fetching_previous_page(&self) -> bool { self.track(); self.state.with(|st| st.store.is_fetching_previous_page()) }
    /// Returns the most recent page fetch error, if any (zero allocations on `None`).
    #[inline] pub fn error(&self) -> Option<Shared<RpcError<P::Error>>> { self.track(); self.state.with(|st| st.store.error_ref().map(Shared::clone)) }

    /// Fetches the next forward page using the trailing page's `next_cursor`.
    pub fn fetch_next_page(&self) { self.trigger_edge_fetch(PageDirection::Next); }
    /// Fetches the previous backward page using `previous_cursor` or evicted cursor history.
    pub fn fetch_previous_page(&self) { self.trigger_edge_fetch(PageDirection::Previous); }
    /// Sequentially rebuilds the retained window from `initial_cursor` (preserving page count).
    pub fn refetch(&self) { self.trigger_refetch_window(); }

    /// Cancels all in-flight fetches, releases all retained slot triggers/subscriptions, and clears
    /// accumulated pages, cursors, and errors.
    pub fn reset(&self) {
        let Ok((bridge, tasks, retained, trig)) = self.state.try_write(|st| {
            let _ = st.store.reset();
            let retained: Vec<RetainedSlot<C>> = st.retained.drain(..).collect();
            (st.bridge.clone(), st.take_all_tasks(), retained, st.trigger)
        }) else { return; };
        for task in tasks { task.cancel(); }
        release_retained_slots(&bridge, retained);
        trig.notify();
    }

    fn trigger_edge_fetch(&self, direction: PageDirection) {
        let Ok(prep) = self.state.try_write(|st| {
            if st.bridge.client().mode() == QueryMode::Ssr { return None; }
            let (ticket, cursor) = st.store.begin_fetch(direction)?;
            let args = (st.make_args)(cursor.clone());
            Some((
                st.bridge.clone(),
                st.owner_scope,
                st.trigger,
                st.store.options().query_options,
                Rc::clone(&st.extract_page),
                ticket,
                cursor,
                args,
            ))
        }) else { return; };
        let Some((bridge, owner_scope, trig, query_opts, extract_page, ticket, cursor, args)) = prep else { return; };
        trig.notify();

        let state = self.state;
        let client = bridge.client().clone();
        let sleep = bridge.sleep_handle();
        let task = spawn_in_scope(owner_scope, async move {
            let (outcome, mut sub_guard) = match client.subscribe::<P>(&args, query_opts) {
                Ok(handle) => {
                    let guard = SubDropGuard::new(client.clone(), handle);
                    let res = client.fetch_handle_with_retry::<P, _, _>(handle, |ms| sleep.sleep_ms(ms)).await;
                    (res, Some(guard))
                }
                Err(codec_err) => (Err(Shared::new(RpcError::Codec(codec_err))), None),
            };

            let mut to_release: Vec<RetainedSlot<C>> = Vec::new();
            let updated = state.try_write(|st| {
                match direction {
                    PageDirection::Next => st.next_task = None,
                    PageDirection::Previous => st.prev_task = None,
                    PageDirection::Refetch => st.refetch_task = None,
                }
                match outcome {
                    Ok(Some(output)) => {
                        let page = (extract_page)(output.as_ref());
                        let (changed, evicted) = st.store.commit_page_tracking_evictions(&ticket, page);
                        if changed {
                            to_release.extend(st.take_retained_for_cursors(&evicted));
                            let page_retained =
                                st.store.retained_pages().iter().any(|p| p.cursor == cursor);
                            if st.store.error_ref().is_none()
                                && page_retained
                                && let Some(mut guard) = sub_guard.take()
                                && let Some(h) = guard.disarm()
                            {
                                let snap = client.read::<P>(h);
                                let slot_trigger = bridge.acquire_slot_trigger(h.slot, snap.data_version);
                                if let Some(old) = st.install_retained(RetainedSlot {
                                    cursor,
                                    handle: h,
                                    slot_trigger,
                                    last_data_ver: snap.data_version,
                                    last_inv_ver: snap.invalidation_version,
                                    refresh_task: None,
                                }) {
                                    to_release.push(old);
                                }
                            }
                        }
                        changed
                    }
                    Ok(None) => st.store.commit_error(
                        &ticket,
                        Shared::new(RpcError::Transport(TransportError::cancelled("page fetch cancelled"))),
                    ),
                    Err(err) => st.store.commit_error(&ticket, err),
                }
            }).unwrap_or(false);

            drop(sub_guard);
            release_retained_slots(&bridge, to_release);
            if updated { trig.notify(); }
        });

        let prev = self.state.try_write(|st| {
            let slot = match direction {
                PageDirection::Next => &mut st.next_task,
                PageDirection::Previous => &mut st.prev_task,
                PageDirection::Refetch => &mut st.refetch_task,
            };
            task.and_then(|t| slot.replace(t))
        }).ok().flatten();
        if let Some(p) = prev { p.cancel(); }
    }

    fn trigger_refetch_window(&self) {
        let Ok(prep) = self.state.try_write(|st| {
            if st.bridge.client().mode() == QueryMode::Ssr { return None; }
            let target_pages = st.store.page_count().max(1);
            let (ticket, first_cursor) = st.store.begin_fetch(PageDirection::Refetch)?;
            let superseded = st.take_all_tasks();
            Some((
                st.bridge.clone(),
                st.owner_scope,
                st.trigger,
                st.store.options().query_options,
                Rc::clone(&st.make_args),
                Rc::clone(&st.extract_page),
                ticket,
                first_cursor,
                target_pages,
                superseded,
            ))
        }) else { return; };
        let Some((bridge, owner_scope, trig, query_opts, make_args, extract_page, ticket, first_cursor, target_pages, superseded)) = prep else { return; };
        for t in superseded { t.cancel(); }
        trig.notify();

        let state = self.state;
        let client = bridge.client().clone();
        let sleep = bridge.sleep_handle();
        let task = spawn_in_scope(owner_scope, async move {
            let mut rebuilt_pages: Vec<InfinitePage<Item, C>> = Vec::with_capacity(target_pages);
            let mut guards: Vec<(Option<C>, SubDropGuard, Option<u32>)> =
                Vec::with_capacity(target_pages);
            let mut refetch_vers: std::collections::HashMap<QueryHandle, u32> =
                std::collections::HashMap::new();
            let mut next_cursor = Some(first_cursor);
            let mut fetch_err: Option<Shared<RpcError<P::Error>>> = None;

            for _ in 0..target_pages {
                let Some(cur) = next_cursor.take() else { break; };
                let args = (make_args)(cur.clone());
                let handle = match client.subscribe::<P>(&args, query_opts) {
                    Ok(h) => h,
                    Err(e) => { fetch_err = Some(Shared::new(RpcError::Codec(e))); break; }
                };
                let guard = SubDropGuard::new(client.clone(), handle);
                match client
                    .fetch_handle_outcome_with_retry::<P, _, _>(handle, |ms| sleep.sleep_ms(ms))
                    .await
                {
                    Ok(outcome) => {
                        let Some(output) = outcome.data else {
                            fetch_err = Some(Shared::new(RpcError::Transport(
                                TransportError::cancelled("refetch cancelled"),
                            )));
                            break;
                        };
                        // Trust the fetch lifecycle's exact `committed_version`: ONLY fetches whose
                        // own completion actually committed to the slot record a refetch-owned
                        // version (never misclassifying an external `set_query_data` that
                        // superseded this fetch in flight!).
                        if let Some(v) = outcome.committed_version {
                            refetch_vers.insert(handle, v);
                        }
                        let page = (extract_page)(output.as_ref());
                        let next = page.next_cursor.clone();
                        rebuilt_pages.push(page);
                        guards.push((cur, guard, outcome.committed_version));
                        next_cursor = next.map(Some);
                    }
                    Err(err) => { fetch_err = Some(err); break; }
                }
            }

            let mut to_release: Vec<RetainedSlot<C>> = Vec::new();
            let updated = state.try_write(|st| {
                let extract = Rc::clone(&st.extract_page);
                if let Some(err) = fetch_err {
                    // Only suppress versions written by this failed refetch; reconcile any
                    // independent concurrent external cache writes (e.g. `set_query_data`)!
                    for slot in &mut st.retained {
                        let snap = client.read::<P>(slot.handle);
                        if refetch_vers.get(&slot.handle) == Some(&snap.data_version) {
                            slot.last_data_ver = snap.data_version;
                        } else if snap.data_version != slot.last_data_ver {
                            slot.last_data_ver = snap.data_version;
                            if let Some(data) = snap.data {
                                let _ = st.store.replace_page_in_place(&slot.cursor, (extract)(data.as_ref()));
                            }
                        }
                    }
                    st.refetch_task = None;
                    return st.store.commit_error(&ticket, err);
                }
                let (changed, _evicted) = st.store.commit_refetch_window(&ticket, rebuilt_pages);
                if changed && st.store.error_ref().is_none() {
                    to_release.extend(st.retained.drain(..));
                    for (cur, mut guard, committed_ver) in guards.drain(..) {
                        let page_retained =
                            st.store.retained_pages().iter().any(|p| p.cursor == cur);
                        if page_retained && let Some(h) = guard.disarm() {
                            let snap = client.read::<P>(h);
                            // Reconcile any concurrent external write that landed while this or a
                            // later page was still fetching!
                            if committed_ver != Some(snap.data_version)
                                && let Some(data) = snap.data
                            {
                                let _ = st.store.replace_page_in_place(&cur, (extract)(data.as_ref()));
                            }
                            let slot_trigger = bridge.acquire_slot_trigger(h.slot, snap.data_version);
                            st.retained.push(RetainedSlot {
                                cursor: cur,
                                handle: h,
                                slot_trigger,
                                last_data_ver: snap.data_version,
                                last_inv_ver: snap.invalidation_version,
                                refresh_task: None,
                            });
                        }
                    }
                } else {
                    for slot in &mut st.retained {
                        let snap = client.read::<P>(slot.handle);
                        if refetch_vers.get(&slot.handle) == Some(&snap.data_version) {
                            slot.last_data_ver = snap.data_version;
                        } else if snap.data_version != slot.last_data_ver {
                            slot.last_data_ver = snap.data_version;
                            if let Some(data) = snap.data {
                                let _ = st.store.replace_page_in_place(&slot.cursor, (extract)(data.as_ref()));
                            }
                        }
                    }
                }
                st.refetch_task = None;
                changed
            }).unwrap_or(false);

            drop(guards);
            release_retained_slots(&bridge, to_release);
            if updated { trig.notify(); }
        });

        let prev = self.state.try_write(|st| task.and_then(|t| st.refetch_task.replace(t))).ok().flatten();
        if let Some(p) = prev { p.cancel(); }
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
    use_infinite_query_with(InfiniteQueryOptions::default(), None, make_args, extract_page)
}

/// Subscribes the current reactive scope to a keyset/cursor infinite/windowed query integrated
/// with [`QueryBridge`] slot triggers, retry backoff, invalidation/reconnect refresh, and SSR.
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
    let bridge = consume_bridge();
    let owner_scope = current_scope_id();
    let trigger = Trigger::new();
    let initial_cursor = options.initial_cursor.clone();
    let query_opts = options.query_options;
    let mut store = InfinitePageStore::new(options);
    if let Some(key_fn) = item_key { store = store.with_item_key(key_fn); }

    let make_args: MakeArgsFn<C, P::Args> = Rc::new(make_args);
    let extract_page: ExtractPageFn<P::Output, Item, C> = Rc::new(extract_page);
    let mut retained = Vec::new();

    if bridge.client().mode() == QueryMode::Ssr {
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
        store,
        make_args,
        extract_page,
        retained,
        next_task: None,
        prev_task: None,
        refetch_task: None,
    });

    // Observe all retained page QueryBridge slot triggers for external `set_query_data`,
    // tag/wildcard invalidations, focus/reconnect refetches, and multi-tab sync updates.
    if bridge.client().mode() == QueryMode::Client {
        create_effect(move || {
            let Ok((bridge, owner_scope, trig, slot_trigs)) = state.try_with(|st| {
                let trigs: Vec<Trigger> = st.retained.iter().map(|r| r.slot_trigger).collect();
                (st.bridge.clone(), st.owner_scope, st.trigger, trigs)
            }) else { return; };
            trig.track();
            for st_trig in slot_trigs { st_trig.track(); }

            untrack(|| {
                let mut changed_data = false;
                let mut to_refresh: Vec<(Option<C>, QueryHandle)> = Vec::new();
                let _ = state.try_write(|st| {
                    // Suppress partial slot observations while a multi-page refetch is staging so
                    // failing page N never exposes mixed new-page-0 + old-page-N in the window!
                    if st.refetch_task.is_some() {
                        return;
                    }
                    let client = st.bridge.client();
                    let extract = Rc::clone(&st.extract_page);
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
                        if snap.is_invalidated
                            && !snap.is_fetching
                            && slot.last_inv_ver != snap.invalidation_version
                            && snap.completed_invalidation_version != snap.invalidation_version
                        {
                            slot.last_inv_ver = snap.invalidation_version;
                            to_refresh.push((slot.cursor.clone(), slot.handle));
                        }
                    }
                });
                if changed_data { trig.notify(); }
                for (cur, handle) in to_refresh {
                    let client = bridge.client().clone();
                    let sleep = bridge.sleep_handle();
                    let task = spawn_in_scope(owner_scope, async move {
                        let _ = client.fetch_handle_with_retry::<P, _, _>(handle, |ms| sleep.sleep_ms(ms)).await;
                    });
                    let prev = state.try_write(|st| {
                        st.retained.iter_mut().find(|r| r.cursor == cur)
                            .and_then(|r| task.and_then(|t| r.refresh_task.replace(t)))
                    }).ok().flatten();
                    if let Some(p) = prev { p.cancel(); }
                }
            });
        });
    }

    on_cleanup(move || {
        if let Ok((bridge, tasks, retained, trig)) = state.try_write(|st| {
            st.store.cancel_in_flight();
            let retained: Vec<RetainedSlot<C>> = st.retained.drain(..).collect();
            (st.bridge.clone(), st.take_all_tasks(), retained, st.trigger)
        }) {
            for task in tasks { task.cancel(); }
            release_retained_slots(&bridge, retained);
            trig.dispose();
        }
    });

    let handle = UseInfiniteQuery { state, _marker: PhantomData };
    if bridge.client().mode() == QueryMode::Client {
        handle.fetch_next_page();
    }
    handle
}
