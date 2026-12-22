//! Zero-allocation guard for [`CosmicTextEngine::glyph_outline`] and
//! [`CosmicTextEngine::glyph_outline_scaled`] cache hits using `CountingAlloc`.

use std::hint::black_box;

use nativeview_test_support::{count_allocs, CountingAlloc};
use nativeview_text::{CosmicTextEngine, OutlineCommand, ShapedRuns, TextAlign};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn glyph_outline_cache_hit_allocates_zero_bytes() {
    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| {
        let v: Vec<u8> = black_box(vec![7u8; 64]);
        black_box(v);
    });
    assert!(probe >= 1, "CountingAlloc positive control must detect heap allocation");

    let engine = CosmicTextEngine::shared();
    assert!(engine.has_system_fonts(), "expected host system fonts");

    let mut runs = ShapedRuns::default();
    assert!(engine.shape_runs("NativeView 0123", 24.0, 600, TextAlign::Left, None, 0.0, &mut runs));
    assert!(!runs.glyphs.is_empty());

    let glyph = runs
        .glyphs
        .iter()
        .find(|g| g.glyph_id != 0)
        .expect("non-.notdef glyph");

    // Cold lookup extracts outline via skrifa and populates the cache.
    let (cold, cold_scale) = engine
        .glyph_outline_scaled(glyph.font_id, glyph.glyph_id, 24.0, 600, &[])
        .expect("vector outline for Latin glyph");
    assert!(cold.units_per_em > 0);
    assert!(cold_scale > 0.0);
    assert!(
        cold.commands.iter().any(|c| matches!(c, OutlineCommand::MoveTo { .. })),
        "expected non-empty vector contour commands"
    );
    assert!(engine.outline_cache_len() >= 1);

    // Warm cache hit must perform zero heap allocations across repeated lookups and font sizes.
    let ((), allocs) = count_allocs(|| {
        for size in [12.0f32, 16.0, 24.0, 36.0, 48.0] {
            let (hit, scale) = engine
                .glyph_outline_scaled(glyph.font_id, glyph.glyph_id, size, 600, &[])
                .expect("cached outline hit");
            assert_eq!(hit.key, cold.key);
            assert_eq!(hit.units_per_em, cold.units_per_em);
            assert!((scale - size / f32::from(cold.units_per_em)).abs() < 1e-6);
            black_box(hit);
        }
    });
    assert_eq!(
        allocs, 0,
        "glyph_outline_scaled cache hit must allocate 0 times, got {allocs}"
    );
}
