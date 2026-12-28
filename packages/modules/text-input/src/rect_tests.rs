//! Unit, IME-offset, and zero-allocation (`CountingAlloc`) tests for [`TextRectQuery`],
//! [`TextSelectionRect`], and (with `feature = "editing"`) [`crate::editing::TextInputEditController`].

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_test_support::alloc::count_allocs;

use crate::{
    decode_selection_rect_payload, encode_selection_rect_payload, text_input_event,
    text_input_selection_rect, TextInputEvent, TextInputEventBufExt, TextRectQuery,
    TextSelectionRect, TEXT_INPUT_RECT_QUERY_LIVE,
};

#[test]
fn selection_rect_payload_and_query_bounds_roundtrip_zero_alloc() {
    const LIVE: u32 = TEXT_INPUT_RECT_QUERY_LIVE as u32;
    assert_eq!(TextRectQuery::LiveSelection.to_table_bounds(), (LIVE, LIVE));
    assert_eq!(TextRectQuery::from_table_bounds(LIVE, 0), TextRectQuery::LiveSelection);
    assert_eq!(TextRectQuery::Caret(12).to_table_bounds(), (12, 12));
    assert_eq!(TextRectQuery::from_table_bounds(12, 12), TextRectQuery::Caret(12));
    assert_eq!(
        TextRectQuery::from_table_bounds(18, 4),
        TextRectQuery::Range { start: 4, end: 18 }
    );

    let sample = TextSelectionRect {
        x: 42.5,
        y: 118.25,
        width: 96.0,
        height: 22.0,
        is_range: true,
        clipped: true,
        rtl: true,
        composing: true,
        query_gen: 7,
    };
    let payload = encode_selection_rect_payload(sample);
    assert_eq!(decode_selection_rect_payload(&payload), Some(sample));
    assert_eq!(decode_selection_rect_payload(&[0; 6]), None);

    // Non-finite floats are rejected on decode and sanitized on encode.
    let mut bad = payload;
    bad[0] = f32::NAN.to_bits();
    assert_eq!(decode_selection_rect_payload(&bad), None);
    let sanitized = decode_selection_rect_payload(&encode_selection_rect_payload(TextSelectionRect {
        x: f32::INFINITY,
        y: f32::NAN,
        width: -5.0,
        height: f32::NEG_INFINITY,
        ..TextSelectionRect::default()
    }))
    .expect("sanitized payload");
    assert_eq!(
        (sanitized.x, sanitized.y, sanitized.width, sanitized.height),
        (0.0, 0.0, 0.0, 0.0)
    );

    let mut buf = EventBatchBuf::with_capacity(4, 32);
    buf.push_selection_rect(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(99), sample);
    let view = buf.as_validated();
    let ev = view.get(0).expect("event 0");
    assert_eq!(text_input_event(&ev), Some(TextInputEvent::SelectionRect));
    assert_eq!(text_input_selection_rect(&ev), Some(sample));

    let (_, allocs) = count_allocs(|| {
        let mut acc = 0u32;
        for i in 0..128u32 {
            let r = TextSelectionRect {
                x: i as f32,
                y: (i * 2) as f32,
                width: 2.0,
                height: 18.0,
                is_range: i % 2 == 0,
                clipped: false,
                rtl: i % 3 == 0,
                composing: false,
                query_gen: i,
            };
            let enc = encode_selection_rect_payload(r);
            let dec = decode_selection_rect_payload(&enc).expect("decode");
            acc = acc.wrapping_add(dec.query_gen);
        }
        std::hint::black_box(acc);
    });
    assert_eq!(allocs, 0, "selection rect encode/decode must allocate 0 times");
}

#[cfg(feature = "editing")]
mod editing_rect_tests {
    use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
    use nativeview_engine::LayoutRect;
    use nativeview_layout::{CaretRect, EditHandler, EditImeEvent, TextMeasurer, TextStyle};
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_test_support::alloc::count_allocs;

    use crate::editing::TextInputEditController;
    use crate::{
        text_input_selection_rect, TextInput, TextInputEvent, TextRectQuery,
    };

    struct ProportionalMeasurer;

    impl TextMeasurer for ProportionalMeasurer {
        fn measure(&self, text: &str, style: &TextStyle<&str>, _max_width: Option<f32>) -> (f32, f32) {
            let w: f32 = text
                .chars()
                .map(|c| if c == 'W' { 14.0 } else if c == 'i' { 4.0 } else { 8.0 })
                .sum();
            (w, style.font_size.max(10.0))
        }

        fn caret_rect(
            &self,
            text: &str,
            style: &TextStyle<&str>,
            _max_width: Option<f32>,
            byte_offset: usize,
        ) -> CaretRect {
            let clamped = text.floor_char_boundary(byte_offset.min(text.len()));
            let prefix = &text[..clamped];
            let mut row = 0u32;
            let mut x = 0.0f32;
            for ch in prefix.chars() {
                if ch == '\n' {
                    row += 1;
                    x = 0.0;
                } else {
                    x += if ch == 'W' { 14.0 } else if ch == 'i' { 4.0 } else { 8.0 };
                }
            }
            let lh = style.font_size.max(10.0) * 1.4;
            CaretRect { x, y: row as f32 * lh, width: 2.0, height: lh }
        }
    }

    #[test]
    fn selection_rect_ime_preedit_cursor_matches_paint_caret_and_separates_explicit_queries() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let input = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<TextInput>(n)
                .multiline(true)
                .value("hello @bob")
                .listen(TextInputEvent::SelectionRect);
            tx.commit_into(&mut changes);
            n
        };
        let ctrl = TextInputEditController::new();
        ctrl.on_focus_changed(&store, None, Some(input));
        ctrl.set_caret_and_selection(&store, 10, 10);

        let measurer = ProportionalMeasurer;
        let rect = LayoutRect { x: 10.0, y: 20.0, width: 320.0, height: 80.0 };
        let mut events = EventBatchBuf::with_capacity(4, 64);
        let mut ctx = nativeview_layout::EditCtx {
            store: &store,
            text_measurer: &measurer,
            surface_id: SurfaceId::ROOT,
            timestamp: TimestampUs(1),
            scale_factor: 1.0,
            events: &mut events,
            rect_of: &|_| Some(rect),
        };
        let _ = ctrl.handle_ime(
            &mut ctx,
            input,
            EditImeEvent::Preedit { text: "nihao", cursor: Some((2, 2)) },
        );

        let live_at_2 = ctrl
            .selection_rect(&store, &measurer, input, rect, TextRectQuery::LiveSelection, 1.0)
            .expect("live preedit caret");
        let paint_caret_at_2 = ctrl
            .with_field_text(&store, &measurer, input, rect, |f| f.caret(10))
            .expect("paint caret");
        assert!(live_at_2.composing);
        assert!(!live_at_2.is_range);
        assert!(
            (live_at_2.x - paint_caret_at_2.x).abs() < 1.0,
            "live selection_rect x ({}) must match FieldText::caret x ({}) mid-composition",
            live_at_2.x,
            paint_caret_at_2.x
        );

        // Explicit query at committed '@' (byte 6) measures '@' rather than jumping to preedit.
        let at_anchor = ctrl
            .selection_rect(&store, &measurer, input, rect, TextRectQuery::Caret(6), 1.0)
            .expect("explicit caret at @");
        assert!(at_anchor.composing);
        assert!(at_anchor.x < live_at_2.x);

        // Advancing IME preedit cursor from 2 to 5 moves both live rect and paint caret rightwards.
        let mut events2 = EventBatchBuf::with_capacity(4, 64);
        let mut ctx2 = nativeview_layout::EditCtx {
            store: &store,
            text_measurer: &measurer,
            surface_id: SurfaceId::ROOT,
            timestamp: TimestampUs(2),
            scale_factor: 1.0,
            events: &mut events2,
            rect_of: &|_| Some(rect),
        };
        let _ = ctrl.handle_ime(
            &mut ctx2,
            input,
            EditImeEvent::Preedit { text: "nihao", cursor: Some((5, 5)) },
        );
        let live_at_5 = ctrl
            .selection_rect(&store, &measurer, input, rect, TextRectQuery::LiveSelection, 1.0)
            .expect("live preedit caret at 5");
        assert!(live_at_5.x > live_at_2.x);
    }

    #[test]
    fn sync_geometry_events_invalidates_on_same_length_text_and_is_zero_alloc_steady_state() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let input = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<TextInput>(n)
                .multiline(true)
                .value("iiii")
                .listen(TextInputEvent::SelectionRect);
            tx.commit_into(&mut changes);
            n
        };
        let ctrl = TextInputEditController::new();
        ctrl.on_focus_changed(&store, None, Some(input));
        ctrl.set_caret_and_selection(&store, 4, 4);

        let measurer = ProportionalMeasurer;
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 320.0, height: 100.0 };
        let mut out = EventBatchBuf::with_capacity(8, 64);

        // Warm up live emission and scratch buffers.
        ctrl.sync_geometry_events(
            &store,
            Some(input),
            &|_| Some(rect),
            1.0,
            &measurer,
            SurfaceId::ROOT,
            TimestampUs(1),
            &mut out,
        );
        let narrow_rect = text_input_selection_rect(&out.as_validated().get(0).expect("ev 0"))
            .expect("narrow rect");
        out.clear();

        // Steady-state re-sync with unchanged caret & layout must allocate 0 bytes and emit nothing.
        let (_, sync_allocs) = count_allocs(|| {
            for i in 2..64u64 {
                ctrl.sync_geometry_events(
                    &store,
                    Some(input),
                    &|_| Some(rect),
                    1.0,
                    &measurer,
                    SurfaceId::ROOT,
                    TimestampUs(i),
                    &mut out,
                );
            }
        });
        assert_eq!(out.len(), 0);
        assert_eq!(sync_allocs, 0, "steady-state sync_geometry_events must allocate 0 times");

        // Replacing "iiii" with "WWWW" at the exact same byte length & value_gen MUST invalidate!
        {
            let mut tx = store.tx();
            tx.edit::<TextInput>(input).value("WWWW");
            tx.commit_into(&mut changes);
        }
        ctrl.sync_geometry_events(
            &store,
            Some(input),
            &|_| Some(rect),
            1.0,
            &measurer,
            SurfaceId::ROOT,
            TimestampUs(70),
            &mut out,
        );
        assert_eq!(out.len(), 1, "same-length content change must emit updated caret rect");
        let wide_rect = text_input_selection_rect(&out.as_validated().get(0).expect("wide ev"))
            .expect("wide rect");
        assert!(wide_rect.x > narrow_rect.x, "'WWWW' caret must sit right of 'iiii' caret");

        // Warmed-up FieldText::selection_rect_with_scratch (collapsed + ranged) allocates 0 bytes.
        let mut boxes = Vec::with_capacity(8);
        let field = crate::editing::field::FieldText::new(
            &store,
            &measurer,
            input,
            rect,
            "hello @alice\nworld",
            None,
        );
        let _ = field.selection_rect_with_scratch(6..18, false, false, 1.0, 1, &mut boxes);
        let (_, query_allocs) = count_allocs(|| {
            for i in 0..64u32 {
                let c = field.selection_rect_with_scratch(6..6, false, false, 1.0, i, &mut boxes);
                let r = field.selection_rect_with_scratch(6..18, false, false, 1.0, i, &mut boxes);
                std::hint::black_box((c, r));
            }
        });
        assert_eq!(
            query_allocs, 0,
            "warmed-up FieldText::selection_rect_with_scratch must allocate 0 times"
        );

        // Long mixed-direction selection (64 alternating LTR/RTL clusters) in `boxes_into`
        // must use unstable zero-alloc sorting and allocate 0 bytes once warm.
        use nativeview_layout::{TextCluster, TextLayout, TextLine};
        let mut mixed_text = String::new();
        let mut clusters = Vec::with_capacity(64);
        for i in 0..64usize {
            let start = mixed_text.len();
            mixed_text.push(if i % 2 == 0 { 'a' } else { 'א' });
            let end = mixed_text.len();
            clusters.push(TextCluster {
                start,
                end,
                x: ((63 - i) as f32) * 8.0,
                width: 8.0,
                rtl: i % 2 == 1,
            });
        }
        let mixed_layout = TextLayout {
            lines: vec![TextLine {
                start: 0,
                end: mixed_text.len(),
                y: 0.0,
                height: 20.0,
                rtl: false,
                clusters: 0..clusters.len(),
            }],
            clusters,
            cells: false,
        };
        let mut mixed_boxes = Vec::with_capacity(128);
        mixed_layout.boxes_into(&mixed_text, 0..mixed_text.len(), &mut mixed_boxes);
        let (_, mixed_allocs) = count_allocs(|| {
            for _ in 0..16 {
                mixed_layout.boxes_into(&mixed_text, 0..mixed_text.len(), &mut mixed_boxes);
                std::hint::black_box(mixed_boxes.len());
            }
        });
        assert_eq!(
            mixed_allocs, 0,
            "long mixed-direction boxes_into must allocate 0 times"
        );
    }
}
