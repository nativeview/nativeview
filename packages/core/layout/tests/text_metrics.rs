//! Zero-alloc and round-trip tests for [`TextMeasurer::measure_metrics`],
//! [`TextMeasurer::caret_rect`], and [`TextMeasurer::hit_test_offset`].

use std::sync::Arc;

use nativeview_layout::{HeuristicTextMeasurer, TextMeasurer, TextStyle};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[test]
fn heuristic_metrics_caret_and_hit_test_roundtrip_and_zero_alloc() {
    let m = HeuristicTextMeasurer;
    let style = TextStyle::sized(20.0);

    let empty = m.measure_metrics("", &style, None);
    assert_eq!(empty.line_count, 0);
    assert_eq!(empty.first_baseline, 0.0);
    assert_eq!(empty.last_baseline, 0.0);

    let multi = m.measure_metrics("Hello\nWorld", &style, None);
    assert_eq!(multi.line_count, 2);
    assert!(multi.first_baseline > 0.0 && multi.first_baseline < multi.last_baseline);
    assert!(multi.last_baseline < multi.height);

    // Caret and hit-test round-trip across ASCII and multibyte UTF-8.
    let sample = "Café\nWorld";
    for (byte_idx, ch) in sample.char_indices() {
        let caret = m.caret_rect(sample, &style, None, byte_idx);
        assert!(caret.height > 0.0);
        let hit = m.hit_test_offset(sample, &style, None, caret.x + 0.5, caret.y + caret.height * 0.5);
        assert_eq!(hit.byte_offset, byte_idx, "round-trip failed at byte {byte_idx}");
        assert_eq!(hit.trailing, ch == '\n');
    }
    // Mid-char byte offset clamps safely to a valid UTF-8 boundary.
    let mid = m.caret_rect("Café", &style, None, 4); // inside 'é' (bytes 3..5)
    let exact = m.caret_rect("Café", &style, None, 3);
    assert_eq!(mid, exact);

    // Arc<dyn TextMeasurer> forwards all three methods with 0 heap allocations.
    let boxed: Arc<dyn TextMeasurer> = Arc::new(HeuristicTextMeasurer);
    let (_, stats) = measure_allocs(|| {
        for _ in 0..64 {
            let tm = boxed.measure_metrics(sample, &style, Some(120.0));
            assert!(tm.line_count >= 2);
            let cr = boxed.caret_rect(sample, &style, Some(120.0), 6);
            assert!(cr.height > 0.0);
            let hp = boxed.hit_test_offset(sample, &style, Some(120.0), cr.x + 1.0, cr.y + 4.0);
            assert!(sample.is_char_boundary(hp.byte_offset));
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "HeuristicTextMeasurer metrics/caret/hit_test must perform 0 heap allocs, got {stats:?}"
    );
}

#[test]
fn heuristic_handles_wrapping_crlf_max_lines_zero_font_size_and_zero_char_width() {
    let m = HeuristicTextMeasurer;

    // 1. font_size == 0.0 returns zeroed metrics, caret, and hit position.
    let zero_fs = TextStyle::sized(0.0);
    assert_eq!(m.measure_metrics("Hello", &zero_fs, None), nativeview_layout::TextMetrics::default());
    assert_eq!(m.caret_rect("Hello", &zero_fs, None, 3), nativeview_layout::CaretRect::default());
    assert_eq!(
        m.hit_test_offset("Hello", &zero_fs, None, 10.0, 5.0),
        nativeview_layout::TextHitPosition::default()
    );

    // 2. char_w == 0.0 (huge negative letter_spacing) clamps hit-test to line start `0`.
    let zero_cw = TextStyle {
        font_size: 16.0,
        letter_spacing: -100.0,
        ..TextStyle::default()
    };
    let hit_zero_cw = m.hit_test_offset("abcdef", &zero_cw, None, 50.0, 4.0);
    assert_eq!(hit_zero_cw.byte_offset, 0);
    assert!(!hit_zero_cw.trailing);

    // 3. Soft wrapping: width fits 4 chars per line at font_size=20 (char_w=11.6, max_width=48.0).
    let style = TextStyle::sized(20.0);
    let wrapped = "abcdefgh";
    let c0 = m.caret_rect(wrapped, &style, Some(48.0), 0);
    let c4 = m.caret_rect(wrapped, &style, Some(48.0), 4);
    let c5 = m.caret_rect(wrapped, &style, Some(48.0), 5);
    assert_eq!(c0.y, 0.0);
    assert_eq!(c4.y, 0.0);
    assert!(c5.y > c0.y, "byte 5 must wrap onto line 1: c0={c0:?}, c5={c5:?}");
    // Clicking past the right edge of visual line 0 returns byte 4 (line 0 end), NOT 8 (end of text).
    let hit_line0_end = m.hit_test_offset(wrapped, &style, Some(48.0), 500.0, c0.height * 0.5);
    assert_eq!(hit_line0_end.byte_offset, 4);
    assert!(hit_line0_end.trailing);

    // 4. CRLF (`\r\n`) and standalone `\r` count as single line breaks.
    let crlf = "ab\r\ncd\ref";
    let c_ab_end = m.caret_rect(crlf, &style, None, 2);
    let c_cd_start = m.caret_rect(crlf, &style, None, 4);
    let c_ef_start = m.caret_rect(crlf, &style, None, 7);
    assert_eq!(c_ab_end.y, 0.0);
    assert!((c_cd_start.y - c_ab_end.height).abs() < 0.01 && c_cd_start.x == 0.0);
    assert!((c_ef_start.y - 2.0 * c_ab_end.height).abs() < 0.01 && c_ef_start.x == 0.0);
    let hit_cd = m.hit_test_offset(crlf, &style, None, 0.5, c_cd_start.y + 4.0);
    assert_eq!(hit_cd.byte_offset, 4);

    // 5. max_lines clamps caret x & y to the last visible line (never accumulates clipped lines).
    let clamped = TextStyle {
        font_size: 20.0,
        max_lines: 1,
        ..TextStyle::default()
    };
    let line0_end = m.caret_rect("ab\ncdefgh", &clamped, None, 2);
    let clipped = m.caret_rect("ab\ncdefgh", &clamped, None, 9);
    assert_eq!(clipped, line0_end, "max_lines=1 caret must stop at end of line 0");
    let hit_below = m.hit_test_offset("ab\ncdefgh", &clamped, None, 500.0, 200.0);
    assert_eq!(hit_below.byte_offset, 2);
}
