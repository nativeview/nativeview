//! Zero-allocation steady-state guard for `CosmicTextEngine::measure_text` cache hits.

nativeview_test_support::install_counting_allocator!();

use std::hint::black_box;

use nativeview_text::CosmicTextEngine;

#[test]
fn measure_text_cache_hit_is_zero_alloc() {
    let engine = CosmicTextEngine::new_without_system_fonts();
    let sample = "Native View Engine shapes and caches paragraphs deterministically.";

    // Prewarm the measure cache once.
    let expected = engine.measure_text(sample, 15.0, Some(320.0));

    let (got, allocs) = nativeview_test_support::count_allocs(|| {
        engine.measure_text(black_box(sample), black_box(15.0), black_box(Some(320.0)))
    });
    assert_eq!(got, expected);
    assert_eq!(allocs, 0, "CosmicTextEngine::measure_text warm cache hit must allocate 0 bytes");
}
