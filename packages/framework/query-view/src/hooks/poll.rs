//! Reactive periodic refetch timer (`QueryOptions::poll_interval_ms`) for [`super::UseQuery`].

use nativeview_query::{QueryHandle, QueryMode, QueryOptions};
use nativeview_reactive::{spawn_in_scope, StoredValue};
use nativeview_rpc::{CborCodec, Procedure, Query, RpcCodec};

use super::state::QueryHookState;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct PollTaskKey {
    pub(super) handle: QueryHandle,
    pub(super) interval_ms: u64,
    pub(super) clear_epoch: u64,
}

#[inline]
pub(super) fn normalized_poll_interval(options: QueryOptions) -> Option<u64> {
    options.poll_interval_ms.filter(|&ms| ms > 0)
}

pub(super) fn cancel_poll_task<T, E>(state: StoredValue<QueryHookState<T, E>>) {
    let old = state
        .try_write(|st| st.poll_task.take().map(|(_, t)| t))
        .ok()
        .flatten();
    if let Some(task) = old {
        task.cancel();
    }
}

pub(super) fn reconcile_poll_task<P>(state: StoredValue<QueryHookState<P::Output, P::Error>>)
where
    P: Procedure<Effect = Query> + 'static,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let desired = state
        .try_with(|st| {
            if !st.enabled || st.bridge.client().mode() != QueryMode::Client {
                return None;
            }
            let interval_ms = normalized_poll_interval(st.options)?;
            let handle = st.bound.as_ref()?.handle;
            let clear_epoch = st.bridge.client().clear_epoch();
            Some((
                PollTaskKey {
                    handle,
                    interval_ms,
                    clear_epoch,
                },
                st.bridge.clone(),
                st.owner_scope,
            ))
        })
        .ok()
        .flatten();

    let Some((key, bridge, owner_scope)) = desired else {
        cancel_poll_task(state);
        return;
    };

    let already_running = state
        .try_with(|st| {
            st.poll_task
                .as_ref()
                .is_some_and(|(cur_key, task)| *cur_key == key && task.is_alive())
        })
        .unwrap_or(false);
    if already_running {
        return;
    }

    let sleep = bridge.sleep_handle();
    let task = spawn_in_scope(owner_scope, async move {
        loop {
            crate::bridge::sleep_u64_ms(&sleep, key.interval_ms).await;
            let active_bridge = state
                .try_with(|st| {
                    if !st.enabled {
                        return None;
                    }
                    let bound = st.bound.as_ref()?;
                    if bound.handle != key.handle {
                        return None;
                    }
                    if normalized_poll_interval(st.options) != Some(key.interval_ms) {
                        return None;
                    }
                    if st.bridge.client().clear_epoch() != key.clear_epoch {
                        return None;
                    }
                    Some(st.bridge.clone())
                })
                .ok()
                .flatten();
            let Some(bridge) = active_bridge else {
                break;
            };
            if bridge.client().mode() != QueryMode::Client {
                break;
            }
            let snap = bridge.client().read::<P>(key.handle);
            let inv_ver = snap.invalidation_version;
            if !snap.is_fetching
                && !snap.is_stream_pending
                && !bridge.has_active_slot_task_for(key.handle, inv_ver)
            {
                bridge.spawn_query_fetch::<P>(key.handle, inv_ver);
            }
        }
    });

    let prev = state
        .try_write(|st| match task {
            Some(t) => st.poll_task.replace((key, t)).map(|(_, old)| old),
            None => st.poll_task.take().map(|(_, old)| old),
        })
        .ok()
        .flatten();
    if let Some(old) = prev {
        old.cancel();
    }
}
