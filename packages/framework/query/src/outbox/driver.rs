//! Zero-polling, cancellation-safe, sans-I/O event-driven outbox flusher
//! ([`run_outbox_flusher`], [`OutboxDispatcher`], [`DispatchResult`], [`OutboxFlushConfig`]).

use core::future::poll_fn;
use core::task::{Poll, Waker};

use nativeview_rpc::{BoxFuture, MaybeSend, MaybeSync, RpcStatus};

use crate::auth::{UnauthorizedCallback, UnauthorizedEvent, UnauthorizedSource};
use crate::engine::CacheLock;
use crate::entity::{EntityRow, EntityStore, SnapshotStamp};
use crate::sleep::SleepHandle;
use crate::types::Shared;

use super::conflict::ConflictPolicy;
use super::status::TerminalFailurePolicy;
use super::types::{CommitOutcome, DispatchToken, OutboxFailureKind, QueuedMutation};

/// Outcome returned by an [`OutboxDispatcher`] for a single dispatched mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchResult {
    /// Server committed the mutation (optionally returning an assigned `server_id`, authoritative
    /// row, and [`SnapshotStamp`]).
    Committed(CommitOutcome),
    /// Dispatch failed with a retryable or terminal [`OutboxFailureKind`].
    Failed(OutboxFailureKind),
    /// Server rejected the mutation with a version/field conflict and returned authoritative truth.
    Conflict {
        /// Authoritative server row.
        server_row: EntityRow,
        /// Server snapshot stamp accompanying `server_row`.
        stamp: SnapshotStamp,
    },
    /// Server rejected the request as unauthenticated (`401` / [`RpcStatus::Unauthenticated`]).
    ///
    /// Pauses the mutation without consuming a retry attempt and invokes `on_unauthorized` once
    /// (guarded by `clear_epoch`) so the application can sign out or refresh credentials.
    Unauthorized,
}

/// Target-independent transport seam invoked by [`run_outbox_flusher`] to send queued mutations.
pub trait OutboxDispatcher: MaybeSend + MaybeSync + 'static {
    /// Sends `mutation` using its durable `token.idempotency_key` and resolves to a
    /// [`DispatchResult`].
    fn dispatch<'a>(
        &'a self,
        mutation: QueuedMutation,
        token: DispatchToken,
    ) -> BoxFuture<'a, DispatchResult>;
}

/// Configuration for [`run_outbox_flusher`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboxFlushConfig {
    /// Maximum number of distinct records dispatched concurrently (`>= 1`, default: `4`).
    pub max_concurrent_records: usize,
    /// Conflict resolution policy applied when a dispatcher returns [`DispatchResult::Conflict`].
    pub conflict_policy: ConflictPolicy,
    /// Policy applied when a mutation transitions to [`super::MutationStatus::TerminalFailed`].
    pub terminal_failure_policy: TerminalFailurePolicy,
}

impl Default for OutboxFlushConfig {
    #[inline]
    fn default() -> Self {
        Self {
            max_concurrent_records: 4,
            conflict_policy: ConflictPolicy::Merge {
                prefer_mine_on_overlap: false,
            },
            terminal_failure_policy: TerminalFailurePolicy::RetainForUser,
        }
    }
}

impl OutboxFlushConfig {
    /// Sets the maximum number of concurrently dispatched records (`>= 1`).
    #[inline]
    pub const fn with_max_concurrent_records(mut self, max: usize) -> Self {
        self.max_concurrent_records = if max == 0 { 1 } else { max };
        self
    }

    /// Sets the [`ConflictPolicy`] applied on [`DispatchResult::Conflict`].
    #[inline]
    pub const fn with_conflict_policy(mut self, policy: ConflictPolicy) -> Self {
        self.conflict_policy = policy;
        self
    }

    /// Sets the [`TerminalFailurePolicy`] applied when a mutation reaches terminal failure.
    #[inline]
    pub const fn with_terminal_failure_policy(mut self, policy: TerminalFailurePolicy) -> Self {
        self.terminal_failure_policy = policy;
        self
    }
}

struct FlusherWakeState {
    woken: bool,
    waker: Option<Waker>,
}

struct InFlightDispatch<'a> {
    token: DispatchToken,
    clear_epoch: u64,
    fut: BoxFuture<'a, DispatchResult>,
}

struct FlusherGuard<'a> {
    store: EntityStore,
    wake_token: u64,
    in_flight: Vec<InFlightDispatch<'a>>,
}

impl Drop for FlusherGuard<'_> {
    fn drop(&mut self) {
        for entry in self.in_flight.drain(..) {
            self.store
                .cancel_outbox_in_flight(entry.token, entry.clear_epoch);
        }
        self.store.clear_outbox_wake_callback(self.wake_token);
    }
}

/// Runs an event-driven, zero-polling, cancellation-safe outbox flush loop over `store`.
///
/// The flusher:
/// - Wakes immediately from [`EntityStore::set_outbox_wake_callback`] when mutations are enqueued,
///   retried, unblocked by `tmp:` promotion, or when connectivity returns (`set_offline(false)`).
/// - Sleeps via `sleep` for the exact [`super::MutationQueue::next_wakeup_ms`] retry backoff
///   deadline when retryable mutations are waiting, using zero timers when idle or offline.
/// - Respects `config.max_concurrent_records` while preserving strict per-record FIFO ordering.
/// - Drops stale pre-`clear()` in-flight dispatches when [`EntityStore::clear_epoch`] advances so
///   previous-session results never commit, retry, or trigger `on_unauthorized` in a new session.
/// - Reverts any active `InFlight` mutations back to `Pending` cleanly if the future is dropped.
pub async fn run_outbox_flusher<D>(
    store: EntityStore,
    dispatcher: Shared<D>,
    sleep: SleepHandle,
    config: OutboxFlushConfig,
    on_unauthorized: Option<UnauthorizedCallback>,
) where
    D: OutboxDispatcher + ?Sized,
{
    let max_concurrent = config.max_concurrent_records.max(1);
    let wake_state = Shared::new(CacheLock::new(FlusherWakeState {
        woken: true,
        waker: None,
    }));
    let wake_for_cb = Shared::clone(&wake_state);
    let wake_token = store.set_outbox_wake_callback(Shared::new(move || {
        let waker = wake_for_cb.with(|st| {
            st.woken = true;
            st.waker.take()
        });
        if let Some(w) = waker {
            w.wake();
        }
    }));

    let dispatcher_ref = dispatcher.as_ref();
    let mut guard = FlusherGuard {
        store: store.clone(),
        wake_token,
        in_flight: Vec::with_capacity(max_concurrent),
    };
    let mut sleep_fut: Option<(u64, BoxFuture<'static, ()>)> = None;
    let mut last_notified_unauth_epoch: Option<u64> = None;
    let mut unauth_pause: Option<(u64, u64)> = None;

    poll_fn(|cx| {
        loop {
            wake_state.with(|st| {
                st.woken = false;
                if st
                    .waker
                    .as_ref()
                    .is_none_or(|prev| !prev.will_wake(cx.waker()))
                {
                    st.waker = Some(cx.waker().clone());
                }
            });

            // 1. Cancel any stale pre-clear dispatches immediately if `clear_epoch` advanced, and
            //    lift any 401 pause if `clear_epoch` or `retry_epoch` advanced.
            let current_epoch = guard.store.clear_epoch();
            guard
                .in_flight
                .retain(|entry| entry.clear_epoch == current_epoch);
            let current_retry = guard.store.retry_epoch();
            if let Some((paused_epoch, paused_retry)) = unauth_pause
                && (paused_epoch != current_epoch || paused_retry != current_retry)
            {
                unauth_pause = None;
            }

            // 2. Poll all active in-flight dispatches and settle any completions.
            let mut completed: Vec<(DispatchToken, u64, DispatchResult)> = Vec::new();
            let mut idx = 0;
            while idx < guard.in_flight.len() {
                match guard.in_flight[idx].fut.as_mut().poll(cx) {
                    Poll::Ready(result) => {
                        let done = guard.in_flight.swap_remove(idx);
                        completed.push((done.token, done.clear_epoch, result));
                    }
                    Poll::Pending => {
                        idx += 1;
                    }
                }
            }

            let mut progressed = !completed.is_empty();
            for (token, dispatch_epoch, result) in completed {
                let now_ms = guard.store.now_ms();
                match result {
                    DispatchResult::Committed(outcome) => {
                        let _ = guard
                            .store
                            .settle_outbox_commit(token, dispatch_epoch, outcome);
                    }
                    DispatchResult::Failed(failure) => {
                        let _ = guard.store.settle_outbox_failure(
                            token,
                            dispatch_epoch,
                            failure,
                            config.terminal_failure_policy,
                            now_ms,
                        );
                    }
                    DispatchResult::Conflict { server_row, stamp } => {
                        let _ = guard.store.settle_outbox_conflict(
                            token,
                            dispatch_epoch,
                            server_row,
                            stamp,
                            config.conflict_policy,
                        );
                    }
                    DispatchResult::Unauthorized => {
                        if guard
                            .store
                            .settle_outbox_unauthorized(token, dispatch_epoch)
                        {
                            let retry_before = guard.store.retry_epoch();
                            unauth_pause = Some((dispatch_epoch, retry_before));
                            if last_notified_unauth_epoch != Some(dispatch_epoch) {
                                last_notified_unauth_epoch = Some(dispatch_epoch);
                                if let Some(ref cb) = on_unauthorized {
                                    cb(UnauthorizedEvent {
                                        source: UnauthorizedSource::Outbox,
                                        status: RpcStatus::Unauthenticated,
                                        clear_epoch: dispatch_epoch,
                                    });
                                }
                            }
                        }
                    }
                }
            }

            // Re-check epoch/retry after settling completions (e.g. if `on_unauthorized` cleared
            // or retried synchronously).
            let current_epoch = guard.store.clear_epoch();
            guard
                .in_flight
                .retain(|entry| entry.clear_epoch == current_epoch);
            let current_retry = guard.store.retry_epoch();
            if let Some((paused_epoch, paused_retry)) = unauth_pause
                && (paused_epoch != current_epoch || paused_retry != current_retry)
            {
                unauth_pause = None;
            }
            let unauth_paused = unauth_pause.is_some();

            // 3. Poll any active backoff timer.
            if let Some((_, ref mut timer)) = sleep_fut
                && timer.as_mut().poll(cx).is_ready()
            {
                sleep_fut = None;
                progressed = true;
            }

            // 4. Fill available concurrency slots with currently dispatchable mutations unless
            //    paused by a 401 in the current epoch/retry generation.
            if !unauth_paused {
                let mut spawned = false;
                while guard.in_flight.len() < max_concurrent {
                    let now_ms = guard.store.now_ms();
                    let Some((mutation, token, clear_epoch)) =
                        guard.store.begin_next_outbox_dispatch(now_ms)
                    else {
                        break;
                    };
                    let fut = dispatcher_ref.dispatch(mutation, token);
                    guard.in_flight.push(InFlightDispatch {
                        token,
                        clear_epoch,
                        fut,
                    });
                    spawned = true;
                }
                if spawned {
                    // Immediately poll newly spawned futures so synchronous or fast dispatches
                    // settle and register their wakers on `cx`.
                    continue;
                }
            }

            // 5. Arm or clear the exact backoff wakeup timer (zero timers when idle, offline, or
            //    paused on 401).
            if unauth_paused {
                sleep_fut = None;
            } else {
                let pre_sleep_now = guard.store.now_ms();
                match guard.store.next_outbox_wakeup_ms(pre_sleep_now) {
                    Some(0) if guard.in_flight.len() < max_concurrent => {
                        sleep_fut = None;
                        continue;
                    }
                    Some(delay_ms) if delay_ms > 0 => {
                        let target_ms = pre_sleep_now.saturating_add(delay_ms);
                        let needs_new_timer = match &sleep_fut {
                            Some((existing_target, _)) => target_ms < *existing_target,
                            None => true,
                        };
                        if needs_new_timer {
                            let clamped = u32::try_from(delay_ms).unwrap_or(u32::MAX);
                            let mut timer = sleep.sleep_ms(clamped);
                            if timer.as_mut().poll(cx).is_ready() {
                                // Guard against a synchronous/instant test SleepHandle with a
                                // frozen clock spinning infinitely: only loop if clock advanced.
                                let after_now = guard.store.now_ms();
                                if after_now >= target_ms || after_now > pre_sleep_now {
                                    sleep_fut = None;
                                    continue;
                                }
                                sleep_fut = None;
                            } else {
                                sleep_fut = Some((target_ms, timer));
                            }
                        }
                    }
                    _ => {
                        sleep_fut = None;
                    }
                }
            }

            // 6. Re-check wake flag in case a wakeup arrived while we were settling/arming timers.
            let woken_again = wake_state.with(|st| st.woken);
            if woken_again {
                continue;
            }
            if !unauth_paused && progressed && guard.in_flight.len() < max_concurrent {
                let now_ms = guard.store.now_ms();
                if guard.store.next_outbox_wakeup_ms(now_ms) == Some(0) {
                    continue;
                }
            }

            return Poll::<()>::Pending;
        }
    })
    .await;
}
