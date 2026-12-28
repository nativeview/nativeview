//! TDD tests for `QueryClient::clear()`, `EntityCache::clear()`, and `QueryOptions::enabled`
//! / `InfiniteQueryOptions::enabled`.

use core::future::poll_fn;
use core::task::{Context, Poll, Waker};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_query::{
    decode_sync_packet, encode_sync_packet, nv0q_entry_count, EntityCache, EntityId, EntityRow,
    EntityValue, FieldOp, FieldPatch, InfiniteQueryOptions, ManualClock, MemoryBroadcastBus,
    MemoryOutboxLock, MemoryPersister, MutationId, MutationKind, MutationQueue, OptimisticOverlay,
    OutboxLock, OverlayKind, QueryClient, QueryClientConfig, QueryOptions, RecordKey, Shared,
    SnapshotStamp, SyncMessage, SyncMessageRef,
};
use nativeview_rpc::{
    BoxFuture, CallReply, CborCodec, RawCall, RawReply, ReplyKind, RpcCodec, RpcError,
    Transport, TransportError,
};

use crate::{GetItem, Item, ListItems, ScriptedTransport};

#[derive(Clone, Default)]
struct DeferredTransport {
    state: Arc<Mutex<DeferredState>>,
}

#[derive(Default)]
struct DeferredState {
    release: bool,
    fail: bool,
    label: String,
    calls: usize,
    wakers: Vec<Waker>,
}

impl DeferredTransport {
    fn new(label: &str) -> Self {
        let t = Self::default();
        t.state.lock().expect("state lock").label = label.to_owned();
        t
    }

    fn release_all(&self) {
        let wakers = {
            let mut g = self.state.lock().expect("state lock");
            g.release = true;
            core::mem::take(&mut g.wakers)
        };
        for w in wakers {
            w.wake();
        }
    }
}

impl Transport for DeferredTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            {
                let mut g = state.lock().expect("state lock");
                g.calls += 1;
            }
            poll_fn(|cx| {
                let mut g = state.lock().expect("state lock");
                if g.release {
                    Poll::Ready(())
                } else {
                    g.wakers.push(cx.waker().clone());
                    Poll::Pending
                }
            })
            .await;
            let (fail, label) = {
                let g = state.lock().expect("state lock");
                (g.fail, g.label.clone())
            };
            if fail {
                return Err(TransportError::network("late pre-clear failure"));
            }
            let id: u64 = CborCodec::default()
                .decode_bounded(&req.body)
                .expect("decode id");
            let item = Item {
                id,
                title: format!("{label}#{id}"),
                closed: false,
            };
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&item, &mut body)
                .expect("encode item");
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: Bytes::from(body),
            })
        })
    }
}

fn item(id: u64, title: &str) -> Item {
    Item { id, title: title.into(), closed: false }
}

fn ok_reply(val: &Item) -> CallReply<Item> {
    CallReply {
        value: val.clone(),
        raw_body: encode_item(val),
        invalidated_tags: Vec::new(),
        invalidate_all: false,
    }
}

fn encode_item(item: &Item) -> Bytes {
    let mut buf = Vec::new();
    CborCodec::default()
        .encode_into(item, &mut buf)
        .expect("encode item");
    Bytes::from(buf)
}

#[test]
fn clear_evicts_inactive_wipes_active_and_rejects_late_pre_clear_commits() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let wakes = Shared::new(AtomicUsize::new(0));
    let wakes_cb = Shared::clone(&wakes);
    client.set_wake_callback(Shared::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));

    let opts = QueryOptions::default().stale_time_ms(60_000);

    // 1. Active slot with settled data + optimistic overlay.
    let h_active = client.subscribe::<GetItem>(&1, opts).unwrap();
    client.set_query_data::<GetItem>(&1, item(1, "Alice Profile")).unwrap();
    let _opt = client.apply_optimistic(|tx| {
        let _ = tx.update_query::<GetItem>(&1, |it| Item {
            id: it.id,
            title: "Alice Optimistic".into(),
            closed: true,
        });
    });
    assert_eq!(client.read::<GetItem>(h_active).data.unwrap().title, "Alice Optimistic");

    // 2. Inactive settled slot (unsubscribed, still retained by gc_time_ms).
    let h_inactive = client.subscribe::<GetItem>(&2, opts).unwrap();
    client.set_query_data::<GetItem>(&2, item(2, "Alice Secret")).unwrap();
    client.unsubscribe(h_inactive);

    // 3. Active slot with an in-flight pre-clear fetch.
    let h_inflight = client.subscribe::<GetItem>(&3, opts).unwrap();
    let (ticket_active, _) = client.begin_fetch_for::<GetItem>(h_inflight).unwrap();
    assert!(client.read::<GetItem>(h_inflight).is_fetching);

    // 4. Inactive slot with an in-flight pre-clear fetch started before unsubscribe.
    let h_inactive_inflight = client.subscribe::<GetItem>(&4, opts).unwrap();
    let (ticket_inactive, _) = client
        .begin_fetch_for::<GetItem>(h_inactive_inflight)
        .unwrap();
    client.unsubscribe(h_inactive_inflight);

    // 5. Active slot with a settled error.
    let h_err = client.subscribe::<GetItem>(&5, opts).unwrap();
    let (ticket_err, _) = client.begin_fetch_for::<GetItem>(h_err).unwrap();
    assert!(client.complete_fetch::<GetItem>(
        ticket_err,
        Err(RpcError::Transport(TransportError::network("alice err")))
    ));
    assert!(client.read::<GetItem>(h_err).is_error());

    // Register a wait_for_settled waiter on h_inflight to ensure clear() wakes it.
    let mut wait_fut = std::pin::pin!(client.wait_for_settled(h_inflight));
    let waker_fired = Arc::new(AtomicBool::new(false));
    let waker = std::task::Waker::from(Arc::new(FlagWaker(Arc::clone(&waker_fired))));
    let mut cx = Context::from_waker(&waker);
    assert!(matches!(wait_fut.as_mut().poll(&mut cx), Poll::Pending));

    assert_eq!(client.live_slot_count(), 5);
    assert_eq!(client.active_slot_count(), 3);
    assert_eq!(client.clear_epoch(), 0);

    // Execute clear() on user sign-out / account switch!
    wakes.store(0, Ordering::Relaxed);
    client.clear();

    assert_eq!(client.clear_epoch(), 1);
    assert!(wakes.load(Ordering::Relaxed) >= 1);
    assert!(waker_fired.load(Ordering::Relaxed));
    assert!(matches!(wait_fut.as_mut().poll(&mut cx), Poll::Ready(())));

    // Every inactive slot MUST be evicted; only active subscriptions remain (empty!).
    assert_eq!(client.live_slot_count(), 3);
    assert_eq!(client.active_slot_count(), 3);

    // Zero post-clear snapshots carry any pre-clear data or errors!
    for &h in &[h_active, h_inactive, h_inflight, h_inactive_inflight, h_err] {
        let snap = client.read::<GetItem>(h);
        assert!(snap.data.is_none(), "post-clear snapshot leaked data: {snap:?}");
        assert!(snap.error.is_none(), "post-clear snapshot leaked error: {snap:?}");
        assert!(!snap.is_fetching);
        assert!(!snap.is_stream_pending);
        assert!(snap.is_pending());
        assert!(snap.is_stale);
    }

    // Dehydrating after clear produces 0 entries.
    let blob = client.dehydrate_bytes().unwrap();
    assert_eq!(nv0q_entry_count(&blob).unwrap(), 0);

    // Re-subscribing to previously cached inactive key #2 starts completely empty.
    let h_resub = client.subscribe::<GetItem>(&2, opts).unwrap();
    assert_ne!(h_resub, h_inactive);
    assert!(client.read::<GetItem>(h_resub).data.is_none());
    assert!(client.needs_fetch(h_resub));

    // Late commits from pre-clear in-flight fetches MUST be rejected without populating cache!
    let late_alice = item(3, "LATE ALICE DATA");
    assert!(!client.complete_fetch::<GetItem>(ticket_active, Ok(ok_reply(&late_alice))));
    assert!(client.read::<GetItem>(h_inflight).data.is_none());

    let late_inactive = item(4, "LATE INACTIVE ALICE");
    assert!(!client.complete_fetch::<GetItem>(ticket_inactive, Ok(ok_reply(&late_inactive))));
    assert!(client.read::<GetItem>(h_inactive_inflight).data.is_none());

    // Post-clear fetch on h_inflight starts cleanly and commits Bob's fresh data even if a late
    // pre-clear reply races against it!
    let (ticket_bob, _) = client.begin_fetch_for::<GetItem>(h_inflight).unwrap();
    assert!(!client.complete_fetch::<GetItem>(ticket_active, Ok(ok_reply(&late_alice))));
    assert!(
        client.read::<GetItem>(h_inflight).is_fetching,
        "stale pre-clear completion must not clobber post-clear in-flight fetch"
    );
    let bob_item = item(3, "Bob Data");
    assert!(client.complete_fetch::<GetItem>(ticket_bob, Ok(ok_reply(&bob_item))));
    assert_eq!(client.read::<GetItem>(h_inflight).data.as_deref(), Some(&bob_item));

    // Unsubscribing everything and calling clear() leaves 0 live slots and 0 tag edges.
    client.unsubscribe(h_active);
    client.unsubscribe(h_inflight);
    client.unsubscribe(h_err);
    client.unsubscribe(h_resub);
    client.clear();
    assert_eq!(client.live_slot_count(), 0);
    assert_eq!(client.active_slot_count(), 0);
    assert_eq!(client.tag_edge_count(), 0);
}

#[test]
fn clear_discards_in_flight_async_fetch_handle_ok_and_err_responses() {
    let clock = Shared::new(ManualClock::new(2_000));
    let transport = DeferredTransport::new("Alice");
    let client = QueryClient::with_clock(
        transport.clone(),
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );

    let h = client
        .subscribe::<GetItem>(&7, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();

    let mut fut = std::pin::pin!(client.fetch_handle::<GetItem>(h));
    let noop = Waker::noop();
    let mut cx = Context::from_waker(noop);
    assert!(matches!(fut.as_mut().poll(&mut cx), Poll::Pending));
    assert!(client.read::<GetItem>(h).is_fetching);

    client.clear();
    assert!(!client.read::<GetItem>(h).is_fetching);

    transport.release_all();
    let res = match fut.as_mut().poll(&mut cx) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("fetch_handle must complete once transport releases"),
    };
    assert_eq!(res.unwrap(), None);
    assert!(client.read::<GetItem>(h).data.is_none());

    // Also verify late error after clear() does NOT populate error on the slot.
    let transport_err = DeferredTransport::new("AliceErr");
    transport_err.state.lock().unwrap().fail = true;
    let client_err = QueryClient::with_clock(
        transport_err.clone(),
        CborCodec::default(),
        Shared::new(ManualClock::new(2_000)),
        QueryClientConfig::default(),
    );
    let he = client_err
        .subscribe::<GetItem>(&8, QueryOptions::default())
        .unwrap();
    let mut err_fut = std::pin::pin!(client_err.fetch_handle::<GetItem>(he));
    assert!(matches!(err_fut.as_mut().poll(&mut cx), Poll::Pending));
    client_err.clear();
    transport_err.release_all();
    let err_res = match err_fut.as_mut().poll(&mut cx) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("err fetch_handle must complete"),
    };
    assert!(err_res.is_err());
    assert!(
        client_err.read::<GetItem>(he).error.is_none(),
        "late pre-clear error must not populate cleared cache slot"
    );
}

#[test]
fn clear_rejects_delayed_pre_clear_multi_tab_sync_packets() {
    let clock = Shared::new(ManualClock::new(5_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let tab_a = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let tab_b = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let _ga = tab_a.attach_sync_with_sender_id(Shared::clone(&bus), 1);
    let _gb = tab_b.attach_sync_with_sender_id(Shared::clone(&bus), 2);

    let ha = tab_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let hb = tab_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    // Seed an inactive slot AND an in-flight fetch on Tab B to verify peer ClearAll wipes all!
    let hb_inactive = tab_b
        .subscribe::<GetItem>(&2, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    tab_b
        .set_query_data::<GetItem>(
            &2,
            Item {
                id: 2,
                title: "Alice Tab B Inactive".into(),
                closed: false,
            },
        )
        .unwrap();
    tab_b.unsubscribe(hb_inactive);
    let hb_inflight = tab_b
        .subscribe::<GetItem>(&3, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let (tb_ticket, _) = tab_b.begin_fetch_for::<GetItem>(hb_inflight).unwrap();

    tab_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Alice".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(tab_b.read::<GetItem>(hb).data.unwrap().title, "Alice");

    // Verify NVQB ClearAll wire codec roundtrip.
    let clear_pkt = encode_sync_packet(77, 5_000, SyncMessageRef::ClearAll).unwrap();
    let decoded = decode_sync_packet(&clear_pkt).unwrap();
    assert_eq!(decoded.message, SyncMessage::ClearAll);

    // Capture a pre-clear NV0Q packet from Tab A, advance clock, and clear Tab A.
    let pre_clear_nv0q = tab_a.dehydrate_bytes().unwrap();
    let pre_clear_packet = encode_sync_packet(
        99,
        5_000,
        SyncMessageRef::QuerySettled(&pre_clear_nv0q),
    )
    .unwrap();

    clock.advance(100);
    tab_a.clear();
    assert!(tab_a.read::<GetItem>(ha).data.is_none());

    // Tab B received ClearAll broadcast: active wiped, inactive evicted, in-flight rejected!
    assert_eq!(tab_b.clear_epoch(), 1);
    assert!(
        tab_b.read::<GetItem>(hb).data.is_none(),
        "peer tab must wipe active slot data on remote ClearAll"
    );
    assert!(
        tab_b.read::<GetItem>(hb_inactive).data.is_none(),
        "peer tab must evict inactive slots on remote ClearAll"
    );
    assert_eq!(tab_b.live_slot_count(), tab_b.active_slot_count());
    let late_b = Item {
        id: 3,
        title: "Late Peer Alice".into(),
        closed: false,
    };
    assert!(!tab_b.complete_fetch::<GetItem>(
        tb_ticket,
        Ok(CallReply {
            value: late_b.clone(),
            raw_body: encode_item(&late_b),
            invalidated_tags: Vec::new(),
            invalidate_all: false,
        }),
    ));
    assert!(tab_b.read::<GetItem>(hb_inflight).data.is_none());

    // Delayed pre-clear sync packet from timestamp 5_000 is rejected on both tabs!
    assert!(!tab_a.apply_remote_sync_packet(&pre_clear_packet).unwrap());
    assert!(tab_a.read::<GetItem>(ha).data.is_none());
    assert!(!tab_b.apply_remote_sync_packet(&pre_clear_packet).unwrap());
    assert!(tab_b.read::<GetItem>(hb).data.is_none());
}

#[test]
fn entity_cache_clear_wipes_tables_overlays_watermarks_and_notifies_subscribers() {
    let mut cache = EntityCache::new();
    let key = RecordKey::new("users", EntityId::new("u1"));
    let notified = Arc::new(AtomicUsize::new(0));
    let notified_cb = Arc::clone(&notified);
    let _sub = cache.subscribe_record(
        key.clone(),
        Some(Arc::new(move |_| {
            notified_cb.fetch_add(1, Ordering::Relaxed);
        })),
    );

    let mut fields = BTreeMap::new();
    fields.insert("name".to_owned(), EntityValue::Text("Alice".to_owned()));
    assert!(cache.apply_table_snapshot(
        "users",
        vec![
            EntityRow::new(EntityId::new("u1"), fields, 10),
            EntityRow::tombstone(EntityId::new("u2"), 10),
        ],
        SnapshotStamp::new(10, 1_000),
        true,
    ));
    assert_eq!(cache.gc_unreferenced(10), 1);
    let del_key = RecordKey::new("users", EntityId::new("u2"));
    assert_eq!(cache.deletion_watermark(&del_key), Some(10));

    let mut patch = FieldPatch::new();
    patch.insert(
        "name".to_owned(),
        FieldOp::Set(EntityValue::Text("Alice Opt".to_owned())),
    );
    cache.push_overlay(OptimisticOverlay {
        mutation_id: MutationId(1),
        owner_tag: 0,
        table: "users".to_owned(),
        id: EntityId::new("u1"),
        kind: OverlayKind::Patch { patch },
    });
    assert_eq!(cache.overlay_count(), 1);

    notified.store(0, Ordering::Relaxed);
    cache.clear();

    assert_eq!(notified.load(Ordering::Relaxed), 1);
    assert!(cache.server_row("users", &EntityId::new("u1")).is_none());
    assert_eq!(cache.overlay_count(), 0);
    assert_eq!(cache.table_watermark("users"), 0);
    assert_eq!(cache.deletion_watermark(&del_key), None);
    assert_eq!(cache.snapshot_stamp(), SnapshotStamp::default());

    // New user's snapshot starting at lower sequence 1 is accepted cleanly after clear()!
    let mut bob_fields = BTreeMap::new();
    bob_fields.insert("name".to_owned(), EntityValue::Text("Bob".to_owned()));
    assert!(cache.apply_table_snapshot(
        "users",
        vec![EntityRow::new(EntityId::new("u2"), bob_fields, 1)],
        SnapshotStamp::new(1, 2_000),
        false,
    ));
    assert_eq!(
        cache.server_field("users", &EntityId::new("u2"), "name"),
        Some(&EntityValue::Text("Bob".to_owned()))
    );
}

#[test]
fn query_options_enabled_controls_needs_fetch_and_focus_reconnect() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        ScriptedTransport::default(),
        CborCodec::default(),
        clock,
        QueryClientConfig::default(),
    );

    let disabled_opts = QueryOptions::default().enabled(false);
    assert!(!disabled_opts.enabled);
    assert!(!InfiniteQueryOptions::<u64>::default().enabled(false).query_options.enabled);

    let h = client.subscribe::<ListItems>(&1, disabled_opts).unwrap();
    assert!(!client.is_slot_enabled(h));
    assert!(!client.needs_fetch(h));
    assert!(client.on_window_focus().is_empty());
    assert!(client.on_network_online().is_empty());
    assert!(client.invalidate_all().is_empty());

    // A second enabled subscriber on the same slot promotes the shared slot to enabled.
    let h2 = client
        .subscribe::<ListItems>(&1, QueryOptions::default().enabled(true))
        .unwrap();
    assert_eq!(h, h2);
    assert!(client.is_slot_enabled(h));
    assert!(client.needs_fetch(h));
    assert_eq!(client.on_window_focus(), vec![h]);
    assert_eq!(client.on_network_online(), vec![h]);
    assert_eq!(client.invalidate_all(), vec![h]);

    // When the enabled subscriber unmounts while the disabled one stays, slot returns to disabled!
    client.unsubscribe_with_enabled(h2, true);
    assert!(!client.is_slot_enabled(h));
    assert!(!client.needs_fetch(h));
    assert!(client.on_window_focus().is_empty());
    assert!(client.on_network_online().is_empty());
    assert!(client.invalidate_all().is_empty());

    // No-op transition `(false, false)` leaves disabled slot disabled (idempotent).
    client.adjust_slot_enabled(h, false, false);
    assert!(!client.is_slot_enabled(h));

    // Flipping the remaining disabled subscriber `false -> true` re-enables focus/reconnect/invalidation!
    client.adjust_slot_enabled(h, false, true);
    // Repeated `(true, true)` is an idempotent no-op and never over-increments refcount.
    client.adjust_slot_enabled(h, true, true);
    assert!(client.is_slot_enabled(h));
    assert!(client.needs_fetch(h));
    assert_eq!(client.on_window_focus(), vec![h]);
    assert_eq!(client.on_network_online(), vec![h]);
    assert_eq!(client.invalidate_all(), vec![h]);

    // Flipping back `true -> false` skips focus/reconnect/invalidation again.
    client.adjust_slot_enabled(h, true, false);
    assert!(!client.is_slot_enabled(h));
    assert!(!client.needs_fetch(h));
    assert!(client.on_window_focus().is_empty());
    assert!(client.on_network_online().is_empty());
    assert!(client.invalidate_all().is_empty());
    client.unsubscribe_with_enabled(h, false);
}

#[test]
fn mutation_queue_clear_and_clear_persisted_wipe_outbox_overlays_and_storage() {
    let mut cache = EntityCache::new();
    let mut queue = MutationQueue::with_client_id(42);
    let mut fields = BTreeMap::new();
    fields.insert("title".to_owned(), EntityValue::Text("Draft".to_owned()));
    let id = queue
        .try_enqueue(
            &mut cache,
            "tasks",
            EntityId::temp("t1"),
            MutationKind::Insert { fields },
            1_000,
        )
        .unwrap();
    assert_eq!(queue.len(), 1);
    assert!(cache.has_overlay_id(id));

    let persister = MemoryPersister::new();
    let lock = MemoryOutboxLock::new();
    let lease = lock.try_acquire("outbox", "tab-a", 5_000, 1_000).unwrap();
    queue
        .persist_fenced(&persister, "outbox", &lock, &lease, 1_000)
        .unwrap();

    queue
        .clear_persisted(&mut cache, &persister, "outbox", &lock, &lease, 1_100)
        .unwrap();
    assert!(queue.is_empty());
    assert!(!cache.has_overlay_id(id));
    assert_eq!(cache.overlay_count(), 0);
    assert!(lock.release(&lease));

    // Reloading persisted storage confirms the outbox is durably empty after sign-out.
    let mut reloaded_cache = EntityCache::new();
    let (reloaded, _) = MutationQueue::adopt(
        &persister,
        "outbox",
        &lock,
        "tab-b",
        5_000,
        1_200,
        &mut reloaded_cache,
    )
    .unwrap()
    .unwrap();
    assert!(reloaded.is_empty());
}

struct FlagWaker(Arc<AtomicBool>);

impl std::task::Wake for FlagWaker {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}
