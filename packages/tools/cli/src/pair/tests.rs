use crossbeam_channel::{bounded, unbounded};
use nativeview_abi::{EventBatchBuf, EventSet, InteractionEvent, TimestampUs, ValidatedEvents};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, Interaction, Layout, TextContent,
};
use nativeview_engine::{StoreBackend, StoreWireReplica, Viewport};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_wire::{
    format_cert_hash_hex, parse_wire_uri, NvWireClient, NvWireClientConfig, NvWireTransportKind,
};

use super::*;

struct CounterMockApp {
    count: i32,
    store: NodeStore,
    changes: ChangeSet,
    encoder: WireEncoder,
    initialized: bool,
}

impl CounterMockApp {
    fn new() -> Self {
        register_core_tables();
        Self {
            count: 0,
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            encoder: WireEncoder::default(),
            initialized: false,
        }
    }
}

impl PairedApp for CounterMockApp {
    fn render(&mut self, frame_id: FrameId) -> Cow<'_, [u8]> {
        let label_id = NodeId::new(2, 0);
        let btn_id = NodeId::new(3, 0);
        {
            let mut tx = self.store.tx();
            if !self.initialized {
                let _ = tx.create_at(NodeId::ROOT);
                tx.edit::<Layout>(NodeId::ROOT)
                    .width(Length::percent(100.0))
                    .height(Length::percent(100.0))
                    .padding_top(Length::points(20.0));
                let _ = tx.create_at(label_id);
                tx.edit::<Layout>(label_id)
                    .width(Length::points(200.0))
                    .height(Length::points(32.0));
                let _ = tx.create_at(btn_id);
                tx.edit::<Layout>(btn_id)
                    .width(Length::points(140.0))
                    .height(Length::points(44.0));
                tx.edit::<Interaction>(btn_id)
                    .listeners(EventSet::one(InteractionEvent::Press));
                tx.set_children(NodeId::ROOT, &[label_id, btn_id]);
                self.initialized = true;
            }
            tx.set_str(label_id, TextContent::TEXT, &format!("Counter: {}", self.count));
            tx.commit_into(&mut self.changes);
        }
        let mut buf = Vec::new();
        if frame_id == FrameId(1) {
            self.encoder.encode_full(&self.store, &mut buf);
        } else {
            self.encoder.encode(&self.store, &self.changes, &mut buf);
        }
        Cow::Owned(buf)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> DispatchResult {
        let mut dirty = false;
        for ev in events.iter() {
            if ev.interaction() == Some(InteractionEvent::Press) {
                self.count += 1;
                dirty = true;
            }
        }
        DispatchResult::new(dirty, false)
    }
}

#[test]
fn pair_token_generation_and_uri_formatting() {
    let (t1, t2) = (generate_pairing_token(), generate_pairing_token());
    assert!(t1.starts_with("nv_") && t1 != t2);
    assert_eq!(
        resolve_or_generate_token(Some("  custom-tok  ".into())),
        "custom-tok"
    );
    assert!(resolve_or_generate_token(Some("   ".into())).starts_with("nv_"));
    assert!(resolve_or_generate_token(None).starts_with("nv_"));

    let fake_hash = [0xABu8; 32];
    let fake_hex = format_cert_hash_hex(&fake_hash);
    let uri = format_pairing_uri("0.0.0.0", 8091, 8092, "tok123", Some(&fake_hash), 393.0, 852.0);
    assert_eq!(
        uri,
        format!("nv://pair?host=127.0.0.1&quic=8091&wss=8092&token=tok123&w=393&h=852&cert_hash={fake_hex}")
    );
    assert_eq!(
        format_browser_pair_query("0.0.0.0", 8092, "tok123", Some(&fake_hex)),
        format!("?pair=ws://127.0.0.1:8092&token=tok123&cert_hash={fake_hex}")
    );
    assert_eq!(format_bind_addr("127.0.0.1", 0), "127.0.0.1:0");
    assert_eq!(format_bind_addr("::1", 0), "[::1]:0");

    let quic_addr: SocketAddr = "127.0.0.1:41001".parse().unwrap();
    let wss_addr: SocketAddr = "127.0.0.1:41002".parse().unwrap();
    let ready = format_pair_ready_line("0.0.0.0", quic_addr, wss_addr, "tok123", &fake_hex);
    assert_eq!(
        ready,
        format!("NV_PAIR_READY ws=ws://127.0.0.1:41002 token=tok123 udp=127.0.0.1:41001 tcp=127.0.0.1:41002 cert_hash={fake_hex}")
    );
    let banner = format_pair_banner(
        Path::new("target/debug/libnativeview_example_kitchen_sink.dylib"),
        "0.0.0.0",
        quic_addr,
        wss_addr,
        "tok123",
        &fake_hash,
        &fake_hex,
        393.0,
        852.0,
    );
    assert!(banner.contains("nv://pair?host=127.0.0.1&quic=41001&wss=41002&token=tok123"));
    assert!(banner.contains(&fake_hex));
    let v6_banner = format_pair_banner(
        Path::new("target/debug/libnativeview_example_kitchen_sink.dylib"),
        "::1",
        "[::1]:41001".parse().unwrap(),
        "[::1]:41002".parse().unwrap(),
        "tok123",
        &fake_hash,
        &fake_hex,
        393.0,
        852.0,
    );
    assert!(v6_banner.contains("https://[::1]:41001/nativeview-wire"));
    assert!(v6_banner.contains("wss://[::1]:41002/nativeview-wire"));
}

#[test]
fn pair_session_dispatches_remote_events_over_quic_webtransport_and_wss() {
    let (ctrl_tx, ctrl_rx) = unbounded();
    let (ready_tx, ready_rx) = bounded(1);
    let server_thread = std::thread::spawn(move || {
        let surface = CounterMockApp::new();
        let mut session = PairSession::start(
            surface,
            "127.0.0.1",
            0,
            0,
            "cli-pair-e2e-token".into(),
            393.0,
            852.0,
        )
        .expect("start PairSession");
        ready_tx
            .send((
                session.udp_addr(),
                session.ws_addr(),
                session.cert_sha256(),
                session.token().to_owned(),
            ))
            .unwrap();
        session.run_until(120, &AtomicBool::new(false), Some(&ctrl_rx));
    });

    let (quic_addr, wss_addr, cert_hash, token) = ready_rx.recv().unwrap();
    let cfg = NvWireClientConfig::new(token.clone(), "cli-test").with_cert_sha256(cert_hash);

    let quic_uri = parse_wire_uri(&format!("quic://{quic_addr}")).unwrap();
    let wt_uri = parse_wire_uri(&format!("https://{quic_addr}/nativeview-wire")).unwrap();
    let wss_uri = parse_wire_uri(&format!("wss://{wss_addr}/nativeview-wire")).unwrap();

    let quic = NvWireClient::connect_uri_sync(&quic_uri, &cfg).expect("QUIC connect");
    let wt = NvWireClient::connect_uri_sync(&wt_uri, &cfg).expect("WebTransport connect");
    let wss = NvWireClient::connect_uri_sync(&wss_uri, &cfg).expect("WSS connect");
    assert_eq!(quic.transport_kind(), NvWireTransportKind::Quic);
    assert_eq!(wt.transport_kind(), NvWireTransportKind::WebTransport);
    assert_eq!(wss.transport_kind(), NvWireTransportKind::Wss);

    let timeout = Duration::from_secs(2);
    let f0 = quic.recv_frame_timeout(timeout).unwrap().payload;
    assert_eq!(f0, wt.recv_frame_timeout(timeout).unwrap().payload);
    assert_eq!(f0, wss.recv_frame_timeout(timeout).unwrap().payload);

    register_core_tables();
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 393.0,
            height: 852.0,
            scale_factor: 1.0,
        },
    );
    let mut replica = StoreWireReplica::new(headless, core_realization_order());
    replica.submit_nv02_frame(&f0).unwrap();
    assert!(replica
        .backend()
        .render_ascii_tree(replica.store())
        .contains("Counter: 0"));
    let btn_node = replica
        .backend()
        .hit_test(replica.store(), 60.0, 75.0)
        .expect("pressable button");

    let make_tap = |ts: u64| {
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, btn_node, TimestampUs(ts), 60.0, 75.0);
        batch.to_wire_bytes()
    };

    // 1. QUIC tap -> Counter: 1 across QUIC, WebTransport, and WSS.
    quic.send_events(make_tap(1000)).unwrap();
    let f1 = quic.recv_frame_timeout(timeout).unwrap().payload;
    assert_eq!(f1, wt.recv_frame_timeout(timeout).unwrap().payload);
    assert_eq!(f1, wss.recv_frame_timeout(timeout).unwrap().payload);
    replica.submit_nv02_frame(&f1).unwrap();
    assert!(replica
        .backend()
        .render_ascii_tree(replica.store())
        .contains("Counter: 1"));

    // 2. WebTransport tap -> Counter: 2 across all 3 transports.
    wt.send_events(make_tap(2000)).unwrap();
    let f2 = wt.recv_frame_timeout(timeout).unwrap().payload;
    assert_eq!(f2, quic.recv_frame_timeout(timeout).unwrap().payload);
    assert_eq!(f2, wss.recv_frame_timeout(timeout).unwrap().payload);
    replica.submit_nv02_frame(&f2).unwrap();
    assert!(replica
        .backend()
        .render_ascii_tree(replica.store())
        .contains("Counter: 2"));

    // 3. WSS tap -> Counter: 3 across all 3 transports.
    wss.send_events(make_tap(3000)).unwrap();
    let f3 = wss.recv_frame_timeout(timeout).unwrap().payload;
    assert_eq!(f3, quic.recv_frame_timeout(timeout).unwrap().payload);
    assert_eq!(f3, wt.recv_frame_timeout(timeout).unwrap().payload);
    replica.submit_nv02_frame(&f3).unwrap();
    assert!(replica
        .backend()
        .render_ascii_tree(replica.store())
        .contains("Counter: 3"));

    ctrl_tx.send(PairControlMsg::Shutdown).unwrap();
    quic.close();
    wt.close();
    wss.close();
    server_thread
        .join()
        .expect("pair server thread exited cleanly");
}

#[test]
fn pair_session_pushes_live_sync_telemetry_props_on_peer_connect_and_traffic() {
    #[derive(Debug, Clone, PartialEq)]
    struct RecordedTelemetry {
        transport: String,
        peers: i64,
    }

    struct TelemetryMockApp {
        updates: Vec<RecordedTelemetry>,
    }

    impl PairedApp for TelemetryMockApp {
        fn render(&mut self, _frame_id: nativeview_abi::FrameId) -> Cow<'_, [u8]> {
            register_core_tables();
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            {
                let mut tx = store.tx();
                let _ = tx.create_at(NodeId::ROOT);
                let _ = tx.create_at(NodeId::new(2, 0));
                tx.set_str(
                    NodeId::new(2, 0),
                    TextContent::TEXT,
                    &format!(
                        "peers={}",
                        self.updates.last().map(|u| u.peers).unwrap_or(-1)
                    ),
                );
                tx.set_children(NodeId::ROOT, &[NodeId::new(2, 0)]);
                tx.commit_into(&mut changes);
            }
            let mut out = Vec::new();
            WireEncoder::default().encode(&store, &changes, &mut out);
            Cow::Owned(out)
        }

        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> DispatchResult {
            DispatchResult::empty()
        }

        fn set_props(&mut self, entries: &[NvMapEntry]) -> bool {
            let mut transport = String::new();
            let mut peers = -1i64;
            for entry in entries {
                // SAFETY: `entries` and their string/value buffers stay live for this synchronous callback.
                let (key, val) = unsafe { (entry.key.as_str().expect("valid utf8 prop key"), entry.value.as_ref()) };
                match key {
                    "syncTransport" => {
                        if let Some(s) = val.as_str() {
                            transport = s.to_owned();
                        }
                    }
                    "syncPeers" => {
                        if let Some(n) = val.as_i64() {
                            peers = n;
                        }
                    }
                    _ => {}
                }
            }
            let rec = RecordedTelemetry { transport, peers };
            if self.updates.last() == Some(&rec) {
                return false;
            }
            self.updates.push(rec);
            true
        }
    }

    let app = TelemetryMockApp {
        updates: Vec::new(),
    };
    let mut session = PairSession::start(
        app,
        "127.0.0.1",
        0,
        0,
        "telemetry-test-token".into(),
        640.0,
        480.0,
    )
    .expect("start telemetry PairSession");

    assert_eq!(session.app.updates.first().unwrap().transport, "offline");
    assert_eq!(session.app.updates.first().unwrap().peers, 0);

    let cfg = NvWireClientConfig::new("telemetry-test-token", "tel-quic")
        .with_cert_sha256(session.cert_sha256());
    let uri = parse_wire_uri(&format!("quic://{}", session.udp_addr())).unwrap();
    let client = NvWireClient::connect_uri_sync(&uri, &cfg).expect("connect QUIC peer");

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        session.poll_once(None);
        if session
            .app
            .updates
            .iter()
            .any(|u| u.transport == "lan-quic" && u.peers == 1)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(session
        .app
        .updates
        .iter()
        .any(|u| u.transport == "lan-quic" && u.peers == 1));
    client.close();
}

#[test]
fn pair_session_answers_keyframe_request_after_deltas_with_fresh_full_snapshot_for_requesting_peer_only() {
    let (ctrl_tx, ctrl_rx) = unbounded();
    let (ready_tx, ready_rx) = bounded(1);
    let server_thread = std::thread::spawn(move || {
        let surface = CounterMockApp::new();
        let mut session = PairSession::start(
            surface,
            "127.0.0.1",
            0,
            0,
            "cli-late-join-kf-token".into(),
            393.0,
            852.0,
        )
        .expect("start PairSession");
        ready_tx
            .send((session.ws_addr(), session.token().to_owned()))
            .unwrap();
        session.run_until(120, &AtomicBool::new(false), Some(&ctrl_rx));
    });

    let (ws_addr, token) = ready_rx.recv().unwrap();
    let uri = parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).unwrap();
    let cfg_a = NvWireClientConfig::new(token.clone(), "peer-a");
    let peer_a = NvWireClient::connect_uri_sync(&uri, &cfg_a).expect("connect peer A");

    let timeout = Duration::from_secs(2);
    let f0 = peer_a.recv_frame_timeout(timeout).expect("peer A initial frame");
    assert_eq!(f0.kind, nativeview_wire::NvWireKind::SceneKeyframe);

    register_core_tables();
    let make_replica = || {
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 393.0,
                height: 852.0,
                scale_factor: 1.0,
            },
        );
        StoreWireReplica::new(headless, core_realization_order())
    };

    let mut rep_a = make_replica();
    rep_a.submit_nv02_keyframe(&f0.payload).unwrap();
    assert!(rep_a
        .backend()
        .render_ascii_tree(rep_a.store())
        .contains("Counter: 0"));
    let btn_node = rep_a
        .backend()
        .hit_test(rep_a.store(), 60.0, 75.0)
        .expect("pressable button");

    let tap = |ts: u64| {
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, btn_node, TimestampUs(ts), 60.0, 75.0);
        batch.to_wire_bytes()
    };

    // Advance scene via incremental CommandDelta -> invalidates server's stale Frame-1 keyframe!
    peer_a.send_events(tap(1000)).unwrap();
    let f1 = peer_a.recv_frame_timeout(timeout).expect("peer A delta 1");
    assert_eq!(f1.kind, nativeview_wire::NvWireKind::CommandDelta);
    rep_a.submit_nv02_frame(&f1.payload).unwrap();
    assert!(rep_a
        .backend()
        .render_ascii_tree(rep_a.store())
        .contains("Counter: 1"));

    // Late-joining Peer B connects AFTER the delta: server emits synthetic KeyframeRequest and
    // PairSession answers ONLY Peer B with a fresh full snapshot containing Counter: 1!
    let cfg_b = NvWireClientConfig::new(token, "peer-b");
    let peer_b = NvWireClient::connect_uri_sync(&uri, &cfg_b).expect("connect peer B");
    let kf_b = peer_b
        .recv_frame_timeout(timeout)
        .expect("peer B receives fresh full SceneKeyframe");
    assert_eq!(kf_b.kind, nativeview_wire::NvWireKind::SceneKeyframe);

    let mut rep_b = make_replica();
    rep_b.submit_nv02_keyframe(&kf_b.payload).unwrap();
    let tree_b = rep_b.backend().render_ascii_tree(rep_b.store());
    assert!(
        tree_b.contains("Counter: 1") && !tree_b.contains("Counter: 0"),
        "late-joining peer B must receive fresh Counter: 1 snapshot, not stale Frame-1 rollback: {tree_b}"
    );

    // Healthy Peer A MUST NOT receive any unsolicited SceneKeyframe reset!
    assert!(
        peer_a.recv_frame_timeout(Duration::from_millis(150)).is_none(),
        "peer B's targeted keyframe must not disrupt healthy peer A"
    );

    // Next tap advances BOTH Peer A and Peer B cleanly to Counter: 2.
    peer_b.send_events(tap(2000)).unwrap();
    let d_a = peer_a.recv_frame_timeout(timeout).expect("peer A delta 2");
    let d_b = peer_b.recv_frame_timeout(timeout).expect("peer B delta 2");
    assert_eq!(d_a.kind, nativeview_wire::NvWireKind::CommandDelta);
    assert_eq!(d_b.kind, nativeview_wire::NvWireKind::CommandDelta);
    rep_a.submit_nv02_frame(&d_a.payload).unwrap();
    rep_b.submit_nv02_frame(&d_b.payload).unwrap();
    assert!(rep_a
        .backend()
        .render_ascii_tree(rep_a.store())
        .contains("Counter: 2"));
    assert!(rep_b
        .backend()
        .render_ascii_tree(rep_b.store())
        .contains("Counter: 2"));

    ctrl_tx.send(PairControlMsg::Shutdown).unwrap();
    peer_a.close();
    peer_b.close();
    server_thread.join().expect("pair server thread exited cleanly");
}

#[test]
fn pair_session_late_join_preserves_wire_slot_labels_and_empty_sparse_tables() {
    use nativeview_abi::Key64;

    /// Builds raw `NV02` frames with TWO dynamic sparse tables at mismatched wire slots `77`
    /// (`"cli.test.badge"`) and `78` (`"cli.test.ephemeral"`):
    /// - Frame 1: DeclareTables(77, 78) + CreateNodes(1, 2) + Patch(77: 10) + Patch(78: 50) + SetChildren(1 -> [2])
    /// - Frame 2: Patch(77: 42) + Detach(78, node 2) — leaves table 78 with ZERO attached rows!
    /// - Frame 3: Patch(77: 99) + Patch(78: 777) — incremental delta referencing wire slots 77 & 78 WITHOUT re-declaring!
    struct DynamicWireSlotApp {
        step: u32,
    }

    impl DynamicWireSlotApp {
        fn encode_frame(frame_num: u32, ops_builder: impl FnOnce(&mut Vec<u8>, &mut u32)) -> Vec<u8> {
            let mut out = vec![0u8; 24];
            let mut ops = 0u32;
            ops_builder(&mut out, &mut ops);
            let total_words = (out.len() / 4) as u32;
            out[0..4].copy_from_slice(&0x3230_564Eu32.to_le_bytes());
            out[4..8].copy_from_slice(&u32::from(nativeview_store::wire::VERSION).to_le_bytes());
            out[8..12].copy_from_slice(&frame_num.to_le_bytes());
            out[12..16].copy_from_slice(&0u32.to_le_bytes());
            out[16..20].copy_from_slice(&ops.to_le_bytes());
            out[20..24].copy_from_slice(&total_words.to_le_bytes());
            out
        }

        fn push_op(out: &mut Vec<u8>, ops: &mut u32, op: u8, table: u8, count: u16, body: impl FnOnce(&mut Vec<u8>)) {
            let start = out.len();
            let head = (op as u32) | ((table as u32) << 8) | ((count as u32) << 16);
            out.extend_from_slice(&head.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            body(out);
            let words = ((out.len() - start) / 4 - 2) as u32;
            out[start + 4..start + 8].copy_from_slice(&words.to_le_bytes());
            *ops += 1;
        }

        fn push_decl(out: &mut Vec<u8>, wire_slot: u8, name: &str) {
            let key = Key64::of(name);
            let schema = Key64::of(&format!("{name}.v1"));
            out.extend_from_slice(&key.lo().to_le_bytes());
            out.extend_from_slice(&key.hi().to_le_bytes());
            out.extend_from_slice(&(schema.0 as u32).to_le_bytes());
            out.extend_from_slice(&((schema.0 >> 32) as u32).to_le_bytes());
            // storage = Sparse(1), flags = PUBLISH_TO_SCENE(2), words = 1.
            let packed = (wire_slot as u32) | (1u32 << 8) | (2u32 << 16) | (1u32 << 24);
            out.extend_from_slice(&packed.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // str_words
            out.extend_from_slice(&0u32.to_le_bytes()); // resource_words
            out.extend_from_slice(&0u32.to_le_bytes()); // realization_priority
            out.extend_from_slice(&0u32.to_le_bytes()); // default[0]
            out.extend_from_slice(&[1u8, 0, 0, 0]); // word_effects[0] padded to 4B
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
        }
    }

    impl PairedApp for DynamicWireSlotApp {
        fn render(&mut self, _frame_id: FrameId) -> Cow<'_, [u8]> {
            match self.step {
                0 => {
                    self.step = 1;
                    Cow::Owned(Self::encode_frame(1, |out, ops| {
                        Self::push_op(out, ops, 1, 0, 2, |b| {
                            Self::push_decl(b, 77, "cli.test.badge");
                            Self::push_decl(b, 78, "cli.test.ephemeral");
                        });
                        Self::push_op(out, ops, 3, 0, 2, |b| {
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&2u32.to_le_bytes());
                        });
                        Self::push_op(out, ops, 6, 77, 1, |b| {
                            b.extend_from_slice(&2u32.to_le_bytes());
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&10u32.to_le_bytes());
                        });
                        Self::push_op(out, ops, 6, 78, 1, |b| {
                            b.extend_from_slice(&2u32.to_le_bytes());
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&50u32.to_le_bytes());
                        });
                        Self::push_op(out, ops, 9, 0, 1, |b| {
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&2u32.to_le_bytes());
                        });
                    }))
                }
                1 => Cow::Borrowed(&[]),
                2 => {
                    // Delta Frame 2: updates badge(77)=42 and DETACHES ephemeral(78) from node 2!
                    Cow::Owned(Self::encode_frame(2, |out, ops| {
                        Self::push_op(out, ops, 6, 77, 1, |b| {
                            b.extend_from_slice(&2u32.to_le_bytes());
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&42u32.to_le_bytes());
                        });
                        Self::push_op(out, ops, 7, 78, 1, |b| {
                            b.extend_from_slice(&2u32.to_le_bytes());
                        });
                    }))
                }
                _ => {
                    // Delta Frame 3: updates badge(77)=99 and RE-ATTACHES ephemeral(78)=777 WITHOUT DeclareTables!
                    Cow::Owned(Self::encode_frame(3, |out, ops| {
                        Self::push_op(out, ops, 6, 77, 1, |b| {
                            b.extend_from_slice(&2u32.to_le_bytes());
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&99u32.to_le_bytes());
                        });
                        Self::push_op(out, ops, 6, 78, 1, |b| {
                            b.extend_from_slice(&2u32.to_le_bytes());
                            b.extend_from_slice(&1u32.to_le_bytes());
                            b.extend_from_slice(&777u32.to_le_bytes());
                        });
                    }))
                }
            }
        }

        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> DispatchResult {
            let pressed = events.iter().any(|e| e.interaction() == Some(InteractionEvent::Press));
            self.step += u32::from(pressed);
            DispatchResult::new(pressed, false)
        }
    }

    let (ctrl_tx, ctrl_rx) = unbounded();
    let (ready_tx, ready_rx) = bounded(1);
    let server_thread = std::thread::spawn(move || {
        let mut session = PairSession::start(
            DynamicWireSlotApp { step: 0 },
            "127.0.0.1",
            0,
            0,
            "cli-dyn-labels-token".into(),
            320.0,
            240.0,
        )
        .expect("start PairSession");
        ready_tx
            .send((session.ws_addr(), session.token().to_owned()))
            .unwrap();
        session.run_until(120, &AtomicBool::new(false), Some(&ctrl_rx));
    });

    let (ws_addr, token) = ready_rx.recv().unwrap();
    let uri = parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).unwrap();
    let peer_a = NvWireClient::connect_uri_sync(
        &uri,
        &NvWireClientConfig::new(token.clone(), "dyn-peer-a"),
    )
    .expect("connect peer A");
    let timeout = Duration::from_secs(2);
    let _f1_a = peer_a.recv_frame_timeout(timeout).expect("peer A frame 1");

    let tap = |ts: u64| {
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, NodeId::new(2, 0), TimestampUs(ts), 10.0, 10.0);
        batch.to_wire_bytes()
    };

    // Trigger Frame 2 delta: badge=42, ephemeral DETACHED (0 live rows in mirror_store!).
    peer_a.send_events(tap(1000)).unwrap();
    let f2_a = peer_a.recv_frame_timeout(timeout).expect("peer A frame 2");
    assert_eq!(f2_a.kind, nativeview_wire::NvWireKind::CommandDelta);

    // Late-join Peer B -> receives targeted SceneKeyframe synthesized with `encode_full_with_labels`.
    let peer_b = NvWireClient::connect_uri_sync(
        &uri,
        &NvWireClientConfig::new(token, "dyn-peer-b"),
    )
    .expect("connect peer B");
    let kf_b = peer_b
        .recv_frame_timeout(timeout)
        .expect("peer B targeted keyframe");
    assert_eq!(kf_b.kind, nativeview_wire::NvWireKind::SceneKeyframe);

    let mut store_b = NodeStore::replica();
    let mut dec_b = WireDecoder::default();
    let mut ch_b = ChangeSet::default();
    {
        let mut tx = store_b.tx();
        dec_b
            .apply(&mut tx, &kf_b.payload)
            .expect("peer B must decode label-preserving keyframe");
        tx.commit_into(&mut ch_b);
    }

    let find_val = |store: &NodeStore, dec: &WireDecoder, wire_slot: u8| -> Option<u32> {
        let (_, slot) = dec.declared_wire_tables().find(|&(w, _)| w == wire_slot)?;
        store.words(NodeId::new(2, 0), slot).and_then(|w| w.first().copied())
    };
    assert_eq!(find_val(&store_b, &dec_b, 77), Some(42));
    assert_eq!(find_val(&store_b, &dec_b, 78), None);
    // Empty sparse wire slot 78 MUST still be declared in Peer B's decoder after the targeted keyframe!
    assert!(
        dec_b.declared_wire_tables().any(|(w, _)| w == 78),
        "empty sparse table on wire slot 78 must be declared in targeted keyframe"
    );

    // Trigger Frame 3 incremental delta (references wire slots 77 & 78 without re-declaring!).
    peer_b.send_events(tap(2000)).unwrap();
    let f3_b = peer_b
        .recv_frame_timeout(timeout)
        .expect("peer B frame 3 delta");
    assert_eq!(f3_b.kind, nativeview_wire::NvWireKind::CommandDelta);
    {
        let mut tx = store_b.tx();
        dec_b
            .apply(&mut tx, &f3_b.payload)
            .expect("peer B MUST apply follow-up delta for wire slots 77 & 78 without UndeclaredTable");
        tx.commit_into(&mut ch_b);
    }
    assert_eq!(find_val(&store_b, &dec_b, 77), Some(99));
    assert_eq!(find_val(&store_b, &dec_b, 78), Some(777));

    ctrl_tx.send(PairControlMsg::Shutdown).unwrap();
    peer_a.close();
    peer_b.close();
    server_thread.join().expect("pair server thread exited cleanly");
}
