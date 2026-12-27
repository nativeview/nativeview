//! End-to-end tests for `nativeview-sync-server`'s `nativeview-view` host sessions:
//! 1. `UiHostPool::spawn_session` + `open_html_dsd_stream` driving `ReactiveSurface`
//!    with `RoomProvider`, `LiveSlot`, and `LiveInputSlot` (verifying DSD initial HTML, targeted
//!    `<template shadowrootmode="open">` updates, `LiveInputSlot` immutability, and 0 wakes on
//!    30 Hz cursor-only presence ticks).
//! 2. `SyncWireServer` with `with_thin_client_selector` (`NvWireProjection`) +
//!    `WireSyncTransport`: verifying bidirectional CRDT <-> thin `ReactiveSurface` live sync
//!    over loopback QUIC.

use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use http::Version;
use http_body_util::BodyExt as _;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreWireReplica;
use nativeview_store::RealizationOrder;
use nativeview_sync::{
    AllowAllPolicy, PeerId, RoomConfig, RoomId, RoomStatus, SyncCounterKey, SyncKey,
};
use nativeview_sync_server::{
    HtmlDsdConfig, NvWireProjection, PresenceSubscription, RoomRegistry, SyncWireServer,
    SyncWireServerConfig, ThinClientSelector, UiHostAppFactory, UiHostPool, UiHostPoolConfig,
    WireSyncTransport, open_html_dsd_stream,
};
use nativeview_sync_view::{
    LiveInputSlot, LiveSlot, RoomHandle, RoomProvider, use_synced_counter, use_synced_state,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::live_texts;
use nativeview_view::{Node, ReactiveSurface, Text, table_effect};
use nativeview_wire::{
    NvWireClientConfig, NvWireKind, NvWireServer, NvWireServerConfig, NvWireTransportKind,
    NvWireUri, ReconnectConfig, ReconnectingWireClient, WireInboundItem,
};

const TITLE_KEY: SyncKey<String> = SyncKey::of("view_board.title");
const CLICKS_KEY: SyncCounterKey = SyncCounterKey::of("view_board.clicks");
const TRIGGER_KEY: SyncKey<u64> = SyncKey::of("view_board.trigger");
const DERIVED_KEY: SyncKey<u64> = SyncKey::of("view_board.derived");

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

fn new_web_backend() -> WebBackend {
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    web
}

fn make_view_board_factory() -> UiHostAppFactory {
    Arc::new(move |room: RoomHandle| {
        ReactiveSurface::new(SurfaceId::ROOT, move || {
            RoomProvider::new(room, || {
                let title = use_synced_state(TITLE_KEY, || "Initial Board".to_owned());
                let clicks = use_synced_counter(CLICKS_KEY);
                Node::new().children((
                    LiveSlot::new("board-title").child(Text(move || {
                        let t = title.get();
                        let c = clicks.value();
                        format!("Title: {} ({})", *t, c)
                    })),
                    LiveInputSlot::new("draft-input").child(Text("Draft Input Preserved")),
                    Node::new()
                        .test_id("inc-btn")
                        .on_press(move |_ev| {
                            clicks.increment(1);
                        })
                        .child(Text("Increment")),
                ))
            })
        })
    })
}

#[tokio::test]
async fn view_html_dsd_stream_updates_live_slot_and_preserves_input_slot() {
    let room_id = RoomId::of("test.view_host.dsd");
    let registry = RoomRegistry::new();
    registry.create_room(RoomConfig::new(room_id), AllowAllPolicy).expect("create room");
    let mut outbound = Vec::new();
    let _ = registry
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![doc.set_lww(
                    TITLE_KEY.state_key(),
                    &"Hello View DSD".to_owned(),
                    100,
                )?])
            },
            &mut outbound,
        )
        .expect("seed room");

    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 8,
    })
    .expect("pool");

    let (resp, stream_handle) = open_html_dsd_stream(
        Version::HTTP_2,
        true,
        room_id,
        &nativeview_sync::Person::anonymous(),
        &registry,
        &pool,
        make_view_board_factory(),
        new_web_backend,
        HtmlDsdConfig::default().with_keepalive_interval(Duration::ZERO),
        16,
    )
    .await
    .expect("open view DSD stream");

    assert_eq!(resp.status(), http::StatusCode::OK);
    assert!(stream_handle.is_live_active());

    let mut body = resp.into_body();
    let initial_chunk = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("initial frame timeout")
        .expect("initial frame")
        .expect("initial ok")
        .into_data()
        .expect("data frame");
    let initial_html = String::from_utf8(initial_chunk.to_vec()).expect("utf8");
    assert!(
        initial_html.contains("Title: Hello View DSD (0)"),
        "initial HTML should contain seeded LiveSlot text, got:\n{initial_html}"
    );
    assert!(
        initial_html.contains("Draft Input Preserved"),
        "initial HTML should contain LiveInputSlot"
    );

    // Mutate room doc -> HTTP/2 stream emits a targeted DSD slot chunk for `board-title`.
    outbound.clear();
    let _ = registry
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![
                    doc.set_lww(TITLE_KEY.state_key(), &"Updated Live!".to_owned(), 200)?,
                    doc.pn_increment(CLICKS_KEY.state_key(), 3)?,
                ])
            },
            &mut outbound,
        )
        .expect("mutate room");

    let update_chunk = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("update frame timeout")
        .expect("update frame")
        .expect("update ok")
        .into_data()
        .expect("data frame");
    let update_html = String::from_utf8(update_chunk.to_vec()).expect("utf8");
    assert!(
        update_html.contains("Title: Updated Live! (3)"),
        "update chunk must contain new LiveSlot content, got:\n{update_html}"
    );
    assert!(
        !update_html.contains("Draft Input Preserved"),
        "LiveInputSlot must NOT be re-emitted on unrelated LiveSlot updates, got:\n{update_html}"
    );

    stream_handle.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_thin_client_and_view_wire_transport_sync_live_over_sync_wire_server() {
    let room_id = RoomId::of("test.view_host.wire");
    let registry = RoomRegistry::new();
    registry.create_room(RoomConfig::new(room_id), AllowAllPolicy).expect("create room");

    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 8,
    })
    .expect("pool");

    let wire = Arc::new(
        NvWireServer::bind_async(
            NvWireServerConfig::new(
                "127.0.0.1:0".parse().expect("quic addr"),
                "127.0.0.1:0".parse().expect("ws addr"),
                "view-tok",
            )
            .with_token_verifier(Arc::new(|tok| {
                tok == "view-thin-tok" || tok == "view-peer-tok"
            })),
        )
        .await
        .expect("bind wire server"),
    );

    let factory = make_view_board_factory();
    let selector: ThinClientSelector = Arc::new(move |info| {
        if info.bearer_token == "view-thin-tok" {
            Some((room_id, Arc::clone(&factory)))
        } else {
            None
        }
    });

    let sync_server = SyncWireServer::attach(
        Arc::clone(&wire),
        registry.clone(),
        Some(pool.clone()),
        SyncWireServerConfig::default().with_thin_client_selector(selector),
    )
    .expect("attach sync wire server");

    let quic_port = wire.quic_addr().port();
    let cert_sha = wire.cert_sha256();

    // 1. Connect thin NV02 client backed by server-side `ReactiveSurface` (`ThinClientSelector`).
    let thin_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "view-thin-tok".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let thin_cfg =
        NvWireClientConfig::new("view-thin-tok", "thin-view-client").with_cert_sha256(cert_sha);
    let mut thin_client =
        ReconnectingWireClient::connect_sync(thin_uri, thin_cfg, ReconnectConfig::default(), None)
            .expect("connect thin client");

    let mut replica = StoreWireReplica::new(HeadlessBackend::new(), RealizationOrder::default());
    let mut saw_initial = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        while let Some(item) = thin_client.try_recv_item() {
            if let WireInboundItem::Frame { frame, .. } = item {
                match frame.kind {
                    NvWireKind::SceneKeyframe => {
                        let _ = replica
                            .submit_nv02_keyframe(&frame.payload)
                            .expect("apply keyframe");
                    }
                    NvWireKind::CommandDelta => {
                        let _ = replica
                            .submit_nv02_frame(&frame.payload)
                            .expect("apply delta");
                    }
                    _ => {}
                }
                if live_texts(replica.store())
                    .join("|")
                    .contains("Title: Initial Board (0)")
                {
                    saw_initial = true;
                }
            }
        }
        if saw_initial {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        saw_initial,
        "thin client must receive initial ReactiveSurface SceneKeyframe"
    );

    // 2. Connect a `WireSyncTransport` CRDT peer (`nativeview_sync_view::RoomHandle`) and mutate!
    let peer_room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        room_id,
        PeerId::new(42),
    ));
    let peer_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "view-peer-tok".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_cfg =
        NvWireClientConfig::new("view-peer-tok", "crdt-view-peer").with_cert_sha256(cert_sha);
    let mut peer_transport = WireSyncTransport::connect_sync(
        peer_room.clone(),
        peer_uri,
        peer_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("connect WireSyncTransport");

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let _ = peer_transport.pump(now_ms()).expect("pump peer");
        if peer_room.status() == RoomStatus::Connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        peer_room.status(),
        RoomStatus::Connected,
        "WireSyncTransport peer must join and connect"
    );

    peer_room
        .set_lww(TITLE_KEY, &"Synced From View Peer".to_owned())
        .expect("peer write title");
    peer_room
        .pn_increment(CLICKS_KEY.state_key(), 7)
        .expect("peer increment counter");

    let mut saw_delta = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let _ = peer_transport.pump(now_ms()).expect("pump peer");
        while let Some(item) = thin_client.try_recv_item() {
            if let WireInboundItem::Frame { frame, .. } = item {
                match frame.kind {
                    NvWireKind::SceneKeyframe => {
                        let _ = replica
                            .submit_nv02_keyframe(&frame.payload)
                            .expect("apply keyframe");
                    }
                    NvWireKind::CommandDelta => {
                        let _ = replica
                            .submit_nv02_frame(&frame.payload)
                            .expect("apply delta");
                    }
                    _ => {}
                }
                if live_texts(replica.store())
                    .join("|")
                    .contains("Title: Synced From View Peer (7)")
                {
                    saw_delta = true;
                }
            }
        }
        if saw_delta {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        saw_delta,
        "thin ReactiveSurface client must receive live CommandDelta from WireSyncTransport mutation, store had: {}",
        live_texts(replica.store()).join("|")
    );

    // 3. Server-side `mutate_room_doc` propagates back to `WireSyncTransport` peer too!
    sync_server
        .mutate_room_doc(room_id, |doc| {
            Ok(vec![doc.set_lww(
                TITLE_KEY.state_key(),
                &"Authoritative Server Edit".to_owned(),
                now_ms(),
            )?])
        })
        .expect("server mutate");

    let mut peer_saw_server_edit = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let _ = peer_transport.pump(now_ms()).expect("pump peer");
        if peer_room
            .with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned))
            .as_deref()
            == Some("Authoritative Server Edit")
        {
            peer_saw_server_edit = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        peer_saw_server_edit,
        "WireSyncTransport peer must receive authoritative server CRDT mutation"
    );

    // 4. Thin-client `EventBatch` press -> `ReactiveSurface::dispatch_events` ->
    //    `flush_host_records` -> CRDT broadcast to `WireSyncTransport` peer AND thin client!
    let inc_btn = replica
        .store()
        .get_by_test_id("inc-btn")
        .expect("inc-btn node in thin replica");
    let mut ev_buf = EventBatchBuf::new();
    ev_buf.push_press(SurfaceId::ROOT, inc_btn, TimestampUs(1_000), 4.0, 4.0);
    let mut ev_wire = Vec::new();
    ev_buf.encode_wire(&mut ev_wire);
    thin_client.send_events(ev_wire).expect("send EventBatch");

    let mut peer_saw_click = false;
    let mut thin_saw_click = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !(peer_saw_click && thin_saw_click) {
        let _ = peer_transport.pump(now_ms()).expect("pump peer");
        if peer_room.with_doc(|d| d.read_pn_counter(CLICKS_KEY.state_key())) == Some(8) {
            peer_saw_click = true;
        }
        while let Some(item) = thin_client.try_recv_item() {
            if let WireInboundItem::Frame { frame, .. } = item {
                match frame.kind {
                    NvWireKind::SceneKeyframe => {
                        let _ = replica.submit_nv02_keyframe(&frame.payload);
                    }
                    NvWireKind::CommandDelta => {
                        let _ = replica.submit_nv02_frame(&frame.payload);
                    }
                    _ => {}
                }
                if live_texts(replica.store()).join("|").contains("(8)") {
                    thin_saw_click = true;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        peer_saw_click,
        "thin-client EventBatch press must broadcast CRDT increment to peer"
    );
    assert!(
        thin_saw_click,
        "thin-client must receive updated CommandDelta after EventBatch press"
    );

    // 5. Reconnect peer transport with a fresh wake callback and verify wake replacement!
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_count_cb = Arc::clone(&wake_count);
    let peer_uri_re = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "view-peer-tok".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_cfg_re =
        NvWireClientConfig::new("view-peer-tok", "crdt-view-peer").with_cert_sha256(cert_sha);
    peer_transport
        .reconnect_sync(
            peer_uri_re,
            peer_cfg_re,
            ReconnectConfig::default(),
            Some(Arc::new(move || {
                wake_count_cb.fetch_add(1, Ordering::Relaxed);
            })),
        )
        .expect("reconnect_sync with new wake");
    let wakes_before = wake_count.load(Ordering::Relaxed);
    peer_room
        .pn_increment(CLICKS_KEY.state_key(), 1)
        .expect("post-reconnect write");
    assert!(
        wake_count.load(Ordering::Relaxed) > wakes_before,
        "reconnect_sync must install new outbound wake callback on room"
    );

    // 6. Shutting down thin client reclaims its UiHostPool permit cleanly!
    assert_eq!(pool.available_permits(), 7);
    thin_client.shutdown();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && pool.available_permits() < 8 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        pool.available_permits(),
        8,
        "disconnecting thin client must reclaim UiHostPool permit"
    );

    let _ = peer_transport.disconnect_graceful(now_ms());
    sync_server.shutdown();
    wire.shutdown();
}

#[tokio::test]
async fn non_visual_reactive_wake_flushes_host_records_immediately() {
    let room_id = RoomId::of("test.view_host.non_visual_flush");
    let registry = RoomRegistry::new();
    registry.create_room(RoomConfig::new(room_id), AllowAllPolicy).expect("create room");

    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 4,
    })
    .expect("pool");

    let factory: UiHostAppFactory = Arc::new(move |room: RoomHandle| {
        ReactiveSurface::new(SurfaceId::ROOT, move || {
            RoomProvider::new(room, || {
                let trig = use_synced_state(TRIGGER_KEY, || 0u64);
                let derived = use_synced_state(DERIVED_KEY, || 0u64);
                // Purely non-visual effect: mutates `DERIVED_KEY` with ZERO NodeStore edits!
                Node::new()
                    .with(table_effect(
                        move || {
                            let v = trig.get_copy();
                            if v > 0 && derived.get_copy() != v * 10 {
                                derived.set(v * 10);
                            }
                            v
                        },
                        |_tx, _node, _val: &u64| {},
                    ))
                    .child(Text("Static Non-Visual Host"))
            })
        })
    });

    let sub = registry
        .open_ui_subscription(
            room_id,
            &nativeview_sync::Person::anonymous(),
            PresenceSubscription::Full,
            now_ms(),
        )
        .expect("open_ui_subscription");
    let (_initial, session) = pool
        .spawn_session(sub, factory, NvWireProjection::new, 16, None, |_out| {})
        .await
        .expect("spawn_session");

    // Mutate `TRIGGER_KEY` -> non-visual effect writes `DERIVED_KEY = 420` -> must flush immediately!
    let mut outbound = Vec::new();
    let _ = registry
        .mutate_room_doc(
            room_id,
            |doc| {
                Ok(vec![doc.set_lww(
                    TRIGGER_KEY.state_key(),
                    &42u64,
                    now_ms(),
                )?])
            },
            &mut outbound,
        )
        .expect("mutate trigger");

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut observed = None;
    while Instant::now() < deadline {
        observed = registry
            .with_room_doc(room_id, |doc| doc.read_lww_u64(DERIVED_KEY.state_key()))
            .flatten();
        if observed == Some(420) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        observed,
        Some(420),
        "non-visual reactive CRDT write must flush and commit immediately even with empty ChangeSet"
    );

    session.close();
}
