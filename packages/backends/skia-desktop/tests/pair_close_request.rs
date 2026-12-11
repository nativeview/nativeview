//! End-to-end test verifying `DesktopSession<PairReplicaClient>` dismisses an escapable overlay
//! on `Escape` via `NvWireKind::DispatchOutcome` -> `LaidOutScene::dispatch_routing_close_request`
//! -> target-only `Custom "close"` (`[INV:close-request-single-path]`).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nativeview_abi::{
    ColorRgba, DispatchResult, EventBatchBuf, EventFlags, KeyEventInput, KeyOutcome, NodeId,
    SurfaceId, TimestampUs, CLOSE_KEY_ESCAPE,
};
use nativeview_backend_skia_desktop::{DesktopSession, PairConnectConfig};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    register_core_tables, Layout, Overlay, OverlayFlags, OverlayLayer, Visual,
};
use nativeview_wire::{
    NvWireKind, NvWireServer, NvWireServerConfig, NvWireServerEvent, NvWireTransportKind,
};
use nv_runtime::PairReplicaClient;

fn encode_overlay_scene(overlay_open: bool, overlay_id: NodeId) -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let _ = tx.create_at(NodeId::ROOT);
    let _ = tx.create_at(overlay_id);
    tx.edit::<Layout>(overlay_id)
        .width(Length::points(180.0))
        .height(Length::points(90.0));
    tx.edit::<Visual>(overlay_id)
        .background(Rgba::rgb(37, 99, 235));
    let flags = if overlay_open {
        OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE
    } else {
        OverlayFlags::CLOSE_ON_ESCAPE
    };
    tx.edit::<Overlay>(overlay_id)
        .layer(OverlayLayer::Modal)
        .options(flags);
    tx.set_children(NodeId::ROOT, &[overlay_id]);
    tx.commit_into(&mut changes);
    let mut out = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut out);
    out
}

#[test]
fn paired_skia_desktop_session_dismisses_overlay_on_escape_via_dispatch_outcome() {
    register_core_tables();
    let overlay_id = NodeId::new(2, 0);
    let token = "skia-desktop-pair-close-request".to_owned();
    let server = Arc::new(
        NvWireServer::bind_sync(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic addr"),
            "127.0.0.1:0".parse().expect("ws addr"),
            token.clone(),
        ))
        .expect("bind NvWireServer"),
    );
    let ws_addr = server.wss_addr();
    let mut server_events = server.take_server_events().expect("server events");

    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let close_hits = Arc::new(AtomicUsize::new(0));
    let close_hits_srv = Arc::clone(&close_hits);
    let server_handle = Arc::clone(&server);

    let srv_thread = thread::spawn(move || {
        let mut seq = 1u32;
        while !stop_srv.load(Ordering::Acquire) {
            while let Ok(ev) = server_events.try_recv() {
                match ev {
                    NvWireServerEvent::PeerConnected { session_id, .. } => {
                        let init = encode_overlay_scene(true, overlay_id);
                        let _ = server_handle.send_scene_keyframe_to_peer(session_id, seq, &init);
                        seq += 1;
                    }
                    NvWireServerEvent::Frame {
                        session_id, frame, ..
                    } if frame.kind == NvWireKind::EventBatch => {
                        let Ok(decoded) = EventBatchBuf::decode_wire(&frame.payload) else {
                            continue;
                        };
                        let mut close_req = false;
                        let mut closed_overlay = false;
                        for e in decoded.as_validated().iter() {
                            if e.is_close_request_key_down() {
                                close_req = true;
                            }
                            if e.is_custom() && e.custom_name() == "close" && e.node() == overlay_id
                            {
                                close_hits_srv.fetch_add(1, Ordering::Relaxed);
                                closed_overlay = true;
                            }
                        }
                        if close_req {
                            let outcome =
                                DispatchResult::from_parts(false, true, KeyOutcome::Unconsumed);
                            let _ = server_handle.send_dispatch_outcome_to_peer(
                                session_id,
                                seq,
                                frame.sequence,
                                outcome,
                            );
                            seq += 1;
                        }
                        if closed_overlay {
                            let closed = encode_overlay_scene(false, overlay_id);
                            let _ =
                                server_handle.send_scene_keyframe_to_peer(session_id, seq, &closed);
                            seq += 1;
                        }
                    }
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
    });

    let cfg = PairConnectConfig::new(
        format!("ws://{ws_addr}/nativeview-wire"),
        token,
        NvWireTransportKind::Ws,
    );
    let app = PairReplicaClient::connect(cfg, "skia-desktop-close-test").expect("connect");
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );

    // Wait for initial overlay scene to mount in the Skia replica.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        session.ingest_frame().expect("ingest init");
        if session
            .replica()
            .backend()
            .layout_tree()
            .scene()
            .open_overlays()
            .len()
            == 1
        {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        session
            .replica()
            .backend()
            .layout_tree()
            .scene()
            .open_overlays()
            .len(),
        1,
        "paired Skia session must mount initial escapable overlay"
    );

    // Send Escape key down through the paired DesktopSession.
    let mut batch = EventBatchBuf::with_capacity(1, 16);
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(100),
        key: CLOSE_KEY_ESCAPE,
        code: CLOSE_KEY_ESCAPE,
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    assert!(session.app_mut().send_events(batch.as_validated()));

    // Pump `ingest_frame()` so the client ingests `DispatchOutcome`, routes `CLOSE_REQUEST`
    // through `LaidOutScene::dispatch_routing_close_request`, sends target-only `Custom "close"`
    // upstream, and ingests the server's updated scene with the overlay dismissed.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        session.ingest_frame().expect("ingest outcome/update");
        if session
            .replica()
            .backend()
            .layout_tree()
            .scene()
            .open_overlays()
            .is_empty()
        {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(close_hits.load(Ordering::Relaxed), 1);
    assert!(
        session
            .replica()
            .backend()
            .layout_tree()
            .scene()
            .open_overlays()
            .is_empty(),
        "paired Skia desktop session must dismiss escapable overlay on Escape"
    );

    stop.store(true, Ordering::Release);
    session.app_mut().disconnect();
    srv_thread.join().expect("server thread");
    server.shutdown();
}
