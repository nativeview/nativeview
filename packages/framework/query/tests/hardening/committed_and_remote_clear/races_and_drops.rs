//! Permanent adversarial regressions covering:
//! - `QueryClient::clear_epochs()` atomic snapshots & `drain_dirty_slots_unless_remote_clear`.
//! - `LazyRaw` races in `get_query_data` / `get_committed_query_data` (concurrent `clear()`,
//!   concurrent reader materializing an optimistic overlay, concurrent raw overwrite).
//! - Per-slot monotonic `committed_rev` CAS allowing concurrent lazy SSR decode mid-patch while
//!   rejecting real concurrent committed writes (including identical-bytes `complete_fetch`).
//! - Forwarding `wake_cb` on lazy-hydrated optimistic recomputation.
//! - Outside-lock `Drop` hardening across `set_query_data`, `complete_fetch` (accepted, same-bytes,
//!   stale, cancelled, error), `apply_optimistic` (matched, unmatched, upsert+GC eviction, seed),
//!   `rollback_optimistic`, `settle_optimistic` + `complete_fetch`, `gc_sweep`, `remove_query`,
//!   and displaced `RemoteClearCallback`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_query::{
    ManualClock, MemoryBroadcastBus, QueryClient, QueryClientConfig, QueryOptions, Shared,
};
use nativeview_rpc::{
    procedures, CallReply, CborCodec, CodecError, CodecFormat, RpcCodec, RpcError, TransportError,
};

use super::{doc, encode_doc, new_client, Doc, DocErr, DummyTransport, GetDoc};

type DecodeHook = Arc<Mutex<Option<Box<dyn FnMut() + Send + Sync>>>>;

#[derive(Clone, Default)]
struct InterceptDocCodec {
    inner: CborCodec,
    on_decode: DecodeHook,
}

impl CodecFormat for InterceptDocCodec {
    const CONTENT_TYPE: &'static str = <CborCodec as CodecFormat>::CONTENT_TYPE;
}

impl RpcCodec<u64> for InterceptDocCodec {
    fn encode_into(&self, value: &u64, buf: &mut Vec<u8>) -> Result<(), CodecError> {
        self.inner.encode_into(value, buf)
    }

    fn decode_bounded(&self, bytes: &[u8]) -> Result<u64, CodecError> {
        self.inner.decode_bounded(bytes)
    }
}

impl RpcCodec<Doc> for InterceptDocCodec {
    fn encode_into(&self, value: &Doc, buf: &mut Vec<u8>) -> Result<(), CodecError> {
        self.inner.encode_into(value, buf)
    }

    fn decode_bounded(&self, bytes: &[u8]) -> Result<Doc, CodecError> {
        let out = self.inner.decode_bounded(bytes)?;
        let hook = self
            .on_decode
            .lock()
            .expect("decode hook lock")
            .take();
        if let Some(mut f) = hook {
            f();
        }
        Ok(out)
    }
}

impl RpcCodec<DocErr> for InterceptDocCodec {
    fn encode_into(&self, value: &DocErr, buf: &mut Vec<u8>) -> Result<(), CodecError> {
        self.inner.encode_into(value, buf)
    }

    fn decode_bounded(&self, bytes: &[u8]) -> Result<DocErr, CodecError> {
        self.inner.decode_bounded(bytes)
    }
}

fn hydrate_intercept_client(
    docs: &[(u64, &str, i32)],
) -> (QueryClient<DummyTransport, InterceptDocCodec>, DecodeHook) {
    let clock = Shared::new(ManualClock::new(1_000));
    let src = new_client(Shared::clone(&clock));
    for &(id, title, count) in docs {
        src.set_query_data::<GetDoc>(&id, doc(id, title, count))
            .expect("seed doc");
    }
    let blob = src.dehydrate_bytes().expect("dehydrate docs");

    let hook: DecodeHook = Arc::new(Mutex::new(None));
    let codec = InterceptDocCodec {
        inner: CborCodec::default(),
        on_decode: Arc::clone(&hook),
    };
    let client = QueryClient::with_clock(
        DummyTransport,
        codec,
        clock,
        QueryClientConfig::default(),
    );
    assert_eq!(client.hydrate_bytes(&blob).expect("hydrate docs"), docs.len());
    (client, hook)
}

#[test]
fn clear_epochs_and_guarded_dirty_drain_prevent_remote_clear_toctou() {
    let clock = Shared::new(ManualClock::new(1_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = new_client(Shared::clone(&clock));
    let client_b = new_client(Shared::clone(&clock));
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 701);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 702);

    let hb = client_b
        .subscribe::<GetDoc>(&1, QueryOptions::default())
        .unwrap();
    client_b.set_query_data::<GetDoc>(&1, doc(1, "init", 1)).unwrap();
    let mut dirty = Vec::new();
    client_b.drain_dirty_slots(&mut dirty);
    assert_eq!(client_b.clear_epochs(), (0, 0));

    // Local clear bumps only `clear_epoch`, leaving `remote_clear_epoch == 0`.
    client_b.clear_local();
    assert_eq!(client_b.clear_epochs(), (1, 0));
    assert_eq!(
        client_b.drain_dirty_slots_unless_remote_clear(0, &mut dirty),
        (1, 0)
    );
    assert_eq!(dirty.len(), 1);

    // Remote `ClearAll` advances both to `(2, 2)`: guarded drain with `handled = 0` must leave
    // `dirty_slots` UNTOUCHED so bridge teardown runs before dirty slot triggers fire!
    client_a.clear();
    assert_eq!(client_b.clear_epochs(), (2, 2));
    assert_eq!(
        client_b.drain_dirty_slots_unless_remote_clear(0, &mut dirty),
        (2, 2)
    );
    assert!(
        dirty.is_empty(),
        "dirty_slots must not be drained while an unhandled remote clear is pending"
    );

    // Raw local clear afterward advances `clear_epoch` to 3 while `remote_clear_epoch` stays 2.
    client_b.clear_local();
    assert_eq!(client_b.clear_epochs(), (3, 2));
    assert_eq!(
        client_b.drain_dirty_slots_unless_remote_clear(1, &mut dirty),
        (3, 2)
    );
    assert!(dirty.is_empty());

    // Once `handled >= 2`, dirty slots drain cleanly with `(3, 2)`.
    assert_eq!(
        client_b.drain_dirty_slots_unless_remote_clear(2, &mut dirty),
        (3, 2)
    );
    assert_eq!(dirty.len(), 1);
    assert_eq!(dirty[0].0, hb.slot);
    client_b.unsubscribe(hb);
}

#[test]
fn lazy_raw_lookup_races_return_none_on_clear_and_overlay_on_concurrent_decode() {
    // 1. Concurrent `clear()` during `LazyRaw` decode on an ACTIVE slot -> `get_query_data` &
    //    `get_committed_query_data` MUST return `None` (never stale pre-clear decoded data!).
    let (client, hook) = hydrate_intercept_client(&[(1, "secret_active", 10), (2, "secret_idle", 20)]);
    let h1 = client
        .subscribe::<GetDoc>(&1, QueryOptions::default())
        .unwrap();
    let c_clear = client.clone();
    *hook.lock().unwrap() = Some(Box::new(move || {
        c_clear.clear();
    }));
    assert!(
        client.get_query_data::<GetDoc>(&1).is_none(),
        "concurrent clear() during lazy decode on active slot must return None"
    );
    assert!(client.get_committed_query_data::<GetDoc>(&1).is_none());
    client.unsubscribe(h1);

    // 2. Concurrent `clear()` during `LazyRaw` decode on an INACTIVE (evicted) slot -> `None`.
    let (client_idle, hook_idle) = hydrate_intercept_client(&[(2, "secret_idle", 20)]);
    let c_idle = client_idle.clone();
    *hook_idle.lock().unwrap() = Some(Box::new(move || {
        c_idle.clear();
    }));
    assert!(
        client_idle.get_committed_query_data::<GetDoc>(&2).is_none(),
        "concurrent clear() evicting inactive slot during lazy decode must return None"
    );

    // 3. Concurrent reader materializing an optimistic overlay during `LazyRaw` decode ->
    //    outer `get_query_data` MUST return the overlayed value (+100), whereas
    //    `get_committed_query_data` returns the committed baseline (10).
    let (client_ov, hook_ov) = hydrate_intercept_client(&[(1, "base", 10)]);
    let h_ov = client_ov
        .subscribe::<GetDoc>(&1, QueryOptions::default())
        .unwrap();
    let _opt = client_ov.apply_optimistic(|tx| {
        tx.update_query::<GetDoc>(&1, |prev| Doc {
            id: prev.id,
            title: format!("{}+ov", prev.title),
            count: prev.count + 100,
        })
        .unwrap();
    });
    let c_ov = client_ov.clone();
    *hook_ov.lock().unwrap() = Some(Box::new(move || {
        // Concurrent reader decodes `raw_response` and materializes the `+100` overlay.
        let snap = c_ov.read::<GetDoc>(h_ov);
        assert_eq!(snap.data.as_ref().unwrap().count, 110);
    }));
    let visible = client_ov
        .get_query_data::<GetDoc>(&1)
        .expect("visible overlayed data");
    assert_eq!(
        *visible,
        doc(1, "base+ov", 110),
        "get_query_data must return the materialized optimistic overlay when a concurrent reader decoded first"
    );
    assert_eq!(*client_ov.get_committed_query_data::<GetDoc>(&1).unwrap(), doc(1, "base", 10));
    client_ov.unsubscribe(h_ov);

    // 4. Concurrent `set_query_data` overwriting the slot during `LazyRaw` decode -> returns the
    //    newer committed value, never the stale decoded SSR bytes.
    let (client_ow, hook_ow) = hydrate_intercept_client(&[(1, "old_ssr", 1)]);
    let c_ow = client_ow.clone();
    *hook_ow.lock().unwrap() = Some(Box::new(move || {
        c_ow.set_query_data::<GetDoc>(&1, doc(1, "fresh_server", 99))
            .unwrap();
    }));
    assert_eq!(
        *client_ow.get_query_data::<GetDoc>(&1).unwrap(),
        doc(1, "fresh_server", 99)
    );
}

#[test]
fn committed_rev_cas_allows_concurrent_lazy_decode_and_rejects_same_bytes_fetch() {
    let clock = Shared::new(ManualClock::new(1_000));
    let src = new_client(Shared::clone(&clock));
    src.set_query_data::<GetDoc>(&1, doc(1, "ssr_1", 10)).unwrap();
    src.set_query_data::<GetDoc>(&2, doc(2, "ssr_2", 20)).unwrap();
    let blob = src.dehydrate_bytes().unwrap();

    let hydrated = new_client(Shared::clone(&clock));
    assert_eq!(hydrated.hydrate_bytes(&blob).unwrap(), 2);
    let h1 = hydrated
        .subscribe::<GetDoc>(&1, QueryOptions::default())
        .unwrap();
    let h2 = hydrated
        .subscribe::<GetDoc>(&2, QueryOptions::default())
        .unwrap();

    // 1. `patch_committed_query_data` on SSR-hydrated slot 1: `f` triggers `read()` (lazy decode
    //    `committed: None -> Some(decoded)`), which MUST NOT bump `committed_rev` or fail CAS!
    assert!(
        hydrated.patch_committed_query_data::<GetDoc>(&1, |d| {
            assert_eq!(*hydrated.read::<GetDoc>(h1).data.unwrap(), doc(1, "ssr_1", 10));
            Doc {
                id: d.id,
                title: "patched_after_lazy_read".into(),
                count: d.count + 5,
            }
        }),
        "lazy SSR decode mid-patch must not cause spurious CAS rejection"
    );
    assert_eq!(
        *hydrated.get_committed_query_data::<GetDoc>(&1).unwrap(),
        doc(1, "patched_after_lazy_read", 15)
    );

    // 2. `patch_each_committed` on still-lazy SSR-hydrated slot 2: `f` triggers `get_query_data()`
    //    mid-batch -> MUST commit cleanly without spurious CAS failure!
    let updated = hydrated.patch_each_committed::<GetDoc>(|d| {
        if d.id == 2 {
            assert_eq!(hydrated.get_query_data::<GetDoc>(&2).unwrap().count, 20);
            Some(Doc {
                id: d.id,
                title: "batch_patched_after_lazy_get".into(),
                count: d.count + 7,
            })
        } else {
            None
        }
    });
    assert_eq!(updated, 1);
    assert_eq!(
        *hydrated.get_committed_query_data::<GetDoc>(&2).unwrap(),
        doc(2, "batch_patched_after_lazy_get", 27)
    );

    // 3. Real committed write via `complete_fetch` (even with IDENTICAL raw bytes!) bumps
    //    `committed_rev` and MUST reject a racing `patch_committed_query_data`.
    let current = doc(1, "patched_after_lazy_read", 15);
    let (ticket, _) = hydrated.begin_fetch_for::<GetDoc>(h1).expect("ticket");
    assert!(
        !hydrated.patch_committed_query_data::<GetDoc>(&1, |_| {
            assert!(hydrated.complete_fetch::<GetDoc>(
                ticket,
                Ok(CallReply {
                    value: current.clone(),
                    raw_body: encode_doc(&current),
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                }),
            ));
            doc(1, "stale_patch", 999)
        }),
        "concurrent complete_fetch must bump committed_rev and reject racing patch"
    );
    assert_eq!(*hydrated.get_committed_query_data::<GetDoc>(&1).unwrap(), current);

    hydrated.unsubscribe(h1);
    hydrated.unsubscribe(h2);
}

#[test]
fn lazy_hydrated_optimistic_recompute_forwards_wake_callback() {
    let clock = Shared::new(ManualClock::new(1_000));
    let src = new_client(Shared::clone(&clock));
    src.set_query_data::<GetDoc>(&1, doc(1, "ssr", 5)).unwrap();
    let blob = src.dehydrate_bytes().unwrap();

    for committed_only in [false, true] {
        let hydrated = new_client(Shared::clone(&clock));
        assert_eq!(hydrated.hydrate_bytes(&blob).unwrap(), 1);
        let _opt = hydrated.apply_optimistic(|tx| {
            tx.update_query::<GetDoc>(&1, |prev| Doc {
                id: prev.id,
                title: format!("{}+opt", prev.title),
                count: prev.count + 10,
            })
            .unwrap();
        });
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = Arc::clone(&wakes);
        hydrated.set_wake_callback(Shared::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        }));

        if committed_only {
            assert_eq!(hydrated.get_committed_query_data::<GetDoc>(&1).unwrap().count, 5);
        } else {
            assert_eq!(hydrated.get_query_data::<GetDoc>(&1).unwrap().count, 15);
        }
        assert!(
            wakes.load(Ordering::Relaxed) >= 1,
            "lazy-hydrated optimistic recomputation must forward wake_cb (committed_only={committed_only})"
        );
    }
}

#[test]
fn reentrant_drop_probe_never_drops_inside_cache_lock_across_all_write_and_gc_paths() {
    #[derive(Clone, Default)]
    struct ProbeCodec;

    impl CodecFormat for ProbeCodec {
        const CONTENT_TYPE: &'static str = "application/x-reentrant-probe";
    }

    impl RpcCodec<u64> for ProbeCodec {
        fn encode_into(&self, value: &u64, buf: &mut Vec<u8>) -> Result<(), CodecError> {
            buf.extend_from_slice(&value.to_le_bytes());
            Ok(())
        }
        fn decode_bounded(&self, bytes: &[u8]) -> Result<u64, CodecError> {
            let arr: [u8; 8] = bytes
                .try_into()
                .map_err(|_| CodecError::Decode("bad u64".into()))?;
            Ok(u64::from_le_bytes(arr))
        }
    }

    struct DropProbe {
        key: u64,
        val: u32,
        client: QueryClient<DummyTransport, ProbeCodec>,
        reentries: Arc<AtomicUsize>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            let _ = self.client.get_query_data::<GetFullProbe>(&self.key);
            let _ = self.client.get_committed_query_data::<GetFullProbe>(&self.key);
            let _ = self.client.clear_epochs();
            let _ = self.client.live_slot_count();
            self.reentries.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl RpcCodec<DropProbe> for ProbeCodec {
        fn encode_into(&self, value: &DropProbe, buf: &mut Vec<u8>) -> Result<(), CodecError> {
            buf.extend_from_slice(&value.val.to_le_bytes());
            Ok(())
        }
        fn decode_bounded(&self, _bytes: &[u8]) -> Result<DropProbe, CodecError> {
            Err(CodecError::Decode("unused".into()))
        }
    }

    procedures! {
        query GetFullProbe = "hardening.v1.FullProbes/Get" (u64) -> DropProbe, DocErr;
    }

    let clock = Shared::new(ManualClock::new(1_000));
    let clock_clone = Shared::clone(&clock);
    let client = QueryClient::with_clock(
        DummyTransport,
        ProbeCodec,
        clock_clone,
        QueryClientConfig {
            max_entries: 3,
            default_options: QueryOptions::default().gc_time_ms(10),
            ..QueryClientConfig::default()
        },
    );
    let reentries = Arc::new(AtomicUsize::new(0));
    let mk = |key: u64, val: u32| DropProbe {
        key,
        val,
        client: client.clone(),
        reentries: Arc::clone(&reentries),
    };

    // 1. Direct `set_query_data` replacing previous committed value & error.
    let h1 = client
        .subscribe::<GetFullProbe>(&1, QueryOptions::default().gc_time_ms(10))
        .unwrap();
    client.set_query_data::<GetFullProbe>(&1, mk(1, 1)).unwrap();
    client.set_query_data::<GetFullProbe>(&1, mk(1, 2)).unwrap();

    // 2. `complete_fetch`: accepted replacement, same-bytes discard, stale discard, cancelled, error.
    let (t_ok, _) = client.begin_fetch_for::<GetFullProbe>(h1).unwrap();
    assert!(client.complete_fetch::<GetFullProbe>(
        t_ok,
        Ok(CallReply {
            value: mk(1, 3),
            raw_body: Bytes::copy_from_slice(&3u32.to_le_bytes()),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        }),
    ));
    let (t_same, _) = client.begin_fetch_for::<GetFullProbe>(h1).unwrap();
    assert!(client.complete_fetch::<GetFullProbe>(
        t_same,
        Ok(CallReply {
            value: mk(1, 3),
            raw_body: Bytes::copy_from_slice(&3u32.to_le_bytes()),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        }),
    ));
    let (t_stale, _) = client.begin_fetch_for::<GetFullProbe>(h1).unwrap();
    client.invalidate_handles(&[h1]);
    assert!(!client.complete_fetch::<GetFullProbe>(
        t_stale,
        Ok(CallReply {
            value: mk(1, 4),
            raw_body: Bytes::copy_from_slice(&4u32.to_le_bytes()),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        }),
    ));
    let (t_cancel, _) = client.begin_fetch_for::<GetFullProbe>(h1).unwrap();
    assert!(client.complete_fetch::<GetFullProbe>(
        t_cancel,
        Err(RpcError::Transport(TransportError::cancelled("abort"))),
    ));

    // 3. `apply_optimistic` (unmatched tx.ops closure holding DropProbe, matched seed_query,
    //    settle_optimistic + complete_fetch retiring layer, and rollback_optimistic).
    let captured_unmatched = Arc::new(mk(999, 99));
    let c_unm = Arc::clone(&captured_unmatched);
    let _noop_opt = client.apply_optimistic(move |tx| {
        let cap = Arc::clone(&c_unm);
        tx.update_query::<GetFullProbe>(&999, move |prev| {
            let _keep = &cap;
            DropProbe {
                key: prev.key,
                val: prev.val + 1,
                client: prev.client.clone(),
                reentries: Arc::clone(&prev.reentries),
            }
        })
        .unwrap();
    });
    drop(captured_unmatched);

    let seed_h = client.apply_optimistic(|tx| {
        tx.seed_query::<GetFullProbe>(&1, mk(1, 50)).unwrap();
    });
    let _ = client.settle_optimistic(&seed_h);
    let (t_settle, _) = client.begin_fetch_for::<GetFullProbe>(h1).unwrap();
    assert!(client.complete_fetch::<GetFullProbe>(
        t_settle,
        Ok(CallReply {
            value: mk(1, 51),
            raw_body: Bytes::copy_from_slice(&51u32.to_le_bytes()),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        }),
    ));

    let rb_h = client.apply_optimistic(|tx| {
        tx.seed_query::<GetFullProbe>(&1, mk(1, 60)).unwrap();
    });
    client.rollback_optimistic(&rb_h);

    // 4. `gc_sweep` (both explicit and triggered via `apply_optimistic` upsert over `max_entries`)
    //    and `remove_query` dropping evicted `DropProbe` strictly outside `CacheLock`.
    client.set_query_data::<GetFullProbe>(&2, mk(2, 20)).unwrap();
    client.set_query_data::<GetFullProbe>(&3, mk(3, 30)).unwrap();
    clock.advance(50);
    let upsert_opt = client.apply_optimistic(|tx| {
        tx.seed_query::<GetFullProbe>(&4, mk(4, 40)).unwrap();
    });
    client.rollback_optimistic(&upsert_opt);
    client.unsubscribe(h1);
    clock.advance(50);
    assert!(client.gc_sweep(64) >= 1);
    client.set_query_data::<GetFullProbe>(&5, mk(5, 50)).unwrap();
    assert!(client.remove_query::<GetFullProbe>(&5).unwrap());

    // 5. Displaced `RemoteClearCallback` drops strictly outside `CacheLock`.
    struct CbDropProbe {
        client: QueryClient<DummyTransport, ProbeCodec>,
        dropped: Arc<AtomicBool>,
    }
    impl Drop for CbDropProbe {
        fn drop(&mut self) {
            let _ = self.client.clear_epochs();
            let _ = self.client.live_slot_count();
            self.dropped.store(true, Ordering::Relaxed);
        }
    }
    let cb_dropped_1 = Arc::new(AtomicBool::new(false));
    let cb_dropped_2 = Arc::new(AtomicBool::new(false));
    let p1 = CbDropProbe {
        client: client.clone(),
        dropped: Arc::clone(&cb_dropped_1),
    };
    let p2 = CbDropProbe {
        client: client.clone(),
        dropped: Arc::clone(&cb_dropped_2),
    };
    let _tok1 = client.set_remote_clear_callback(Shared::new(move |_| {
        let _ = &p1;
    }));
    let tok2 = client.set_remote_clear_callback(Shared::new(move |_| {
        let _ = &p2;
    }));
    assert!(cb_dropped_1.load(Ordering::Relaxed));
    client.clear_remote_clear_callback(tok2);
    assert!(cb_dropped_2.load(Ordering::Relaxed));

    assert!(
        reentries.load(Ordering::Relaxed) >= 10,
        "DropProbe::drop must have re-entered CacheLock across every write, settle, rollback, and GC path"
    );
}

#[test]
fn get_query_data_succeeds_during_thread_local_teardown() {
    use core::cell::RefCell;

    struct TlsTeardownReader {
        client: QueryClient<DummyTransport, CborCodec>,
        observed: Arc<AtomicUsize>,
    }

    impl Drop for TlsTeardownReader {
        fn drop(&mut self) {
            if let Some(d) = self.client.get_query_data::<GetDoc>(&1) {
                self.observed.store(d.count as usize, Ordering::Relaxed);
            }
        }
    }

    thread_local! {
        static TEARDOWN_READER: RefCell<Option<TlsTeardownReader>> = const { RefCell::new(None) };
    }

    let clock = Shared::new(ManualClock::new(1_000));
    let client = new_client(clock);
    client.set_query_data::<GetDoc>(&1, doc(1, "tls_ok", 42)).unwrap();
    let observed = Arc::new(AtomicUsize::new(0));
    let obs_bg = Arc::clone(&observed);
    let c_bg = client.clone();

    std::thread::spawn(move || {
        // Initialize `TEARDOWN_READER` BEFORE touching `KEY_ENCODE_SCRATCH` so LIFO TLS teardown
        // destroys `KEY_ENCODE_SCRATCH` first and exercises the `try_with` fallback without panic.
        TEARDOWN_READER.with(|cell| {
            *cell.borrow_mut() = Some(TlsTeardownReader {
                client: c_bg.clone(),
                observed: obs_bg,
            });
        });
        assert_eq!(c_bg.get_query_data::<GetDoc>(&1).unwrap().count, 42);
    })
    .join()
    .expect("thread exit during TLS teardown must not panic");

    assert_eq!(observed.load(Ordering::Relaxed), 42);
}
