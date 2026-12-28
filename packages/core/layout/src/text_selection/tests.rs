use nativeview_abi::ColorRgba;
use nativeview_store::{FlatResource, ValidatedWords};

use super::*;
use crate::text_layout::{TextCluster, TextLayout, TextLine};

fn sample_bidi_layout() -> (String, TextLayout) {
    // Line 0: "Hi של" (LTR "Hi " + RTL "של"), Line 1: empty line, Line 2: "end"
    let text = "Hi של\n\nend".to_owned();
    let rtl_start = "Hi ".len();
    let rtl_end = "Hi של".len();
    let end_start = "Hi של\n\n".len();
    let layout = TextLayout {
        lines: vec![
            TextLine { start: 0, end: rtl_end, y: 0.0, height: 20.0, rtl: false, clusters: 0..3 },
            TextLine { start: rtl_end + 1, end: rtl_end + 1, y: 20.0, height: 20.0, rtl: false, clusters: 3..3 },
            TextLine { start: end_start, end: text.len(), y: 40.0, height: 20.0, rtl: false, clusters: 3..4 },
        ],
        clusters: vec![
            TextCluster { start: 0, end: 2, x: 0.0, width: 16.0, rtl: false },
            TextCluster { start: 2, end: rtl_start, x: 16.0, width: 6.0, rtl: false },
            TextCluster { start: rtl_start, end: rtl_end, x: 40.0, width: 24.0, rtl: true },
            TextCluster { start: end_start, end: text.len(), x: 0.0, width: 27.0, rtl: false },
        ],
        cells: false,
    };
    (text, layout)
}

#[test]
fn highlights_flat_resource_roundtrip_and_validation() {
    let src = TextHighlights::new(vec![
        TextHighlightSpan::selection(2, 10, true, true, false),
        TextHighlightSpan::find_match(12, 16, false, true),
        TextHighlightSpan::find_match(20, 24, true, true),
    ]);
    let mut words = Vec::new();
    assert!(src.write_words(&mut words));
    assert!(TextHighlights::validate(&words));
    let validated = ValidatedWords::<TextHighlights>::try_new(&words).expect("valid");
    let view = TextHighlights::view(validated);
    assert_eq!(view.len(), 3);
    let decoded: Vec<_> = view.iter().collect();
    assert_eq!(decoded, src.spans);
    assert!(decoded[0].show_start_handle());
    assert!(decoded[0].show_end_handle());
    assert!(!decoded[0].is_dark());
    assert_eq!(decoded[1].kind, TextHighlightKind::FindPassive);
    assert_eq!(decoded[2].kind, TextHighlightKind::FindActive);

    let mut bad_kind = words.clone();
    bad_kind[3] = 99;
    assert!(!TextHighlights::validate(&bad_kind));
    assert!(!TextHighlights::validate(&words[..2]));
    assert!(!TextHighlights::validate(&[]));
}

#[test]
fn selection_geometry_multiline_bidi_empty_line_and_handles() {
    let (text, layout) = sample_bidi_layout();
    let geom = layout.selection_geometry(&text, 0..text.len(), true, true);
    assert_eq!(geom.rects.len(), 4);
    assert_eq!(geom.rects[0].x, 0.0);
    assert_eq!(geom.rects[0].width, 22.0);
    assert_eq!(geom.rects[1].x, 40.0);
    assert_eq!(geom.rects[1].width, 24.0);
    assert_eq!(geom.rects[2].y, 20.0);
    assert!(geom.rects[2].width >= 5.0);
    assert_eq!(geom.rects[3].y, 40.0);
    assert_eq!(geom.rects[3].width, 27.0);

    let sh = geom.start_handle.expect("start handle");
    let eh = geom.end_handle.expect("end handle");
    assert_eq!(sh.x, 0.0);
    assert_eq!(sh.knob_cy, -SELECTION_HANDLE_KNOB_RADIUS);
    assert!(!sh.rtl);
    assert_eq!(eh.x, 27.0);
    assert_eq!(eh.knob_cy, 60.0 + SELECTION_HANDLE_KNOB_RADIUS);
    assert!(!eh.rtl);
    assert!(hit_test_selection_handle(&sh, 2.0, -4.0));
    assert!(!hit_test_selection_handle(&sh, 80.0, 80.0));

    // Pure RTL selection places start handle on right edge and end handle on left edge.
    let rtl_start = "Hi ".len();
    let rtl_end = "Hi של".len();
    let rtl_geom = layout.selection_geometry(&text, rtl_start..rtl_end, true, true);
    assert_eq!(rtl_geom.rects.len(), 1);
    let rsh = rtl_geom.start_handle.expect("rtl start");
    let reh = rtl_geom.end_handle.expect("rtl end");
    assert!(rsh.rtl);
    assert!(reh.rtl);
    assert_eq!(rsh.x, 64.0);
    assert_eq!(reh.x, 40.0);

    // Mixed LTR->RTL on a single line anchors start at LTR left (0.0) and end at RTL left (40.0).
    let mixed = layout.selection_geometry(&text, 0..rtl_end, true, true);
    let msh = mixed.start_handle.expect("mixed start");
    let meh = mixed.end_handle.expect("mixed end");
    assert!(!msh.rtl);
    assert_eq!(msh.x, 0.0);
    assert!(meh.rtl);
    assert_eq!(meh.x, 40.0);
}

#[test]
fn selection_geometry_into_reuses_buffer_with_zero_allocs() {
    let (text, layout) = sample_bidi_layout();
    let mut buf = Vec::with_capacity(8);
    let _ = layout.selection_geometry_into(&text, 0..text.len(), true, true, &mut buf);
    let cap_before = buf.capacity();
    let ptr_before = buf.as_ptr();
    let (sh, eh) = layout.selection_geometry_into(&text, 0..text.len(), true, true, &mut buf);
    assert!(sh.is_some() && eh.is_some());
    assert_eq!(buf.capacity(), cap_before);
    assert_eq!(buf.as_ptr(), ptr_before);
}

#[test]
fn light_dark_highlight_palette_and_override() {
    let light_sel = resolve_highlight_color(TextHighlightKind::Selection, 0, false);
    let dark_sel = resolve_highlight_color(TextHighlightKind::Selection, 0, true);
    assert_ne!(light_sel, dark_sel);
    assert!(dark_sel.a > light_sel.a);
    let passive = resolve_highlight_color(TextHighlightKind::FindPassive, 0, false);
    let active = resolve_highlight_color(TextHighlightKind::FindActive, 0, false);
    assert_ne!(passive, active);
    let custom = ColorRgba::rgba(12, 34, 56, 200);
    assert_eq!(
        resolve_highlight_color(TextHighlightKind::Selection, custom.to_u32(), true),
        custom
    );
}

#[test]
fn keyboard_step_selection_offset_grapheme_word_and_lines() {
    let s = "Hello world\nSecond line";
    assert_eq!(step_selection_offset(s, None, 0, 1, SelectionMoveUnit::Grapheme), 1);
    assert_eq!(step_selection_offset(s, None, 0, 1, SelectionMoveUnit::Word), 5);
    assert_eq!(step_selection_offset(s, None, 5, 1, SelectionMoveUnit::Word), 11);
    assert_eq!(step_selection_offset(s, None, 11, -1, SelectionMoveUnit::Word), 6);
    assert_eq!(step_selection_offset(s, None, 3, 1, SelectionMoveUnit::Line), 15);
    assert_eq!(step_selection_offset(s, None, 15, -1, SelectionMoveUnit::Line), 3);
    assert_eq!(step_selection_offset(s, None, 3, 1, SelectionMoveUnit::LineBoundary), 11);
    assert_eq!(step_selection_offset(s, None, 15, -1, SelectionMoveUnit::LineBoundary), 12);

    // UAX #29 regional-indicator flag pairs & ZWJ emoji never split mid-cluster.
    let flags = "A🇩🇪B👨‍👩‍👧C";
    let p1 = step_selection_offset(flags, None, 0, 1, SelectionMoveUnit::Grapheme);
    assert_eq!(&flags[..p1], "A");
    let p2 = step_selection_offset(flags, None, p1, 1, SelectionMoveUnit::Grapheme);
    assert_eq!(&flags[p1..p2], "🇩🇪");
    let p3 = step_selection_offset(flags, None, p2, 1, SelectionMoveUnit::Grapheme);
    assert_eq!(&flags[p2..p3], "B");
    let p4 = step_selection_offset(flags, None, p3, 1, SelectionMoveUnit::Grapheme);
    assert_eq!(&flags[p3..p4], "👨‍👩‍👧");
    assert_eq!(step_selection_offset(flags, None, p2, -1, SelectionMoveUnit::Grapheme), p1);
    assert_eq!(step_selection_offset(flags, None, p4, -1, SelectionMoveUnit::Grapheme), p3);
}
