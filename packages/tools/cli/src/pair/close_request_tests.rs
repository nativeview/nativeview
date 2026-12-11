//! End-to-end tests of `cli::pair::PairSession` `NvWireKind::DispatchOutcome` routing against
//! live `nv_runtime::SurfaceRuntime` paired thin clients (`[INV:close-request-single-path]`).

use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_abi::{
    DispatchResult, EventBatchBuf, EventFlags, FrameId, KeyEventInput, KeyOutcome, SurfaceId,
    TimestampUs, ValidatedEvents, CLOSE_KEY_ESCAPE, CLOSE_KEY_GO_BACK,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, OverlayLayer};
use nativeview_wire::{
    parse_wire_uri, NvWireClient, NvWireClientConfig, NvWireKind,
};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

use super::{PairSession, PairedApp};

struct OverlayPairApp {
    store: NodeStore,
    enc: WireEncoder,
    changes: ChangeSet,
    dirty: bool,
    buf: Vec<u8>,
    dialog: NodeId,
    upper: NodeId,
    close_count: Arc<AtomicUsize>,
}

impl OverlayPairApp {
    fn new(top_flags: OverlayFlags, top_layer: OverlayLayer) -> (Self, Arc<AtomicUsize>) {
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
                    .height(Length::points(80.0));
                tx.edit::<Overlay>(id).layer(layer).options(flags);
            }
            tx.set_children(NodeId::ROOT, &[dialog, upper]);
            tx.commit_into(&mut changes);
            (dialog, upper)
        };
        let close_count = Arc::new(AtomicUsize::new(0));
        (
            Self {
                store,
                enc: WireEncoder::default(),
                changes,
                dirty: true,
                buf: Vec::new(),
                dialog,
                upper,
                close_count: Arc::clone(&close_count),
            },
            close_count,
        )
    }
}

impl PairedApp for OverlayPairApp {
    fn render(&mut self, _frame_id: FrameId) -> Cow<'_, [u8]> {
        if !std::mem::take(&mut self.dirty) {
            return Cow::Borrowed(&[]);
        }
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        Cow::Borrowed(&self.buf)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> DispatchResult {
        let mut dirty = false;
        let mut close_req = false;
        let mut key_outcome = KeyOutcome::Consumed;
        for ev in events.iter() {
            if ev.is_close_request_key_down() {
                close_req = true;
                key_outcome = KeyOutcome::Unconsumed;
            } else if ev.interaction() == Some(nativeview_abi::InteractionEvent::KeyDown) {
                key_outcome = KeyOutcome::Unconsumed;
            }
            if ev.is_custom() && ev.custom_name() == "close" {
                self.close_count.fetch_add(1, Ordering::Relaxed);
                let target = ev.node();
                if target == self.dialog || target == self.upper {
                    self.changes = ChangeSet::default();
                    let mut tx = self.store.tx();
                    tx.edit::<Overlay>(target)
                        .options(OverlayFlags::CLOSE_ON_ESCAPE);
                    tx.commit_into(&mut self.changes);
                    self.dirty = true;
                    dirty = true;
                }
            }
        }
        DispatchResult::from_parts(dirty, close_req, key_outcome)
    }
}

fn pump_until(
    timeout: Duration,
    session: &mut PairSession<OverlayPairApp>,
    rt: &mut SurfaceRuntime,
    mut pred: impl FnMut(&mut SurfaceRuntime) -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let _ = session.poll_once(None);
        let _ = rt.tick(0.016);
        if pred(rt) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    pred(rt)
}

fn key_batch(key: &str, ts: u64) -> EventBatchBuf {
    let mut b = EventBatchBuf::with_capacity(1, 16);
    b.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(ts),
        key,
        code: key,
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    b
}

#[test]
fn pair_session_routes_escape_and_goback_and_isolates_dispatch_outcome_per_peer() {
    let (app, close_count) = OverlayPairApp::new(
        OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE,
        OverlayLayer::Popover,
    );
    let token = "cli-pair-close-escapable".to_owned();
    let mut session =
        PairSession::start(app, "127.0.0.1", 0, 0, token.clone(), 400.0, 300.0).expect("start");
    let ws_addr = session.ws_addr();

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .build();
    rt.pair_connect(&format!("ws://{ws_addr}/nativeview-wire"), &token)
        .expect("pair_connect");

    // Second peer connected via raw NvWireClient to verify DispatchOutcome is never broadcast.
    let peer_b_uri = parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).expect("peer B uri");
    let peer_b = NvWireClient::connect_uri_sync(
        &peer_b_uri,
        &NvWireClientConfig::new(token.clone(), "observer-peer-b"),
    )
    .expect("connect peer B");
    // Drain Peer B's initial keyframe.
    let init_b = peer_b
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("Peer B initial keyframe");
    assert_eq!(init_b.kind, NvWireKind::SceneKeyframe);

    assert!(
        pump_until(Duration::from_secs(3), &mut session, &mut rt, |rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 2)
        }),
        "paired client must mount both overlays"
    );

    // 1. Escape closes the topmost escapable popover via DispatchOutcome -> dispatch_routing_close_request.
    rt.dispatch_events(key_batch(CLOSE_KEY_ESCAPE, 11).as_validated())
        .expect("dispatch Escape");
    assert!(
        pump_until(Duration::from_secs(3), &mut session, &mut rt, |rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 1)
        }),
        "Escape must close the topmost popover over nv://pair"
    );
    assert_eq!(close_count.load(Ordering::Relaxed), 1);

    // Verify Peer B received only the scene CommandDelta, NEVER a DispatchOutcome frame.
    let mut peer_b_saw_delta = false;
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        if let Some(frame) = peer_b.try_recv_frame() {
            assert_ne!(
                frame.kind,
                NvWireKind::DispatchOutcome,
                "DispatchOutcome must never be broadcast to other peers"
            );
            if frame.kind == NvWireKind::CommandDelta {
                peer_b_saw_delta = true;
            }
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    assert!(peer_b_saw_delta, "Peer B should still receive scene updates");

    // 2. GoBack closes the remaining escapable modal dialog beneath.
    rt.dispatch_events(key_batch(CLOSE_KEY_GO_BACK, 12).as_validated())
        .expect("dispatch GoBack");
    assert!(
        pump_until(Duration::from_secs(3), &mut session, &mut rt, |rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 0)
        }),
        "GoBack must close the remaining escapable dialog over nv://pair"
    );
    assert_eq!(close_count.load(Ordering::Relaxed), 2);

    peer_b.close();
    rt.pair_disconnect().expect("disconnect");
}

#[test]
fn pair_session_non_escapable_modal_blocks_escape_from_closing_overlays() {
    let (app, close_count) = OverlayPairApp::new(OverlayFlags::OPEN, OverlayLayer::Modal);
    let token = "cli-pair-close-modal-block".to_owned();
    let mut session =
        PairSession::start(app, "127.0.0.1", 0, 0, token.clone(), 400.0, 300.0).expect("start");
    let ws_addr = session.ws_addr();

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .build();
    rt.pair_connect(&format!("ws://{ws_addr}/nativeview-wire"), &token)
        .expect("pair_connect");

    assert!(
        pump_until(Duration::from_secs(3), &mut session, &mut rt, |rt| {
            rt.acquire_scene().is_ok_and(|g| g.view().overlay_count == 2)
        }),
        "paired client must mount both overlays"
    );

    rt.dispatch_events(key_batch(CLOSE_KEY_ESCAPE, 21).as_validated())
        .expect("dispatch Escape");
    let settle_until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < settle_until {
        let _ = session.poll_once(None);
        let _ = rt.tick(0.016);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        close_count.load(Ordering::Relaxed),
        0,
        "non-escapable modal must block Escape from emitting close"
    );
    assert_eq!(rt.acquire_scene().expect("scene").view().overlay_count, 2);

    rt.pair_disconnect().expect("disconnect");
}

#[test]
fn pair_session_skips_dispatch_outcome_for_ordinary_unconsumed_keydown() {
    let (app, _) = OverlayPairApp::new(
        OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE,
        OverlayLayer::Popover,
    );
    let token = "cli-pair-ordinary-key-no-outcome".to_owned();
    let mut session =
        PairSession::start(app, "127.0.0.1", 0, 0, token.clone(), 400.0, 300.0).expect("start");
    let ws_addr = session.ws_addr();

    let uri = parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).expect("uri");
    let peer = NvWireClient::connect_uri_sync(
        &uri,
        &NvWireClientConfig::new(token, "ordinary-key-peer"),
    )
    .expect("connect peer");
    let init = peer
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("initial keyframe");
    assert_eq!(init.kind, NvWireKind::SceneKeyframe);

    // Send ordinary unconsumed KeyDown ("a", no CLOSE_REQUEST) -> server must NOT emit DispatchOutcome.
    peer.send_events(key_batch("a", 31).to_wire_bytes())
        .expect("send key a");
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        let _ = session.poll_once(None);
        if let Some(frame) = peer.try_recv_frame() {
            assert_ne!(
                frame.kind,
                NvWireKind::DispatchOutcome,
                "ordinary unconsumed key without CLOSE_REQUEST must not emit DispatchOutcome"
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    // Contrast: Escape (sets CLOSE_REQUEST) MUST emit DispatchOutcome.
    peer.send_events(key_batch(CLOSE_KEY_ESCAPE, 32).to_wire_bytes())
        .expect("send Escape");
    let mut saw_outcome = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !saw_outcome {
        let _ = session.poll_once(None);
        if let Some(frame) = peer.try_recv_frame()
            && frame.kind == NvWireKind::DispatchOutcome
        {
            saw_outcome = true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_outcome, "Escape with CLOSE_REQUEST must emit DispatchOutcome");
    peer.close();
}
