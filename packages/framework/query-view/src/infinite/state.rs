//! Internal state, RAII subscription guard, retained-slot management, and async page-fetch
//! runners for [`super::UseInfiniteQuery`].

use std::rc::Rc;

use nativeview_query::{
    InfinitePage, InfinitePageStore, PageDirection, QueryHandle, QueryMode, Shared,
};
use nativeview_reactive::{spawn_in_scope, ScopeId, StoredValue, Task, Trigger};
use nativeview_rpc::{CborCodec, Procedure, Query, RpcCodec, RpcError, TransportError};

use crate::bridge::{ErasedQueryClient, QueryBridge};

pub(super) type MakeArgsFn<C, A> = Rc<dyn Fn(Option<C>) -> A>;
pub(super) type ExtractPageFn<O, Item, C> = Rc<dyn Fn(&O) -> InfinitePage<Item, C>>;

/// RAII subscription guard ensuring cancelled futures never leak active `QueryClient` slots.
pub(super) struct SubDropGuard {
    client: ErasedQueryClient,
    handle: Option<QueryHandle>,
    was_enabled: bool,
}

impl SubDropGuard {
    pub(super) fn new(client: ErasedQueryClient, handle: QueryHandle, was_enabled: bool) -> Self {
        Self {
            client,
            handle: Some(handle),
            was_enabled,
        }
    }

    pub(super) fn disarm(&mut self) -> Option<QueryHandle> {
        self.handle.take()
    }
}

impl Drop for SubDropGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.unsubscribe_with_enabled(handle, self.was_enabled);
        }
    }
}

pub(super) struct RetainedSlot<C> {
    pub(super) cursor: Option<C>,
    pub(super) handle: QueryHandle,
    pub(super) slot_trigger: Trigger,
    pub(super) last_data_ver: u32,
    pub(super) last_inv_ver: u64,
    pub(super) refresh_task: Option<Task>,
}

pub(super) struct InfiniteHookState<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    C: Clone + PartialEq + 'static,
{
    pub(super) bridge: QueryBridge,
    pub(super) owner_scope: ScopeId,
    pub(super) trigger: Trigger,
    pub(super) enabled: bool,
    pub(super) last_clear_epoch: u64,
    pub(super) needs_clear_reload: bool,
    pub(super) store: InfinitePageStore<Item, C, P::Error>,
    pub(super) make_args: MakeArgsFn<C, P::Args>,
    pub(super) extract_page: ExtractPageFn<P::Output, Item, C>,
    pub(super) retained: Vec<RetainedSlot<C>>,
    pub(super) next_task: Option<Task>,
    pub(super) prev_task: Option<Task>,
    pub(super) refetch_task: Option<Task>,
    pub(super) poll_task: Option<(u64, u64, Task)>,
}

impl<P, Item, C> InfiniteHookState<P, Item, C>
where
    P: Procedure<Effect = Query> + 'static,
    C: Clone + PartialEq + 'static,
{
    pub(super) fn take_fetch_tasks(&mut self) -> Vec<Task> {
        let mut out = Vec::new();
        if let Some(t) = self.next_task.take() {
            out.push(t);
        }
        if let Some(t) = self.prev_task.take() {
            out.push(t);
        }
        if let Some(t) = self.refetch_task.take() {
            out.push(t);
        }
        for slot in &mut self.retained {
            if let Some(t) = slot.refresh_task.take() {
                out.push(t);
            }
        }
        out
    }

    pub(super) fn take_all_tasks(&mut self) -> Vec<Task> {
        let mut out = self.take_fetch_tasks();
        if let Some((_, _, t)) = self.poll_task.take() {
            out.push(t);
        }
        out
    }

    pub(super) fn take_retained_for_cursors(
        &mut self,
        cursors: &[Option<C>],
    ) -> Vec<RetainedSlot<C>> {
        let mut out = Vec::new();
        for c in cursors {
            if let Some(pos) = self.retained.iter().position(|r| r.cursor == *c) {
                out.push(self.retained.swap_remove(pos));
            }
        }
        out
    }

    pub(super) fn install_retained(&mut self, slot: RetainedSlot<C>) -> Option<RetainedSlot<C>> {
        if let Some(pos) = self.retained.iter().position(|r| r.cursor == slot.cursor) {
            Some(core::mem::replace(&mut self.retained[pos], slot))
        } else {
            self.retained.push(slot);
            None
        }
    }
}

pub(super) fn release_retained_slots<C>(
    bridge: &QueryBridge,
    slots: Vec<RetainedSlot<C>>,
    was_enabled: bool,
) {
    for mut s in slots {
        if let Some(task) = s.refresh_task.take() {
            task.cancel();
        }
        bridge
            .client()
            .unsubscribe_with_enabled(s.handle, was_enabled);
        bridge.release_slot_trigger(s.handle.slot);
    }
}

pub(super) fn sync_clear_if_needed<P, Item, C>(state: StoredValue<InfiniteHookState<P, Item, C>>)
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
{
    let cur_clear = state.with(|st| st.bridge.client().clear_epoch());
    let stale = state.with(|st| st.last_clear_epoch != cur_clear);
    if !stale {
        return;
    }
    let Ok((bridge, tasks, retained, was_enabled)) = state.try_write(|st| {
        st.last_clear_epoch = cur_clear;
        st.needs_clear_reload = st.enabled;
        let _ = st.store.reset();
        let retained: Vec<RetainedSlot<C>> = core::mem::take(&mut st.retained);
        (st.bridge.clone(), st.take_all_tasks(), retained, st.enabled)
    }) else {
        return;
    };
    for task in tasks {
        task.cancel();
    }
    release_retained_slots(&bridge, retained, was_enabled);
}

pub(super) fn run_edge_fetch<P, Item, C>(
    state: StoredValue<InfiniteHookState<P, Item, C>>,
    direction: PageDirection,
) where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    sync_clear_if_needed(state);
    let Ok(prep) = state.try_write(|st| {
        if st.bridge.client().mode() == QueryMode::Ssr {
            return None;
        }
        let (ticket, cursor) = st.store.begin_fetch(direction)?;
        let args = (st.make_args)(cursor.clone());
        let query_opts = st.store.options().query_options.enabled(st.enabled);
        Some((
            st.bridge.clone(),
            st.owner_scope,
            st.trigger,
            query_opts,
            Rc::clone(&st.extract_page),
            ticket,
            cursor,
            args,
        ))
    }) else {
        return;
    };
    let Some((bridge, owner_scope, trig, query_opts, extract_page, ticket, cursor, args)) = prep
    else {
        return;
    };
    trig.notify();

    let client = bridge.client().clone();
    let sleep = bridge.sleep_handle();
    let task = spawn_in_scope(owner_scope, async move {
        let (outcome, mut sub_guard) = match client.subscribe::<P>(&args, query_opts) {
            Ok(handle) => {
                let guard = SubDropGuard::new(client.clone(), handle, query_opts.enabled);
                let res = client
                    .fetch_handle_with_retry::<P, _, _>(handle, |ms| sleep.sleep_ms(ms))
                    .await;
                (res, Some(guard))
            }
            Err(codec_err) => (Err(Shared::new(RpcError::Codec(codec_err))), None),
        };

        let mut to_release: Vec<RetainedSlot<C>> = Vec::new();
        let mut release_was_enabled = query_opts.enabled;
        let updated = state
            .try_write(|st| {
                release_was_enabled = st.enabled;
                match direction {
                    PageDirection::Next => st.next_task = None,
                    PageDirection::Previous => st.prev_task = None,
                    PageDirection::Refetch => st.refetch_task = None,
                }
                match outcome {
                    Ok(Some(output)) => {
                        let page = (extract_page)(output.as_ref());
                        let (changed, evicted) =
                            st.store.commit_page_tracking_evictions(&ticket, page);
                        if changed {
                            to_release.extend(st.take_retained_for_cursors(&evicted));
                            let page_retained =
                                st.store.retained_pages().iter().any(|p| p.cursor == cursor);
                            if st.store.error_ref().is_none()
                                && page_retained
                                && let Some(mut guard) = sub_guard.take()
                                && let Some(h) = guard.disarm()
                            {
                                client.adjust_slot_enabled(h, query_opts.enabled, st.enabled);
                                let snap = client.read::<P>(h);
                                let slot_trigger =
                                    bridge.acquire_slot_trigger(h.slot, snap.data_version);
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
                        Shared::new(RpcError::Transport(TransportError::cancelled(
                            "page fetch cancelled",
                        ))),
                    ),
                    Err(err) => st.store.commit_error(&ticket, err),
                }
            })
            .unwrap_or(false);

        drop(sub_guard);
        release_retained_slots(&bridge, to_release, release_was_enabled);
        if updated {
            trig.notify();
        }
    });

    let prev = state
        .try_write(|st| {
            let slot = match direction {
                PageDirection::Next => &mut st.next_task,
                PageDirection::Previous => &mut st.prev_task,
                PageDirection::Refetch => &mut st.refetch_task,
            };
            task.and_then(|t| slot.replace(t))
        })
        .ok()
        .flatten();
    if let Some(p) = prev {
        p.cancel();
    }
}

pub(super) fn run_refetch_window<P, Item, C>(state: StoredValue<InfiniteHookState<P, Item, C>>)
where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    sync_clear_if_needed(state);
    let Ok(prep) = state.try_write(|st| {
        if st.bridge.client().mode() == QueryMode::Ssr {
            return None;
        }
        let target_pages = st.store.page_count().max(1);
        let (ticket, first_cursor) = st.store.begin_fetch(PageDirection::Refetch)?;
        let superseded = st.take_fetch_tasks();
        let query_opts = st.store.options().query_options.enabled(st.enabled);
        Some((
            st.bridge.clone(),
            st.owner_scope,
            st.trigger,
            query_opts,
            Rc::clone(&st.make_args),
            Rc::clone(&st.extract_page),
            ticket,
            first_cursor,
            target_pages,
            superseded,
        ))
    }) else {
        return;
    };
    let Some((
        bridge,
        owner_scope,
        trig,
        query_opts,
        make_args,
        extract_page,
        ticket,
        first_cursor,
        target_pages,
        superseded,
    )) = prep
    else {
        return;
    };
    for t in superseded {
        t.cancel();
    }
    trig.notify();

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
            let Some(cur) = next_cursor.take() else {
                break;
            };
            let args = (make_args)(cur.clone());
            let handle = match client.subscribe::<P>(&args, query_opts) {
                Ok(h) => h,
                Err(e) => {
                    fetch_err = Some(Shared::new(RpcError::Codec(e)));
                    break;
                }
            };
            let guard = SubDropGuard::new(client.clone(), handle, query_opts.enabled);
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
                    if let Some(v) = outcome.committed_version {
                        refetch_vers.insert(handle, v);
                    }
                    let page = (extract_page)(output.as_ref());
                    let next = page.next_cursor.clone();
                    rebuilt_pages.push(page);
                    guards.push((cur, guard, outcome.committed_version));
                    next_cursor = next.map(Some);
                }
                Err(err) => {
                    fetch_err = Some(err);
                    break;
                }
            }
        }

        let mut to_release: Vec<RetainedSlot<C>> = Vec::new();
        let mut release_was_enabled = query_opts.enabled;
        let updated = state
            .try_write(|st| {
                release_was_enabled = st.enabled;
                let extract = Rc::clone(&st.extract_page);
                if let Some(err) = fetch_err {
                    reconcile_retained_external_writes::<P, Item, C>(
                        &client,
                        &mut st.retained,
                        &mut st.store,
                        &refetch_vers,
                        &extract,
                    );
                    st.refetch_task = None;
                    return st.store.commit_error(&ticket, err);
                }
                let (changed, _evicted) = st.store.commit_refetch_window(&ticket, rebuilt_pages);
                if changed && st.store.error_ref().is_none() {
                    to_release.append(&mut st.retained);
                    for (cur, mut guard, committed_ver) in guards.drain(..) {
                        let page_retained =
                            st.store.retained_pages().iter().any(|p| p.cursor == cur);
                        if page_retained && let Some(h) = guard.disarm() {
                            client.adjust_slot_enabled(h, query_opts.enabled, st.enabled);
                            let snap = client.read::<P>(h);
                            if committed_ver != Some(snap.data_version)
                                && let Some(data) = snap.data
                            {
                                let _ = st
                                    .store
                                    .replace_page_in_place(&cur, (extract)(data.as_ref()));
                            }
                            let slot_trigger =
                                bridge.acquire_slot_trigger(h.slot, snap.data_version);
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
                    reconcile_retained_external_writes::<P, Item, C>(
                        &client,
                        &mut st.retained,
                        &mut st.store,
                        &refetch_vers,
                        &extract,
                    );
                }
                st.refetch_task = None;
                changed
            })
            .unwrap_or(false);

        drop(guards);
        release_retained_slots(&bridge, to_release, release_was_enabled);
        if updated {
            trig.notify();
        }
    });

    let prev = state
        .try_write(|st| task.and_then(|t| st.refetch_task.replace(t)))
        .ok()
        .flatten();
    if let Some(p) = prev {
        p.cancel();
    }
}

fn reconcile_retained_external_writes<P, Item, C>(
    client: &ErasedQueryClient,
    retained: &mut [RetainedSlot<C>],
    store: &mut InfinitePageStore<Item, C, P::Error>,
    refetch_vers: &std::collections::HashMap<QueryHandle, u32>,
    extract: &ExtractPageFn<P::Output, Item, C>,
) where
    P: Procedure<Effect = Query> + 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    for slot in retained {
        let snap = client.read::<P>(slot.handle);
        if refetch_vers.get(&slot.handle) == Some(&snap.data_version) {
            slot.last_data_ver = snap.data_version;
        } else if snap.data_version != slot.last_data_ver {
            slot.last_data_ver = snap.data_version;
            if let Some(data) = snap.data {
                let _ = store.replace_page_in_place(&slot.cursor, (extract)(data.as_ref()));
            }
        }
    }
}

pub(super) fn reconcile_infinite_poll_task<P, Item, C>(
    state: StoredValue<InfiniteHookState<P, Item, C>>,
) where
    P: Procedure<Effect = Query> + 'static,
    Item: 'static,
    C: Clone + PartialEq + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let desired = state
        .try_with(|st| {
            if !st.enabled || st.bridge.client().mode() != QueryMode::Client {
                return None;
            }
            let interval_ms = st.store.options().query_options.poll_interval_ms.filter(|&ms| ms > 0)?;
            let clear_epoch = st.bridge.client().clear_epoch();
            Some((interval_ms, clear_epoch, st.bridge.clone(), st.owner_scope))
        })
        .ok()
        .flatten();

    let Some((interval_ms, clear_epoch, bridge, owner_scope)) = desired else {
        let old = state
            .try_write(|st| st.poll_task.take().map(|(_, _, t)| t))
            .ok()
            .flatten();
        if let Some(task) = old {
            task.cancel();
        }
        return;
    };

    let already_running = state
        .try_with(|st| {
            st.poll_task
                .as_ref()
                .is_some_and(|(ms, ep, t)| *ms == interval_ms && *ep == clear_epoch && t.is_alive())
        })
        .unwrap_or(false);
    if already_running {
        return;
    }

    let sleep = bridge.sleep_handle();
    let task = spawn_in_scope(owner_scope, async move {
        loop {
            crate::bridge::sleep_u64_ms(&sleep, interval_ms).await;
            let action = state
                .try_with(|st| {
                    if !st.enabled || st.bridge.client().mode() != QueryMode::Client {
                        return None;
                    }
                    if st.bridge.client().clear_epoch() != clear_epoch {
                        return None;
                    }
                    if st.store.is_fetching() {
                        return Some(None);
                    }
                    Some(Some(st.store.page_count() > 0))
                })
                .ok()
                .flatten();
            match action {
                None => break,
                Some(None) => {}
                Some(Some(true)) => run_refetch_window(state),
                Some(Some(false)) => run_edge_fetch(state, PageDirection::Next),
            }
        }
    });

    let prev = state
        .try_write(|st| match task {
            Some(t) => st
                .poll_task
                .replace((interval_ms, clear_epoch, t))
                .map(|(_, _, old)| old),
            None => st.poll_task.take().map(|(_, _, old)| old),
        })
        .ok()
        .flatten();
    if let Some(old) = prev {
        old.cancel();
    }
}
