use nativeview_abi::{
    ColorScheme, DisplayCornerRadii, DisplayCutout, HostServiceId, NvHostEventBatchBuilder,
    NvHostEventBatchRef, NvHostEventKind, SurfaceId, WindowStateLatch,
    NV_EVENT_WINDOW_COLOR_SCHEME, NV_EVENT_WINDOW_DISPLAY_CORNERS, NV_EVENT_WINDOW_DISPLAY_CUTOUT,
    NV_EVENT_WINDOW_HIGH_CONTRAST, NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_POINTER_KIND,
    NV_EVENT_WINDOW_PRINTING, NV_EVENT_WINDOW_REDUCED_MOTION, NV_EVENT_WINDOW_SAFE_AREA_INSETS,
    SERVICE_WINDOW,
};
use nativeview_abi::keyboard::{KeyboardInsetFlags, KeyboardInsets};
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use nativeview_interop::traits::{
    decode_color_scheme_payload, decode_display_corners_payload, decode_display_cutout_payload,
    decode_high_contrast_payload, decode_keyboard_insets_payload, decode_pointer_kind_payload,
    decode_printing_payload, decode_reduced_motion_payload, decode_safe_area_insets_payload,
    dispatch_window_events, HighContrast, PointerKind, Printing, ReactiveTraitStore, ReducedMotion,
    TraitStore,
};
use nativeview_reactive::{FlushMode, ReactiveRuntime};
use nativeview_interop::SafeAreaInsets;
use nativeview_tables::media::MediaContrastPref;
use nativeview_wire_core::{
    NvWireFrame, NvWireFrameRef, NvWireHelloAck, NvWireKind, DEFAULT_MAX_WIRE_FRAME_BYTES,
    DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_SCENE_ARCHIVE,
};

use super::{deliver_env_changes_to_paired, WindowEnv};

fn records(batch: &[u8]) -> Vec<(u32, Vec<u8>)> {
    NvHostEventBatchRef::parse(batch)
        .expect("valid batch")
        .iter()
        .map(|r| {
            assert_eq!(r.kind, NvHostEventKind::Push);
            assert_eq!(r.service_id, HostServiceId(SERVICE_WINDOW));
            (r.method_or_event_or_channel, r.payload.to_vec())
        })
        .collect()
}

#[test]
fn paired_session_latches_and_forwards_window_env_insets() {
    let mut paired = crate::pairing::PairedWebSession::new(
        SurfaceId::ROOT,
        WebBackend::new(),
        Viewport { width: 393.0, height: 852.0, scale_factor: 3.0 },
        "pair-token-env",
    );

    // 1. Pre-handshake safe-area + cutout + pointer insets latch before the socket connects.
    let base = WindowEnv::INITIAL;
    let boot = WindowEnv {
        safe_area: SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        display_cutout: DisplayCutout::dynamic_island(393.0),
        pointer_kind: Some(PointerKind::Coarse),
        ..base
    };
    assert!(deliver_env_changes_to_paired(&mut paired, &base, &boot));
    assert!(!deliver_env_changes_to_paired(&mut paired, &boot, &boot), "unchanged env emits nothing");
    assert!(paired.take_outbound_message().is_none(), "not connected yet");

    // 2. Completing the pairing handshake flushes latched window insets as a HostEvents wire frame.
    let _hello = paired.build_hello();
    let ack_payload = NvWireHelloAck {
        session_id: nativeview_wire_core::WireSessionId(7),
        schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
        server_capabilities: NV_WIRE_CAP_SCENE_ARCHIVE,
    }
    .encode();
    let server_hello = NvWireFrame::new(NvWireKind::HelloAck, 1, ack_payload.to_vec())
        .encode()
        .expect("encode HelloAck");
    let first = paired.on_pair_binary_message(&server_hello).expect("client handshake");
    let mut outbound = vec![first];
    while let Some(pkt) = paired.take_outbound_message() {
        outbound.push(pkt);
    }
    let host_batches: Vec<Vec<u8>> = outbound
        .iter()
        .filter_map(|raw| {
            let frame = NvWireFrameRef::decode(raw, DEFAULT_MAX_WIRE_FRAME_BYTES).ok()?;
            (frame.header.kind == NvWireKind::HostEvents).then(|| frame.payload.to_vec())
        })
        .collect();
    assert_eq!(host_batches.len(), 1, "expected 1 handshake HostEvents frame");
    let handshake_recs = records(&host_batches[0]);
    assert!(
        handshake_recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_SAFE_AREA_INSETS
                && decode_safe_area_insets_payload(p) == Some(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0))
        }),
        "handshake HostEvents must include latched safe area: {handshake_recs:?}"
    );
    assert!(
        handshake_recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_DISPLAY_CUTOUT
                && decode_display_cutout_payload(p) == Some(DisplayCutout::dynamic_island(393.0))
        }),
        "handshake HostEvents must include latched display cutout: {handshake_recs:?}"
    );
    assert!(
        handshake_recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_POINTER_KIND && decode_pointer_kind_payload(p) == Some(PointerKind::Coarse)
        }),
        "handshake HostEvents must include latched pointer kind: {handshake_recs:?}"
    );

    // 3. Live soft-keyboard change while connected immediately queues an incremental HostEvents frame.
    let kb_open = WindowEnv {
        keyboard: KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE),
        ..boot
    };
    assert!(deliver_env_changes_to_paired(&mut paired, &boot, &kb_open));
    let kb_pkt = paired.take_outbound_message().expect("live keyboard HostEvents frame");
    let frame = NvWireFrameRef::decode(&kb_pkt, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode");
    assert_eq!(frame.header.kind, NvWireKind::HostEvents);
    let kb_recs = records(frame.payload);
    assert_eq!(kb_recs.len(), 1);
    assert_eq!(kb_recs[0].0, NV_EVENT_WINDOW_KEYBOARD_INSETS);
    assert_eq!(decode_keyboard_insets_payload(&kb_recs[0].1), Some(kb_open.keyboard));
    assert!(paired.take_outbound_message().is_none());
}

#[test]
fn sequential_paired_desktop_clears_previous_phone_non_zero_insets() {
    let complete_handshake = |session: &mut crate::pairing::PairedWebSession, sid: u32| -> Vec<Vec<u8>> {
        let _ = session.build_hello();
        let ack = NvWireHelloAck {
            session_id: nativeview_wire_core::WireSessionId(sid),
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            server_capabilities: NV_WIRE_CAP_SCENE_ARCHIVE,
        }
        .encode();
        let raw_ack = NvWireFrame::new(NvWireKind::HelloAck, 1, ack.to_vec()).encode().unwrap();
        let first = session.on_pair_binary_message(&raw_ack).expect("handshake");
        let mut out = vec![first];
        while let Some(pkt) = session.take_outbound_message() {
            out.push(pkt);
        }
        out.into_iter()
            .filter_map(|raw| {
                let frame = NvWireFrameRef::decode(&raw, DEFAULT_MAX_WIRE_FRAME_BYTES).ok()?;
                (frame.header.kind == NvWireKind::HostEvents).then(|| frame.payload.to_vec())
            })
            .collect()
    };

    let server_latch = WindowStateLatch::new();

    // 1. Phone connects with non-zero safe area, dynamic island cutout, and visible soft keyboard.
    let mut phone = crate::pairing::PairedWebSession::new(
        SurfaceId::ROOT,
        WebBackend::new(),
        Viewport { width: 393.0, height: 852.0, scale_factor: 3.0 },
        "pair-token-seq",
    );
    let phone_env = WindowEnv {
        safe_area: SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        display_cutout: DisplayCutout::dynamic_island(393.0),
        display_corners: DisplayCornerRadii::uniform(55.0, true),
        keyboard: KeyboardInsets::new(336.0, 0, KeyboardInsetFlags::VISIBLE),
        pointer_kind: Some(PointerKind::Coarse),
        reduced_motion: true,
        high_contrast: true,
        printing: true,
        ..WindowEnv::INITIAL
    };
    assert!(deliver_env_changes_to_paired(&mut phone, &WindowEnv::INITIAL, &phone_env));
    for batch in complete_handshake(&mut phone, 1) {
        let _ = server_latch.ingest_batch(&batch);
    }
    let mut drained = NvHostEventBatchBuilder::new();
    assert!(server_latch.drain_into(&mut drained) >= 3);

    // 2. Phone disconnects; desktop client connects with all-zero/hidden/none defaults.
    drop(phone);
    let mut desktop = crate::pairing::PairedWebSession::new(
        SurfaceId::ROOT,
        WebBackend::new(),
        Viewport { width: 1440.0, height: 900.0, scale_factor: 2.0 },
        "pair-token-seq",
    );
    assert!(!deliver_env_changes_to_paired(&mut desktop, &WindowEnv::INITIAL, &WindowEnv::INITIAL));
    let desktop_batches = complete_handshake(&mut desktop, 2);
    assert_eq!(desktop_batches.len(), 1);
    assert!(server_latch.ingest_batch(&desktop_batches[0]), "desktop defaults must overwrite phone's non-zero insets");

    drained.clear();
    let _ = server_latch.drain_into(&mut drained);
    let recs = records(drained.as_bytes());
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_SAFE_AREA_INSETS
                && decode_safe_area_insets_payload(p) == Some(SafeAreaInsets::ZERO)
        }),
        "desktop must reset server safe area to ZERO: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_DISPLAY_CUTOUT
                && decode_display_cutout_payload(p) == Some(DisplayCutout::NONE)
        }),
        "desktop must reset server display cutout to NONE: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_DISPLAY_CORNERS
                && decode_display_corners_payload(p) == Some(DisplayCornerRadii::ZERO)
        }),
        "desktop must reset server display corners to ZERO: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_KEYBOARD_INSETS
                && decode_keyboard_insets_payload(p) == Some(KeyboardInsets::HIDDEN)
        }),
        "desktop must reset server keyboard to HIDDEN: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_REDUCED_MOTION && decode_reduced_motion_payload(p) == Some(false)
        }),
        "desktop must reset server reduced motion to false: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_HIGH_CONTRAST && decode_high_contrast_payload(p) == Some(false)
        }),
        "desktop must reset server high contrast to false: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_PRINTING && decode_printing_payload(p) == Some(false)
        }),
        "desktop must reset server printing to false: {recs:?}"
    );
}

#[test]
fn paired_session_syncs_display_corners_reduced_motion_and_media_env() {
    let mut paired = crate::pairing::PairedWebSession::new(
        SurfaceId::ROOT,
        WebBackend::new(),
        Viewport { width: 402.0, height: 874.0, scale_factor: 3.0 },
        "pair-token-media",
    );

    let _ = paired.build_hello();
    let ack = NvWireHelloAck {
        session_id: nativeview_wire_core::WireSessionId(9),
        schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
        server_capabilities: NV_WIRE_CAP_SCENE_ARCHIVE,
    }
    .encode();
    let raw_ack = NvWireFrame::new(NvWireKind::HelloAck, 1, ack.to_vec()).encode().unwrap();
    let _ = paired.on_pair_binary_message(&raw_ack).expect("handshake");
    while paired.take_outbound_message().is_some() {}

    let next = WindowEnv {
        display_corners: DisplayCornerRadii::uniform(62.0, true),
        color_scheme: Some(ColorScheme::Dark),
        pointer_kind: Some(PointerKind::Coarse),
        printing: true,
        reduced_motion: true,
        high_contrast: true,
        ..WindowEnv::INITIAL
    };
    assert!(deliver_env_changes_to_paired(&mut paired, &WindowEnv::INITIAL, &next));

    let env = paired.backend().media_env();
    assert!(env.dark_mode);
    assert!(env.coarse_pointer);
    assert!(env.is_print);
    assert!(env.reduced_motion);
    assert_eq!(env.contrast, MediaContrastPref::More);

    let pkt = paired.take_outbound_message().expect("live HostEvents packet");
    let frame = NvWireFrameRef::decode(&pkt, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode");
    assert_eq!(frame.header.kind, NvWireKind::HostEvents);
    let recs = records(frame.payload);
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_DISPLAY_CORNERS
                && decode_display_corners_payload(p) == Some(DisplayCornerRadii::uniform(62.0, true))
        }),
        "expected display corners record: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_REDUCED_MOTION && decode_reduced_motion_payload(p) == Some(true)
        }),
        "expected reduced motion record: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_COLOR_SCHEME
                && decode_color_scheme_payload(p) == Some(ColorScheme::Dark)
        }),
        "expected color scheme record: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_HIGH_CONTRAST && decode_high_contrast_payload(p) == Some(true)
        }),
        "expected high contrast record: {recs:?}"
    );
    assert!(
        recs.iter().any(|(id, p)| {
            *id == NV_EVENT_WINDOW_PRINTING && decode_printing_payload(p) == Some(true)
        }),
        "expected printing record: {recs:?}"
    );

    // Remote server latches and dispatches the HostEvents frame directly into a ReactiveTraitStore.
    let remote_latch = WindowStateLatch::new();
    assert!(remote_latch.ingest_batch(frame.payload));
    let mut remote_batch = NvHostEventBatchBuilder::new();
    assert!(remote_latch.drain_into(&mut remote_batch) >= 5);
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let traits = ReactiveTraitStore::new_root(TraitStore::default());
        let dispatch = dispatch_window_events(remote_batch.as_bytes(), &traits)
            .expect("valid remote window batch");
        assert!(dispatch.any_trait_changed);
        assert!(!dispatch.has_other_records);
        assert_eq!(traits.peek::<ColorScheme>(), ColorScheme::Dark);
        assert!(traits.peek::<HighContrast>());
        assert!(traits.peek::<Printing>());
        assert!(traits.peek::<ReducedMotion>());
        assert_eq!(traits.peek::<PointerKind>(), PointerKind::Coarse);
        assert_eq!(
            traits.peek::<DisplayCornerRadii>(),
            DisplayCornerRadii::uniform(62.0, true)
        );
    });

    // Toggling back to Light / normal contrast / screen mode forwards incremental resets too.
    let reverted = WindowEnv {
        color_scheme: Some(ColorScheme::Light),
        printing: false,
        high_contrast: false,
        reduced_motion: false,
        ..next
    };
    assert!(deliver_env_changes_to_paired(&mut paired, &next, &reverted));
    let pkt2 = paired.take_outbound_message().expect("reverted HostEvents packet");
    let frame2 = NvWireFrameRef::decode(&pkt2, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode");
    let recs2 = records(frame2.payload);
    assert!(recs2.iter().any(|(id, p)| {
        *id == NV_EVENT_WINDOW_COLOR_SCHEME
            && decode_color_scheme_payload(p) == Some(ColorScheme::Light)
    }));
    assert!(recs2.iter().any(|(id, p)| {
        *id == NV_EVENT_WINDOW_HIGH_CONTRAST && decode_high_contrast_payload(p) == Some(false)
    }));
    assert!(recs2.iter().any(|(id, p)| {
        *id == NV_EVENT_WINDOW_PRINTING && decode_printing_payload(p) == Some(false)
    }));

    // Refreshing visibility on an empty queue and draining produces no spurious frame.
    paired.refresh_visibility();
    assert!(paired.drain_dom_events_as_wire_frame().expect("drain").is_none());
}
