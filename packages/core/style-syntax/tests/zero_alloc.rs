//! `CountingAlloc` zero-allocation proofs for `nativeview-style-syntax`:
//! proves static variant/color classification, deterministic `XXH64` hashing, whitespace
//! tokenization, line/col lookup, and bounded edit-distance matching perform **0 heap allocations**.

nativeview_test_support::install_counting_allocator!();

use nativeview_style_syntax::{
    bounded_edit_distance, classify_static_color, classify_static_variant, closest_match,
    hash_style_key, iter_whitespace_tokens, line_col_at, ColorValue, InteractiveVariant,
    PaletteFamily, PaletteShade, SemanticColor, Variant, KNOWN_UTILITIES, KNOWN_VARIANTS,
};
use nativeview_test_support::measure_allocs;

#[test]
fn static_classifiers_hashing_and_edit_distance_are_zero_alloc() {
    let ((hash, tok_count, sug_v, sug_u, lc), stats) = measure_allocs(|| {
        let mut h = 0u64;
        let mut count = 0usize;
        for _ in 0..50 {
            h ^= hash_style_key("dark:md:group-hover:bg-primary/80 ios:pt-safe");
            for (tok, _) in iter_whitespace_tokens("flex items-center gap-4 p-4 bg-primary/80") {
                count += tok.len();
            }
            assert_eq!(
                classify_static_variant("hover"),
                Some(Variant::Interactive(InteractiveVariant::Hover))
            );
            assert_eq!(
                classify_static_color("primary"),
                Some(ColorValue::Semantic(SemanticColor::Primary))
            );
            assert_eq!(
                classify_static_color("slate-500"),
                Some(ColorValue::Palette {
                    family: PaletteFamily::Slate,
                    shade: PaletteShade::S500,
                })
            );
            assert_eq!(bounded_edit_distance("hovre", "hover", 2), Some(1));
        }
        let sv = closest_match("hovre", KNOWN_VARIANTS);
        let su = closest_match("item-center", KNOWN_UTILITIES);
        let pos = line_col_at("@theme {\n  --color-primary: #fff;\n}", 20);
        (h, count, sv, su, pos)
    });

    assert_eq!(hash, 0); // XORed even number (50) of identical hashes
    assert!(tok_count > 0);
    assert_eq!(sug_v, Some("hover"));
    assert_eq!(sug_u, Some("items-center"));
    assert_eq!(lc.line, 2);
    assert_eq!(
        stats.allocs, 0,
        "static classifiers, hashing, and bounded edit distance must perform 0 heap allocations, got {stats:?}"
    );
}
