//! End-to-end integration tests for `NvWireKind::DispatchOutcome` close-request routing over
//! `nv://pair` (`[INV:close-request-single-path]`):
//! - Unconsumed `Escape` / `GoBack` closes the topmost escapable overlay via target-only
//!   `Custom "close"` routed client-side through `LaidOutScene::dispatch_routing_close_request`.
//! - A non-escapable modal (`OPEN`, no `CLOSE_ON_ESCAPE`) blocks close requests for everything
//!   beneath it.
//! - Consumed keys, auto-repeat keys, and IME-composing keys never emit a `close`.
//! - `send_dispatch_outcome_to_peer` delivers strictly to the originating peer (never broadcast).

use super::*;
use nativeview_abi::{
    DispatchResult, EventFlags, KeyEventInput, KeyOutcome, CLOSE_KEY_ESCAPE, CLOSE_KEY_GO_BACK,
};
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
use nv_runtime::SurfaceRuntime;

struct OverlayPairServer {
    server: NvWireServer,
    store: NodeStore,
    enc: WireEncoder,
    frame_seq: u32,
    ctrl_seq: u32,
    dialog: NodeId,
    upper: NodeId,
}

impl OverlayPairServer {
    fn new(token: &str, top_flags: OverlayFlags, top_layer: OverlayLayer) -> Self {
        let cfg = NvWireServerConfig::new(
            "127.0.0.1:0".parse::<SocketAddr>().expect("udp addr"),
            "127.0.0.1:0".parse::<SocketAddr>().expect("tcp addr"),
            token,
        );
        let server = NvWireServer::bind_sync(cfg).expect("bind overlay pair server");

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (dialog, upper) = {
            let mut tx = store.tx();
            let dialog = tx.create();
            let upper = tx.create();
            for (id, layer, flags) in [
                (
                    dialog,
                    OverlayLayer::Modal,
                    OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE,
                ),
                (upper, top_layer, top_flags),
            ] {
                tx.edit::<Layout>(id)
                    .width(Length::points(160.0))
                    .height(Length::points(90.0));
                tx.edit::<Overlay>(id).layer(layer).options(flags);
            }
            tx.set_children(NodeId::ROOT, &[dialog, upper]);
            tx.commit_into(&mut changes);
            (dialog, upper)
        };

        let mut enc = WireEncoder::default();
        let mut keyframe = Vec::new();
        enc.encode(&store, &changes, &mut keyframe);
        server
            .broadcast_scene_keyframe(1, &keyframe)
            .expect("broadcast keyframe");

        Self {
            server,
            store,
            enc,
            frame_seq: 1,
            ctrl_seq: 1,
            dialog,
            upper,
        }
    }

    fn close_overlay(&mut self, id: NodeId) {
        let mut changes = ChangeSet::default();
        {
            let mut tx = self.store.tx();
            tx.edit::<Overlay>(id).options(OverlayFlags::CLOSE_ON_ESCAPE);
            tx.commit_into(&mut changes);
        }
        let mut delta = Vec::new();
        self.enc.encode(&self.store, &changes, &mut delta);
        self.frame_seq += 1;
        self.server
            .broadcast_command_delta(self.frame_seq, &delta)
            .expect("broadcast delta");
    }

    fn send_outcome(&mut self, peer_sid: u32, event_seq: u32, outcome: DispatchResult) {
        self.ctrl_seq += 1;
        self.server
            .send_dispatch_outcome_to_peer(peer_sid, self.ctrl_seq, event_seq, outcome)
            .expect("send dispatch outcome");
    }

    /// Pumps inbound `EventBatch` frames on the server, returning any `(peer_sid, event_seq, batch)`
    /// containing non-viewport events.
    fn next_non_viewport_batch(&self, timeout: Duration) -> Option<(u32, u32, EventBatchBuf)> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            let msg = self.server.recv_inbound_timeout(rem)?;
            if msg.frame.kind != NvWireKind::EventBatch {
                continue;
            }
            let decoded = EventBatchBuf::decode_wire(&msg.frame.payload).ok()?;
            let is_only_layout = decoded
                .as_validated()
                .iter()
                .all(|ev| ev.layout_event().is_some());
            if is_only_layout {
                continue;
            }
            return Some((msg.session_id.0, msg.frame.sequence, decoded));
        }
        None
    }
}

fn connect_runtime(ws_addr: SocketAddr, token: &str) -> SurfaceRuntime {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .build();
    rt.pair_connect(&format!("ws://{ws_addr}/nativeview-wire"), token)
        .expect("pair_connect");
    assert!(
        wait_until(Duration::from_secs(3), || rt.pair_is_connected()),
        "runtime must connect"
    );
    assert!(
        wait_until(Duration::from_secs(3), || rt.tick(0.016).unwrap_or(false)),
        "initial keyframe must arrive"
    );
    rt
}

fn key_down_batch(key: &str, ts: u64, flags: EventFlags) -> EventBatchBuf {
    let mut b = EventBatchBuf::with_capacity(1, 16);
    b.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(ts),
        key,
        code: key,
        flags,
        key_code: 0,
    });
    b
}

#[test]
fn paired_escape_and_goback_close_topmost_escapable_overlays_in_order() {
    let token = "pair-close-escapable";
    let mut srv = OverlayPairServer::new(
        token,
        OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE,
        OverlayLayer::Popover,
    );
    let mut rt = connect_runtime(srv.server.wss_addr(), token);
    assert_eq!(rt.acquire_scene().expect("scene").view().overlay_count, 2);

    // 1. Send Escape -> server reports unconsumed CLOSE_REQUEST -> client routes target-only
    //    `close` for the topmost popover -> server closes popover -> overlay_count drops to 1.
    let esc = key_down_batch(CLOSE_KEY_ESCAPE, 101, EventFlags::EMPTY);
    rt.dispatch_events(esc.as_validated()).expect("dispatch Escape");

    let (peer_sid, ev_seq, batch) = srv
        .next_non_viewport_batch(Duration::from_secs(2))
        .expect("server must receive Escape EventBatch");
    assert!(batch.as_validated().get(0).expect("first event").is_close_request_key_down());
    srv.send_outcome(
        peer_sid,
        ev_seq,
        DispatchResult::from_parts(false, true, KeyOutcome::Unconsumed),
    );

    // Client ticks to process DispatchOutcome and emit target-only Custom "close".
    let (_, _, close_batch) = loop {
        let _ = rt.tick(0.016).expect("tick");
        if let Some(found) = srv.next_non_viewport_batch(Duration::from_millis(50)) {
            break found;
        }
    };
    let close_ev = close_batch.as_validated().get(0).expect("routed close event");
    assert!(close_ev.is_custom());
    assert_eq!(close_ev.custom_name(), "close");
    assert_eq!(close_ev.node(), srv.upper, "topmost popover must close first");
    assert_eq!(close_ev.timestamp(), TimestampUs(101));
    assert!(close_ev.flags().contains(EventFlags::NO_BUBBLE));

    // Server handles `close` and broadcasts delta closing the popover.
    srv.close_overlay(srv.upper);
    assert!(wait_until(Duration::from_secs(3), || {
        let _ = rt.tick(0.016).expect("tick");
        rt.acquire_scene().expect("scene").view().overlay_count == 1
    }));

    // 2. Auto-repeat Escape never triggers close even if server were to report CLOSE_REQUEST.
    let repeat_esc = key_down_batch(CLOSE_KEY_ESCAPE, 102, EventFlags::MOD_REPEAT);
    rt.dispatch_events(repeat_esc.as_validated()).expect("dispatch repeat Escape");
    let (rep_sid, rep_seq, _) = srv
        .next_non_viewport_batch(Duration::from_secs(2))
        .expect("repeat Escape batch");
    srv.send_outcome(
        rep_sid,
        rep_seq,
        DispatchResult::from_parts(false, true, KeyOutcome::Unconsumed),
    );
    let _ = rt.tick(0.016).expect("tick");
    assert!(
        srv.next_non_viewport_batch(Duration::from_millis(100)).is_none(),
        "auto-repeat Escape must never synthesize a close event"
    );

    // 3. GoBack closes the remaining escapable modal dialog beneath.
    let goback = key_down_batch(CLOSE_KEY_GO_BACK, 103, EventFlags::EMPTY);
    rt.dispatch_events(goback.as_validated()).expect("dispatch GoBack");
    let (gb_sid, gb_seq, _) = srv
        .next_non_viewport_batch(Duration::from_secs(2))
        .expect("GoBack batch");
    srv.send_outcome(
        gb_sid,
        gb_seq,
        DispatchResult::from_parts(false, true, KeyOutcome::Unconsumed),
    );
    let (_, _, close_batch2) = loop {
        let _ = rt.tick(0.016).expect("tick");
        if let Some(found) = srv.next_non_viewport_batch(Duration::from_millis(50)) {
            break found;
        }
    };
    let close_ev2 = close_batch2.as_validated().get(0).expect("second close event");
    assert_eq!(close_ev2.custom_name(), "close");
    assert_eq!(close_ev2.node(), srv.dialog);
    assert_eq!(close_ev2.timestamp(), TimestampUs(103));

    srv.close_overlay(srv.dialog);
    assert!(wait_until(Duration::from_secs(3), || {
        let _ = rt.tick(0.016).expect("tick");
        rt.acquire_scene().expect("scene").view().overlay_count == 0
    }));

    rt.pair_disconnect().expect("disconnect");
    srv.server.shutdown();
}

#[test]
fn paired_non_escapable_modal_blocks_close_request_and_outcomes_are_peer_isolated() {
    let token = "pair-close-modal-and-isolation";
    // Non-escapable modal (`OPEN` without `CLOSE_ON_ESCAPE`) sitting above an escapable dialog.
    let mut srv = OverlayPairServer::new(token, OverlayFlags::OPEN, OverlayLayer::Modal);
    let mut rt_a = connect_runtime(srv.server.wss_addr(), token);
    let mut rt_b = connect_runtime(srv.server.wss_addr(), token);
    assert_eq!(rt_a.acquire_scene().expect("scene A").view().overlay_count, 2);
    assert_eq!(rt_b.acquire_scene().expect("scene B").view().overlay_count, 2);

    // Peer A presses Escape; server replies CLOSE_REQUEST to Peer A ONLY.
    let esc_a = key_down_batch(CLOSE_KEY_ESCAPE, 201, EventFlags::EMPTY);
    rt_a.dispatch_events(esc_a.as_validated()).expect("dispatch Escape A");
    let (sid_a, seq_a, _) = srv
        .next_non_viewport_batch(Duration::from_secs(2))
        .expect("Peer A Escape");
    srv.send_outcome(
        sid_a,
        seq_a,
        DispatchResult::from_parts(false, true, KeyOutcome::Unconsumed),
    );
    let _ = rt_a.tick(0.016).expect("tick A");
    let _ = rt_b.tick(0.016).expect("tick B");

    // Non-escapable modal must swallow the close request (ZERO close events sent upstream!).
    assert!(
        srv.next_non_viewport_batch(Duration::from_millis(120)).is_none(),
        "non-escapable modal must block Escape from closing itself or the dialog beneath"
    );
    assert_eq!(rt_a.acquire_scene().expect("scene A").view().overlay_count, 2);

    // Now test peer isolation on an escapable overlay: close the non-escapable modal so the
    // escapable dialog is on top, have BOTH peers send Escape, reply CLOSE_REQUEST ONLY to Peer A,
    // and verify ONLY Peer A emits a `close` event!
    srv.close_overlay(srv.upper);
    assert!(wait_until(Duration::from_secs(3), || {
        let _ = rt_a.tick(0.016).expect("tick A");
        let _ = rt_b.tick(0.016).expect("tick B");
        rt_a.acquire_scene().expect("scene A").view().overlay_count == 1
            && rt_b.acquire_scene().expect("scene B").view().overlay_count == 1
    }));

    let esc_a2 = key_down_batch(CLOSE_KEY_ESCAPE, 301, EventFlags::EMPTY);
    rt_a.dispatch_events(esc_a2.as_validated()).expect("dispatch Escape A2");
    let (sid_a2, seq_a2, _) = srv
        .next_non_viewport_batch(Duration::from_secs(2))
        .expect("Peer A Escape #2");

    let esc_b = key_down_batch(CLOSE_KEY_ESCAPE, 302, EventFlags::EMPTY);
    rt_b.dispatch_events(esc_b.as_validated()).expect("dispatch Escape B");
    let (sid_b, _seq_b, _) = srv
        .next_non_viewport_batch(Duration::from_secs(2))
        .expect("Peer B Escape");
    assert_ne!(sid_a2, sid_b);

    // Reply DispatchOutcome strictly to Peer A (NOT Peer B).
    srv.send_outcome(
        sid_a2,
        seq_a2,
        DispatchResult::from_parts(false, true, KeyOutcome::Unconsumed),
    );

    let (close_sid, _, close_batch) = loop {
        let _ = rt_a.tick(0.016).expect("tick A");
        let _ = rt_b.tick(0.016).expect("tick B");
        if let Some(found) = srv.next_non_viewport_batch(Duration::from_millis(50)) {
            break found;
        }
    };
    assert_eq!(close_sid, sid_a2, "only Peer A should emit close");
    assert_eq!(
        close_batch.as_validated().get(0).expect("close event").timestamp(),
        TimestampUs(301)
    );

    // Peer B must NEVER receive Peer A's DispatchOutcome or synthesize a close.
    let _ = rt_b.tick(0.016).expect("tick B");
    assert!(
        srv.next_non_viewport_batch(Duration::from_millis(120)).is_none(),
        "Peer B must not receive Peer A's DispatchOutcome"
    );

    rt_a.pair_disconnect().expect("disconnect A");
    rt_b.pair_disconnect().expect("disconnect B");
    srv.server.shutdown();
}
