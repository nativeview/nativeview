//! End-to-end tests for `PairClientMachine` and `PairedWebSession` over real `nativeview-wire`
//! `NvWireServer` (WebSocket fallback + `NvWireFrame` v2 `CommandDelta` + `EventBatch`).

use std::time::Duration;

use nativeview_abi::{
    EventBatchBuf, FrameId, InteractionEvent, LayoutEvent, NodeId, TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_wire::{
    decode_frame_ack_payload, NvWireFrame, NvWireKind, NvWireRejectReason, NvWireServer,
    NvWireServerConfig, FRAME_ACK_STATUS_APPLIED, NV_WIRE_MAGIC,
};
use tungstenite::Message;

use nativeview_abi::SurfaceId;
use nativeview_tables::TestIdExt;

use crate::{PairClientMachine, PairClientState, PairedWebSession};

#[test]
fn web_pair_client_full_wire_v2_ws_handshake_delta_dom_render_and_event_batch() {
    let token = "nv_web_pair_e2e_token";
    let server = NvWireServer::bind_sync(NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token,
    ))
    .expect("bind NvWireServer");

    let mut kitchen_sink = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    let frame1 = kitchen_sink.render_nv02_slice(FrameId(1)).to_vec();
    server
        .broadcast_scene_keyframe(1, &frame1)
        .expect("seed initial keyframe");

    let viewport = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    let mut web_session = PairedWebSession::new_with_registrar(
        SurfaceId::ROOT,
        WebBackend::new(),
        viewport,
        token,
        crate::register_dev_web_systems,
        nativeview_web_html::register_web_html_tables,
    );

    let ws_url = format!("ws://127.0.0.1:{}/nativeview-wire", server.wss_addr().port());
    let (mut ws, _) = tungstenite::connect(&ws_url).expect("connect WS");

    let hello = web_session.build_hello();
    assert_eq!(&hello[0..2], &NV_WIRE_MAGIC);
    ws.send(Message::Binary(hello.into())).unwrap();

    while web_session.frames_received() == 0 {
        let Message::Binary(msg) = ws.read().expect("read ws binary") else {
            continue;
        };
        let reply = web_session
            .on_pair_binary_message(&msg)
            .expect("valid NvWireFrame server message");
        if !reply.is_empty() {
            ws.send(Message::Binary(reply.into())).unwrap();
        }
        while let Some(extra) = web_session.take_outbound_message() {
            ws.send(Message::Binary(extra.into())).unwrap();
        }
    }

    assert!(web_session.is_connected());
    assert_ne!(web_session.session_id(), 0);
    assert_eq!(web_session.frames_received(), 1);
    assert!(web_session.render_html().contains("Count: 0"));

    // On the handshake the server first receives this browser host's environment: the DOM
    // toolkit and the tables its `WebBackend` realizes, exactly what a local app would get.
    let env_msg = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server received the host environment");
    assert_eq!(env_msg.frame.kind, NvWireKind::HostEvents);
    let batch = nativeview_abi::NvHostEventBatchRef::parse(&env_msg.frame.payload).unwrap();
    let recs: Vec<_> = batch.iter().collect();
    let expected_env_bytes = web_session.backend().host_environment_batch();
    let expected_env = nativeview_abi::NvHostEventBatchRef::parse(&expected_env_bytes)
        .unwrap()
        .iter()
        .next()
        .unwrap();
    assert_eq!(recs[0].service_id.raw(), nativeview_abi::SERVICE_WINDOW);
    assert_eq!(
        recs[0].method_or_event_or_channel,
        nativeview_abi::NV_EVENT_WINDOW_HOST_ENVIRONMENT
    );
    assert_eq!(
        recs[0].payload, expected_env.payload,
        "the paired app gets the web host's own environment report first"
    );
    assert!(
        recs.iter().any(|r| {
            r.method_or_event_or_channel == nativeview_abi::NV_EVENT_WINDOW_SAFE_AREA_INSETS
                && r.payload == nativeview_abi::SafeAreaInsets::ZERO.to_le_bytes()
        }),
        "handshake HostEvents includes baseline zero safe-area insets"
    );
    let (cutout_zero, cutout_len) = nativeview_abi::DisplayCutout::NONE.to_le_bytes();
    assert!(
        recs.iter().any(|r| {
            r.method_or_event_or_channel == nativeview_abi::NV_EVENT_WINDOW_DISPLAY_CUTOUT
                && r.payload == &cutout_zero[..cutout_len]
        }),
        "handshake HostEvents includes baseline NONE display cutout"
    );
    assert!(
        recs.iter().any(|r| {
            r.method_or_event_or_channel == nativeview_abi::NV_EVENT_WINDOW_DISPLAY_CORNERS
                && r.payload == nativeview_abi::DisplayCornerRadii::ZERO.to_le_bytes()
        }),
        "handshake HostEvents includes baseline zero display corners"
    );
    assert!(
        recs.iter().any(|r| {
            r.method_or_event_or_channel == nativeview_abi::NV_EVENT_WINDOW_KEYBOARD_INSETS
                && r.payload == nativeview_abi::keyboard::KeyboardInsets::HIDDEN.to_le_bytes()
        }),
        "handshake HostEvents includes baseline hidden keyboard insets"
    );
    let zero_u32 = 0u32.to_le_bytes();
    for (event_id, label) in [
        (nativeview_abi::NV_EVENT_WINDOW_REDUCED_MOTION, "reduced motion"),
        (nativeview_abi::NV_EVENT_WINDOW_HIGH_CONTRAST, "high contrast"),
        (nativeview_abi::NV_EVENT_WINDOW_PRINTING, "printing"),
    ] {
        assert!(
            recs.iter().any(|r| r.method_or_event_or_channel == event_id && r.payload == zero_u32),
            "handshake HostEvents includes baseline false {label}"
        );
    }
    let env = nativeview_abi::HostEnvironmentRef::parse(recs[0].payload).unwrap();
    assert_eq!(env.host_toolkit, nativeview_abi::NV_HOST_TOOLKIT_WEB_DOM);
    assert!(env.table_keys().len() > 0, "the dev web systems realize tables");

    // Server receives initial Layout EventBatch and FrameAck(1) after keyframe commit.
    let layout_msg = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server received initial Layout EventBatch");
    assert_eq!(layout_msg.frame.kind, NvWireKind::EventBatch);
    let layout_evs =
        EventBatchBuf::decode_wire(&layout_msg.frame.payload).expect("valid Layout EventBatch");
    assert_eq!(
        layout_evs.as_validated().get(0).unwrap().layout_event(),
        Some(LayoutEvent::Layout)
    );
    let ack1_msg = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server received FrameAck(1)");
    assert_eq!(ack1_msg.frame.kind, NvWireKind::FrameAck);
    assert_eq!(
        decode_frame_ack_payload(&ack1_msg.frame.payload),
        Ok((1, FRAME_ACK_STATUS_APPLIED))
    );

    // Local DOM click -> EventBatch -> server mutates KitchenSinkApp -> CommandDelta -> Count: 1.
    let btn_id = web_session.store().get_by_test_id("ks-counter-inc")
        .unwrap_or_else(|e| panic!("{e}"));
    web_session.backend_mut().with_pending_events(|evs| {
        evs.push_press(SurfaceId::ROOT, btn_id, TimestampUs(12_345), 24.0, 18.0);
    });
    let click_frame = web_session
        .drain_dom_events_as_wire_frame()
        .expect("encode click EventBatch")
        .expect("non-empty click frame");
    assert_eq!(&click_frame[0..2], &NV_WIRE_MAGIC);
    assert_eq!(click_frame[4], NvWireKind::EventBatch as u8);
    ws.send(Message::Binary(click_frame.into())).unwrap();

    let click_in = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server received click EventBatch");
    let click_evs =
        EventBatchBuf::decode_wire(&click_in.frame.payload).expect("valid click EventBatch");
    assert!(kitchen_sink.dispatch_events(click_evs.as_validated()));
    let frame2 = kitchen_sink.render_nv02_slice(FrameId(2)).to_vec();
    assert_eq!(server.broadcast_command_delta(2, &frame2).unwrap(), 1);

    while web_session.frames_received() < 2 {
        let Message::Binary(msg) = ws.read().expect("read frame2") else {
            continue;
        };
        let reply = web_session
            .on_pair_binary_message(&msg)
            .expect("valid delta message");
        if !reply.is_empty() {
            ws.send(Message::Binary(reply.into())).unwrap();
        }
    }
    assert!(web_session.render_html().contains("Count: 1"));

    let ack2_msg = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server received FrameAck(2)");
    assert_eq!(ack2_msg.frame.kind, NvWireKind::FrameAck);
    assert_eq!(
        decode_frame_ack_payload(&ack2_msg.frame.payload),
        Ok((2, FRAME_ACK_STATUS_APPLIED))
    );

    // Synthetic keydown -> EventBatch -> decoded by server.
    let kd_frame = web_session
        .encode_keydown("k", true, false)
        .expect("encode keydown")
        .expect("non-empty keydown packet");
    ws.send(Message::Binary(kd_frame.into())).unwrap();
    let kd_in = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server received keydown");
    let kd_evs = EventBatchBuf::decode_wire(&kd_in.frame.payload).expect("decode keydown EventBatch");
    let kd0 = kd_evs.as_validated().get(0).unwrap();
    assert_eq!(kd0.interaction(), Some(InteractionEvent::KeyDown));
    assert_eq!(kd0.key(), "k");
    assert!(kd0.meta());

    if let Some(bye) = web_session.build_bye() {
        let _ = ws.send(Message::Binary(bye.into()));
    }
    assert!(!web_session.is_connected());
    server.shutdown();
}

#[test]
fn pair_client_machine_rejects_bad_frames_and_unauthorized_reject() {
    let mut client = PairClientMachine::new("secret-token");
    assert!(!client.is_connected());
    let mut focus_ev = EventBatchBuf::new();
    focus_ev.push_focus(SurfaceId::ROOT, NodeId::ROOT, TimestampUs::ZERO);
    assert!(client.encode_input_events(&focus_ev).is_err());

    // Truncated / bad magic / bad version frames are rejected.
    assert!(client.on_binary_message(b"NW").is_err());
    assert!(client.on_binary_message(&[0u8; 16]).is_err());

    let _ = client.build_hello();
    let reject = NvWireFrame::new(
        NvWireKind::Reject,
        1,
        NvWireRejectReason::Unauthorized.encode("invalid bearer token"),
    )
    .encode()
    .unwrap();
    assert!(client.on_binary_message(&reject).is_err());
    assert!(matches!(client.state(), PairClientState::Rejected(_)));
}

#[test]
fn paired_dev_web_session_renders_all_7_native_controls() {
    let token = "nv_web_pair_native_controls_token";
    let server = NvWireServer::bind_sync(NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token,
    ))
    .expect("bind NvWireServer");

    let ks_state = nativeview_example_kitchen_sink_app::KitchenSinkState {
        active_section: nativeview_example_kitchen_sink_app::GallerySection::Forms,
        ..Default::default()
    };
    let store = std::sync::Arc::new(std::sync::Mutex::new(ks_state));
    let mut kitchen_sink =
        nativeview_example_kitchen_sink_app::create_surface_with_store(SurfaceId::ROOT, store);
    let frame1 = kitchen_sink.render_nv02_slice(FrameId(1)).to_vec();
    server
        .broadcast_scene_keyframe(1, &frame1)
        .expect("seed Forms keyframe");

    let viewport = Viewport {
        width: 1280.0,
        height: 840.0,
        scale_factor: 1.0,
    };
    let mut web_session = PairedWebSession::new_with_registrar(
        SurfaceId::ROOT,
        WebBackend::new(),
        viewport,
        token,
        crate::register_dev_web_systems,
        nativeview_web_html::register_web_html_tables,
    );

    let ws_url = format!("ws://127.0.0.1:{}/nativeview-wire", server.wss_addr().port());
    let (mut ws, _) = tungstenite::connect(&ws_url).expect("connect WS");
    ws.send(Message::Binary(web_session.build_hello().into())).unwrap();

    while web_session.frames_received() == 0 {
        let Message::Binary(msg) = ws.read().expect("read ws binary") else {
            continue;
        };
        let reply = web_session
            .on_pair_binary_message(&msg)
            .expect("valid NvWireFrame");
        if !reply.is_empty() {
            ws.send(Message::Binary(reply.into())).unwrap();
        }
        while let Some(extra) = web_session.take_outbound_message() {
            ws.send(Message::Binary(extra.into())).unwrap();
        }
    }

    fn opening_tag<'a>(html: &'a str, test_id: &str) -> &'a str {
        let needle = format!("data-testid=\"{test_id}\"");
        let pos = html
            .find(&needle)
            .unwrap_or_else(|| panic!("missing {needle} in HTML: {html}"));
        let start = html[..pos]
            .rfind('<')
            .unwrap_or_else(|| panic!("missing opening '<' before {needle}"));
        let end_rel = html[pos..]
            .find('>')
            .unwrap_or_else(|| panic!("missing closing '>' after {needle}"));
        &html[start..=pos + end_rel]
    }

    let html = web_session.render_html();
    let btn = opening_tag(&html, "ks-native-button");
    assert!(btn.starts_with("<button "), "ks-native-button tag: {btn}");

    let sw = opening_tag(&html, "ks-native-switch");
    assert!(
        sw.starts_with("<input ")
            && sw.contains("type=\"checkbox\"")
            && sw.contains(" switch")
            && sw.contains("role=\"switch\""),
        "ks-native-switch tag: {sw}"
    );

    let cb = opening_tag(&html, "ks-native-checkbox");
    assert!(
        cb.starts_with("<input ")
            && cb.contains("type=\"checkbox\"")
            && cb.contains("data-nv-checkbox-state=\"indeterminate\""),
        "ks-native-checkbox tag: {cb}"
    );

    let sl = opening_tag(&html, "ks-native-slider");
    assert!(
        sl.starts_with("<input ") && sl.contains("type=\"range\""),
        "ks-native-slider tag: {sl}"
    );

    let pr = opening_tag(&html, "ks-native-progress");
    assert!(pr.starts_with("<progress "), "ks-native-progress tag: {pr}");

    let sel = opening_tag(&html, "ks-native-select");
    assert!(sel.starts_with("<select "), "ks-native-select tag: {sel}");

    let dp = opening_tag(&html, "ks-native-date-picker");
    assert!(
        dp.starts_with("<input ")
            && dp.contains("type=\"date\"")
            && dp.contains("data-nv-date-picker=\"\""),
        "ks-native-date-picker tag: {dp}"
    );
    server.shutdown();
}
