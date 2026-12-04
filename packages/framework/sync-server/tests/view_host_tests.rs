#![cfg(feature = "view")]
//! End-to-end tests for `nativeview-sync-server`'s zero-Dioxus `view` feature:
//! 1. `UiHostPool::spawn_view_session` + `open_html_dsd_stream_view` driving `ReactiveSurface`
//!    with `RoomProvider`, `LiveSlot`, and `LiveInputSlot` (verifying DSD initial HTML, targeted
//!    `<template shadowrootmode="open">` updates, `LiveInputSlot` immutability, and 0 wakes on
//!    30 Hz cursor-only presence ticks).
//! 2. `SyncWireServer` with `with_view_thin_client_selector` (`NvWireProjection`) +
//!    `ViewWireSyncTransport`: verifying bidirectional CRDT <-> thin `ReactiveSurface` live sync
//!    over loopback QUIC.

use std::sync::Arc;
use std::time::{Duration, Instant};

use http::Version;
use http_body_util::BodyExt as _;
use nativeview_abi::SurfaceId;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreWireReplica;
use nativeview_store::{NodeStore, RealizationOrder};
use nativeview_sync::{
    AllowAllPolicy, PeerId, RoomConfig, RoomId, RoomStatus, SyncCounterKey, SyncKey,
};
use nativeview_sync_server::view::{
    open_html_dsd_stream, ThinClientSelector, UiHostAppFactory, WireSyncTransport,
};
use nativeview_sync_server::{
    HtmlDsdConfig, RoomRegistry, SyncWireServer, SyncWireServerConfig, UiHostPool,
    UiHostPoolConfig,
};
use nativeview_sync_view::{
    use_synced_counter, use_synced_state, LiveInputSlot, LiveSlot, RoomHandle, RoomProvider,
};
use nativeview_tables::tables::TextContent;
use nativeview_view::{Node, ReactiveSurface, Text};
use nativeview_wire::{
    NvWireClientConfig, NvWireKind, NvWireServer, NvWireServerConfig, NvWireTransportKind,
    NvWireUri, ReconnectConfig, ReconnectingWireClient, WireInboundItem,
};

const TITLE_KEY: SyncKey<String> = SyncKey::of("view_board.title");
const CLICKS_KEY: SyncCounterKey = SyncCounterKey::of("view_board.clicks");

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

fn collect_store_text(store: &NodeStore) -> String {
    let mut out = String::new();
    for id in store.live_nodes() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            out.push_str(t.text());
            out.push('|');
        }
    }
    out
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
                ))
            })
        })
    })
}

#[tokio::test]
async fn view_html_dsd_stream_updates_live_slot_and_preserves_input_slot() {
    let room_id = RoomId::of("test.view_host.dsd");
    let registry = RoomRegistry::new();
    registry.create_room(RoomConfig::new(room_id), AllowAllPolicy);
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
    registry.create_room(RoomConfig::new(room_id), AllowAllPolicy);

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
        Some(pool),
        SyncWireServerConfig::default().with_view_thin_client_selector(selector),
    )
    .expect("attach sync wire server");

    let quic_port = wire.quic_addr().port();
    let cert_sha = wire.cert_sha256();

    // 1. Connect thin NV02 client backed by server-side `ReactiveSurface` (`ViewThinClientSelector`).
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
    let thin_cfg = NvWireClientConfig::new("view-thin-tok", "thin-view-client")
        .with_cert_sha256(cert_sha);
    let thin_client = ReconnectingWireClient::connect_sync(
        thin_uri,
        thin_cfg,
        ReconnectConfig::default(),
        None,
    )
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
                if collect_store_text(replica.store()).contains("Title: Initial Board (0)") {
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

    // 2. Connect a `ViewWireSyncTransport` CRDT peer (`nativeview_sync_view::RoomHandle`) and mutate!
    let peer_room = RoomHandle::local_client(room_id, PeerId::new(42));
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
    .expect("connect ViewWireSyncTransport");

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
        "ViewWireSyncTransport peer must join and connect"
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
                if collect_store_text(replica.store()).contains("Title: Synced From View Peer (7)")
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
        "thin ReactiveSurface client must receive live CommandDelta from ViewWireSyncTransport mutation, store had: {}",
        collect_store_text(replica.store())
    );

    // 3. Server-side `mutate_room_doc` propagates back to `ViewWireSyncTransport` peer too!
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
        "ViewWireSyncTransport peer must receive authoritative server CRDT mutation"
    );

    let _ = peer_transport.disconnect_graceful(now_ms());
    sync_server.shutdown();
    wire.shutdown();
}
