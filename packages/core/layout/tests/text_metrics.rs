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
