//! Hardening regressions for side-effect-free `QueryClient::{get_query_data,
//! get_committed_query_data}`, lock-free `QueryClient::{patch_committed_query_data,
//! patch_each_committed}`, and cross-tab `RemoteClearCallback` ordering & lock safety.

mod races_and_drops;
mod snapshot_optimistic;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_query::{
    ManualClock, MemoryBroadcastBus, QueryClient, QueryClientConfig, QueryOptions, Shared,
};
use nativeview_rpc::{
    procedures, BoxFuture, CallReply, CborCodec, CodecError, CodecFormat, DomainStatus, RawCall,
    RawReply, RpcCodec, RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_test_support::count_allocs;

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct Doc {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    count: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DocErr {
    #[n(0)]
    NotFound,
}

impl DomainStatus for DocErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::NotFound
    }
}

procedures! {
    query GetDoc = "hardening.v1.Docs/Get" (u64) -> Doc, DocErr,
        tags |id, sink| { sink.push(Tag64::keyed("doc", *id)); };
    query GetOther = "hardening.v1.Other/Get" (u64) -> Doc, DocErr,
        tags |id, sink| { sink.push(Tag64::keyed("other", *id)); };
}

#[derive(Clone, Default)]
struct DummyTransport;

impl Transport for DummyTransport {
    fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async { Err(TransportError::network("unused")) })
    }
}

fn new_client(clock: Shared<ManualClock>) -> QueryClient<DummyTransport, CborCodec> {
    QueryClient::with_clock(
        DummyTransport,
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    )
}

fn doc(id: u64, title: &str, count: i32) -> Doc {
    Doc {
        id,
        title: title.into(),
        count,
    }
}

fn encode_doc(d: &Doc) -> Bytes {
    let mut buf = Vec::new();
    CborCodec::default()
        .encode_into(d, &mut buf)
        .expect("encode doc");
    Bytes::from(buf)
}

#[test]
fn patch_committed_rebases_optimistic_overlay_rolls_back_cleanly_and_reads_zero_alloc() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = new_client(Shared::clone(&clock));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let _sync = client.attach_sync_with_sender_id(Shared::clone(&bus), 11);

    let h = client
        .subscribe::<GetDoc>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client.set_query_data::<GetDoc>(&1, doc(1, "v0", 10)).unwrap();
    let sent_after_set = bus.sent_count();

    // Stack an optimistic overlay (+100) on top of committed baseline (count = 10).
    let opt = client.apply_optimistic(|tx| {
        tx.update_query::<GetDoc>(&1, |prev| Doc {
            id: prev.id,
            title: prev.title.clone(),
            count: prev.count + 100,
        })
        .unwrap();
    });

    // Warm up thread-local key scratch buffer, then verify steady-state 0-alloc reads (hit & miss).
    assert_eq!(client.get_query_data::<GetDoc>(&1).unwrap().count, 110);
    assert_eq!(client.get_committed_query_data::<GetDoc>(&1).unwrap().count, 10);
    assert!(client.get_query_data::<GetDoc>(&999).is_none());

    let (_, pos) = count_allocs(|| {
        let _probe = String::from("query-read-positive-control");
    });
    assert!(pos > 0);
    let (acc, read_allocs) = count_allocs(|| {
        let mut total = 0i32;
        for _ in 0..100 {
            total += client.get_query_data::<GetDoc>(&1).unwrap().count;
            total += client.get_committed_query_data::<GetDoc>(&1).unwrap().count;
            assert!(client.get_query_data::<GetDoc>(&999).is_none());
            assert!(client.get_committed_query_data::<GetDoc>(&999).is_none());
        }
        total
    });
    assert_eq!(acc, 100 * 120);
    assert_eq!(
        read_allocs, 0,
        "steady-state get_query_data / get_committed_query_data must allocate 0 bytes"
    );

    // Patch committed baseline while optimistic overlay is active -> overlay rebases on top,
    // committed gets patched value, and BroadcastChannel emits ZERO packets.
    assert!(client.patch_committed_query_data::<GetDoc>(&1, |prev| Doc {
        id: prev.id,
        title: "push_v1".into(),
        count: prev.count + 10,
    }));
    assert_eq!(
        bus.sent_count(),
        sent_after_set,
        "patch_committed_query_data must never broadcast over BroadcastChannel"
    );

    let visible = client.get_query_data::<GetDoc>(&1).unwrap();
    assert_eq!(*visible, doc(1, "push_v1", 120));
    let committed = client.get_committed_query_data::<GetDoc>(&1).unwrap();
    assert_eq!(*committed, doc(1, "push_v1", 20));
    assert_eq!(*client.read::<GetDoc>(h).data.unwrap(), doc(1, "push_v1", 120));

    // Roll back the failed optimistic overlay -> cleanly reveals patched committed baseline (20),
    // never baking the failed (+100) overlay into committed truth.
    client.rollback_optimistic(&opt);
    assert_eq!(*client.get_query_data::<GetDoc>(&1).unwrap(), doc(1, "push_v1", 20));
    assert_eq!(
        *client.get_committed_query_data::<GetDoc>(&1).unwrap(),
        doc(1, "push_v1", 20)
    );
    assert_eq!(client.read::<GetDoc>(h).optimistic_count, 0);
    client.unsubscribe(h);
}

#[test]
fn patch_committed_preserves_in_flight_fetch_options_side_effects_and_handles_lazy_hydration() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = new_client(Shared::clone(&clock));

    let wakes = Arc::new(AtomicUsize::new(0));
    let tag_flips = Arc::new(AtomicUsize::new(0));
    let w_cb = Arc::clone(&wakes);
    let t_cb = Arc::clone(&tag_flips);
    client.set_wake_callback(Shared::new(move || {
        w_cb.fetch_add(1, Ordering::Relaxed);
    }));
    client.set_tag_interest_callback(Shared::new(move || {
        t_cb.fetch_add(1, Ordering::Relaxed);
    }));

    // 1. Missing slot: zero side effects (no slot allocation, no wake, no tag flip).
    assert!(client.get_query_data::<GetDoc>(&404).is_none());
    assert!(client.get_committed_query_data::<GetDoc>(&404).is_none());
    assert!(!client.patch_committed_query_data::<GetDoc>(&404, |_| doc(404, "bad", 1)));
    assert_eq!(client.live_slot_count(), 0);
    assert_eq!(client.tag_edge_count(), 0);
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    assert_eq!(tag_flips.load(Ordering::Relaxed), 0);

    // 2. Seed slot, invalidate, start in-flight refetch, then patch committed mid-flight.
    let opts = QueryOptions::default()
        .stale_time_ms(45_000)
        .gc_time_ms(123_000);
    let h = client.subscribe::<GetDoc>(&1, opts).unwrap();
    let initial = doc(1, "server_v0", 1);
    client.set_query_data::<GetDoc>(&1, initial.clone()).unwrap();
    let _ = client.invalidate_tags(&[Tag64::keyed("doc", 1)]);
    let (ticket, _call) = client.begin_fetch_for::<GetDoc>(h).expect("begin_fetch");
    let before = client.read::<GetDoc>(h);
    assert!(before.is_fetching);
    assert!(before.is_invalidated);

    assert!(client.patch_committed_query_data::<GetDoc>(&1, |_| doc(1, "push_mid", 2)));
    let during = client.read::<GetDoc>(h);
    assert_eq!(*during.data.unwrap(), doc(1, "push_mid", 2));
    assert!(during.is_fetching, "must not clear FLAG_IS_FETCHING");
    assert!(during.is_invalidated, "must not clear FLAG_IS_INVALIDATED");
    assert_eq!(
        during.invalidation_version, before.invalidation_version,
        "must not bump fetch_gen"
    );

    // Complete in-flight refetch even when server returns the original bytes (`initial`), proving
    // neither fetch_gen nor stale `raw_response` blocks the authoritative refetch commit.
    let accepted = client.complete_fetch::<GetDoc>(
        ticket,
        Ok(CallReply {
            value: initial.clone(),
            raw_body: encode_doc(&initial),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        }),
    );
    assert!(accepted, "in-flight refetch must still commit after patch_committed_query_data");
    let after_fetch = client.read::<GetDoc>(h);
    assert!(!after_fetch.is_fetching);
    assert!(!after_fetch.is_invalidated);
    assert_eq!(*after_fetch.data.unwrap(), initial);

    // 3. Unsubscribe -> inactive slot preserves `QueryOptions` (`stale_time_ms == 45_000`) and
    //    zero tag-interest callbacks fire across reads & committed patches.
    client.unsubscribe(h);
    assert_eq!(client.active_slot_count(), 0);
    let flips_before = tag_flips.load(Ordering::Relaxed);
    assert!(client.patch_committed_query_data::<GetDoc>(&1, |_| doc(1, "inactive_patch", 3)));
    assert_eq!(client.get_query_data::<GetDoc>(&1).unwrap().count, 3);
    assert_eq!(client.active_slot_count(), 0);
    assert_eq!(tag_flips.load(Ordering::Relaxed), flips_before);
    clock.advance(40_000);
    let h_check = client.subscribe::<GetDoc>(&1, opts).unwrap();
    assert!(!client.read::<GetDoc>(h_check).is_stale);
    clock.advance(6_000);
    assert!(client.read::<GetDoc>(h_check).is_stale);
    client.unsubscribe(h_check);

    // 4. Optimistic-seed-only slot (no committed baseline): `get_query_data` sees seed,
    //    `get_committed_query_data` returns `None`, `patch_committed_query_data` returns `false`.
    let seed_opt = client.apply_optimistic(|tx| {
        tx.seed_query::<GetDoc>(&77, doc(77, "seeded", 7)).unwrap();
    });
    assert_eq!(client.get_query_data::<GetDoc>(&77).unwrap().count, 7);
    assert!(client.get_committed_query_data::<GetDoc>(&77).is_none());
    assert!(!client.patch_committed_query_data::<GetDoc>(&77, |_| doc(77, "nope", 8)));
    client.rollback_optimistic(&seed_opt);

    // 5. Lazy-hydrated SSR slot (`committed == None`, `raw_response == Some`): reads & patches
    //    decode cleanly outside `CacheLock` and rebase deferred optimistic overlays.
    let blob = client.dehydrate_bytes().unwrap();
    let hydrated = new_client(Shared::clone(&clock));
    assert_eq!(hydrated.hydrate_bytes(&blob).unwrap(), 1);
    let h_opt = hydrated.apply_optimistic(|tx| {
        tx.update_query::<GetDoc>(&1, |prev| Doc {
            id: prev.id,
            title: format!("{}+opt", prev.title),
            count: prev.count + 50,
        })
        .unwrap();
    });
    assert!(hydrated.patch_committed_query_data::<GetDoc>(&1, |prev| Doc {
        id: prev.id,
        title: format!("{}_hydrated_patch", prev.title),
        count: prev.count + 1,
    }));
    assert_eq!(
        *hydrated.get_committed_query_data::<GetDoc>(&1).unwrap(),
        doc(1, "inactive_patch_hydrated_patch", 4)
    );
    assert_eq!(
        *hydrated.get_query_data::<GetDoc>(&1).unwrap(),
        doc(1, "inactive_patch_hydrated_patch+opt", 54)
    );
    hydrated.rollback_optimistic(&h_opt);
    assert_eq!(
        *hydrated.get_query_data::<GetDoc>(&1).unwrap(),
        doc(1, "inactive_patch_hydrated_patch", 4)
    );
}

#[test]
fn patch_committed_cas_guards_concurrent_clear_and_set_and_drops_outside_cache_lock() {
    #[derive(Clone, Default)]
    struct ProbeCodec;

    impl CodecFormat for ProbeCodec {
        const CONTENT_TYPE: &'static str = "application/x-probe";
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
        drop_reentries: Arc<AtomicUsize>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            // Re-entering `QueryClient`'s `CacheLock` inside `Drop` deadlocks on native `Mutex`
            // if any value is dropped while holding the lock.
            let _ = self.client.get_query_data::<GetProbe>(&self.key);
            let _ = self.client.get_committed_query_data::<GetProbe>(&self.key);
            self.drop_reentries.fetch_add(1, Ordering::Relaxed);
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
        query GetProbe = "hardening.v1.Probes/Get" (u64) -> DropProbe, DocErr;
    }

    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        DummyTransport,
        ProbeCodec,
        clock,
        QueryClientConfig::default(),
    );
    let drop_reentries = Arc::new(AtomicUsize::new(0));
    let mk = |key: u64, val: u32| DropProbe {
        key,
        val,
        client: client.clone(),
        drop_reentries: Arc::clone(&drop_reentries),
    };

    client.set_query_data::<GetProbe>(&1, mk(1, 10)).unwrap();

    // 1. Successful patch without overlays drops old committed value strictly outside `CacheLock`.
    assert!(client.patch_committed_query_data::<GetProbe>(&1, |prev| mk(1, prev.val + 1)));
    assert_eq!(client.get_committed_query_data::<GetProbe>(&1).unwrap().val, 11);

    // 2. Successful patch WITH active optimistic overlay drops BOTH old committed AND old
    //    `effective_optimistic` strictly outside `CacheLock`.
    let c_opt = client.clone();
    let dr_opt = Arc::clone(&drop_reentries);
    let opt = client.apply_optimistic(move |tx| {
        tx.update_query::<GetProbe>(&1, move |prev| DropProbe {
            key: 1,
            val: prev.val + 100,
            client: c_opt.clone(),
            drop_reentries: Arc::clone(&dr_opt),
        })
        .unwrap();
    });
    assert_eq!(client.get_query_data::<GetProbe>(&1).unwrap().val, 111);
    assert!(client.patch_committed_query_data::<GetProbe>(&1, |prev| mk(1, prev.val + 9)));
    assert_eq!(client.get_committed_query_data::<GetProbe>(&1).unwrap().val, 20);
    assert_eq!(client.get_query_data::<GetProbe>(&1).unwrap().val, 120);
    client.rollback_optimistic(&opt);

    // 3. Concurrent `set_query_data` inside `f` rejects stale CAS and drops rejected value outside lock.
    assert!(!client.patch_committed_query_data::<GetProbe>(&1, |_| {
        client.set_query_data::<GetProbe>(&1, mk(1, 777)).unwrap();
        mk(1, 999)
    }));
    assert_eq!(client.get_committed_query_data::<GetProbe>(&1).unwrap().val, 777);

    // 4. Concurrent `patch_committed_query_data` inside `f`: inner wins, outer CAS rejects cleanly.
    assert!(!client.patch_committed_query_data::<GetProbe>(&1, |_| {
        assert!(client.patch_committed_query_data::<GetProbe>(&1, |_| mk(1, 888)));
        mk(1, 111)
    }));
    assert_eq!(client.get_committed_query_data::<GetProbe>(&1).unwrap().val, 888);

    // 5. Concurrent `clear()` inside `f` rejects CAS and never resurrects cleared slot.
    let h = client.subscribe::<GetProbe>(&1, QueryOptions::default()).unwrap();
    assert!(!client.patch_committed_query_data::<GetProbe>(&1, |_| {
        client.clear();
        mk(1, 555)
    }));
    assert!(client.get_committed_query_data::<GetProbe>(&1).is_none());
    assert!(client.get_query_data::<GetProbe>(&1).is_none());
    client.unsubscribe(h);

    assert!(
        drop_reentries.load(Ordering::Relaxed) >= 6,
        "DropProbe::drop must have re-entered CacheLock across replaced, rebased, rejected, and cleared paths"
    );
}

#[test]
fn patch_each_committed_updates_matching_slots_and_skips_none_without_dirtying() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = new_client(Shared::clone(&clock));
    let wakes = Arc::new(AtomicUsize::new(0));
    let w_cb = Arc::clone(&wakes);
    client.set_wake_callback(Shared::new(move || {
        w_cb.fetch_add(1, Ordering::Relaxed);
    }));

    let h1 = client.subscribe::<GetDoc>(&1, QueryOptions::default()).unwrap();
    let h2 = client.subscribe::<GetDoc>(&2, QueryOptions::default()).unwrap();
    let h3 = client.subscribe::<GetDoc>(&3, QueryOptions::default()).unwrap();
    let ho = client.subscribe::<GetOther>(&1, QueryOptions::default()).unwrap();
    client.set_query_data::<GetDoc>(&1, doc(1, "one", 10)).unwrap();
    client.set_query_data::<GetDoc>(&2, doc(2, "two", 20)).unwrap();
    client.set_query_data::<GetDoc>(&3, doc(3, "three", 30)).unwrap();
    client.set_query_data::<GetOther>(&1, doc(1, "other", 10)).unwrap();

    // Add an optimistic overlay on slot 1 to confirm rebasing inside `patch_each_committed`.
    let opt1 = client.apply_optimistic(|tx| {
        tx.update_query::<GetDoc>(&1, |prev| Doc {
            id: prev.id,
            title: prev.title.clone(),
            count: prev.count + 1000,
        })
        .unwrap();
    });

    let mut dirty = Vec::new();
    client.drain_dirty_slots(&mut dirty);
    wakes.store(0, Ordering::Relaxed);

    let v1_before = client.read::<GetDoc>(h1).data_version;
    let v2_before = client.read::<GetDoc>(h2).data_version;
    let v3_before = client.read::<GetDoc>(h3).data_version;
    let vo_before = client.read::<GetOther>(ho).data_version;

    // Update only slots whose id is odd (1 and 3); return `None` for slot 2.
    let patched = client.patch_each_committed::<GetDoc>(|d| {
        (d.id % 2 == 1).then(|| Doc {
            id: d.id,
            title: format!("{}_patched", d.title),
            count: d.count + 5,
        })
    });
    assert_eq!(patched, 2);
    assert_eq!(
        wakes.load(Ordering::Relaxed),
        1,
        "patch_each_committed must fire ONE coalesced wake"
    );

    client.drain_dirty_slots(&mut dirty);
    let dirty_slots: Vec<_> = dirty.iter().map(|(s, _)| *s).collect();
    assert!(dirty_slots.contains(&h1.slot));
    assert!(dirty_slots.contains(&h3.slot));
    assert!(!dirty_slots.contains(&h2.slot), "skipped slot 2 must not be dirtied");
    assert!(!dirty_slots.contains(&ho.slot), "different procedure must not be dirtied");

    assert!(client.read::<GetDoc>(h1).data_version > v1_before);
    assert_eq!(client.read::<GetDoc>(h2).data_version, v2_before);
    assert!(client.read::<GetDoc>(h3).data_version > v3_before);
    assert_eq!(client.read::<GetOther>(ho).data_version, vo_before);

    assert_eq!(*client.get_committed_query_data::<GetDoc>(&1).unwrap(), doc(1, "one_patched", 15));
    assert_eq!(*client.get_query_data::<GetDoc>(&1).unwrap(), doc(1, "one_patched", 1015));
    assert_eq!(*client.get_committed_query_data::<GetDoc>(&2).unwrap(), doc(2, "two", 20));
    assert_eq!(*client.get_committed_query_data::<GetDoc>(&3).unwrap(), doc(3, "three_patched", 35));

    // Returning `None` for every slot produces 0 updates, 0 wakes, and 0 dirty slots.
    wakes.store(0, Ordering::Relaxed);
    assert_eq!(client.patch_each_committed::<GetDoc>(|_| None), 0);
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    client.drain_dirty_slots(&mut dirty);
    assert!(dirty.is_empty());

    // Per-slot CAS: racing `set_query_data` on slot 1 rejects slot 1 while slot 2 still commits.
    let partial = client.patch_each_committed::<GetDoc>(|d| {
        if d.id == 1 {
            client.set_query_data::<GetDoc>(&1, doc(1, "raced", 99)).unwrap();
            return Some(doc(1, "stale_batch", 0));
        }
        (d.id == 2).then(|| doc(2, "two_v2", 22))
    });
    assert_eq!(partial, 1);
    assert_eq!(*client.get_committed_query_data::<GetDoc>(&1).unwrap(), doc(1, "raced", 99));
    assert_eq!(*client.get_committed_query_data::<GetDoc>(&2).unwrap(), doc(2, "two_v2", 22));

    client.rollback_optimistic(&opt1);
    client.unsubscribe(h1);
    client.unsubscribe(h2);
    client.unsubscribe(h3);
    client.unsubscribe(ho);
}

#[test]
fn remote_clear_callback_fires_outside_lock_before_wake_and_never_on_local_clear() {
    let clock = Shared::new(ManualClock::new(1_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = new_client(Shared::clone(&clock));
    let client_b = new_client(Shared::clone(&clock));
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 101);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 202);

    let events_a = Arc::new(Mutex::new(Vec::<String>::new()));
    let events_b = Arc::new(Mutex::new(Vec::<String>::new()));

    let ea = Arc::clone(&events_a);
    let _tok_a = client_a.set_remote_clear_callback(Shared::new(move |ep| {
        ea.lock().unwrap().push(format!("remote:{ep}"));
    }));

    let eb_remote = Arc::clone(&events_b);
    let cb_client = client_b.clone();
    let tok_b = client_b.set_remote_clear_callback(Shared::new(move |ep| {
        // Re-enter `CacheLock` inside callback to prove lock is NOT held.
        let cur_epoch = cb_client.clear_epoch();
        let live = cb_client.live_slot_count();
        let data = cb_client.get_query_data::<GetDoc>(&1);
        assert_eq!(cur_epoch, ep);
        assert!(data.is_none());
        eb_remote
            .lock()
            .unwrap()
            .push(format!("remote:{ep}:live={live}"));
    }));

    let eb_wake = Arc::clone(&events_b);
    client_b.set_wake_callback(Shared::new(move || {
        eb_wake.lock().unwrap().push("wake".into());
    }));

    let hb = client_b.subscribe::<GetDoc>(&1, QueryOptions::default()).unwrap();
    client_b.set_query_data::<GetDoc>(&1, doc(1, "secret", 42)).unwrap();
    events_b.lock().unwrap().clear();

    // 1. Local `clear_local()` on Tab A wipes Tab A ONLY (0 broadcasts, 0 remote_clear calls).
    client_a.set_query_data::<GetDoc>(&1, doc(1, "a_only", 1)).unwrap();
    let sent_before_local = bus.sent_count();
    client_a.clear_local();
    assert_eq!(bus.sent_count(), sent_before_local);
    assert!(events_a.lock().unwrap().is_empty());
    assert!(events_b.lock().unwrap().is_empty());
    assert_eq!(client_b.get_query_data::<GetDoc>(&1).unwrap().count, 42);
    assert_eq!(client_a.remote_clear_epoch(), 0);
    assert_eq!(client_b.remote_clear_epoch(), 0);

    // 2. Broadcasting `client_a.clear()` delivers `ClearAll` to Tab B:
    //    - Tab A's own `remote_clear_cb` does NOT fire.
    //    - Tab B's `remote_clear_cb` fires strictly outside `CacheLock` BEFORE `wake_cb`.
    client_a.clear();
    assert!(
        events_a.lock().unwrap().is_empty(),
        "local client.clear() must never invoke local remote_clear_cb"
    );
    assert_eq!(client_b.clear_epoch(), 1);
    assert_eq!(client_b.remote_clear_epoch(), 1);
    assert_eq!(
        events_b.lock().unwrap().as_slice(),
        &["remote:1:live=1".to_owned(), "wake".to_owned()],
        "remote_clear_cb must run BEFORE wake_cb on remote ClearAll"
    );

    // 3. Clearing with a wrong token is a no-op; clearing with the real token detaches cleanly.
    events_b.lock().unwrap().clear();
    client_b.clear_remote_clear_callback(tok_b + 999);
    client_a.clear();
    assert_eq!(events_b.lock().unwrap().len(), 2);

    events_b.lock().unwrap().clear();
    client_b.clear_remote_clear_callback(tok_b);
    client_a.clear();
    assert_eq!(
        events_b.lock().unwrap().as_slice(),
        &["wake".to_owned()],
        "detached remote_clear_cb must not fire on subsequent remote ClearAll"
    );
    client_b.unsubscribe(hb);
}
