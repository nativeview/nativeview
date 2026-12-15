//! R5 settled-prefix compaction, noncommuting fold invariance, 258-op stalled-head preservation,
//! suffix backpressure, randomized property tests, and concurrent writer/drainer safety tests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use nativeview_codec::{NvCodec, NvEncode};
use nativeview_widgets::{
    encode_op_envelope, OpId, OutboxError, OutboxOpEnvelope, OutboxOpKind, WidgetDomain,
    WidgetOutboxStore, WidgetStateSnapshot, MAX_APPLIED_OP_IDS, MAX_PENDING_SUFFIX_OPS,
};

use super::temp_container;

#[derive(Debug, Clone, PartialEq, Eq, Default, NvCodec)]
struct SetState {
    value: u32,
    count: u32,
}

impl WidgetDomain for SetState {
    type Op = u32;

    fn apply(&mut self, v: &u32) {
        self.value = *v;
        self.count += 1;
    }
}

/// Non-commutative, non-associative hash-chain domain: any reordering, drop, or duplication
/// alters `chain_hash` immediately.
#[derive(Debug, Clone, PartialEq, Eq, Default, NvCodec)]
struct ChainState {
    chain_hash: u64,
    last: u32,
    count: u32,
}

impl WidgetDomain for ChainState {
    type Op = u32;

    fn apply(&mut self, v: &u32) {
        let mut buf = [0u8; 16];
        buf[0..8].copy_from_slice(&self.chain_hash.to_le_bytes());
        buf[8..12].copy_from_slice(&v.to_le_bytes());
        buf[12..16].copy_from_slice(&self.count.to_le_bytes());
        self.chain_hash = nativeview_widgets::hash::xxh64(&buf, 0x517C_C1B7_2722_0A95);
        self.last = *v;
        self.count += 1;
    }
}

fn enc_u32(v: u32) -> Vec<u8> {
    v.encode_to_vec().expect("encode u32")
}

#[test]
fn noncommuting_pending_set1_then_apply_set2_preserves_order_across_drain_commit_rollback_expiry() {
    // 1. Commit path: Pending Set(1) + Apply Set(2) -> fold is 2 before drain, after drain, and after commit.
    let dir = temp_container("r5_noncommuting_commit");
    let store = WidgetOutboxStore::new(&dir);
    let mut snap = WidgetStateSnapshot::<SetState>::default();

    let p = store
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 9_999,
                op_bytes: enc_u32(1),
            },
            1,
        )
        .unwrap();
    store
        .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(2) }, 2)
        .unwrap();

    let before = store.fold_state::<SetState>(502).unwrap();
    assert_eq!(before.domain, SetState { value: 2, count: 2 });

    store.drain_into_snapshot(&mut snap, 2).unwrap();
    assert_eq!(snap.domain, SetState::default());
    assert!(snap.applied_floor_hlc.is_none());
    assert!(snap.sealed_hlc().is_none());
    assert_eq!(snap.pending_suffix.len(), 2);
    assert!(store.has_pending_op(p).unwrap());

    let after_drain = store.fold_state::<SetState>(502).unwrap();
    assert_eq!(after_drain.domain, SetState { value: 2, count: 2 });

    store
        .append_op(OutboxOpKind::CommitPending { target_op_id: p }, 501)
        .unwrap();
    assert_eq!(
        store.fold_state::<SetState>(502).unwrap().domain,
        SetState { value: 2, count: 2 }
    );

    store.drain_into_snapshot(&mut snap, 501).unwrap();
    assert_eq!(snap.domain, SetState { value: 2, count: 2 });
    assert!(snap.pending_suffix.is_empty());
    assert!(!store.has_pending_op(p).unwrap());
    assert_eq!(
        store.fold_state::<SetState>(502).unwrap().domain,
        SetState { value: 2, count: 2 }
    );
    let _ = fs::remove_dir_all(&dir);

    // 2. Rollback path: Pending Set(1) + Apply Set(2) -> drain -> Rollback(p) -> drain => (2, 1).
    let dir_rb = temp_container("r5_noncommuting_rollback");
    let store_rb = WidgetOutboxStore::new(&dir_rb);
    let mut snap_rb = WidgetStateSnapshot::<SetState>::default();
    let p_rb = store_rb
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 9_999,
                op_bytes: enc_u32(1),
            },
            1,
        )
        .unwrap();
    store_rb
        .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(2) }, 2)
        .unwrap();
    store_rb.drain_into_snapshot(&mut snap_rb, 2).unwrap();
    store_rb
        .append_op(OutboxOpKind::RollbackOp { target_op_id: p_rb }, 10)
        .unwrap();
    assert_eq!(
        store_rb.fold_state::<SetState>(10).unwrap().domain,
        SetState { value: 2, count: 1 }
    );
    store_rb.drain_into_snapshot(&mut snap_rb, 10).unwrap();
    assert_eq!(snap_rb.domain, SetState { value: 2, count: 1 });
    assert!(snap_rb.pending_suffix.is_empty());
    assert_eq!(
        store_rb.fold_state::<SetState>(10).unwrap().domain,
        SetState { value: 2, count: 1 }
    );
    let _ = fs::remove_dir_all(&dir_rb);

    // 3. Expiry path: Pending Set(1, exp=100) + Apply Set(2) -> drain at 50 -> drain at 200 => (2, 1).
    let dir_exp = temp_container("r5_noncommuting_expiry");
    let store_exp = WidgetOutboxStore::new(&dir_exp);
    let mut snap_exp = WidgetStateSnapshot::<SetState>::default();
    store_exp
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 100,
                op_bytes: enc_u32(1),
            },
            1,
        )
        .unwrap();
    store_exp
        .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(2) }, 2)
        .unwrap();
    store_exp.drain_into_snapshot(&mut snap_exp, 50).unwrap();
    assert_eq!(
        store_exp.fold_state::<SetState>(50).unwrap().domain,
        SetState { value: 2, count: 2 }
    );
    assert_eq!(
        store_exp.fold_state::<SetState>(200).unwrap().domain,
        SetState { value: 2, count: 1 }
    );
    // Outbox is empty, yet drain at t=200 must expire the head of pending_suffix and compact Set(2).
    store_exp.drain_into_snapshot(&mut snap_exp, 200).unwrap();
    assert_eq!(snap_exp.domain, SetState { value: 2, count: 1 });
    assert!(snap_exp.pending_suffix.is_empty());
    let _ = fs::remove_dir_all(&dir_exp);
}

#[test]
fn pending_head_with_257_subsequent_writes_across_drains_counts_all_258_on_commit() {
    let dir = temp_container("r5_258_ops");
    let store = WidgetOutboxStore::new(&dir);
    let mut snap = WidgetStateSnapshot::<SetState>::default();

    let p = store
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 9_999,
                op_bytes: enc_u32(1),
            },
            1,
        )
        .unwrap();
    store
        .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(2) }, 2)
        .unwrap();
    store.drain_into_snapshot(&mut snap, 2).unwrap();

    for i in 3..=258u32 {
        store
            .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(i) }, u64::from(i))
            .unwrap();
        if i % 50 == 0 || i == 258 {
            store.drain_into_snapshot(&mut snap, 500).unwrap();
            assert!(
                snap.applied_floor_hlc.is_none(),
                "applied_floor_hlc must never pass unsettled pending op {p:?} at i={i}"
            );
            assert!(store.has_pending_op(p).unwrap());
            assert_eq!(
                store.fold_state::<SetState>(502).unwrap().domain,
                SetState { value: i, count: i }
            );
        }
    }

    assert_eq!(snap.pending_suffix.len(), 258);
    assert!(store.scan_outbox().unwrap().is_empty());

    store
        .append_op(OutboxOpKind::CommitPending { target_op_id: p }, 501)
        .unwrap();
    store.drain_into_snapshot(&mut snap, 501).unwrap();

    assert!(snap.pending_suffix.is_empty());
    assert!(!store.has_pending_op(p).unwrap());
    assert_eq!(snap.domain, SetState { value: 258, count: 258 });
    assert_eq!(snap.applied_op_ids.len(), MAX_APPLIED_OP_IDS);
    assert!(snap.applied_floor_hlc.is_some_and(|f| f >= p));
    assert_eq!(
        store.fold_state::<SetState>(502).unwrap().domain,
        SetState { value: 258, count: 258 }
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stalled_head_enforces_pending_suffix_cap_while_control_ops_still_settle() {
    let dir = temp_container("r5_suffix_cap");
    let store = WidgetOutboxStore::new(&dir);
    let mut snap = WidgetStateSnapshot::<SetState>::default();

    let p = store
        .append_op(
            OutboxOpKind::PendingApply {
                expires_at_ns: 1_000_000,
                op_bytes: enc_u32(1),
            },
            1,
        )
        .unwrap();

    for i in 2..=(MAX_PENDING_SUFFIX_OPS as u32) {
        store
            .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(i) }, u64::from(i))
            .unwrap();
        if i % 50 == 0 || i as usize == MAX_PENDING_SUFFIX_OPS {
            store.drain_into_snapshot(&mut snap, 5_000).unwrap();
        }
    }

    assert_eq!(snap.pending_suffix.len(), MAX_PENDING_SUFFIX_OPS);
    assert!(matches!(
        store.append_op(OutboxOpKind::Apply { op_bytes: enc_u32(9999) }, 6_000),
        Err(OutboxError::QueueFull {
            current,
            max: MAX_PENDING_SUFFIX_OPS,
        }) if current == MAX_PENDING_SUFFIX_OPS
    ));

    // Control op bypasses suffix cap to settle stalled head.
    store
        .append_op(OutboxOpKind::CommitPending { target_op_id: p }, 6_001)
        .unwrap();
    store.drain_into_snapshot(&mut snap, 6_001).unwrap();
    assert!(snap.pending_suffix.is_empty());
    assert_eq!(
        snap.domain,
        SetState {
            value: MAX_PENDING_SUFFIX_OPS as u32,
            count: MAX_PENDING_SUFFIX_OPS as u32,
        }
    );

    // Subsequent normal op succeeds once suffix clears.
    store
        .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(42) }, 6_002)
        .unwrap();
    store.drain_into_snapshot(&mut snap, 6_002).unwrap();
    assert_eq!(
        snap.domain,
        SetState {
            value: 42,
            count: MAX_PENDING_SUFFIX_OPS as u32 + 1,
        }
    );

    let _ = fs::remove_dir_all(&dir);
}

struct XorShift64(u64);
impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

#[derive(Clone)]
enum OracleEntry {
    Apply(u32),
    Pending {
        val: u32,
        expires_at_ns: u64,
        committed: bool,
        rolled_back: bool,
        expired_settled: bool,
    },
}

fn oracle_fold(log: &BTreeMap<OpId, OracleEntry>, now_ns: u64) -> ChainState {
    let mut st = ChainState::default();
    for entry in log.values() {
        match entry {
            OracleEntry::Apply(v) => st.apply(v),
            OracleEntry::Pending {
                val,
                expires_at_ns,
                committed,
                rolled_back,
                expired_settled,
            } => {
                if *rolled_back || *expired_settled {
                    continue;
                }
                if !*committed && now_ns > *expires_at_ns {
                    continue;
                }
                st.apply(val);
            }
        }
    }
    st
}

#[test]
fn randomized_property_fold_equality_across_drains_controls_expiries_and_crashes() {
    for seed in 1u64..=12 {
        let dir = temp_container(&format!("r5_prop_{seed}"));
        let store = WidgetOutboxStore::new(&dir);
        let mut snap = WidgetStateSnapshot::<ChainState>::default();
        let mut rng = XorShift64(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1));
        let mut log: BTreeMap<OpId, OracleEntry> = BTreeMap::new();
        let mut pending_ids: Vec<OpId> = Vec::new();
        let mut now_ns = 1_000u64;

        for step in 0..40u32 {
            now_ns += (rng.next() % 25) + 1;
            let action = rng.next() % 10;
            match action {
                0..=2 => {
                    let v = (rng.next() % 10_000) as u32;
                    let id = store
                        .append_op(OutboxOpKind::Apply { op_bytes: enc_u32(v) }, now_ns)
                        .unwrap();
                    log.insert(id, OracleEntry::Apply(v));
                }
                3..=4 => {
                    let v = (rng.next() % 10_000) as u32;
                    let ttl = (rng.next() % 120) + 10;
                    let exp = now_ns + ttl;
                    let id = store
                        .append_op(
                            OutboxOpKind::PendingApply {
                                expires_at_ns: exp,
                                op_bytes: enc_u32(v),
                            },
                            now_ns,
                        )
                        .unwrap();
                    log.insert(
                        id,
                        OracleEntry::Pending {
                            val: v,
                            expires_at_ns: exp,
                            committed: false,
                            rolled_back: false,
                            expired_settled: false,
                        },
                    );
                    pending_ids.push(id);
                }
                5 if !pending_ids.is_empty() => {
                    let idx = (rng.next() as usize) % pending_ids.len();
                    let target = pending_ids.swap_remove(idx);
                    if let Some(OracleEntry::Pending {
                        expires_at_ns,
                        committed,
                        rolled_back,
                        expired_settled,
                        ..
                    }) = log.get_mut(&target)
                        && !*rolled_back
                        && !*expired_settled
                        && now_ns <= *expires_at_ns
                    {
                        store
                            .append_op(OutboxOpKind::CommitPending { target_op_id: target }, now_ns)
                            .unwrap();
                        *committed = true;
                    }
                }
                6 if !pending_ids.is_empty() => {
                    let idx = (rng.next() as usize) % pending_ids.len();
                    let target = pending_ids.swap_remove(idx);
                    if let Some(OracleEntry::Pending {
                        committed,
                        rolled_back,
                        expired_settled,
                        ..
                    }) = log.get_mut(&target)
                        && !*committed
                        && !*expired_settled
                    {
                        store
                            .append_op(OutboxOpKind::RollbackOp { target_op_id: target }, now_ns)
                            .unwrap();
                        *rolled_back = true;
                    }
                }
                7 | 8 => {
                    // Full drain; mark any currently-expired pending ops as expired_settled in oracle.
                    let before_fold = store.fold_state::<ChainState>(now_ns).unwrap().domain;
                    assert_eq!(
                        before_fold,
                        oracle_fold(&log, now_ns),
                        "seed={seed} step={step} pre-drain mismatch"
                    );
                    store.drain_into_snapshot(&mut snap, now_ns).unwrap();
                    for entry in log.values_mut() {
                        if let OracleEntry::Pending {
                            expires_at_ns,
                            committed,
                            rolled_back,
                            expired_settled,
                            ..
                        } = entry
                            && !*committed
                            && !*rolled_back
                            && now_ns > *expires_at_ns
                        {
                            *expired_settled = true;
                        }
                    }
                }
                _ => {
                    // Simulated mid-drain crash: publish snapshot, unlink half the files, reload.
                    let (prepared, files) = store.prepare_drain(&snap, now_ns).unwrap();
                    store.publish_snapshot(&prepared).unwrap();
                    let half = files.len() / 2;
                    store.unlink_drained_files(&files[..half]).unwrap();
                    snap = store.read_snapshot::<ChainState>().unwrap().unwrap();
                    for entry in log.values_mut() {
                        if let OracleEntry::Pending {
                            expires_at_ns,
                            committed,
                            rolled_back,
                            expired_settled,
                            ..
                        } = entry
                            && !*committed
                            && !*rolled_back
                            && now_ns > *expires_at_ns
                        {
                            *expired_settled = true;
                        }
                    }
                }
            }

            // Structural invariant: sealed_hlc and applied_floor_hlc must ALWAYS precede pending_suffix.
            if let Some(first_suffix) = snap.pending_suffix.first() {
                if let Some(sealed) = snap.sealed_hlc() {
                    assert!(
                        sealed < first_suffix.id,
                        "seed={seed} step={step}: sealed {sealed:?} >= suffix head {:?}",
                        first_suffix.id
                    );
                }
                if let Some(floor) = snap.applied_floor_hlc {
                    assert!(
                        floor < first_suffix.id,
                        "seed={seed} step={step}: floor {floor:?} >= suffix head {:?}",
                        first_suffix.id
                    );
                }
            }

            let actual = store.fold_state::<ChainState>(now_ns).unwrap().domain;
            let expected = oracle_fold(&log, now_ns);
            assert_eq!(
                actual, expected,
                "seed={seed} step={step} fold mismatch after action {action}"
            );
        }

        // Advance well past all TTLs, drain twice, and assert exact final settlement.
        let settle_ns = now_ns + 10_000;
        store.drain_into_snapshot(&mut snap, settle_ns).unwrap();
        store.drain_into_snapshot(&mut snap, settle_ns).unwrap();
        assert!(snap.pending_suffix.is_empty());
        assert!(store.scan_outbox().unwrap().is_empty());
        assert_eq!(snap.domain, oracle_fold(&log, settle_ns));
        assert_eq!(
            store.fold_state::<ChainState>(settle_ns).unwrap().domain,
            oracle_fold(&log, settle_ns)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn concurrent_writers_and_drainer_never_lose_ops_below_sealed_floor() {
    let dir = temp_container("r5_concurrent_writers");
    let store = Arc::new(WidgetOutboxStore::new(&dir));
    let done = Arc::new(AtomicBool::new(false));
    let written = Arc::new(AtomicUsize::new(0));

    let drainer_store = Arc::clone(&store);
    let drainer_done = Arc::clone(&done);
    let drainer = thread::spawn(move || {
        let mut snap = WidgetStateSnapshot::<SetState>::default();
        let mut tick = 10_000u64;
        while !drainer_done.load(Ordering::Acquire) {
            tick += 1;
            let _ = drainer_store.drain_into_snapshot(&mut snap, tick);
            thread::yield_now();
        }
        // Final drains after writers finish.
        drainer_store
            .drain_into_snapshot(&mut snap, tick + 1_000)
            .expect("final drain 1");
        drainer_store
            .drain_into_snapshot(&mut snap, tick + 2_000)
            .expect("final drain 2");
        snap
    });

    let mut handles = Vec::new();
    for worker in 0..4u32 {
        let s = Arc::clone(&store);
        let w_cnt = Arc::clone(&written);
        handles.push(thread::spawn(move || {
            let mut ids = Vec::new();
            for i in 0..80u32 {
                let val = worker * 1_000 + i + 1;
                let wall = 1_000 + u64::from(i) * 5 + u64::from(worker);
                loop {
                    match s.append_op(OutboxOpKind::Apply { op_bytes: enc_u32(val) }, wall) {
                        Ok(id) => {
                            w_cnt.fetch_add(1, Ordering::Relaxed);
                            ids.push(id);
                            break;
                        }
                        Err(OutboxError::QueueFull { .. }) => thread::yield_now(),
                        Err(e) => panic!("unexpected append_op error on worker {worker}: {e}"),
                    }
                }
            }
            ids
        }));
    }

    let mut all_ids = BTreeSet::new();
    for h in handles {
        for id in h.join().expect("writer join") {
            assert!(all_ids.insert(id), "duplicate OpId generated: {id:?}");
        }
    }
    done.store(true, Ordering::Release);
    let final_snap = drainer.join().expect("drainer join");

    let total = written.load(Ordering::Relaxed);
    assert_eq!(total, 320);
    assert_eq!(final_snap.domain.count as usize, total);
    assert!(final_snap.pending_suffix.is_empty());
    assert!(store.scan_outbox().unwrap().is_empty());
    assert!(
        final_snap.applied_floor_hlc.is_some(),
        "320 ops (> MAX_APPLIED_OP_IDS=256) must exercise applied_floor_hlc advancement"
    );
    for id in &all_ids {
        assert!(
            final_snap.is_applied(*id),
            "returned OpId {id:?} was lost (not recorded in applied_op_ids or <= floor)"
        );
    }
    assert_eq!(
        store.fold_state::<SetState>(1_000_000).unwrap().domain,
        final_snap.domain
    );

    // Deterministic late-writer injection below sealed_hlc (above applied_floor_hlc):
    // Verify `fold_state` and `prepare_drain` refuse to apply an unapplied op <= sealed_hlc
    // out of order and leave its file untouched so a live late writer can reclaim and retry.
    let mut snap2 = final_snap.clone();
    let sealed = snap2.sealed_hlc().unwrap();
    let floor = snap2.applied_floor_hlc.unwrap();
    let late_id = OpId {
        hlc_ns: floor.hlc_ns,
        logical_seq: floor.logical_seq.saturating_add(1),
        writer_nonce: 0xDEAD_BEEF,
    };
    assert!(late_id > floor && late_id <= sealed && !snap2.is_applied(late_id));
    let env = OutboxOpEnvelope {
        id: late_id,
        kind: OutboxOpKind::Apply {
            op_bytes: enc_u32(77_777),
        },
    };
    let framed = encode_op_envelope(&env.encode_to_vec().unwrap()).unwrap();
    let late_path = store.outbox_dir().join(late_id.filename());
    fs::write(&late_path, framed).unwrap();

    assert_eq!(
        store.fold_state::<SetState>(1_000_000).unwrap().domain,
        snap2.domain,
        "fold_state must never apply an unrecorded op <= sealed_hlc out of order"
    );
    let (prep, drained) = store.prepare_drain(&snap2, 1_000_000).unwrap();
    assert_eq!(prep.domain, snap2.domain);
    assert!(
        drained.is_empty() && late_path.exists(),
        "prepare_drain must leave unapplied late file <= sealed_hlc for writer reclamation"
    );
    let _ = fs::remove_file(&late_path);
    snap2 = prep;
    let _ = snap2;

    let _ = fs::remove_dir_all(&dir);
}
