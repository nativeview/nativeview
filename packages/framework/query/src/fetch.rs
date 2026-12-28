//! Sans-I/O fetch lifecycle (`begin_fetch`, `begin_fetch_for`, `complete_fetch`, cancellation)
//! and outside-lock optimistic layer recomputation on [`QueryClient`].

use core::sync::atomic::Ordering;

use nativeview_hash::xxh64;
use nativeview_rpc::{CallReply, CodecFormat, ProcId, Procedure, Query, RawCall, RpcError, RpcStatus};

use crate::auth::UnauthorizedSource;
use crate::engine::{run_side_effects, QueryClient, BODY_HASH_SEED};
use crate::optimistic::{
    fold_recompute_job, prepare_recompute_job_collecting, settle_layers_up_to, RecomputeJob,
};
use crate::slab::{
    pack_invalidation_version, DeferredDrops, QuerySlotId, RawErrorWire, FLAG_HAS_DATA,
    FLAG_HAS_ERROR, FLAG_HYDRATED, FLAG_IS_FETCHING, FLAG_IS_INVALIDATED,
};
use crate::types::{into_shared_any, FetchTicket, QueryHandle, Shared};

/// Outcome returned by [`QueryClient::fetch_handle_outcome`] and
/// [`QueryClient::fetch_handle_outcome_with_retry`], distinguishing whether this specific fetch
/// completion actually committed a new slot `data_version` (`committed_version: Some(v)`) versus
/// returning cached/externally-superseded data (`committed_version: None`).
#[derive(Debug)]
pub struct FetchHandleOutcome<T> {
    /// Current settled slot value after the fetch lifecycle completes, if present.
    pub data: Option<Shared<T>>,
    /// Exact slot `data_version` committed by this fetch completion, or `None` if the fetch was
    /// superseded (e.g. by a concurrent `set_query_data`), deduplicated onto a leader, or unused.
    pub committed_version: Option<u32>,
}

pub(crate) enum FetchStart {
    Started(FetchTicket, RawCall),
    Wait { completed_seq: u32, inv_ver: u64 },
    Unavailable,
}

impl<T, C> QueryClient<T, C> {
    /// Sans-I/O fetch start: transitions `handle` to `IS_FETCHING` and returns its deduplicated
    /// `(FetchTicket, RawCall)`, or `None` if already fetching (dedup!), invalid, or missing a
    /// procedure name (prefer [`Self::begin_fetch_for`] for hydrated slots).
    pub fn begin_fetch(&self, handle: QueryHandle) -> Option<(FetchTicket, RawCall)>
    where
        C: CodecFormat,
    {
        match self.begin_fetch_inner(handle, None, None) {
            FetchStart::Started(ticket, call) => Some((ticket, call)),
            FetchStart::Wait { .. } | FetchStart::Unavailable => None,
        }
    }

    /// Typed sans-I/O fetch start verifying `meta.proc_id == P::ID` and binding `P::NAME`
    /// explicitly so even hydrated-only slots always produce a valid RPC route path.
    pub fn begin_fetch_for<P>(&self, handle: QueryHandle) -> Option<(FetchTicket, RawCall)>
    where
        P: Procedure<Effect = Query>,
        C: CodecFormat,
    {
        match self.begin_fetch_inner(handle, Some(P::ID), Some(P::NAME)) {
            FetchStart::Started(ticket, call) => Some((ticket, call)),
            FetchStart::Wait { .. } | FetchStart::Unavailable => None,
        }
    }

    /// Atomically starts a fetch for `(P, handle)` OR returns the `(completed_seq, inv_ver)` wait
    /// snapshot in one lock acquisition so multi-threaded callers never observe a TOCTOU gap
    /// between checking `is_fetching()` and recording the pre-wait watermark.
    pub(crate) fn begin_fetch_or_wait_snapshot<P>(&self, handle: QueryHandle) -> FetchStart
    where
        P: Procedure<Effect = Query>,
        C: CodecFormat,
    {
        self.begin_fetch_inner(handle, Some(P::ID), Some(P::NAME))
    }

    fn begin_fetch_inner(
        &self,
        handle: QueryHandle,
        expected_proc_id: Option<ProcId>,
        proc_name_override: Option<&'static str>,
    ) -> FetchStart
    where
        C: CodecFormat,
    {
        let (out, wake) = self.inner.state.with(|s| {
            if !s.is_live(handle) {
                return (FetchStart::Unavailable, None);
            }
            let idx = handle.slot.index();
            let meta = &mut s.metas[idx];
            if let Some(pid) = expected_proc_id
                && meta.proc_id != pid
            {
                return (FetchStart::Unavailable, None);
            }
            if meta.is_fetching() {
                let inv_ver = pack_invalidation_version(s.wildcard_epoch, meta.fetch_gen);
                return (
                    FetchStart::Wait {
                        completed_seq: s.payloads[idx].completed_seq,
                        inv_ver,
                    },
                    None,
                );
            }
            let payload = &mut s.payloads[idx];
            if let Some(name) = proc_name_override {
                payload.proc_name = name;
            }
            if payload.proc_name.is_empty() {
                return (FetchStart::Unavailable, None);
            }
            meta.flags |= FLAG_IS_FETCHING;
            payload.in_flight_clear_epoch = self.inner.clear_epoch.load(Ordering::Acquire);
            #[cfg(feature = "devtools")]
            {
                payload.fetch_count = payload.fetch_count.saturating_add(1);
            }
            let ticket = FetchTicket {
                handle,
                fetch_gen: meta.fetch_gen,
                wildcard_epoch: s.wildcard_epoch,
            };
            let call = RawCall {
                proc_id: meta.proc_id,
                name: payload.proc_name,
                effect: nativeview_rpc::Effect::Query,
                content_type: C::CONTENT_TYPE,
                body: payload.encoded_args.clone(),
            };
            let wake = s.mark_dirty(handle.slot);
            (FetchStart::Started(ticket, call), wake)
        });
        if let Some(cb) = wake {
            cb();
        }
        out
    }

    /// Sans-I/O fetch completion: commits `result` if `ticket` is still current (`slot_gen`,
    /// `fetch_gen`, and `wildcard_epoch` all match), performs structural-sharing equality check,
    /// retires settled optimistic layers (recomputing outside the lock), wakes deduplicated
    /// waiters, and notifies observers. Returns `false` if the reply was stale and discarded.
    pub fn complete_fetch<P>(
        &self,
        ticket: FetchTicket,
        result: Result<CallReply<P::Output>, RpcError<P::Error>>,
    ) -> bool
    where
        P: Procedure<Effect = Query>,
    {
        let raw_error = result
            .as_ref()
            .err()
            .and_then(RawErrorWire::from_non_domain_error);
        self.complete_fetch_shared::<P>(ticket, result.map_err(Shared::new), raw_error)
    }

    pub(crate) fn complete_fetch_shared<P>(
        &self,
        ticket: FetchTicket,
        result: Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>,
        raw_error: Option<RawErrorWire>,
    ) -> bool
    where
        P: Procedure<Effect = Query>,
    {
        self.complete_fetch_shared_with_version::<P>(ticket, result, raw_error)
            .0
    }

    pub(crate) fn complete_fetch_shared_with_version<P>(
        &self,
        ticket: FetchTicket,
        result: Result<CallReply<P::Output>, Shared<RpcError<P::Error>>>,
        raw_error: Option<RawErrorWire>,
    ) -> (bool, Option<u32>)
    where
        P: Procedure<Effect = Query>,
    {
        let now_ms = self.inner.clock.now_ms();
        let is_ok_result = result.is_ok();
        let mut result = Some(result);
        let (accepted, committed_ver, wake, waiters, job, sync_payload, unauth_epoch, drops) =
            self.inner.state.with(|s| {
                let mut drops = DeferredDrops::default();
                if !s.is_live(ticket.handle) {
                    return (false, None, None, Vec::new(), None, None, None, drops);
                }
                let idx = ticket.handle.slot.index();
                let same_fetch =
                    s.metas[idx].proc_id == P::ID && s.metas[idx].fetch_gen == ticket.fetch_gen;
                if !same_fetch || s.wildcard_epoch != ticket.wildcard_epoch {
                    let (wake, waiters) = if same_fetch {
                        s.clear_stream_pending(idx, FLAG_IS_FETCHING);
                        let waiters = core::mem::take(&mut s.payloads[idx].in_flight_waiters);
                        let wake = s.mark_dirty(ticket.handle.slot);
                        (wake, waiters)
                    } else {
                        (None, Vec::new())
                    };
                    return (false, None, wake, waiters, None, None, None, drops);
                }
                s.clear_stream_pending(idx, FLAG_IS_FETCHING | FLAG_HYDRATED);
                let meta = &mut s.metas[idx];
                let payload = &mut s.payloads[idx];
                let waiters = core::mem::take(&mut payload.in_flight_waiters);

                match result.as_ref().expect("result present") {
                    Ok(reply) => {
                        let body_hash = xxh64(&reply.raw_body, BODY_HASH_SEED);
                        let same_bytes = meta.has_data()
                            && !meta.has_error()
                            && payload.raw_body_hash == body_hash
                            && payload
                                .raw_response
                                .as_ref()
                                .is_some_and(|prev| prev.as_ref() == reply.raw_body.as_ref());
                        let has_layers = !payload.optimistic_layers.is_empty();

                        meta.updated_at_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
                        meta.invalidated_epoch = ticket.wildcard_epoch;
                        meta.flags |= FLAG_HAS_DATA;
                        meta.flags &= !(FLAG_HAS_ERROR | FLAG_IS_INVALIDATED);
                        payload.raw_error = None;
                        payload.bump_committed_rev();
                        payload.record_commit(pack_invalidation_version(
                            ticket.wildcard_epoch,
                            ticket.fetch_gen,
                        ));

                        let job = if !same_bytes || has_layers {
                            let Some(Ok(reply)) = result.take() else {
                                unreachable!();
                            };
                            payload.raw_response = Some(reply.raw_body);
                            payload.raw_body_hash = body_hash;
                            drops.push_value(payload.committed.replace(into_shared_any(reply.value)));
                            drops.push_value(payload.committed_error.take());
                            settle_layers_up_to(payload, ticket.fetch_gen, &mut drops.layers);
                            prepare_recompute_job_collecting(
                                ticket.handle.slot,
                                meta,
                                payload,
                                &mut drops.values,
                            )
                        } else {
                            drops.push_value(payload.committed_error.take());
                            None
                        };
                        let wake = s.mark_dirty(ticket.handle.slot);
                        let committed_ver = Some(s.metas[idx].data_version);
                        let sync_payload =
                            crate::sync::prepare_slot_sync_emit(s, ticket.handle.slot, now_ms);
                        (
                            true,
                            committed_ver,
                            wake,
                            waiters,
                            job,
                            sync_payload,
                            None,
                            drops,
                        )
                    }
                    Err(err)
                        if matches!(
                            err.as_ref(),
                            RpcError::Transport(terr)
                                if terr.kind == nativeview_rpc::TransportErrorKind::Cancelled
                        ) =>
                    {
                        let wake = s.mark_dirty(ticket.handle.slot);
                        (true, None, wake, waiters, None, None, None, drops)
                    }
                    Err(_) => {
                        let Some(Err(shared_err)) = result.take() else {
                            unreachable!();
                        };
                        let unauth_epoch = matches!(
                            shared_err.as_ref(),
                            RpcError::Protocol {
                                status: RpcStatus::Unauthenticated,
                                ..
                            }
                        )
                        .then_some(payload.in_flight_clear_epoch);
                        if !meta.has_data() {
                            meta.updated_at_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
                        }
                        meta.flags |= FLAG_HAS_ERROR;
                        drops.push_value(payload.committed_error.replace(shared_err));
                        payload.raw_error = raw_error;
                        payload.record_commit(pack_invalidation_version(
                            ticket.wildcard_epoch,
                            ticket.fetch_gen,
                        ));
                        let wake = s.mark_dirty(ticket.handle.slot);
                        (true, None, wake, waiters, None, None, unauth_epoch, drops)
                    }
                }
            });
        drop(result);
        drop(drops);
        let (recompute_wake, recompute_ver, recompute_ownership_lost) = match job {
            Some(j) => self.recompute_jobs_outside_lock_tracking(
                vec![j],
                (accepted && is_ok_result)
                    .then_some((ticket.handle, ticket.fetch_gen, ticket.wildcard_epoch)),
            ),
            None => (None, None, false),
        };
        let final_ver = if accepted && is_ok_result && !recompute_ownership_lost {
            recompute_ver.or(committed_ver)
        } else {
            None
        };
        run_side_effects(recompute_wake.or(wake), waiters);
        if let Some((cb, emit)) = sync_payload {
            emit.dispatch(&cb, i64::try_from(now_ms).unwrap_or(i64::MAX));
        }
        if let Some(epoch) = unauth_epoch {
            let _ = self.notify_unauthorized(UnauthorizedSource::Query(P::ID), epoch);
        }
        (accepted, final_ver)
    }

    /// Cancels an in-flight ticket when the driving future is dropped mid-`.await`, clearing
    /// `FLAG_IS_FETCHING` and waking any deduplicated waiters so the slot never wedges.
    pub(crate) fn cancel_fetch_ticket(&self, ticket: FetchTicket) {
        let (wake, waiters) = self.inner.state.with(|s| {
            if !s.is_live(ticket.handle) {
                return (None, Vec::new());
            }
            let idx = ticket.handle.slot.index();
            let meta = &mut s.metas[idx];
            if meta.fetch_gen != ticket.fetch_gen || !meta.is_fetching() {
                return (None, Vec::new());
            }
            meta.flags &= !FLAG_IS_FETCHING;
            let waiters = core::mem::take(&mut s.payloads[idx].in_flight_waiters);
            let wake = s.mark_dirty(ticket.handle.slot);
            (wake, waiters)
        });
        run_side_effects(wake, waiters);
    }

    /// Executes every optimistic layer closure strictly OUTSIDE the cache lock and commits the
    /// folded values only if each slot's `slot_gen` and `optimistic_rev` still match (retrying
    /// if a concurrent mutation raced). Returns the registered wake callback if any slot became
    /// dirty so callers can fire ONE coalesced wake after releasing all locks.
    pub(crate) fn recompute_jobs_outside_lock(
        &self,
        jobs: Vec<RecomputeJob>,
    ) -> Option<crate::state::WakeCallback> {
        self.recompute_jobs_outside_lock_tracking(jobs, None).0
    }

    fn recompute_jobs_outside_lock_tracking(
        &self,
        mut jobs: Vec<RecomputeJob>,
        track: Option<(QueryHandle, u32, u32)>,
    ) -> (Option<crate::state::WakeCallback>, Option<u32>, bool) {
        let mut wake_out = None;
        let mut tracked_ver = None;
        let mut ownership_lost = false;
        while !jobs.is_empty() {
            let computed: Vec<(QuerySlotId, u32, u16, Option<crate::types::SharedAny>)> = jobs
                .iter()
                .map(|job| (job.slot, job.generation, job.rev, fold_recompute_job(job)))
                .collect();
            jobs.clear();

            let (wake, drops) = self.inner.state.with(|s| {
                let mut wake_cb = None;
                let mut drops: Vec<crate::types::SharedAny> = Vec::new();
                for (slot, generation, rev, value) in computed {
                    let handle = QueryHandle { slot, generation };
                    if !s.is_live(handle) {
                        if let Some(unused) = value {
                            drops.push(unused);
                        }
                        if track.is_some_and(|(th, _, _)| th == handle) {
                            ownership_lost = true;
                            tracked_ver = None;
                        }
                        continue;
                    }
                    let idx = slot.index();
                    if s.metas[idx].optimistic_rev == rev {
                        if let Some(old) =
                            core::mem::replace(&mut s.payloads[idx].effective_optimistic, value)
                        {
                            drops.push(old);
                        }
                        if let Some(cb) = s.mark_dirty(slot) {
                            wake_cb = Some(cb);
                        }
                        if let Some((th, fgen, wepoch)) = track
                            && th == handle
                        {
                            if s.metas[idx].fetch_gen == fgen && s.wildcard_epoch == wepoch {
                                tracked_ver = Some(s.metas[idx].data_version);
                            } else {
                                ownership_lost = true;
                                tracked_ver = None;
                            }
                        }
                    } else {
                        if let Some(unused) = value {
                            drops.push(unused);
                        }
                        if let Some(retry) = prepare_recompute_job_collecting(
                            slot,
                            &mut s.metas[idx],
                            &mut s.payloads[idx],
                            &mut drops,
                        ) {
                            jobs.push(retry);
                        }
                    }
                }
                (wake_cb, drops)
            });
            drop(drops);
            if wake.is_some() {
                wake_out = wake;
            }
        }
        (wake_out, tracked_ver, ownership_lost)
    }
}

#[cfg(test)]
mod tests {
    use nativeview_rpc::{procedures, BoxFuture, CborCodec, RawCall, RawReply, Transport, TransportError};

    use super::FetchStart;
    use crate::{QueryClient, QueryOptions};

    procedures! {
        query FetchA = "fetch.v1.Test/A" (u64) -> u64, ();
        query FetchB = "fetch.v1.Test/B" (u64) -> u64, ();
    }

    #[derive(Clone, Default)]
    struct DummyTransport;

    impl Transport for DummyTransport {
        fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
            Box::pin(async { Err(TransportError::network("unused")) })
        }
    }

    #[test]
    fn begin_fetch_or_wait_snapshot_transitions_atomically_across_cancel_and_complete() {
        let clock = crate::Shared::new(crate::ManualClock::new(1_000));
        let client = QueryClient::with_clock(
            DummyTransport,
            CborCodec::default(),
            clock.clone(),
            crate::QueryClientConfig::default(),
        );
        let h = client
            .subscribe::<FetchA>(&1, QueryOptions::default().gc_time_ms(0))
            .unwrap();

        // 1. Cold slot starts atomically and marks slot in-flight.
        let ticket1 = match client.begin_fetch_or_wait_snapshot::<FetchA>(h) {
            FetchStart::Started(ticket, call) => {
                assert_eq!(call.name, <FetchA as nativeview_rpc::Procedure>::NAME);
                ticket
            }
            _ => panic!("expected FetchStart::Started on cold slot"),
        };

        // 2. Concurrent follower sees exact pre-wait `(completed_seq=0, inv_ver)` in one lock.
        let expected_inv_ver = client.read::<FetchA>(h).invalidation_version;
        match client.begin_fetch_or_wait_snapshot::<FetchA>(h) {
            FetchStart::Wait {
                completed_seq,
                inv_ver,
            } => {
                assert_eq!(completed_seq, 0);
                assert_eq!(inv_ver, expected_inv_ver);
            }
            _ => panic!("expected FetchStart::Wait while in-flight"),
        }

        // 3. Mismatched procedure returns Unavailable even while slot is live & in-flight.
        assert!(matches!(
            client.begin_fetch_or_wait_snapshot::<FetchB>(h),
            FetchStart::Unavailable
        ));

        // 4. Immediately after leader cancel, next caller atomically takes over (`Started`, never
        //    `Unavailable` or stale `Wait`).
        client.cancel_fetch_ticket(ticket1);
        let ticket2 = match client.begin_fetch_or_wait_snapshot::<FetchA>(h) {
            FetchStart::Started(ticket, _) => ticket,
            _ => panic!("expected atomic takeover FetchStart::Started after cancel"),
        };

        // 5. Completing ticket2 bumps `completed_seq` to 1 and records `completed_invalidation_version`;
        //    invalidation advances `invalidation_version` without advancing `completed_*`;
        //    non-cancelled error commits advance both while `Cancelled` / `cancel_fetch_ticket` do not;
        //    `set_query_data` and hydration advance both in lockstep.
        let pre_snap = client.read::<FetchA>(h);
        assert_eq!(pre_snap.completed_seq, 0);
        assert_eq!(pre_snap.completed_invalidation_version, 0);
        let reply = nativeview_rpc::CallReply {
            value: 42u64,
            raw_body: bytes::Bytes::from_static(&[0x18, 0x2a]),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        };
        assert!(client.complete_fetch::<FetchA>(ticket2, Ok(reply)));
        let ok_snap = client.read::<FetchA>(h);
        assert_eq!(ok_snap.completed_seq, 1);
        assert_eq!(ok_snap.completed_invalidation_version, ok_snap.invalidation_version);

        let ticket3 = match client.begin_fetch_or_wait_snapshot::<FetchA>(h) {
            FetchStart::Started(ticket, _) => ticket,
            _ => panic!("expected Started after prior fetch completed"),
        };
        match client.begin_fetch_or_wait_snapshot::<FetchA>(h) {
            FetchStart::Wait { completed_seq, .. } => assert_eq!(completed_seq, 1),
            _ => panic!("expected Wait with completed_seq=1"),
        }
        client.cancel_fetch_ticket(ticket3);
        let after_cancel = client.read::<FetchA>(h);
        assert_eq!(after_cancel.completed_seq, 1);
        assert_eq!(
            after_cancel.completed_invalidation_version,
            ok_snap.invalidation_version
        );

        client.invalidate_handles(&[h]);
        let after_inv = client.read::<FetchA>(h);
        assert!(after_inv.is_invalidated);
        assert_ne!(
            after_inv.completed_invalidation_version,
            after_inv.invalidation_version
        );
        let ticket4 = match client.begin_fetch_or_wait_snapshot::<FetchA>(h) {
            FetchStart::Started(ticket, _) => ticket,
            _ => panic!("expected Started on invalidated slot"),
        };
        assert!(client.complete_fetch::<FetchA>(
            ticket4,
            Err(nativeview_rpc::RpcError::Transport(TransportError::cancelled("aborted")))
        ));
        let after_cancelled_err = client.read::<FetchA>(h);
        assert_eq!(after_cancelled_err.completed_seq, 1);
        assert_ne!(
            after_cancelled_err.completed_invalidation_version,
            after_inv.invalidation_version
        );
        let ticket5 = match client.begin_fetch_or_wait_snapshot::<FetchA>(h) {
            FetchStart::Started(ticket, _) => ticket,
            _ => panic!("expected Started after cancelled error"),
        };
        assert!(client.complete_fetch::<FetchA>(
            ticket5,
            Err(nativeview_rpc::RpcError::Transport(TransportError::network("boom")))
        ));
        let after_err = client.read::<FetchA>(h);
        assert!(after_err.is_invalidated);
        assert_eq!(after_err.completed_seq, 2);
        assert_eq!(
            after_err.completed_invalidation_version,
            after_err.invalidation_version
        );

        client.set_query_data::<FetchA>(&1, 99u64).unwrap();
        let after_set = client.read::<FetchA>(h);
        assert_eq!(after_set.completed_seq, 3);
        assert_eq!(
            after_set.completed_invalidation_version,
            after_set.invalidation_version
        );
        let mismatch = client.read::<FetchB>(h);
        assert_eq!(mismatch.completed_seq, 0);
        assert_eq!(mismatch.completed_invalidation_version, 0);

        let blob = client.dehydrate_bytes().unwrap();
        let hydrated = QueryClient::with_clock(
            DummyTransport,
            CborCodec::default(),
            clock.clone(),
            crate::QueryClientConfig::default(),
        );
        assert_eq!(hydrated.hydrate_bytes(&blob).unwrap(), 1);
        let hh = hydrated
            .subscribe::<FetchA>(&1, QueryOptions::default())
            .unwrap();
        let h_snap = hydrated.read::<FetchA>(hh);
        assert!(h_snap.completed_seq >= 1);
        assert_eq!(h_snap.completed_invalidation_version, h_snap.invalidation_version);

        // 6. Evicted handle returns Unavailable and `read()` reports `completed_* == 0`.
        client.unsubscribe(h);
        clock.advance(1);
        assert_eq!(client.gc_sweep(64), 1);
        assert!(matches!(
            client.begin_fetch_or_wait_snapshot::<FetchA>(h),
            FetchStart::Unavailable
        ));
        let evicted = client.read::<FetchA>(h);
        assert_eq!(evicted.completed_seq, 0);
        assert_eq!(evicted.completed_invalidation_version, 0);

        // 7. Recycling the evicted slot into a new key must observe `QueryPayload::reset()` having
        //    zeroed `completed_seq` and `completed_invalidation_version`, even after invalidations
        //    advance the recycled slot to the prior slot's `(wildcard_epoch, fetch_gen)`.
        let reused = client
            .subscribe::<FetchA>(&2, QueryOptions::default())
            .unwrap();
        assert_eq!(reused.slot, h.slot);
        assert_ne!(reused.generation, h.generation);
        let reused_init = client.read::<FetchA>(reused);
        assert_eq!(reused_init.completed_seq, 0);
        assert_eq!(reused_init.completed_invalidation_version, 0);
        client.invalidate_handles(&[reused]);
        client.invalidate_handles(&[reused]);
        let reused_inv = client.read::<FetchA>(reused);
        assert_eq!(reused_inv.invalidation_version, after_set.invalidation_version);
        assert_eq!(reused_inv.completed_invalidation_version, 0);
        assert_ne!(
            reused_inv.completed_invalidation_version,
            reused_inv.invalidation_version
        );
    }
}
