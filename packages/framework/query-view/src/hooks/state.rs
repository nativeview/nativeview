//! Internal state, slot binding, driver effect, and reader-scope suspense helpers for
//! [`super::UseQuery`].

use bytes::Bytes;
use nativeview_query::{
    BoundaryHookRecord, QueryHandle, QueryMode, QueryOptions, QuerySnapshot, Shared,
};
use nativeview_reactive::{
    create_effect, current_scope_id, on_cleanup, untrack, ScopeId, StoredValue, SuspendGuard, Task,
    Trigger,
};
use nativeview_rpc::{encode_args, CborCodec, CodecError, Procedure, Query, RpcCodec, RpcError};

use super::poll::{cancel_poll_task, normalized_poll_interval, reconcile_poll_task, PollTaskKey};
use crate::bridge::{consume_bridge, QueryBridge};
use crate::suspense::BoundaryQuerySet;

/// Bound cache slot owned by a [`super::UseQuery`] hook.
pub(super) struct BoundSlot {
    pub(super) handle: QueryHandle,
    pub(super) slot_trigger: Trigger,
    pub(super) encoded_args: Bytes,
}

/// Per-reader-scope suspense & boundary tracking entry so a hoisted `UseQuery` handle can be read
/// across sibling `QuerySuspense` boundaries or inside shorter-lived `ErrorBoundary` / `Show`
/// scopes without colliding or deadlocking when a reader scope unmounts.
pub(super) struct ReaderSuspenseEntry {
    pub(super) scope: ScopeId,
    pub(super) suspend_guard: Option<SuspendGuard>,
    pub(super) boundary_record: BoundaryHookRecord,
}

impl ReaderSuspenseEntry {
    pub(super) fn release(&mut self) -> Option<SuspendGuard> {
        self.boundary_record.release();
        self.suspend_guard.take()
    }
}

pub(super) struct QueryHookState<T, E> {
    pub(super) bridge: QueryBridge,
    pub(super) owner_scope: ScopeId,
    pub(super) bound: Option<BoundSlot>,
    pub(super) bind_error: Option<Shared<RpcError<E>>>,
    pub(super) rebind_trigger: Trigger,
    pub(super) options: QueryOptions,
    pub(super) enabled: bool,
    pub(super) last_clear_epoch: u64,
    pub(super) last_invalidation_ver: u64,
    pub(super) fetched_for_key: bool,
    pub(super) external_wait_seq: Option<u32>,
    pub(super) previous_data: Option<Shared<T>>,
    pub(super) readers: Vec<ReaderSuspenseEntry>,
    pub(super) poll_task: Option<(PollTaskKey, Task)>,
}

impl<T, E> QueryHookState<T, E> {
    pub(super) fn ensure_reader(&mut self, scope: ScopeId) -> (&mut ReaderSuspenseEntry, bool) {
        if let Some(pos) = self.readers.iter().position(|r| r.scope == scope) {
            (&mut self.readers[pos], false)
        } else {
            let idx = self.readers.len();
            self.readers.push(ReaderSuspenseEntry {
                scope,
                suspend_guard: None,
                boundary_record: BoundaryHookRecord::new(),
            });
            (&mut self.readers[idx], true)
        }
    }

    pub(super) fn record_in_boundary(
        &mut self,
        scope: ScopeId,
        set: BoundaryQuerySet,
        handle: QueryHandle,
    ) -> bool {
        let (entry, is_new) = self.ensure_reader(scope);
        entry.boundary_record.record(set, handle);
        is_new
    }

    pub(super) fn release_all_suspend_guards(&mut self) -> Vec<SuspendGuard> {
        self.readers
            .iter_mut()
            .filter_map(|r| r.suspend_guard.take())
            .collect()
    }

    pub(super) fn clear_readers_for_rebind(&mut self) -> Vec<SuspendGuard> {
        self.readers
            .iter_mut()
            .filter_map(ReaderSuspenseEntry::release)
            .collect()
    }

    pub(super) fn drain_all_readers(&mut self) -> Vec<SuspendGuard> {
        self.readers
            .drain(..)
            .filter_map(|mut e| e.release())
            .collect()
    }
}

/// Returns an empty pending [`QuerySnapshot`] for unbound (`None` args) dependent queries.
#[inline]
pub(super) fn empty_snapshot<T, E>() -> QuerySnapshot<T, E> {
    QuerySnapshot::empty()
}

/// Encodes `args`, subscribes on `bridge.client()`, acquires its slot trigger, and increments the
/// bridge's per-slot enabled count when `enabled` is `true`. Returns `Err(CodecError)` on encode
/// failure so hooks surface the error cleanly without panicking or silently going blank.
pub(super) fn bind_slot<P>(
    bridge: &QueryBridge,
    args: &P::Args,
    options: QueryOptions,
    enabled: bool,
) -> Result<(BoundSlot, u64), CodecError>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let encoded_args = encode_args::<P, CborCodec>(bridge.client().codec(), args)?;
    let handle = bridge.client().subscribe::<P>(args, options)?;
    let snap = bridge.client().read::<P>(handle);
    let slot_trigger = bridge.acquire_slot_trigger(handle.slot, snap.data_version);
    if enabled {
        bridge.inc_slot_enabled(handle.slot);
    }
    Ok((
        BoundSlot {
            handle,
            slot_trigger,
            encoded_args,
        },
        snap.invalidation_version,
    ))
}

/// Releases a previously bound slot (decrementing enabled count if `was_enabled`, unsubscribing
/// from `QueryClient` with exact `was_enabled`, and releasing the bridge's detached slot trigger).
pub(super) fn unbind_slot(bridge: &QueryBridge, old: BoundSlot, was_enabled: bool) {
    if was_enabled {
        bridge.dec_slot_enabled(old.handle.slot);
    }
    bridge
        .client()
        .unsubscribe_with_enabled(old.handle, was_enabled);
    bridge.release_slot_trigger(old.handle.slot);
}

pub(super) fn set_enabled_inner<T, E>(state: StoredValue<QueryHookState<T, E>>, enabled: bool) {
    let (bridge, handle_to_inc, handle_to_dec, old_guards, old_poll, rebind_trig) =
        state.with_mut(|st| {
            let cur_clear = st.bridge.client().clear_epoch();
            if st.last_clear_epoch != cur_clear {
                st.last_clear_epoch = cur_clear;
                st.previous_data = None;
            }
            if st.enabled == enabled {
                return (st.bridge.clone(), None, None, Vec::new(), None, None);
            }
            st.enabled = enabled;
            st.options.enabled = enabled;
            st.fetched_for_key = false;
            st.external_wait_seq = None;
            if enabled {
                let inc = st.bound.as_ref().map(|b| b.handle);
                (
                    st.bridge.clone(),
                    inc,
                    None,
                    Vec::new(),
                    None,
                    Some(st.rebind_trigger),
                )
            } else {
                let dec = st.bound.as_ref().map(|b| b.handle);
                let guards = st.release_all_suspend_guards();
                let poll = st.poll_task.take().map(|(_, t)| t);
                (
                    st.bridge.clone(),
                    None,
                    dec,
                    guards,
                    poll,
                    Some(st.rebind_trigger),
                )
            }
        });
    drop(old_guards);
    if let Some(task) = old_poll {
        task.cancel();
    }
    if let Some(handle) = handle_to_inc {
        bridge.client().adjust_slot_enabled(handle, false, true);
        bridge.inc_slot_enabled(handle.slot);
    }
    if let Some(handle) = handle_to_dec {
        bridge.client().adjust_slot_enabled(handle, true, false);
        bridge.dec_slot_enabled(handle.slot);
    }
    if let Some(trig) = rebind_trig {
        trig.notify();
    }
}

pub(super) fn rebind_option_ref_inner<P>(
    state: StoredValue<QueryHookState<P::Output, P::Error>>,
    args: Option<&P::Args>,
    options: QueryOptions,
) where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let bridge = state.with(|st| st.bridge.clone());
    let cur_clear = bridge.client().clear_epoch();
    let encoded_res = args.map(|a| encode_args::<P, CborCodec>(bridge.client().codec(), a));

    enum SameKeyAction {
        ContinueRebind,
        Noop,
        ToggleEnabled(bool),
        UpdatePoll(Option<Task>, Option<Trigger>),
    }
    let same_key = state.with_mut(|st| {
        if st.last_clear_epoch != cur_clear {
            st.last_clear_epoch = cur_clear;
            st.previous_data = None;
        }
        let unchanged = match (&st.bound, &encoded_res) {
            (None, None) if st.bind_error.is_none() => true,
            (Some(b), Some(Ok(enc))) => b.encoded_args == *enc,
            _ => false,
        };
        if !unchanged {
            return SameKeyAction::ContinueRebind;
        }
        if !options.keep_previous_data {
            st.previous_data = None;
        }
        let prev_enabled = st.enabled;
        let prev_poll = normalized_poll_interval(st.options);
        st.options = options;
        if prev_enabled != options.enabled {
            SameKeyAction::ToggleEnabled(options.enabled)
        } else if prev_poll != normalized_poll_interval(options) {
            SameKeyAction::UpdatePoll(
                st.poll_task.take().map(|(_, t)| t),
                st.enabled.then_some(st.rebind_trigger),
            )
        } else {
            SameKeyAction::Noop
        }
    });
    match same_key {
        SameKeyAction::Noop => return,
        SameKeyAction::ToggleEnabled(next) => {
            set_enabled_inner(state, next);
            return;
        }
        SameKeyAction::UpdatePoll(old_poll, trig) => {
            if let Some(task) = old_poll {
                task.cancel();
            }
            if let Some(trig) = trig {
                trig.notify();
            }
            return;
        }
        SameKeyAction::ContinueRebind => {}
    }

    let (old_bound, was_enabled, old_data, old_guards, old_poll, rebind_trig) =
        state.with_mut(|st| {
            let clear_fresh = st.last_clear_epoch == cur_clear;
            let prev = if options.keep_previous_data && clear_fresh {
                st.bound
                    .as_ref()
                    .and_then(|b| st.bridge.client().read::<P>(b.handle).data)
                    .or_else(|| st.previous_data.as_ref().map(Shared::clone))
            } else {
                None
            };
            let guards = st.clear_readers_for_rebind();
            let poll = st.poll_task.take().map(|(_, t)| t);
            (
                st.bound.take(),
                st.enabled,
                prev,
                guards,
                poll,
                st.rebind_trigger,
            )
        });
    drop(old_guards);
    if let Some(task) = old_poll {
        task.cancel();
    }

    let (bound, inv_ver, bind_error) = match (args, encoded_res) {
        (Some(a), Some(Ok(_))) => match bind_slot::<P>(&bridge, a, options, options.enabled) {
            Ok((b, v)) => (Some(b), v, None),
            Err(err) => (None, 0, Some(Shared::new(RpcError::Codec(err)))),
        },
        (Some(_), Some(Err(err))) => (None, 0, Some(Shared::new(RpcError::Codec(err)))),
        _ => (None, 0, None),
    };

    if let Some(old) = old_bound {
        unbind_slot(&bridge, old, was_enabled);
    }

    state.with_mut(|st| {
        st.bound = bound;
        st.bind_error = bind_error;
        st.options = options;
        st.enabled = options.enabled;
        st.last_clear_epoch = cur_clear;
        st.last_invalidation_ver = inv_ver;
        st.fetched_for_key = false;
        st.external_wait_seq = None;
        st.previous_data = old_data;
    });
    rebind_trig.notify();
}

pub(super) fn spawn_ssr_fetch<P>(bridge: QueryBridge, handle: QueryHandle, inv_ver: u64)
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let client = bridge.client().clone();
    bridge.spawn_slot_fetch(handle, inv_ver, async move {
        let _ = client.fetch_handle::<P>(handle).await;
    });
}

/// Initializes a [`QueryHookState`] for `args: Option<&P::Args>`, wires scope cleanup, and
/// registers the client-mode reactive fetch/invalidation driver effect.
pub(super) fn create_query_hook_state<P>(
    args: Option<&P::Args>,
    options: QueryOptions,
) -> StoredValue<QueryHookState<P::Output, P::Error>>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let state = create_query_hook_state_detached::<P>(args, options);
    install_client_driver_if_needed::<P>(state);
    state
}

/// Initializes a [`QueryHookState`] and registers scope cleanup WITHOUT installing the client-mode
/// clear/fetch driver effect yet, allowing callers (e.g. [`super::UseQuery::dependent_with_enabled`])
/// to register reactive `args`/`enabled` sync effects strictly earlier in `creation_order`.
pub(super) fn create_query_hook_state_detached<P>(
    args: Option<&P::Args>,
    options: QueryOptions,
) -> StoredValue<QueryHookState<P::Output, P::Error>>
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let bridge = consume_bridge();
    let owner_scope = current_scope_id();
    let initial_clear_epoch = bridge.client().clear_epoch();
    let (bound, last_invalidation_ver, bind_error) = match args {
        Some(a) => match bind_slot::<P>(&bridge, a, options, options.enabled) {
            Ok((b, inv_ver)) => (Some(b), inv_ver, None),
            Err(err) => (None, 0, Some(Shared::new(RpcError::Codec(err)))),
        },
        None => (None, 0, None),
    };
    let rebind_trigger = Trigger::new();

    let state = StoredValue::new(QueryHookState {
        bridge,
        owner_scope,
        bound,
        bind_error,
        rebind_trigger,
        options,
        enabled: options.enabled,
        last_clear_epoch: initial_clear_epoch,
        last_invalidation_ver,
        fetched_for_key: false,
        external_wait_seq: None,
        previous_data: None,
        readers: Vec::new(),
        poll_task: None,
    });

    on_cleanup(move || {
        if let Ok((bridge, old_bound, was_enabled, guards, old_poll)) = state.try_write(|st| {
            let guards = st.drain_all_readers();
            let poll = st.poll_task.take().map(|(_, t)| t);
            (
                st.bridge.clone(),
                st.bound.take(),
                st.enabled,
                guards,
                poll,
            )
        }) {
            drop(guards);
            if let Some(task) = old_poll {
                task.cancel();
            }
            if let Some(old) = old_bound {
                unbind_slot(&bridge, old, was_enabled);
            }
        }
    });

    state
}

pub(super) fn install_client_driver_if_needed<P>(
    state: StoredValue<QueryHookState<P::Output, P::Error>>,
) where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    if state.with(|st| st.bridge.client().mode()) == QueryMode::Client {
        install_client_driver::<P>(state);
    }
}

fn install_client_driver<P>(state: StoredValue<QueryHookState<P::Output, P::Error>>)
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    create_effect(move || {
        let Ok((
            bridge,
            bound,
            rebind_trig,
            enabled,
            last_clear_epoch,
            mut fetched_for_key,
            mut last_inv_ver,
            mut external_wait_seq,
        )) = state.try_with(|st| {
            (
                st.bridge.clone(),
                st.bound.as_ref().map(|b| (b.handle, b.slot_trigger)),
                st.rebind_trigger,
                st.enabled,
                st.last_clear_epoch,
                st.fetched_for_key,
                st.last_invalidation_ver,
                st.external_wait_seq,
            )
        })
        else {
            return;
        };
        rebind_trig.track();
        bridge.clear_trigger().track();
        let Some((handle, slot_trig)) = bound else {
            untrack(|| {
                let cur_clear = bridge.client().clear_epoch();
                if cur_clear != last_clear_epoch {
                    let _ = state.try_write(|st| {
                        st.last_clear_epoch = cur_clear;
                        st.previous_data = None;
                    });
                }
                cancel_poll_task(state);
            });
            return;
        };
        slot_trig.track();

        untrack(|| {
            let cur_clear = bridge.client().clear_epoch();
            if cur_clear != last_clear_epoch {
                let snap = bridge.client().read::<P>(handle);
                let _ = state.try_write(|st| {
                    st.last_clear_epoch = cur_clear;
                    st.previous_data = None;
                    st.external_wait_seq = None;
                    st.fetched_for_key = false;
                    st.last_invalidation_ver = snap.invalidation_version;
                });
                fetched_for_key = false;
                last_inv_ver = snap.invalidation_version;
                external_wait_seq = None;
            }
            if !enabled {
                cancel_poll_task(state);
                return;
            }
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
                    bridge.spawn_query_fetch::<P>(handle, snap.invalidation_version);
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
            reconcile_poll_task::<P>(state);
        });
    });
}
