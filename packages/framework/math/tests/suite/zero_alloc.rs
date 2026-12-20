//! Zero-allocation heap guards for `nativeview-math` hot lookup and reusable-buffer paths.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_math::{
    MathLayoutConfig, MathSvgConfig, layout_math, lookup_big_op, lookup_symbol,
    math_to_spoken_text_into, parse_math, render_math_box_svg_into, spoken_for_glyph,
    validate_color,
};
use nativeview_test_support::count_allocs;

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn symbol_lookups_and_warm_buffer_speech_svg_perform_zero_allocations() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive probe: verify CountingAlloc detects an intentional heap allocation.
    let (_, probe_allocs) = count_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        black_box(v.capacity())
    });
    assert!(
        probe_allocs > 0,
        "positive probe failed: Vec allocation must increment CountingAlloc (got {probe_allocs})"
    );

    let parsed = parse_math(
        r"\sum_{i=1}^{n} \frac{-b \pm \sqrt{b^2 - 4ac}}{2a} + \int_0^\infty f''''(x)^2\,dx + \left[0, 1\right) + \begin{cases} a & b & c \end{cases}",
    );
    let laid = layout_math(&parsed.ast, &MathLayoutConfig::default());
    let svg_cfg = MathSvgConfig::default();

    let mut speech_buf = String::with_capacity(1024);
    math_to_spoken_text_into(&parsed.ast, &mut speech_buf);
    let mut svg_buf = String::with_capacity(32 * 1024);
    render_math_box_svg_into(&laid, &speech_buf, &svg_cfg, &mut svg_buf);

    let (_, lookup_allocs) = count_allocs(|| {
        for _ in 0..64 {
            black_box(lookup_symbol("alpha"));
            black_box(lookup_symbol("varepsilon"));
            black_box(lookup_symbol("Longleftrightarrow"));
            black_box(lookup_big_op("sum"));
            black_box(lookup_big_op("int"));
            black_box(spoken_for_glyph("±"));
            black_box(validate_color("#1d4ed8"));
            black_box(validate_color("crimson"));
        }
    });
    assert_eq!(
        lookup_allocs, 0,
        "symbol/color lookups must allocate 0 times"
    );

    let (speech_len, speech_allocs) = count_allocs(|| {
        math_to_spoken_text_into(&parsed.ast, &mut speech_buf);
        black_box(speech_buf.len())
    });
    assert!(speech_len > 0);
    assert_eq!(
        speech_allocs, 0,
        "warm math_to_spoken_text_into must allocate 0 times"
    );

    let (svg_len, svg_allocs) = count_allocs(|| {
        render_math_box_svg_into(&laid, &speech_buf, &svg_cfg, &mut svg_buf);
        black_box(svg_buf.len())
    });
    assert!(svg_len > 0);
    assert_eq!(
        svg_allocs, 0,
        "warm render_math_box_svg_into must allocate 0 times"
    );
}
