use super::*;
use nativeview_abi::schema::NvEnumSchema;
use nativeview_abi::{
    EventBatchBuf, EventEnum, EventId, EventSet, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceId};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn text_input_table_key_words_defaults_and_roundtrip() {
    assert_eq!(TextInput::DESC.name, "nv.text_input");
    assert_eq!(TextInput::DESC.key, Key64::of("nv.text_input"));
    assert_eq!(TextInput::DESC.words(), 24);
    assert_eq!(TextInput::DESC.events_word, 0);
    assert_eq!(TextInput::DESC.realization_priority, 40);
    assert_ne!(
        TextInput::DESC.flags & nativeview_abi::table::table_flags::INHERITS_TYPOGRAPHY,
        0
    );

    let layout: Vec<(&str, u8, u8, u8)> = TextInput::DESC
        .fields
        .iter()
        .map(|f| (f.name, f.word, f.shift, f.bits))
        .collect();
    assert_eq!(
        layout,
        vec![
            ("value", 1, 0, 64),
            ("placeholder", 3, 0, 64),
            ("pattern", 5, 0, 64),
            ("multiline", 7, 0, 1),
            ("secure", 8, 0, 1),
            ("read_only", 9, 0, 1),
            ("required", 9, 1, 1),
            ("input_kind", 10, 0, 4),
            ("input_mode", 9, 2, 3),
            ("autofill", 9, 5, 5),
            ("min_length", 9, 10, 17),
            ("max_length", 11, 0, 17),
            ("value_gen", 12, 0, 32),
            ("spans", 13, 0, 32),
            ("selection_start", 14, 0, 32),
            ("selection_end", 15, 0, 32),
            ("selection_gen", 16, 0, 32),
            ("conversation_context", 17, 0, 32),
            ("placeholder_color", 18, 0, 1),
            ("rich", 20, 0, 1),
            ("rect_query_start", 21, 0, 32),
            ("rect_query_end", 22, 0, 32),
            ("rect_query_gen", 23, 0, 32),
            ("blur_on_submit", 9, 27, 1),
        ]
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    // Default row values.
    let n_def = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextInput>(n);
        tx.commit_into(&mut changes);
        n
    };
    let def = store.try_row::<TextInput>(n_def).expect("default row");
    assert_eq!(def.value(), "");
    assert_eq!(def.placeholder(), "");
    assert_eq!(def.pattern(), "");
    assert!(!def.multiline());
    assert!(!def.secure());
    assert!(!def.read_only());
    assert!(!def.required());
    assert_eq!(def.input_kind(), InputKind::Text);
    assert_eq!(def.input_mode(), InputMode::Text);
    assert_eq!(def.autofill(), None);
    assert_eq!(def.min_length(), None);
    assert_eq!(def.max_length(), None);
    assert_eq!(def.value_gen(), 0);
    assert_eq!(def.spans(), ResourceId::NONE);
    assert_eq!(def.selection_start(), 0);
    assert_eq!(def.selection_end(), 0);
    assert_eq!(def.selection_gen(), 0);
    assert_eq!(def.listeners(), EventSet::EMPTY);

    // Full field + event set round-trip.
    let n_full = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n_def, n]);
        tx.edit::<TextInput>(n)
            .value("hunter2")
            .placeholder("Password")
            .pattern("[A-Za-z0-9]{8,}")
            .multiline(false)
            .secure(true)
            .read_only(true)
            .required(true)
            .input_kind(InputKind::Password)
            .input_mode(InputMode::Numeric)
            .autofill(Some(AutofillHint::CurrentPassword))
            .min_length(Some(8))
            .max_length(Some(64))
            .value_gen(42)
            .selection_start(2)
            .selection_end(5)
            .selection_gen(9)
            .listen(TextInputEvent::Change)
            .listen(TextInputEvent::Submit)
            .listen(TextInputEvent::CompositionEnd)
            .listen(TextInputEvent::SelectionChange);
        tx.commit_into(&mut changes);
        n
    };
    let row = store.try_row::<TextInput>(n_full).expect("populated row");
    assert_eq!(row.value(), "hunter2");
    assert_eq!(row.placeholder(), "Password");
    assert_eq!(row.pattern(), "[A-Za-z0-9]{8,}");
    assert!(!row.multiline());
    assert!(row.secure());
    assert!(row.read_only());
    assert!(row.required());
    assert_eq!(row.input_kind(), InputKind::Password);
    assert_eq!(row.input_mode(), InputMode::Numeric);
    assert_eq!(row.autofill(), Some(AutofillHint::CurrentPassword));
    assert_eq!(row.min_length(), Some(8));
    assert_eq!(row.max_length(), Some(64));
    assert_eq!(row.value_gen(), 42);
    assert_eq!(row.selection_start(), 2);
    assert_eq!(row.selection_end(), 5);
    assert_eq!(row.selection_gen(), 9);
    assert!(row.listeners().contains(TextInputEvent::Change));
    assert!(row.listeners().contains(TextInputEvent::Submit));
    assert!(!row.listeners().contains(TextInputEvent::CompositionStart));
    assert!(row.listeners().contains(TextInputEvent::CompositionEnd));
    assert!(row.listeners().contains(TextInputEvent::SelectionChange));

    // Mutating listeners and flags preserves all other fields.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(n_full)
            .read_only(false)
            .unlisten(TextInputEvent::Submit);
        tx.commit_into(&mut changes);
    }
    let updated = store.try_row::<TextInput>(n_full).expect("updated row");
    assert!(!updated.read_only());
    assert_eq!(updated.value(), "hunter2");
    assert!(!updated.listeners().contains(TextInputEvent::Submit));
    assert!(updated.listeners().contains(TextInputEvent::Change));
}

#[test]
fn text_input_row_write_and_event_batch_roundtrip() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let row = TextInputValue {
        value: "seed".to_owned(),
        placeholder: "Type".to_owned(),
        pattern: "[a-z]+".to_owned(),
        multiline: true,
        secure: false,
        read_only: true,
        required: true,
        input_kind: InputKind::Search,
        input_mode: InputMode::Search,
        autofill: Some(AutofillHint::Username),
        min_length: Some(1),
        max_length: Some(64),
        value_gen: 7,
        spans: None,
        selection_start: 1,
        selection_end: 4,
        selection_gen: 3,
        conversation_context: None,
        placeholder_color: Some(Rgba::new(12, 34, 56, 200)),
        rich: true,
        rect_query_start: 1,
        rect_query_end: 4,
        rect_query_gen: 5,
        blur_on_submit: true,
    };
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        row.write(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    let r = store.try_row::<TextInput>(node).expect("row");
    assert_eq!(r.value(), "seed");
    assert_eq!(r.placeholder(), "Type");
    assert_eq!(r.pattern(), "[a-z]+");
    assert!(r.multiline());
    assert!(!r.secure());
    assert!(r.read_only());
    assert!(r.required());
    assert_eq!(r.input_kind(), InputKind::Search);
    assert_eq!(r.placeholder_color(), Some(Rgba::new(12, 34, 56, 200)));
    assert_eq!(r.input_mode(), InputMode::Search);
    assert_eq!(r.autofill(), Some(AutofillHint::Username));
    assert_eq!(r.min_length(), Some(1));
    assert_eq!(r.max_length(), Some(64));
    assert_eq!(r.value_gen(), 7);
    assert_eq!(r.selection_start(), 1);
    assert_eq!(r.selection_end(), 4);
    assert_eq!(r.selection_gen(), 3);
    assert!(r.rich());
    assert!(store.inherits_typography_slots().contains(TextInput::slot()));

    // Wire & FFI event batch round-trip for Change / Submit / Composition* / SelectionChange.
    let mut buf = EventBatchBuf::new();
    buf.push_text_change(SurfaceId::ROOT, node, TimestampUs(10), "hello");
    buf.push_submit(SurfaceId::ROOT, node, TimestampUs(20), "hello");
    buf.push_composition(SurfaceId::ROOT, node, TimestampUs(30), TextInputEvent::CompositionStart, "ni");
    buf.push_composition(SurfaceId::ROOT, node, TimestampUs(40), TextInputEvent::CompositionUpdate, "nihao");
    buf.push_composition(SurfaceId::ROOT, node, TimestampUs(50), TextInputEvent::CompositionEnd, "你好");
    buf.push_selection_change(SurfaceId::ROOT, node, TimestampUs(60), TextSelection::new(5, 2));
    buf.push_text_change_with_selection(
        SurfaceId::ROOT,
        node,
        TimestampUs(70),
        "hello!",
        TextSelection::collapsed(6),
    );
    let wire = buf.to_wire_bytes();
    let decoded = EventBatchBuf::decode_wire(&wire).expect("decode");
    let raw = decoded.as_raw_batch();
    // SAFETY: `decoded` stays alive for `view`.
    let view = unsafe { ValidatedEvents::try_from_raw(raw) }.expect("validate");
    assert_eq!(view.len(), 7);
    assert_eq!(text_input_event(&view.get(0).expect("ev 0")), Some(TextInputEvent::Change));
    assert_eq!(view.get(0).expect("ev 0").text(), "hello");
    assert_eq!(text_input_selection(&view.get(0).expect("ev 0")), None);
    assert_eq!(text_input_event(&view.get(1).expect("ev 1")), Some(TextInputEvent::Submit));
    assert_eq!(text_input_event(&view.get(2).expect("ev 2")), Some(TextInputEvent::CompositionStart));
    assert_eq!(text_input_event(&view.get(3).expect("ev 3")), Some(TextInputEvent::CompositionUpdate));
    assert_eq!(text_input_event(&view.get(4).expect("ev 4")), Some(TextInputEvent::CompositionEnd));
    assert_eq!(view.get(4).expect("ev 4").text(), "你好");
    assert_eq!(text_input_event(&view.get(5).expect("ev 5")), Some(TextInputEvent::SelectionChange));
    assert_eq!(
        text_input_selection(&view.get(5).expect("ev 5")),
        Some(TextSelection::new(5, 2))
    );
    assert_eq!(text_input_event(&view.get(6).expect("ev 6")), Some(TextInputEvent::Change));
    assert_eq!(view.get(6).expect("ev 6").text(), "hello!");
    assert_eq!(
        text_input_selection(&view.get(6).expect("ev 6")),
        Some(TextSelection::collapsed(6))
    );
}

#[test]
fn steady_state_row_reads_and_writes_allocate_zero_times() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextInput>(n)
            .value("hello")
            .placeholder("Type here")
            .pattern(".*")
            .input_kind(InputKind::Email)
            .input_mode(InputMode::Email)
            .autofill(Some(AutofillHint::Email))
            .min_length(Some(1))
            .max_length(Some(120))
            .listen(TextInputEvent::Change);
        tx.commit_into(&mut changes);
        n
    };
    // Prime steady-state edit + ChangeSet buffers once before measuring.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(node).read_only(true);
        tx.commit_into(&mut changes);
    }

    let (_, allocs) = count_allocs(|| {
        for i in 0..64u16 {
            let row = store.try_row::<TextInput>(node).expect("row");
            std::hint::black_box((
                row.value(),
                row.placeholder(),
                row.pattern(),
                row.multiline(),
                row.secure(),
                row.read_only(),
                row.required(),
                row.input_kind(),
                row.input_mode(),
                row.autofill(),
                row.min_length(),
                row.max_length(),
                row.value_gen(),
                row.listeners(),
            ));
            let mut tx = store.tx();
            let edit = tx
                .edit::<TextInput>(node)
                .read_only(i % 2 == 0)
                .secure(i % 3 == 0)
                .min_length(Some(i))
                .max_length(Some(i + 10))
                .value_gen(u32::from(i));
            if i % 2 == 0 {
                edit.listen(TextInputEvent::Submit);
            } else {
                edit.unlisten(TextInputEvent::Submit);
            }
            tx.commit_into(&mut changes);
        }
    });
    assert_eq!(allocs, 0, "steady-state TextInput row reads/writes must allocate 0 times");
}

#[test]
fn text_input_event_abi_and_event_set() {
    assert_eq!(TextInputEvent::COUNT, 7);
    assert_eq!(TextInputEvent::SCHEMA.name, "NvTextInputEvent");
    assert_eq!(TextInputEvent::SCHEMA.c_prefix, Some("NV_TEXT_INPUT_EVENT_"));
    assert_eq!(TextInputEvent::EVENT_SET.name, "TextInputEventSet");

    let expected = [
        (TextInputEvent::Change, 0u32),
        (TextInputEvent::Submit, 1u32),
        (TextInputEvent::CompositionStart, 2u32),
        (TextInputEvent::CompositionUpdate, 3u32),
        (TextInputEvent::CompositionEnd, 4u32),
        (TextInputEvent::SelectionChange, 5u32),
        (TextInputEvent::SelectionRect, 6u32),
    ];
    for (ev, id) in expected {
        assert_eq!(ev.event_id(), EventId(id));
        assert_eq!(ev.bit(), 1u32 << id);
        assert_eq!(TextInputEvent::from_event_id(EventId(id)), Some(ev));
    }
    assert_eq!(TextInputEvent::from_event_id(EventId(7)), None);

    let set: EventSet<TextInputEvent> = TextInputEvent::Change
        | TextInputEvent::CompositionStart
        | TextInputEvent::CompositionEnd;
    assert_eq!(set.raw(), (1 << 0) | (1 << 2) | (1 << 4));
    assert_eq!(set.len(), 3);
    assert!(set.contains(TextInputEvent::Change));
    assert!(!set.contains(TextInputEvent::Submit));
    assert!(set.contains(TextInputEvent::CompositionStart));
    assert!(set.contains(TextInputEvent::CompositionEnd));
}

#[test]
fn input_kind_mode_and_autofill_roundtrips() {
    let kinds = [
        ("text", InputKind::Text),
        ("EMAIL", InputKind::Email),
        ("password", InputKind::Password),
        ("tel", InputKind::Tel),
        ("url", InputKind::Url),
        ("number", InputKind::Number),
        ("search", InputKind::Search),
        ("date", InputKind::Date),
        ("time", InputKind::Time),
        ("hidden", InputKind::Hidden),
    ];
    for (tok, expected) in kinds {
        assert_eq!(InputKind::parse(tok), Some(expected));
    }
    assert_eq!(InputKind::parse("bogus"), None);

    for &mode in InputMode::ALL {
        let tok = mode.whatwg_token();
        assert_eq!(InputMode::from_whatwg_token(tok), Some(mode));
        assert_eq!(
            InputMode::from_whatwg_token(&format!(" {} ", tok.to_ascii_uppercase())),
            Some(mode)
        );
        assert_eq!(mode.to_string(), tok);
        assert!(!mode.as_apple_keyboard_type().is_empty());
        assert!(!mode.as_android_input_type().is_empty());
    }
    assert_eq!(InputMode::from_whatwg_token("invalid"), None);

    for &hint in AutofillHint::ALL {
        let tok = hint.whatwg_token();
        assert_eq!(AutofillHint::from_whatwg_token(tok), Some(hint));
        assert_eq!(
            AutofillHint::from_whatwg_token(&format!("  {}  ", tok.to_ascii_uppercase())),
            Some(hint)
        );
        assert_eq!(hint.to_string(), tok);
        if hint == AutofillHint::Off {
            assert_eq!(hint.as_apple_content_type(), None);
            assert_eq!(hint.as_android_autofill_hint(), None);
        } else {
            assert!(hint.as_apple_content_type().is_some());
            assert!(hint.as_android_autofill_hint().is_some());
        }
    }
    assert_eq!(AutofillHint::from_whatwg_token("unknown"), None);
}

#[test]
fn text_input_spans_wire_canonicalization_validation_and_utf8_clamping() {
    use nativeview_abi::ColorRgba;
    use nativeview_store::FlatResource;

    // Out-of-order + overlapping + empty + over-weight + unknown-flag inputs canonicalize cleanly.
    let mut spans = TextInputSpans::new();
    spans.push(
        TextInputSpan::new(10, 15)
            .with_color(ColorRgba::rgba(0x11, 0x22, 0x33, 0xFF))
            .with_font_weight(1200)
            .italic()
            .underline(),
    );
    spans.push(TextInputSpan::new(5, 5)); // empty -> skipped
    spans.push(TextInputSpan::new(8, 6)); // reversed -> skipped
    spans.push(
        TextInputSpan::new(0, 4)
            .with_background(ColorRgba::rgba(0xAA, 0xBB, 0xCC, 0x40))
            .monospace(),
    );
    // Overlaps 0..4 -> dropped after canonical sort.
    spans.push(TextInputSpan::new(2, 6).strikethrough());
    // Adjacent to 0..4 and before 10..15 -> kept.
    spans.push(TextInputSpan::new(4, 10).with_font_weight(700).strikethrough());

    assert_eq!(spans.len(), 3);
    assert_eq!(spans.as_slice()[0].start_byte, 0);
    assert_eq!(spans.as_slice()[0].end_byte, 4);
    assert!(spans.as_slice()[0].flags.monospace());
    assert_eq!(spans.as_slice()[1].start_byte, 4);
    assert_eq!(spans.as_slice()[1].end_byte, 10);
    assert_eq!(spans.as_slice()[1].font_weight, 700);
    assert!(spans.as_slice()[1].flags.strikethrough());
    assert_eq!(spans.as_slice()[2].start_byte, 10);
    assert_eq!(spans.as_slice()[2].end_byte, 15);
    assert_eq!(spans.as_slice()[2].font_weight, MAX_TEXT_INPUT_SPAN_FONT_WEIGHT);
    assert!(spans.as_slice()[2].flags.italic());
    assert!(spans.as_slice()[2].flags.underline());

    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    assert_eq!(
        words.len(),
        TEXT_INPUT_SPANS_HEADER_WORDS + 3 * TEXT_INPUT_SPAN_ENTRY_WORDS
    );
    assert!(TextInputSpans::validate(&words));

    let view = TextInputSpansView::decode(&words).expect("valid decode");
    assert_eq!(view.len(), 3);
    assert!(!view.is_empty());
    assert_ne!(view.content_hash(), 0);
    let decoded: Vec<TextInputSpan> = view.iter().collect();
    assert_eq!(decoded.as_slice(), spans.as_slice());

    // Tampering with hash, payload, count, overlap, font_weight, or unknown flags fails validation.
    let mut bad_hash = words.clone();
    bad_hash[1] ^= 1;
    assert!(TextInputSpansView::decode(&bad_hash).is_none());

    let mut bad_len = words.clone();
    bad_len.pop();
    assert!(TextInputSpansView::decode(&bad_len).is_none());

    let mut bad_overlap = words.clone();
    bad_overlap[TEXT_INPUT_SPANS_HEADER_WORDS + TEXT_INPUT_SPAN_ENTRY_WORDS] = 3; // < prev_end (4)
    let h = nativeview_hash::xxh64_words(
        &bad_overlap[TEXT_INPUT_SPANS_HEADER_WORDS..],
        TextInputSpans::KIND.0,
    );
    bad_overlap[1] = h as u32;
    bad_overlap[2] = (h >> 32) as u32;
    assert!(TextInputSpansView::decode(&bad_overlap).is_none());

    let mut bad_weight = words.clone();
    bad_weight[TEXT_INPUT_SPANS_HEADER_WORDS + 4] = 1001;
    let h = nativeview_hash::xxh64_words(
        &bad_weight[TEXT_INPUT_SPANS_HEADER_WORDS..],
        TextInputSpans::KIND.0,
    );
    bad_weight[1] = h as u32;
    bad_weight[2] = (h >> 32) as u32;
    assert!(TextInputSpansView::decode(&bad_weight).is_none());

    let mut bad_flags = words.clone();
    bad_flags[TEXT_INPUT_SPANS_HEADER_WORDS + 4] = (1u32 << 16) << 4; // unknown bit 4
    let h = nativeview_hash::xxh64_words(
        &bad_flags[TEXT_INPUT_SPANS_HEADER_WORDS..],
        TextInputSpans::KIND.0,
    );
    bad_flags[1] = h as u32;
    bad_flags[2] = (h >> 32) as u32;
    assert!(TextInputSpansView::decode(&bad_flags).is_none());

    // MAX_TEXT_INPUT_SPANS cap enforced cleanly.
    let too_many = TextInputSpans::from_spans(
        (0..(MAX_TEXT_INPUT_SPANS as u32 + 32)).map(|i| TextInputSpan::new(i * 2, i * 2 + 1)),
    );
    assert_eq!(too_many.len(), MAX_TEXT_INPUT_SPANS);

    // UTF-8 char-boundary safe clamping on multibyte emoji & CJK.
    let sample = "🚀你好a"; // 🚀 = 0..4, 你 = 4..7, 好 = 7..10, a = 10..11
    assert_eq!(clamp_span_to_text(TextInputSpan::new(0, 4), sample), Some((0, 4)));
    assert_eq!(clamp_span_to_text(TextInputSpan::new(1, 3), sample), None);
    assert_eq!(clamp_span_to_text(TextInputSpan::new(1, 7), sample), Some((4, 7)));
    assert_eq!(clamp_span_to_text(TextInputSpan::new(5, 9), sample), None);
    assert_eq!(clamp_span_to_text(TextInputSpan::new(7, 999), sample), Some((7, 11)));
    assert_eq!(clamp_span_to_text(TextInputSpan::new(99, 120), sample), None);

    // NodeStore Res<TextInputSpans> roundtrip.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextInput>(n)
            .value("Hello **world**")
            .spans(Some(&spans));
        tx.commit_into(&mut changes);
        n
    };
    let row = store.try_row::<TextInput>(node).expect("row");
    assert_ne!(row.spans(), ResourceId::NONE);
    let stored = store
        .resource::<TextInputSpans>(row.spans())
        .expect("stored spans resource");
    assert_eq!(stored.len(), 3);
    assert_eq!(stored.content_hash(), view.content_hash());
}

#[test]
fn text_input_spans_decode_iter_and_clamp_allocate_zero_times() {
    use nativeview_abi::ColorRgba;
    use nativeview_store::FlatResource;

    let mut spans = TextInputSpans::with_capacity(8);
    spans.push(
        TextInputSpan::new(0, 4)
            .with_color(ColorRgba::rgba(37, 99, 235, 255))
            .with_font_weight(700),
    );
    spans.push(
        TextInputSpan::new(5, 11)
            .with_background(ColorRgba::rgba(226, 232, 240, 255))
            .monospace()
            .italic(),
    );
    spans.push(TextInputSpan::new(12, 16).underline().strikethrough());

    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    let sample = "🚀ab `code` 🎉z";

    let (_, allocs) = count_allocs(|| {
        for _ in 0..128 {
            let view = TextInputSpansView::decode(&words).expect("valid");
            let mut acc = view.content_hash();
            for span in view.iter() {
                if let Some((s, e)) = clamp_span_to_text(span, sample) {
                    acc = acc.wrapping_add((s ^ e) as u64);
                }
            }
            std::hint::black_box(acc);
        }
    });
    assert_eq!(
        allocs, 0,
        "TextInputSpansView::decode + iter + clamp_span_to_text must allocate 0 times"
    );
}

#[test]
fn text_input_span_alpha_zero_inherits_and_policy_includes_wire_layout_constants() {
    // Non-zero RGB with alpha == 0 must be treated as None/inherit consistently.
    let transparent_rgb = TextInputSpan {
        start_byte: 0,
        end_byte: 4,
        color_rgba: 0x00_FF_80_40,
        background_rgba: 0x00_10_20_30,
        font_weight: 0,
        flags: TextInputSpanFlags::EMPTY,
    };
    assert_eq!(transparent_rgb.color(), None);
    assert_eq!(transparent_rgb.background(), None);
    assert!(!transparent_rgb.has_style());

    // Canonicalizing via TextInputSpans::push normalizes alpha == 0 channels to 0.
    let mut spans = TextInputSpans::new();
    spans.push(transparent_rgb);
    assert_eq!(spans.as_slice()[0].color_rgba, 0);
    assert_eq!(spans.as_slice()[0].background_rgba, 0);

    let names: Vec<&str> = TEXT_INPUT_SPANS_POLICY.constants.iter().map(|c| c.name).collect();
    assert!(names.contains(&"TEXT_INPUT_SPANS_HEADER_WORDS"), "{names:?}");
    assert!(names.contains(&"TEXT_INPUT_SPAN_ENTRY_WORDS"), "{names:?}");
    assert!(names.contains(&"MAX_TEXT_INPUT_SPAN_FONT_WEIGHT"), "{names:?}");
}

#[test]
fn text_selection_utf8_utf16_clamping_and_zero_alloc() {
    let s = "a🚀你b"; // 'a'(0..1/0..1), '🚀'(1..5/1..3), '你'(5..8/3..4), 'b'(8..9/4..5)
    assert_eq!(utf8_byte_to_utf16_offset(s, 0), 0);
    assert_eq!(utf8_byte_to_utf16_offset(s, 1), 1);
    assert_eq!(utf8_byte_to_utf16_offset(s, 2), 1);
    assert_eq!(utf8_byte_to_utf16_offset(s, 5), 3);
    assert_eq!(utf8_byte_to_utf16_offset(s, 8), 4);
    assert_eq!(utf8_byte_to_utf16_offset(s, 9), 5);
    assert_eq!(utf8_byte_to_utf16_offset(s, 99), 5);
    assert_eq!(utf16_offset_to_utf8_byte(s, 0), 0);
    assert_eq!(utf16_offset_to_utf8_byte(s, 1), 1);
    assert_eq!(utf16_offset_to_utf8_byte(s, 2), 1);
    assert_eq!(utf16_offset_to_utf8_byte(s, 3), 5);
    assert_eq!(utf16_offset_to_utf8_byte(s, 4), 8);
    assert_eq!(utf16_offset_to_utf8_byte(s, 5), 9);
    assert_eq!(utf16_offset_to_utf8_byte(s, 99), 9);
    let sel = TextSelection::new(7, 3).clamp(s);
    assert_eq!(sel, TextSelection::new(5, 1));
    assert_eq!(sel.ordered(), (1, 5));
    assert_eq!(sel.caret(), 1);
    assert!(!sel.is_collapsed());
    let (_, allocs) = count_allocs(|| {
        let mut acc = 0usize;
        for off in 0..=12 {
            let u16_off = utf8_byte_to_utf16_offset(s, off);
            let u8_off = utf16_offset_to_utf8_byte(s, u16_off);
            let clamped = TextSelection::new(off as u32, u8_off as u32).clamp(s);
            acc = acc.wrapping_add((clamped.anchor ^ clamped.focus) as usize);
        }
        std::hint::black_box(acc);
    });
    assert_eq!(allocs, 0, "selection UTF-8/UTF-16 conversions & clamping must allocate 0 times");
}

