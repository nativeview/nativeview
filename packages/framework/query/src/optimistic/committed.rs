//! Side-effect-free query cache reads (`get_query_data`, `get_committed_query_data`) and
//! lock-free committed-baseline patching (`patch_committed_query_data`, `patch_each_committed`)
//! on [`QueryClient`].

use core::cell::RefCell;
use core::sync::atomic::Ordering;

use bytes::Bytes;
use nativeview_hash::xxh64;
use nativeview_rpc::{CodecError, ProcId, Procedure, Query, RpcCodec};

use crate::engine::{query_key_hash, QueryClient, BODY_HASH_SEED};
use crate::slab::QuerySlotId;
use crate::state::{CacheState, WakeCallback};
use crate::types::{downcast_shared, into_shared_any, QueryHandle, Shared, SharedAny};

use super::layer::{prepare_recompute_job_collecting, RecomputeJob};

const MAX_SCRATCH_CAP: usize = 4096;

thread_local! {
    static KEY_ENCODE_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn with_encoded_args<P, C, R>(
    codec: &C,
    args: &P::Args,
    f: impl FnOnce(u64, &[u8]) -> R,
) -> Result<R, CodecError>
where
    P: Procedure<Effect = Query>,
    C: RpcCodec<P::Args>,
{
    const {
        assert!(
            P::ID.raw() == ProcId::of(P::NAME).raw(),
            "Procedure::ID must match ProcId::of(Procedure::NAME)"
        );
    }
    let mut f = Some(f);
    match KEY_ENCODE_SCRATCH.try_with(|cell| {
        let f = f.take().expect("try_with invokes closure once");
        if let Ok(mut buf) = cell.try_borrow_mut() {
            buf.clear();
            let res = codec.encode_into(args, &mut buf).map(|()| {
                let key_hash = query_key_hash(P::ID, &buf);
                f(key_hash, &buf)
            });
            if buf.capacity() > MAX_SCRATCH_CAP {
                buf.clear();
                buf.shrink_to(256);
            }
            res
        } else {
            let mut buf = Vec::with_capacity(64);
            codec.encode_into(args, &mut buf)?;
            let key_hash = query_key_hash(P::ID, &buf);
            Ok(f(key_hash, &buf))
        }
    }) {
        Ok(res) => res,
        Err(_) => {
            let f = f.take().expect("closure not invoked on AccessError");
            let mut buf = Vec::with_capacity(64);
            codec.encode_into(args, &mut buf)?;
            let key_hash = query_key_hash(P::ID, &buf);
            Ok(f(key_hash, &buf))
        }
    }
}

fn encode_raw_best_effort<O, C: RpcCodec<O>>(codec: &C, value: &O) -> Option<(Bytes, u64)> {
    let mut raw_buf = Vec::with_capacity(64);
    codec.encode_into(value, &mut raw_buf).ok().map(|()| {
        let bytes = Bytes::from(raw_buf);
        let hash = xxh64(&bytes, BODY_HASH_SEED);
        (bytes, hash)
    })
}

enum DataLookup<T> {
    Hit(Option<Shared<T>>),
    LazyRaw {
        handle: QueryHandle,
        raw: Bytes,
        expected_committed_rev: u64,
        expected_hash: u64,
    },
}

enum LazyCommitOutcome<T> {
    Done(Option<Shared<T>>, Option<RecomputeJob>),
    Retry {
        raw: Bytes,
        expected_committed_rev: u64,
        expected_hash: u64,
    },
}

enum SlotBaseline<T> {
    Committed {
        handle: QueryHandle,
        committed_rev: u64,
        committed: Shared<T>,
    },
    LazyRaw {
        handle: QueryHandle,
        committed_rev: u64,
        raw: Bytes,
    },
}

struct PendingCommittedPatch {
    handle: QueryHandle,
    expected_committed_rev: u64,
    next_any: SharedAny,
    raw_encoded: Option<(Bytes, u64)>,
}

/// Attempts a single-slot CAS commit of a patched committed baseline under `CacheLock`.
///
/// Preserves `fetch_gen`, `FLAG_IS_FETCHING`, `FLAG_IS_INVALIDATED`, `QueryOptions`, and
/// never broadcasts over multi-tab sync; moves every displaced or rejected `SharedAny` into
/// `drops` so callers drop user values strictly outside `CacheLock`.
fn commit_patched_slot_locked(
    s: &mut CacheState,
    proc_id: ProcId,
    pending: PendingCommittedPatch,
    drops: &mut Vec<SharedAny>,
    jobs: &mut Vec<RecomputeJob>,
    wake_out: &mut Option<WakeCallback>,
) -> bool {
    let PendingCommittedPatch {
        handle,
        expected_committed_rev,
        next_any,
        raw_encoded,
    } = pending;
    if !s.is_live(handle) {
        drops.push(next_any);
        return false;
    }
    let idx = handle.slot.index();
    if s.metas[idx].proc_id != proc_id
        || !s.metas[idx].has_data()
        || s.payloads[idx].committed_rev != expected_committed_rev
    {
        drops.push(next_any);
        return false;
    }

    let payload = &mut s.payloads[idx];
    payload.bump_committed_rev();
    if let Some(old) = payload.committed.replace(next_any) {
        drops.push(old);
    }
    match raw_encoded {
        Some((raw_body, raw_hash)) => {
            payload.raw_response = Some(raw_body);
            payload.raw_body_hash = raw_hash;
        }
        None => {
            payload.raw_response = None;
            payload.raw_body_hash = 0;
        }
    }

    if payload.optimistic_layers.is_empty() {
        s.metas[idx].optimistic_rev = s.metas[idx].optimistic_rev.wrapping_add(1);
        if let Some(old_opt) = payload.effective_optimistic.take() {
            drops.push(old_opt);
        }
        if let Some(cb) = s.mark_dirty(handle.slot) {
            *wake_out = Some(cb);
        }
    } else if let Some(job) =
        prepare_recompute_job_collecting(handle.slot, &mut s.metas[idx], payload, drops)
    {
        jobs.push(job);
    } else if let Some(cb) = s.mark_dirty(handle.slot) {
        *wake_out = Some(cb);
    }
    true
}

impl<T, C> QueryClient<T, C> {
    /// Side-effect-free lookup of the currently **visible** cached value for `(P, args)`
    /// (returning the materialized optimistic overlay when active, otherwise committed data).
    ///
    /// Never allocates a slot, never mutates `QueryOptions` or `subscriber_count`, never triggers
    /// tag-interest callbacks, and never runs GC sweeps. Performs zero heap allocations in steady
    /// state on both hits and misses; lazily decodes hydrated `raw_response` bytes strictly
    /// outside the cache lock when needed.
    pub fn get_query_data<P>(&self, args: &P::Args) -> Option<Shared<P::Output>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output>,
    {
        self.lookup_query_data::<P>(args, false)
    }

    /// Side-effect-free lookup of ONLY the server-committed baseline for `(P, args)`, ignoring
    /// all active optimistic overlays.
    ///
    /// Never allocates a slot, never mutates `QueryOptions` or `subscriber_count`, never triggers
    /// tag-interest callbacks, and never runs GC sweeps. Performs zero heap allocations in steady
    /// state on both hits and misses; lazily decodes hydrated `raw_response` bytes strictly
    /// outside the cache lock when needed.
    pub fn get_committed_query_data<P>(&self, args: &P::Args) -> Option<Shared<P::Output>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output>,
    {
        self.lookup_query_data::<P>(args, true)
    }

    fn lookup_query_data<P>(&self, args: &P::Args, committed_only: bool) -> Option<Shared<P::Output>>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output>,
    {
        let lookup = with_encoded_args::<P, C, _>(&self.inner.codec, args, |key_hash, encoded| {
            self.inner.state.with(|s| {
                let Some(slot) = s.lookup_slot(P::ID, key_hash, encoded) else {
                    return DataLookup::Hit(None);
                };
                let idx = slot.index();
                let meta = s.metas[idx];
                let payload = &s.payloads[idx];
                if payload.committed.is_none()
                    && meta.has_data()
                    && let Some(raw) = payload.raw_response.as_ref()
                {
                    return DataLookup::LazyRaw {
                        handle: QueryHandle {
                            slot,
                            generation: meta.slot_gen,
                        },
                        raw: raw.clone(),
                        expected_committed_rev: payload.committed_rev,
                        expected_hash: payload.raw_body_hash,
                    };
                }
                let data_ref = if committed_only {
                    payload.committed.as_ref()
                } else {
                    payload.visible_data()
                };
                DataLookup::Hit(data_ref.and_then(downcast_shared::<P::Output>))
            })
        })
        .ok()?;

        match lookup {
            DataLookup::Hit(hit) => hit,
            DataLookup::LazyRaw {
                handle,
                mut raw,
                mut expected_committed_rev,
                mut expected_hash,
            } => loop {
                let decoded: P::Output = self.inner.codec.decode_bounded(&raw).ok()?;
                let shared = Shared::new(decoded);
                let cloned = Shared::clone(&shared);
                let candidate_any: SharedAny = cloned;
                let (outcome, unused, drops) = self.inner.state.with(|s| {
                    let mut drops = Vec::new();
                    if !s.is_live(handle) {
                        return (LazyCommitOutcome::Done(None, None), Some(candidate_any), drops);
                    }
                    let idx = handle.slot.index();
                    if s.metas[idx].proc_id != P::ID || !s.metas[idx].has_data() {
                        return (LazyCommitOutcome::Done(None, None), Some(candidate_any), drops);
                    }
                    let payload = &mut s.payloads[idx];
                    if payload.committed.is_none() {
                        if payload.committed_rev == expected_committed_rev
                            && payload.raw_body_hash == expected_hash
                        {
                            payload.committed = Some(candidate_any);
                            let job = if !payload.optimistic_layers.is_empty() {
                                prepare_recompute_job_collecting(
                                    handle.slot,
                                    &mut s.metas[idx],
                                    payload,
                                    &mut drops,
                                )
                            } else {
                                None
                            };
                            (
                                LazyCommitOutcome::Done(Some(Shared::clone(&shared)), job),
                                None,
                                drops,
                            )
                        } else if let Some(new_raw) = payload.raw_response.as_ref() {
                            (
                                LazyCommitOutcome::Retry {
                                    raw: new_raw.clone(),
                                    expected_committed_rev: payload.committed_rev,
                                    expected_hash: payload.raw_body_hash,
                                },
                                Some(candidate_any),
                                drops,
                            )
                        } else {
                            (LazyCommitOutcome::Done(None, None), Some(candidate_any), drops)
                        }
                    } else {
                        let current = if committed_only {
                            payload.committed.as_ref()
                        } else {
                            payload.visible_data()
                        }
                        .and_then(downcast_shared::<P::Output>);
                        (LazyCommitOutcome::Done(current, None), Some(candidate_any), drops)
                    }
                });
                drop(unused);
                drop(drops);
                drop(shared);
                match outcome {
                    LazyCommitOutcome::Retry {
                        raw: next_raw,
                        expected_committed_rev: next_rev,
                        expected_hash: next_hash,
                    } => {
                        raw = next_raw;
                        expected_committed_rev = next_rev;
                        expected_hash = next_hash;
                    }
                    LazyCommitOutcome::Done(result, job) => {
                        if let Some(job) = job {
                            if let Some(wake) = self.recompute_jobs_outside_lock(vec![job]) {
                                wake();
                            }
                            if !committed_only {
                                return self.inner.state.with(|s| {
                                    if !s.is_live(handle) {
                                        return None;
                                    }
                                    let idx = handle.slot.index();
                                    if s.metas[idx].proc_id != P::ID || !s.metas[idx].has_data() {
                                        return None;
                                    }
                                    s.payloads[idx]
                                        .visible_data()
                                        .and_then(downcast_shared::<P::Output>)
                                });
                            }
                        }
                        return result;
                    }
                }
            },
        }
    }

    /// Patches ONLY the committed baseline of an existing loaded `(P, args)` slot strictly
    /// outside the cache lock using compare-and-swap, rebasing any active optimistic overlays on
    /// top of the patched baseline without baking overlays into committed truth.
    ///
    /// Returns `false` (leaving the cache untouched and dropping `f` outside the lock) if no slot
    /// exists, the slot has no committed/hydrated data, decoding fails, or a concurrent clear or
    /// write raced before commit. Never allocates a slot, never bumps `fetch_gen`, never clears
    /// `is_fetching` or `is_invalidated`, never mutates `QueryOptions`, and never broadcasts over
    /// multi-tab sync.
    pub fn patch_committed_query_data<P>(
        &self,
        args: &P::Args,
        f: impl FnOnce(&P::Output) -> P::Output,
    ) -> bool
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args> + RpcCodec<P::Output>,
    {
        let Ok(phase1) = with_encoded_args::<P, C, _>(&self.inner.codec, args, |key_hash, encoded| {
            self.inner.state.with(|s| {
                let slot = s.lookup_slot(P::ID, key_hash, encoded)?;
                let idx = slot.index();
                let meta = s.metas[idx];
                let payload = &s.payloads[idx];
                let handle = QueryHandle {
                    slot,
                    generation: meta.slot_gen,
                };
                let clear_epoch = self.inner.clear_epoch.load(Ordering::Acquire);
                let committed_rev = payload.committed_rev;
                if let Some(ref committed_any) = payload.committed {
                    let committed = downcast_shared::<P::Output>(committed_any)?;
                    Some((
                        clear_epoch,
                        SlotBaseline::Committed {
                            handle,
                            committed_rev,
                            committed,
                        },
                    ))
                } else if meta.has_data()
                    && let Some(ref raw) = payload.raw_response
                {
                    Some((
                        clear_epoch,
                        SlotBaseline::LazyRaw {
                            handle,
                            committed_rev,
                            raw: raw.clone(),
                        },
                    ))
                } else {
                    None
                }
            })
        }) else {
            return false;
        };

        let Some((clear_epoch, baseline)) = phase1 else {
            return false;
        };

        // Phase 2: decode (if lazy-hydrated), execute `f`, and encode strictly outside `CacheLock`.
        let pending = match &baseline {
            SlotBaseline::Committed {
                handle,
                committed_rev,
                committed,
            } => {
                let next_val = f(committed);
                let raw_encoded = encode_raw_best_effort(&self.inner.codec, &next_val);
                PendingCommittedPatch {
                    handle: *handle,
                    expected_committed_rev: *committed_rev,
                    next_any: into_shared_any(next_val),
                    raw_encoded,
                }
            }
            SlotBaseline::LazyRaw {
                handle,
                committed_rev,
                raw,
            } => {
                let Ok(decoded) = RpcCodec::<P::Output>::decode_bounded(&self.inner.codec, raw)
                else {
                    return false;
                };
                let next_val = f(&decoded);
                drop(decoded);
                let raw_encoded = encode_raw_best_effort(&self.inner.codec, &next_val);
                PendingCommittedPatch {
                    handle: *handle,
                    expected_committed_rev: *committed_rev,
                    next_any: into_shared_any(next_val),
                    raw_encoded,
                }
            }
        };

        // Phase 3: atomic CAS commit under `CacheLock` (all drops collected for outside-lock drop).
        let (committed_ok, drops, jobs, wake) = self.inner.state.with(|s| {
            let mut drops = Vec::new();
            let mut jobs = Vec::new();
            let mut wake = None;
            if self.inner.clear_epoch.load(Ordering::Acquire) != clear_epoch {
                drops.push(pending.next_any);
                return (false, drops, jobs, wake);
            }
            let ok = commit_patched_slot_locked(s, P::ID, pending, &mut drops, &mut jobs, &mut wake);
            (ok, drops, jobs, wake)
        });

        // Phase 4: drop baseline & displaced/rejected values, rebase optimistic overlays, and wake
        // strictly outside `CacheLock`.
        drop(baseline);
        drop(drops);
        if !committed_ok {
            return false;
        }
        let recompute_wake = if jobs.is_empty() {
            None
        } else {
            self.recompute_jobs_outside_lock(jobs)
        };
        if let Some(cb) = recompute_wake.or(wake) {
            cb();
        }
        true
    }

    /// Applies committed-baseline patches across every live loaded slot matching procedure `P`,
    /// running `f`, optimistic overlay rebasing, and value drops strictly outside the cache lock.
    ///
    /// Returning `None` from `f` leaves that slot completely untouched (zero version bump, zero
    /// dirty queue entry, zero wake). Returns the number of slots whose CAS commit succeeded.
    pub fn patch_each_committed<P>(
        &self,
        f: impl Fn(&P::Output) -> Option<P::Output>,
    ) -> usize
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Output>,
    {
        // Phase 1: snapshot every live loaded slot matching `P::ID` under `CacheLock`.
        let (clear_epoch, snapshots) = self.inner.state.with(|s| {
            let clear_epoch = self.inner.clear_epoch.load(Ordering::Acquire);
            let mut out = Vec::new();
            for idx in 0..s.metas.len() {
                let meta = s.metas[idx];
                if meta.is_free() || meta.proc_id != P::ID {
                    continue;
                }
                let handle = QueryHandle {
                    slot: QuerySlotId(idx as u32),
                    generation: meta.slot_gen,
                };
                let payload = &s.payloads[idx];
                let committed_rev = payload.committed_rev;
                if let Some(ref committed_any) = payload.committed {
                    if let Some(committed) = downcast_shared::<P::Output>(committed_any) {
                        out.push(SlotBaseline::Committed {
                            handle,
                            committed_rev,
                            committed,
                        });
                    }
                } else if meta.has_data()
                    && let Some(ref raw) = payload.raw_response
                {
                    out.push(SlotBaseline::LazyRaw {
                        handle,
                        committed_rev,
                        raw: raw.clone(),
                    });
                }
            }
            (clear_epoch, out)
        });

        if snapshots.is_empty() {
            return 0;
        }

        // Phase 2: evaluate `f` strictly outside `CacheLock`.
        let mut pending = Vec::new();
        for snap in &snapshots {
            match snap {
                SlotBaseline::Committed {
                    handle,
                    committed_rev,
                    committed,
                } => {
                    if let Some(next_val) = f(committed) {
                        let raw_encoded = encode_raw_best_effort(&self.inner.codec, &next_val);
                        pending.push(PendingCommittedPatch {
                            handle: *handle,
                            expected_committed_rev: *committed_rev,
                            next_any: into_shared_any(next_val),
                            raw_encoded,
                        });
                    }
                }
                SlotBaseline::LazyRaw {
                    handle,
                    committed_rev,
                    raw,
                } => {
                    let Ok(decoded) = RpcCodec::<P::Output>::decode_bounded(&self.inner.codec, raw)
                    else {
                        continue;
                    };
                    let next_opt = f(&decoded);
                    drop(decoded);
                    if let Some(next_val) = next_opt {
                        let raw_encoded = encode_raw_best_effort(&self.inner.codec, &next_val);
                        pending.push(PendingCommittedPatch {
                            handle: *handle,
                            expected_committed_rev: *committed_rev,
                            next_any: into_shared_any(next_val),
                            raw_encoded,
                        });
                    }
                }
            }
        }

        if pending.is_empty() {
            drop(snapshots);
            return 0;
        }

        // Phase 3: per-slot CAS commit batch under ONE `CacheLock` acquisition.
        let (patched_count, drops, jobs, wake) = self.inner.state.with(|s| {
            let mut drops = Vec::new();
            let mut jobs = Vec::new();
            let mut wake = None;
            if self.inner.clear_epoch.load(Ordering::Acquire) != clear_epoch {
                for p in pending {
                    drops.push(p.next_any);
                }
                return (0usize, drops, jobs, wake);
            }
            let mut count = 0usize;
            for p in pending {
                if commit_patched_slot_locked(s, P::ID, p, &mut drops, &mut jobs, &mut wake) {
                    count += 1;
                }
            }
            (count, drops, jobs, wake)
        });

        // Phase 4: drop baselines & displaced/rejected values, rebase overlays, and fire ONE wake.
        drop(snapshots);
        drop(drops);
        if patched_count == 0 {
            return 0;
        }
        let recompute_wake = if jobs.is_empty() {
            None
        } else {
            self.recompute_jobs_outside_lock(jobs)
        };
        if let Some(cb) = recompute_wake.or(wake) {
            cb();
        }
        patched_count
    }
}
