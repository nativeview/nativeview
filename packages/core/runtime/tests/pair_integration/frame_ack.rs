//! Contract tests for paired `NvWireKind::FrameAck` emission across visible (`acquire_scene` ->
//! `release`), headless (immediate on `tick`), and decode-error resync paths.

use super::*;
use nativeview_wire::{
    decode_frame_ack_payload, FRAME_ACK_STATUS_APPLIED, FRAME_ACK_STATUS_DECODE_ERROR,
};

fn next_frame_ack(server: &NvWireServer, timeout: Duration) -> Option<(u32, u8)> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        while let Some(msg) = server.try_recv_inbound() {
            if msg.frame.kind == NvWireKind::FrameAck {
                return decode_frame_ack_payload(&msg.frame.payload).ok();
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn visible_paired_surface_acks_strictly_on_scene_release() {
    let cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        "ack-token-visible",
    );
    let server = NvWireServer::bind_sync(cfg).expect("bind server");
    let ws_addr = server.wss_addr();

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 393.0,
            height: 852.0,
            scale_factor: 2.0,
        })
        .build();
    rt.pair_connect(&format!("ws://{ws_addr}/nativeview-wire"), "ack-token-visible")
        .expect("pair_connect");

    assert!(
        wait_until(Duration::from_secs(3), || rt.pair_is_connected()),
        "runtime must connect to loopback server"
    );

    let (mut scene_srv, initial_wire) = StatefulSceneServer::new("FrameAck V1");
    server.broadcast_scene_keyframe(5, &initial_wire).unwrap();

    assert!(
        wait_until(Duration::from_secs(3), || rt.tick(0.016).unwrap_or(false)),
        "visible runtime must apply paired keyframe"
    );

    // Strictly BEFORE scene_acquire + release — even after an extra idle `!changed` tick —
    // no FrameAck should have been emitted yet!
    assert!(!rt.tick(0.016).unwrap());
    assert!(
        next_frame_ack(&server, Duration::from_millis(80)).is_none(),
        "FrameAck must not fire before the host acquires and releases the reconciled scene"
    );

    // Nested acquire: releasing only the inner reader must NOT fire FrameAck early.
    let outer = rt.acquire_scene().expect("outer acquire");
    assert!(read_text_slab(outer.view()).contains("FrameAck V1"));
    {
        let _inner = rt.acquire_scene().expect("inner acquire");
    }
    assert!(
        next_frame_ack(&server, Duration::from_millis(50)).is_none(),
        "nested inner scene_release must not fire FrameAck while outer reader holds scene"
    );
    drop(outer);

    let ack = next_frame_ack(&server, Duration::from_secs(2))
        .expect("server must receive FrameAck(5) right after final scene_release");
    assert_eq!(ack, (5, FRAME_ACK_STATUS_APPLIED));

    // Incremental delta advances sequence to 6.
    let delta_wire = scene_srv.update_label_delta("FrameAck V2");
    server.broadcast_command_delta(6, &delta_wire).unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        rt.tick(0.016).unwrap_or(false)
    }));
    {
        let guard = rt.acquire_scene().expect("acquire delta scene");
        assert!(read_text_slab(guard.view()).contains("FrameAck V2"));
    }
    let ack2 = next_frame_ack(&server, Duration::from_secs(2))
        .expect("server must receive FrameAck(6) after delta scene_release");
    assert_eq!(ack2, (6, FRAME_ACK_STATUS_APPLIED));

    rt.pair_disconnect().unwrap();
    server.shutdown();
}

#[test]
fn headless_paired_surface_acks_immediately_in_tick() {
    let cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        "ack-token-headless",
    );
    let server = NvWireServer::bind_sync(cfg).expect("bind server");
    let ws_addr = server.wss_addr();

    let mut rt = RuntimeBuilder::new().headless(true).build();
    rt.pair_connect(&format!("ws://{ws_addr}/nativeview-wire"), "ack-token-headless")
        .expect("pair_connect");
    assert!(wait_until(Duration::from_secs(3), || rt.pair_is_connected()));

    let keyframe = encode_scene("Headless Ack");
    server.broadcast_scene_keyframe(11, &keyframe).unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        rt.tick(0.016).unwrap_or(false)
    }));

    let ack = next_frame_ack(&server, Duration::from_secs(2))
        .expect("headless runtime must emit FrameAck immediately in tick()");
    assert_eq!(ack, (11, FRAME_ACK_STATUS_APPLIED));

    // Corrupt delta triggers decode-error ack + KeyframeRequest, then resync keyframe acks >= 12.
    server
        .broadcast_command_delta(12, b"CORRUPT_NV02_PAYLOAD")
        .unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || {
            let _ = rt.tick(0.016);
            while let Some(m) = server.try_recv_inbound() {
                if m.frame.kind == NvWireKind::FrameAck
                    && decode_frame_ack_payload(&m.frame.payload)
                        .is_ok_and(|(s, st)| s == 12 && st == FRAME_ACK_STATUS_DECODE_ERROR)
                {
                    return true;
                }
            }
            false
        }),
        "corrupt delta must emit FrameAck(12, DECODE_ERROR)"
    );

    let resync_kf = encode_scene("Resynced Headless");
    server.broadcast_scene_keyframe(13, &resync_kf).unwrap();
    assert!(wait_until(Duration::from_secs(3), || {
        rt.tick(0.016).unwrap_or(false)
    }));
    let ack_resync = next_frame_ack(&server, Duration::from_secs(2))
        .expect("resynced keyframe must emit FrameAck(13)");
    assert_eq!(ack_resync, (13, FRAME_ACK_STATUS_APPLIED));

    rt.pair_disconnect().unwrap();
    server.shutdown();
}
