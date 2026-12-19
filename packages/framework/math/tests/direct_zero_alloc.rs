//! Zero-allocation steady-state wire dispatch guard and functional wire round-trip tests for
//! `nativeview-math`'s `impl = "rust", stateless = true` Direct-FFI dispatcher.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_math::spec::wire::dispatch_math_wire;
use nativeview_math::spec::{
    MathDiagnostic, MathDiagnosticSeverity, MathDisplayMode, MathSvgConfig, RenderedMathSvg,
    NV_MOD_MATH_METHOD_TEX_TO_SPOKEN_TEXT, NV_MOD_MATH_METHOD_TEX_TO_SVG,
    NV_MOD_MATH_METHOD_VALIDATE_TEX,
};
use nativeview_math::DirectMathEngine;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn direct_math_wire_dispatch_round_trip_and_zero_alloc_guard() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive probe: verify CountingAlloc detects an intentional heap allocation.
    let (_, probe_allocs) = count_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        black_box(v.capacity())
    });
    assert!(
        probe_allocs > 0,
        "positive probe failed: expected CountingAlloc > 0, got {probe_allocs}"
    );

    // 1. Zero-allocation wire dispatch guard on borrowed raw-string requests (`validate_tex` &
    //    `tex_to_spoken_text` with empty/whitespace input): proves wire decode, dispatch, and
    //    reply encoding add 0 heap allocations.
    let mut empty_diags_count = usize::MAX;
    let (_, allocs_validate) = count_allocs(|| {
        dispatch_math_wire::<DirectMathEngine>(
            NV_MOD_MATH_METHOD_VALIDATE_TEX,
            b"   ",
            |reply| {
                let mut r = ByteReader::new(reply);
                empty_diags_count = r.read_u32().unwrap() as usize;
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_validate, 0, "validate_tex wire dispatch must allocate 0 times on empty input");
    assert_eq!(empty_diags_count, 0);

    let mut spoken_len = usize::MAX;
    let (_, allocs_spoken) = count_allocs(|| {
        dispatch_math_wire::<DirectMathEngine>(
            NV_MOD_MATH_METHOD_TEX_TO_SPOKEN_TEXT,
            b"",
            |reply| {
                spoken_len = reply.len();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_spoken, 0, "tex_to_spoken_text wire dispatch must allocate 0 times on empty input");
    assert_eq!(spoken_len, 0);

    // 2. tex_to_svg full wire round-trip (quadratic formula).
    let mut w = ByteWriter::new();
    let tex = r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}";
    tex.encode(&mut w).unwrap();
    MathSvgConfig {
        display: MathDisplayMode::Display,
        font_size: 20.0,
        color: "#1e293b".to_owned(),
        padding: 4.0,
    }
    .encode(&mut w)
    .unwrap();

    let mut rendered: Option<RenderedMathSvg> = None;
    dispatch_math_wire::<DirectMathEngine>(
        NV_MOD_MATH_METHOD_TEX_TO_SVG,
        w.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            rendered = Some(RenderedMathSvg::decode(&mut r).unwrap());
            r.finish().unwrap();
        },
    )
    .unwrap();
    let rendered = rendered.expect("tex_to_svg reply");
    assert!(rendered.svg.starts_with("<svg "));
    assert!(rendered.svg.ends_with("</svg>"));
    assert!(rendered.width > 0.0 && rendered.height > 0.0 && rendered.baseline > 0.0);
    assert!(rendered.spoken.contains("square root of"));
    assert!(rendered.spoken.contains("plus or minus"));
    assert!(rendered.diagnostics.is_empty());

    // 3. tex_to_spoken_text wire round-trip (single String = raw UTF-8 bytes).
    let mut spoken = String::new();
    dispatch_math_wire::<DirectMathEngine>(
        NV_MOD_MATH_METHOD_TEX_TO_SPOKEN_TEXT,
        br"e^{i\pi} + 1 = 0",
        |reply| {
            spoken = core::str::from_utf8(reply).unwrap().to_owned();
        },
    )
    .unwrap();
    assert!(spoken.contains("pi"), "got: {spoken}");

    // 4. validate_tex wire round-trip on valid and malformed LaTeX.
    let mut valid_diags: Vec<MathDiagnostic> = vec![];
    dispatch_math_wire::<DirectMathEngine>(
        NV_MOD_MATH_METHOD_VALIDATE_TEX,
        br"\sum_{i=1}^{n} i^2",
        |reply| {
            let mut r = ByteReader::new(reply);
            valid_diags = Vec::<MathDiagnostic>::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert!(valid_diags.is_empty());

    let mut bad_diags: Vec<MathDiagnostic> = vec![];
    dispatch_math_wire::<DirectMathEngine>(
        NV_MOD_MATH_METHOD_VALIDATE_TEX,
        br"\frac{1",
        |reply| {
            let mut r = ByteReader::new(reply);
            bad_diags = Vec::<MathDiagnostic>::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert!(!bad_diags.is_empty());
    assert!(bad_diags
        .iter()
        .any(|d| d.severity == MathDiagnosticSeverity::Error || d.severity == MathDiagnosticSeverity::Warning));

    // 5. Malformed wire payload & unknown method rejection.
    assert!(
        dispatch_math_wire::<DirectMathEngine>(
            NV_MOD_MATH_METHOD_TEX_TO_SVG,
            &[0xFF, 0xFF],
            |_| unreachable!(),
        )
        .is_err()
    );
    assert!(dispatch_math_wire::<DirectMathEngine>(9999, &[], |_| unreachable!()).is_err());
}
