use super::*;

#[test]
fn multi_tab_sync_propagates_data_invalidations_actions_removals_and_suppresses_loops() {
    let clock = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());

    let transport_a = ScriptedTransport::default();
    let transport_b = ScriptedTransport::default();
    let transport_c = ScriptedTransport::default();

    let client_a = make_client(Shared::clone(&clock), transport_a.clone());
    let client_b = make_client(Shared::clone(&clock), transport_b.clone());
    let client_c = make_client(Shared::clone(&clock), transport_c.clone());

    let wakes_b = Shared::new(AtomicUsize::new(0));
    let wakes_b_cb = Shared::clone(&wakes_b);
    client_b.set_wake_callback(Shared::new(move || {
        wakes_b_cb.fetch_add(1, Ordering::Relaxed);
    }));

    let _sync_a = QuerySyncBridge::attach_with_sender_id(&client_a, Shared::clone(&bus), 101);
    let sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 202);
    let _sync_c = client_c.attach_sync_with_sender_id(Shared::clone(&bus), 303);
    assert_eq!(bus.subscriber_count(), 3);
    assert_eq!(sync_b.sender_id(), 202);

    // Subscribe B to GetItem(1) before A fetches; C has no active subscriber.
    let ha = client_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    assert!(client_b.read::<GetItem>(hb).is_pending());

    // 1. Tab A fetches GetItem(1) -> propagates QuerySettled to Tab B & Tab C with ZERO transport
    //    calls on B or C, and exactly ONE packet sent (no ping-pong!).
    block_on(client_a.fetch_handle::<GetItem>(ha)).unwrap();
    assert_eq!(bus.sent_count(), 1, "exactly one QuerySettled broadcast (zero loops)");
    assert_eq!(transport_a.calls.load(Ordering::Relaxed), 1);
    assert_eq!(transport_b.calls.load(Ordering::Relaxed), 0);
    assert_eq!(transport_c.calls.load(Ordering::Relaxed), 0);
    assert!(wakes_b.load(Ordering::Relaxed) >= 1);

    let snap_b = client_b.read::<GetItem>(hb);
    assert_eq!(snap_b.data.as_deref().unwrap().title, "Item 1 v0");
    assert!(!snap_b.is_stale);

    // Tab C (which wasn't subscribed yet) also received the slot in its cache.
    let hc = client_c
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    assert_eq!(client_c.read::<GetItem>(hc).data.unwrap().title, "Item 1 v0");
    client_c.unsubscribe(hc);

    // 2. Tab A invalidates by tag -> Tab B's slot becomes invalidated live, still 1 packet only.
    let _ = client_a.invalidate_tags(&[Tag64::keyed("item", 1)]);
    assert_eq!(bus.sent_count(), 2);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // 3. Post-invalidation refetch (+1ms) propagates to Tab B cleanly.
    clock.advance(1);
    block_on(client_a.fetch_handle::<GetItem>(ha)).unwrap();
    assert_eq!(bus.sent_count(), 3);
    let snap_b2 = client_b.read::<GetItem>(hb);
    assert!(!snap_b2.is_invalidated);
    assert_eq!(snap_b2.data.unwrap().title, "Item 1 v1");

    // 4. Tab A executes RenameItem action -> action invalidation propagates to Tab B!
    let _ = block_on(client_a.execute_action::<RenameItem>(&RenameInput {
        id: 1,
        title: "Renamed".into(),
    }))
    .unwrap();
    assert_eq!(bus.sent_count(), 4);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // 5. Tab A invalidates all -> Tab B's wildcard epoch advances!
    let _ = client_a.invalidate_all();
    assert_eq!(bus.sent_count(), 5);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // 6. Tab A removes slot -> Tab B clears subscribed slot while keeping handle live,
    //    Tab C evicts inactive slot.
    assert!(client_a.remove_query::<GetItem>(&1).unwrap());
    assert_eq!(bus.sent_count(), 6);
    assert!(client_b.read::<GetItem>(hb).is_pending());
    assert_eq!(client_c.live_slot_count(), 0);

    // 7. Dropping Tab B's RAII QuerySyncHandle detaches cleanly.
    drop(sync_b);
    assert_eq!(bus.subscriber_count(), 2);

    clock.advance(1_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "After drop".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(bus.sent_count(), 7);
    assert!(
        client_b.read::<GetItem>(hb).is_pending(),
        "detached Tab B must not receive further broadcasts"
    );

    // Detached Tab B writes must not post onto the bus.
    client_b
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Local B only".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(bus.sent_count(), 7);
}

#[test]
fn multi_tab_sync_guards_against_stale_timestamps_optimistic_layers_and_in_flight_fetches() {
    let clock_a = Shared::new(ManualClock::new(5_000));
    let clock_b = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());

    let client_a = make_client(Shared::clone(&clock_a), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock_b), ScriptedTransport::default());

    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 1);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 2);

    // Client B has newer data at t = 10_000.
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client_b
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Newer B (10s)".into(),
                closed: false,
            },
        )
        .unwrap();

    // 1. Slower Client A commits at t = 5_000 -> Client B MUST reject it.
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Stale A (5s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Newer B (10s)"
    );

    // 2. Equal timestamp (t = 10_000) on non-invalidated slot -> Client B MUST reject it.
    clock_a.set(10_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Equal A (10s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Newer B (10s)"
    );

    // 3. Active optimistic layer on Client B -> even fresher remote t = 12_000 MUST NOT clobber!
    let opt = client_b.apply_optimistic(|tx| {
        tx.update_query::<GetItem>(&1, |item| Item {
            id: item.id,
            title: "Optimistic B".into(),
            closed: true,
        })
        .unwrap();
    });
    assert_eq!(client_b.read::<GetItem>(hb).data.unwrap().title, "Optimistic B");
    clock_a.set(12_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Remote A (12s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Optimistic B",
        "remote QuerySettled must not clobber local optimistic overlay"
    );
    client_b.rollback_optimistic(&opt);

    // 4. Active in-flight fetch on Client B -> remote t = 13_000 MUST NOT clobber mid-fetch!
    let (ticket, _) = client_b.begin_fetch(hb).unwrap();
    clock_a.set(13_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Remote A (13s)".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Newer B (10s)",
        "remote QuerySettled must not clobber active local in-flight fetch"
    );
    // Complete cancelled fetch cleanly so slot is idle again.
    client_b.complete_fetch::<GetItem>(
        ticket,
        Err(RpcError::Transport(
            nativeview_rpc::TransportError::cancelled("done"),
        )),
    );

    // 5. Once idle, strictly fresher remote t = 14_000 updates Client B!
    clock_a.set(14_000);
    clock_b.set(14_000);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Fresher A (14s)".into(),
                closed: true,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Fresher A (14s)"
    );
}

#[test]
fn remove_query_and_remote_remove_slot_clear_in_flight_fetch_flag_without_wedging() {
    let clock = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 1);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 2);

    let ha = client_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();

    // Start in-flight fetches on BOTH A and B.
    let (ticket_a, _) = client_a.begin_fetch(ha).unwrap();
    let (ticket_b, _) = client_b.begin_fetch(hb).unwrap();
    assert!(client_a.read::<GetItem>(ha).is_fetching);
    assert!(client_b.read::<GetItem>(hb).is_fetching);

    // Local remove_query on A (also broadcasting RemoveSlot to B) MUST clear FLAG_IS_FETCHING!
    assert!(client_a.remove_query::<GetItem>(&1).unwrap());
    assert!(
        !client_a.read::<GetItem>(ha).is_fetching,
        "local remove_query must clear FLAG_IS_FETCHING on subscribed slot"
    );
    assert!(
        !client_b.read::<GetItem>(hb).is_fetching,
        "remote RemoveSlot must clear FLAG_IS_FETCHING on subscribed slot"
    );

    // Stale pre-removal fetch tickets must be rejected cleanly on completion.
    assert!(!client_a.complete_fetch::<GetItem>(
        ticket_a,
        Err(RpcError::Transport(
            nativeview_rpc::TransportError::network("late")
        )),
    ));
    assert!(!client_b.complete_fetch::<GetItem>(
        ticket_b,
        Err(RpcError::Transport(
            nativeview_rpc::TransportError::network("late")
        )),
    ));

    // Subsequent fetch on A AND remote QuerySettled propagation to B must both succeed!
    clock.advance(5);
    block_on(client_a.fetch_handle::<GetItem>(ha)).unwrap();
    assert_eq!(client_a.read::<GetItem>(ha).data.unwrap().title, "Item 1 v0");
    assert_eq!(client_b.read::<GetItem>(hb).data.unwrap().title, "Item 1 v0");
}

#[test]
fn remote_sync_clock_skew_rejection_clamping_pre_invalidation_and_gc_refresh() {
    let clock_a = Shared::new(ManualClock::new(10_000));
    let clock_b = Shared::new(ManualClock::new(10_000));
    let client_a = make_client(Shared::clone(&clock_a), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock_b), ScriptedTransport::default());

    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Remote v1".into(),
                closed: false,
            },
        )
        .unwrap();
    let nv0q = client_a.dehydrate_bytes().unwrap();

    // 1. Negative sent_at_ms rejected with ClockSkew.
    let neg_pkt = encode_sync_packet(99, -1, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(matches!(
        client_b.apply_remote_sync_packet(&neg_pkt),
        Err(SyncError::ClockSkew { sent_at_ms: -1, .. })
    ));

    // 2. Far-future sent_at_ms (> now + MAX_SYNC_FUTURE_SKEW_MS) rejected with ClockSkew.
    let far_future = 10_000 + MAX_SYNC_FUTURE_SKEW_MS + 1;
    let future_pkt =
        encode_sync_packet(99, far_future, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(matches!(
        client_b.apply_remote_sync_packet(&future_pkt),
        Err(SyncError::ClockSkew {
            sent_at_ms,
            now_ms: 10_000,
        }) if sent_at_ms == far_future
    ));

    // 3. Within-tolerance future skew (+2_000ms <= 5_000ms) accepted, AND stored updated_at_ms is
    //    clamped to local now_ms (10_000) so stale_time_ms=3_000 expires at t=13_000 (not 15_000)!
    let mild_skew_pkt =
        encode_sync_packet(99, 12_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(client_b.apply_remote_sync_packet(&mild_skew_pkt).unwrap());
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(3_000))
        .unwrap();
    assert!(!client_b.read::<GetItem>(hb).is_stale);
    clock_b.set(13_000);
    assert!(
        client_b.read::<GetItem>(hb).is_stale,
        "clamped updated_at_ms must expire on local clock without freezing freshness"
    );

    // 4. Pre-invalidation delayed QuerySettled MUST NOT clear a newer local invalidation!
    clock_b.set(15_000);
    let _ = client_b.invalidate_tags(&[Tag64::keyed("item", 1)]);
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    let pre_inv_pkt = encode_sync_packet(99, 14_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(
        !client_b.apply_remote_sync_packet(&pre_inv_pkt).unwrap(),
        "pre-invalidation remote QuerySettled (14s < 15s) must be rejected"
    );
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    let same_ms_pkt = encode_sync_packet(99, 15_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(
        !client_b.apply_remote_sync_packet(&same_ms_pkt).unwrap(),
        "same-ms remote QuerySettled (15s == 15s) must fail closed against invalidation"
    );
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // Post-invalidation packet (15_001 > 15_000) is accepted!
    clock_b.set(15_001);
    let post_inv_pkt =
        encode_sync_packet(99, 15_001, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(client_b.apply_remote_sync_packet(&post_inv_pkt).unwrap());
    assert!(!client_b.read::<GetItem>(hb).is_invalidated);

    // Wildcard invalidate_all at t=20_000 also rejects delayed packets for absent slots!
    clock_b.set(20_000);
    let _ = client_b.invalidate_all();
    client_a
        .set_query_data::<GetItem>(
            &77,
            Item {
                id: 77,
                title: "Pre-wildcard".into(),
                closed: false,
            },
        )
        .unwrap();
    let nv0q_77 = client_a.dehydrate_bytes().unwrap();
    let stale_wc_pkt =
        encode_sync_packet(99, 19_000, SyncMessageRef::QuerySettled(&nv0q_77)).unwrap();
    assert!(!client_b.apply_remote_sync_packet(&stale_wc_pkt).unwrap());

    // 5. Refresh `last_inactive_ms` when remote QuerySettled updates an inactive slot.
    let clock_gc = Shared::new(ManualClock::new(10_000));
    let client_gc = make_client(Shared::clone(&clock_gc), ScriptedTransport::default());
    let h_gc = client_gc
        .subscribe::<GetItem>(&1, QueryOptions::default().gc_time_ms(5_000))
        .unwrap();
    client_gc.unsubscribe(h_gc); // inactive since 10_000
    clock_gc.set(14_000);
    let refresh_pkt = encode_sync_packet(99, 14_000, SyncMessageRef::QuerySettled(&nv0q)).unwrap();
    assert!(client_gc.apply_remote_sync_packet(&refresh_pkt).unwrap());
    clock_gc.set(16_000); // 6s since 10_000, but only 2s since remote refresh at 14_000
    assert_eq!(
        client_gc.gc_sweep(64),
        0,
        "remote QuerySettled must refresh last_inactive_ms on inactive slot"
    );
}

#[test]
fn reattach_sync_handle_suppresses_superseded_self_echo_and_chunks_large_tag_batches() {
    let clock = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let client_b = make_client(Shared::clone(&clock), ScriptedTransport::default());

    // Attach h1 then re-attach h2 on the SAME client_a while h1 stays alive.
    let h1 = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 100);
    let h2 = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 200);
    let _hb_sync = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 300);

    let ha = client_a
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    let hb = client_b
        .subscribe::<GetItem>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Before inv".into(),
                closed: false,
            },
        )
        .unwrap();
    let inv_ver_before = client_a.read::<GetItem>(ha).invalidation_version;
    let _ = client_a.invalidate_tags(&[Tag64::keyed("item", 1)]);
    let inv_ver_after = client_a.read::<GetItem>(ha).invalidation_version;
    // Superseded h1 MUST NOT apply h2's broadcast back onto client_a (single bump, not double!).
    assert_eq!(
        inv_ver_after - inv_ver_before,
        1,
        "superseded QuerySyncHandle must not self-echo double-invalidate"
    );
    assert!(client_b.read::<GetItem>(hb).is_invalidated);

    // Dropping old h1 must NOT detach active h2.
    drop(h1);
    clock.advance(5);
    client_a
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Still synced via h2".into(),
                closed: false,
            },
        )
        .unwrap();
    assert_eq!(
        client_b.read::<GetItem>(hb).data.unwrap().title,
        "Still synced via h2"
    );

    // Chunking > MAX_SYNC_TAGS (1050 tags where the matching tag is at index 1049).
    let mut many_tags: Vec<Tag64> = (0..1049u64).map(|i| Tag64::keyed("filler", i)).collect();
    many_tags.push(Tag64::keyed("item", 1));
    let sent_before = bus.sent_count();
    let _ = client_a.invalidate_tags(&many_tags);
    assert_eq!(
        bus.sent_count() - sent_before,
        2,
        "1050 tags must be chunked into 2 NVQB packets (1024 + 26)"
    );
    assert!(
        client_b.read::<GetItem>(hb).is_invalidated,
        "second chunk containing tag #1050 must invalidate Tab B"
    );

    drop(h2);
}

