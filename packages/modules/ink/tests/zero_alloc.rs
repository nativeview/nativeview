use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NodeId, NvEvent, NvPointerExt, NvPointerSample,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_PEN,
};
use nativeview_ink::{
    ExtendOutcome, InkBinaryEncoding, InkDocument, InkEventOutcome, InkPoint, InkSession,
    PointerKind, StrokeOutline, StrokeStyle, SvgExportOptions,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn extending_stroke_and_outline_allocates_nothing_in_steady_state() {
    const N: usize = 10_000;
    let mut session = InkSession::new(1000.0, 600.0).with_active_capacity(N + 4);
    assert!(session.begin(1, PointerKind::Pen, InkPoint::new(0.0, 100.0, 0, Some(0.5)), None));

    // Steady-state 10,000-point extend must perform zero heap allocations.
    let (accepted, allocs) = count_allocs(|| {
        let mut count = 0usize;
        for i in 1..N {
            let t = i as u64 * 4_166;
            let x = i as f32 * 0.5;
            let y = 100.0 + (i as f32 * 0.05).sin() * 40.0;
            let p = 0.25 + 0.5 * ((i % 200) as f32 / 200.0);
            if let ExtendOutcome::Applied(delta) =
                session.extend(1, PointerKind::Pen, InkPoint::new(x, y, t, Some(p)))
            {
                assert!(delta.first_changed + 3 >= delta.new_len, "extend must only touch tail");
                count += delta.accepted_samples;
            }
        }
        count
    });
    assert_eq!(allocs, 0, "steady-state extend must allocate 0 bytes");
    assert_eq!(accepted, N - 1);
    assert_eq!(session.active_outline().expect("outline").len(), N);
}

#[test]
fn coalesced_event_handling_path_emission_svg_and_binary_encode_allocate_zero() {
    let mut session = InkSession::new(800.0, 600.0).with_active_capacity(512);
    let mut batch = EventBatchBuf::new();
    let down = NvEvent::pointer(PointerEventInput {
        pointer_id: 3,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(1_000),
            InteractionEvent::PointerDown,
            10.0,
            10.0,
        )
    });
    batch
        .try_push_pointer(down, Some(NvPointerExt { pressure: 0.4, ..Default::default() }), &[])
        .unwrap();
    for frame in 1u64..=32 {
        let base_t = frame * 16_000;
        let samples = [
            NvPointerSample {
                timestamp: TimestampUs(base_t - 12_000),
                x: frame as f32 * 8.0 - 6.0,
                y: 20.0,
                pressure: 0.5,
                _pad: 0,
            },
            NvPointerSample {
                timestamp: TimestampUs(base_t - 8_000),
                x: frame as f32 * 8.0 - 4.0,
                y: 22.0,
                pressure: 0.6,
                _pad: 0,
            },
            NvPointerSample {
                timestamp: TimestampUs(base_t - 4_000),
                x: frame as f32 * 8.0 - 2.0,
                y: 24.0,
                pressure: 0.7,
                _pad: 0,
            },
            NvPointerSample {
                timestamp: TimestampUs(base_t),
                x: frame as f32 * 8.0,
                y: 26.0,
                pressure: 0.8,
                _pad: 0,
            },
        ];
        let mv = NvEvent::pointer(PointerEventInput {
            pointer_id: 3,
            buttons: 1,
            pointer_type: NV_POINTER_TYPE_PEN,
            primary: true,
            ..PointerEventInput::at(
                SurfaceId::ROOT,
                NodeId::ROOT,
                TimestampUs(base_t),
                InteractionEvent::PointerMove,
                frame as f32 * 8.0,
                26.0,
            )
        });
        batch
            .try_push_pointer(mv, Some(NvPointerExt { pressure: 0.8, ..Default::default() }), &samples)
            .unwrap();
    }

    let validated = batch.as_validated();
    assert_eq!(session.handle_event(&validated.get(0).unwrap()), InkEventOutcome::Began);

    // Steady-state handle_event across 32 frames * 4 coalesced samples = 128 samples -> 0 allocs.
    let (_, ev_allocs) = count_allocs(|| {
        for i in 1..validated.len() {
            let outcome = session.handle_event(&validated.get(i).unwrap());
            assert!(matches!(outcome, InkEventOutcome::Extended(_)));
        }
    });
    assert_eq!(ev_allocs, 0, "handle_event steady-state must allocate 0");

    // Zero-alloc path command streaming and reused SVG/binary buffers.
    let outline = session.active_outline().unwrap();
    let mut cmds = Vec::with_capacity(1024);
    let mut svg_d = String::with_capacity(16_384);
    let (_, path_allocs) = count_allocs(|| {
        outline.write_path_commands(&mut cmds);
        outline.write_svg_path_d(2, &mut svg_d);
    });
    assert_eq!(path_allocs, 0, "reused path/svg_d buffers must allocate 0");
    assert!(!cmds.is_empty() && !svg_d.is_empty());

    assert!(session.end(3));
    let doc = session.to_document();
    let mut bin_buf = Vec::with_capacity(8_192);
    let mut replay_doc = InkDocument::new(800.0, 600.0);
    // Warm up replay_doc stroke capacity once.
    doc.replay_into(doc.total_duration_us(), &mut replay_doc);
    let mut svg_doc = String::with_capacity(32_768);
    let opts = SvgExportOptions::default();

    let (_, io_allocs) = count_allocs(|| {
        doc.encode_into(InkBinaryEncoding::Exact, &mut bin_buf).unwrap();
        doc.encode_into(InkBinaryEncoding::Compact, &mut bin_buf).unwrap();
        doc.replay_into(doc.total_duration_us() / 2, &mut replay_doc);
    });
    assert_eq!(io_allocs, 0, "encode_into and replay_into into warm buffers must allocate 0");

    // Verify StrokeOutline reuse across strokes also allocates zero.
    let mut reusable = StrokeOutline::with_capacity(StrokeStyle::signature(), 256);
    let (_, reuse_allocs) = count_allocs(|| {
        doc.strokes[0].build_outline_into(&mut reusable);
        reusable.write_svg_path_d(2, &mut svg_doc);
    });
    assert_eq!(reuse_allocs, 0, "reusable outline build + svg_d must allocate 0");
    let _ = opts;
}
