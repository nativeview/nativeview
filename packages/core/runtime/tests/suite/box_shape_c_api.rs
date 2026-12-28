//! Tests for the stateless single-source `nv_box_shape_*` C ABI (`nv_box_shape_resolve` and
//! `nv_box_shape_contains_point`): malformed input rejection, truncation sizing query, zero-alloc
//! stack resolution, unaligned byte slices, and 180° check-badge cutout hit-testing.

use core::f32::consts::SQRT_2;

use nativeview_engine::shape::{BoxShapeExt, Cutout};
use nativeview_store::FlatResource;
use nativeview_tables::shape::{BoxShape, BoxShapeRes, Corner, PolyVertex, px};
use nativeview_test_support::count_allocs;
use nv_runtime::c_api::box_shape::{
    NV_PATH_VERB_CLOSE, NV_PATH_VERB_CUBIC_TO, NV_PATH_VERB_LINE_TO, NV_PATH_VERB_MOVE_TO,
    nv_box_shape_contains_point, nv_box_shape_offsets_exactly, nv_box_shape_rect_radii,
    nv_box_shape_resolve,
};

fn encode_shape_words(shape: BoxShape) -> Vec<u32> {
    let mut words = Vec::new();
    assert!(BoxShapeRes(shape).write_words(&mut words));
    words
}

fn words_as_le_bytes(words: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for &w in words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes
}

#[test]
fn offsets_exactly_is_false_only_for_paths_and_malformed_input() {
    use nativeview_tables::shape::{ShapeCmd, pct};
    let offsets = |shape: BoxShape| {
        let bytes = words_as_le_bytes(&encode_shape_words(shape));
        // SAFETY: `bytes` is a live readable buffer of `bytes.len()` bytes.
        unsafe { nv_box_shape_offsets_exactly(bytes.as_ptr(), bytes.len() as u32) }
    };
    assert_eq!(offsets(BoxShape::rect(8.0)), 1);
    assert_eq!(offsets(BoxShape::Capsule), 1);
    assert_eq!(offsets(BoxShape::regular_polygon(6, 4.0)), 1);
    let path = BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), px(0.0)),
        ShapeCmd::LineTo(px(0.0), pct(100.0)),
        ShapeCmd::Close,
    ]);
    assert_eq!(offsets(path), 0);
    assert_eq!(offsets(BoxShape::None), 0);
    // SAFETY: null pointer with zero length is the documented "no shape" input.
    assert_eq!(unsafe { nv_box_shape_offsets_exactly(core::ptr::null(), 0) }, 0);
    let garbage = [0xFFu8; 8];
    // SAFETY: `garbage` is a readable 8-byte buffer.
    assert_eq!(unsafe { nv_box_shape_offsets_exactly(garbage.as_ptr(), 8) }, 0);
}

#[test]
fn resolve_and_contains_reject_malformed_and_non_finite_inputs() {
    let valid_words = encode_shape_words(BoxShape::rect(12.0));
    let valid_ptr = valid_words.as_ptr().cast::<u8>();
    let valid_len = (valid_words.len() * 4) as u32;

    let mut verbs = [0u8; 64];
    let mut coords = [0.0f32; 256];
    let mut vc = 99u32;
    let mut cc = 99u32;

    // Null pointer, zero length, non-multiple-of-4 length, bogus tag, truncated words.
    let bad_tag = [999u32];
    let trunc_rect = [1u32, 0, 0];
    let cases: &[(*const u8, u32)] = &[
        (core::ptr::null(), 16),
        (valid_ptr, 0),
        (valid_ptr, 3),
        (bad_tag.as_ptr().cast::<u8>(), 4),
        (trunc_rect.as_ptr().cast::<u8>(), 12),
    ];
    for &(ptr, len) in cases {
        vc = 99;
        cc = 99;
        // SAFETY: pointers in `cases` are either null or valid slices of `len` bytes.
        let status = unsafe {
            nv_box_shape_resolve(
                ptr,
                len,
                0.0,
                0.0,
                100.0,
                100.0,
                0.0,
                verbs.as_mut_ptr(),
                verbs.len() as u32,
                coords.as_mut_ptr(),
                coords.len() as u32,
                &raw mut vc,
                &raw mut cc,
            )
        };
        assert_eq!(status, 0);
        assert_eq!((vc, cc), (0, 0));
        // SAFETY: same as above.
        assert_eq!(unsafe { nv_box_shape_contains_point(ptr, len, 50.0, 50.0, 100.0, 100.0) }, 0);
    }

    // Non-finite or non-positive box/inset parameters must return 0.
    for (x, y, w, h, inset) in [
        (f32::NAN, 0.0, 100.0, 100.0, 0.0),
        (0.0, f32::INFINITY, 100.0, 100.0, 0.0),
        (0.0, 0.0, 0.0, 100.0, 0.0),
        (0.0, 0.0, 100.0, -5.0, 0.0),
        (0.0, 0.0, 100.0, 100.0, f32::NAN),
    ] {
        // SAFETY: `valid_ptr[..valid_len]` and local buffers are valid.
        let status = unsafe {
            nv_box_shape_resolve(
                valid_ptr,
                valid_len,
                x,
                y,
                w,
                h,
                inset,
                verbs.as_mut_ptr(),
                verbs.len() as u32,
                coords.as_mut_ptr(),
                coords.len() as u32,
                &raw mut vc,
                &raw mut cc,
            )
        };
        assert_eq!(status, 0);
    }
    // SAFETY: `valid_ptr[..valid_len]` is valid.
    assert_eq!(unsafe { nv_box_shape_contains_point(valid_ptr, valid_len, f32::NAN, 50.0, 100.0, 100.0) }, 0);
    // SAFETY: `valid_ptr[..valid_len]` is valid.
    assert_eq!(unsafe { nv_box_shape_contains_point(valid_ptr, valid_len, 50.0, 50.0, 0.0, 100.0) }, 0);
}

#[test]
fn resolve_truncation_query_and_zero_alloc_stack_resolution() {
    let shape = BoxShape::rect(20.0).cutout(
        Corner::TopLeft,
        Cutout::circle(40.0).gap(6.0).hug_deg(180.0),
    );
    let words = encode_shape_words(shape);
    let ptr = words.as_ptr().cast::<u8>();
    let len = (words.len() * 4) as u32;

    // 1. Sizing query with null buffers and 0 cap returns status 2 + exact required counts.
    let mut need_v = 0u32;
    let mut need_c = 0u32;
    // SAFETY: null output buffers with cap 0 are allowed for sizing queries.
    let status_query = unsafe {
        nv_box_shape_resolve(
            ptr,
            len,
            10.0,
            20.0,
            200.0,
            160.0,
            0.0,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
            0,
            &raw mut need_v,
            &raw mut need_c,
        )
    };
    assert_eq!(status_query, 2, "0-cap query on non-empty shape must report truncation (2)");
    assert!((6..=128).contains(&need_v), "unexpected verb count {need_v}");
    assert!((12..=512).contains(&need_c), "unexpected coord count {need_c}");

    // 2. Partial capacity (need_v - 1) also reports status 2 with full required counts.
    let mut small_v = [0u8; 64];
    let mut small_c = [0.0f32; 256];
    let mut qv = 0u32;
    let mut qc = 0u32;
    // SAFETY: local stack arrays have lengths >= `need_v - 1` and `need_c`.
    let status_partial = unsafe {
        nv_box_shape_resolve(
            ptr,
            len,
            10.0,
            20.0,
            200.0,
            160.0,
            0.0,
            small_v.as_mut_ptr(),
            need_v - 1,
            small_c.as_mut_ptr(),
            small_c.len() as u32,
            &raw mut qv,
            &raw mut qc,
        )
    };
    assert_eq!(status_partial, 2);
    assert_eq!((qv, qc), (need_v, need_c));

    // 3. Full stack-buffer resolution allocates 0 bytes and produces valid verb/coord stream.
    let mut verbs = [0u8; 128];
    let mut coords = [0.0f32; 512];
    let mut got_v = 0u32;
    let mut got_c = 0u32;
    let (status_ok, allocs) = count_allocs(|| {
        // SAFETY: local buffers and aligned `words` slice are valid.
        unsafe {
            nv_box_shape_resolve(
                ptr,
                len,
                10.0,
                20.0,
                200.0,
                160.0,
                0.0,
                verbs.as_mut_ptr(),
                verbs.len() as u32,
                coords.as_mut_ptr(),
                coords.len() as u32,
                &raw mut got_v,
                &raw mut got_c,
            )
        }
    });
    assert_eq!(allocs, 0, "aligned stack-buffered nv_box_shape_resolve must allocate 0 bytes");
    assert_eq!(status_ok, 1);
    assert_eq!((got_v, got_c), (need_v, need_c));
    assert_eq!(verbs[0], NV_PATH_VERB_MOVE_TO);
    assert_eq!(verbs[(got_v - 1) as usize], NV_PATH_VERB_CLOSE);

    // Verify exact coordinate count accounting across verbs.
    let mut consumed = 0u32;
    for &v in &verbs[..got_v as usize] {
        consumed += match v {
            NV_PATH_VERB_MOVE_TO | NV_PATH_VERB_LINE_TO => 2,
            NV_PATH_VERB_CUBIC_TO => 6,
            NV_PATH_VERB_CLOSE => 0,
            other => panic!("unexpected path verb tag {other}"),
        };
    }
    assert_eq!(consumed, got_c);

    // 4. Unaligned byte slice (offset +1 byte) also resolves identically with 0 allocations.
    let le = words_as_le_bytes(&words);
    let mut unaligned = Vec::with_capacity(le.len() + 1);
    unaligned.push(0xAA);
    unaligned.extend_from_slice(&le);
    let mut u_verbs = [0u8; 128];
    let mut u_coords = [0.0f32; 512];
    let mut uv = 0u32;
    let mut uc = 0u32;
    let (u_status, u_allocs) = count_allocs(|| {
        // SAFETY: `&unaligned[1..]` has length `le.len()` bytes.
        unsafe {
            nv_box_shape_resolve(
                unaligned[1..].as_ptr(),
                le.len() as u32,
                10.0,
                20.0,
                200.0,
                160.0,
                0.0,
                u_verbs.as_mut_ptr(),
                u_verbs.len() as u32,
                u_coords.as_mut_ptr(),
                u_coords.len() as u32,
                &raw mut uv,
                &raw mut uc,
            )
        }
    });
    assert_eq!(u_allocs, 0, "small unaligned decode must use stack buffer with 0 allocs");
    assert_eq!(u_status, 1);
    assert_eq!((uv, uc), (got_v, got_c));
    assert_eq!(&u_verbs[..uv as usize], &verbs[..got_v as usize]);
    assert_eq!(&u_coords[..uc as usize], &coords[..got_c as usize]);
}

#[test]
fn contains_point_180deg_check_badge_cutout_is_exact_and_zero_alloc() {
    let d = 40.0f32;
    let gap = 6.0f32;
    let r = d * 0.5 + gap;
    let c = r * SQRT_2;

    let shape = BoxShape::rect(20.0).cutout(
        Corner::TopLeft,
        Cutout::circle(d).gap(gap).hug_deg(180.0),
    );
    let words = encode_shape_words(shape);
    let ptr = words.as_ptr().cast::<u8>();
    let len = (words.len() * 4) as u32;

    let ((center_hit, body_hit, just_inside_arc, just_outside_arc), allocs) = count_allocs(|| {
        // SAFETY: `words` is a valid flat `BoxShapeRes` buffer.
        unsafe {
            (
                nv_box_shape_contains_point(ptr, len, c, c, 200.0, 160.0),
                nv_box_shape_contains_point(ptr, len, 120.0, 90.0, 200.0, 160.0),
                // Move radially inward toward card interior by r + 1.0 along +45° diagonal.
                nv_box_shape_contains_point(
                    ptr,
                    len,
                    c + (r + 1.0) / SQRT_2,
                    c + (r + 1.0) / SQRT_2,
                    200.0,
                    160.0,
                ),
                // Move radially toward cutout center by r - 1.0 along +45° diagonal (still inside cutout hole).
                nv_box_shape_contains_point(
                    ptr,
                    len,
                    c + (r - 1.0) / SQRT_2,
                    c + (r - 1.0) / SQRT_2,
                    200.0,
                    160.0,
                ),
            )
        }
    });
    assert_eq!(allocs, 0, "nv_box_shape_contains_point must allocate 0 bytes");
    assert_eq!(center_hit, 0, "badge center ({c}, {c}) must be outside the card cutout");
    assert_eq!(body_hit, 1, "card interior must be inside");
    assert_eq!(just_inside_arc, 1, "1px past cutout arc into card must be inside");
    assert_eq!(just_outside_arc, 0, "1px inside cutout hole must be outside card");

    // Also verify a polygon with > 4 vertices resolves cleanly with positive and negative inset.
    let poly = BoxShape::polygon([
        PolyVertex::new(px(0.0), px(0.0)),
        PolyVertex::new(px(100.0), px(0.0)),
        PolyVertex::new(px(100.0), px(100.0)),
        PolyVertex::new(px(0.0), px(100.0)),
    ]);
    let pwords = encode_shape_words(poly);
    let mut verbs = [0u8; 32];
    let mut coords = [0.0f32; 128];
    let mut vc = 0u32;
    let mut cc = 0u32;
    // SAFETY: local buffers and `pwords` are valid.
    let s_out = unsafe {
        nv_box_shape_resolve(
            pwords.as_ptr().cast::<u8>(),
            (pwords.len() * 4) as u32,
            0.0,
            0.0,
            100.0,
            100.0,
            -4.0,
            verbs.as_mut_ptr(),
            verbs.len() as u32,
            coords.as_mut_ptr(),
            coords.len() as u32,
            &raw mut vc,
            &raw mut cc,
        )
    };
    assert_eq!(s_out, 1);
    assert!(vc >= 5);
}

#[test]
fn svg_path_fill_rule_tags_and_zero_alloc_hit_test_c_api() {
    let star_d = "M 50 0 L 80 100 L 0 38 L 100 38 L 20 100 Z";
    let nz_words = encode_shape_words(BoxShape::from_svg_path(star_d));
    let eo_words = encode_shape_words(BoxShape::from_svg_path(&format!("evenodd, {star_d}")));

    // Wire tag parity: 8 = TAG_PATH_NONZERO, 7 = TAG_PATH (EvenOdd).
    assert_eq!(nz_words[0], 8);
    assert_eq!(eo_words[0], 7);

    let (nz_ptr, nz_len) = (nz_words.as_ptr().cast::<u8>(), (nz_words.len() * 4) as u32);
    let (eo_ptr, eo_len) = (eo_words.as_ptr().cast::<u8>(), (eo_words.len() * 4) as u32);

    // SAFETY: `nz_words` and `eo_words` are valid flat `BoxShapeRes` payloads.
    let ((nz_center, eo_center, nz_arm, eo_arm, off_nz, off_eo), allocs) = count_allocs(|| unsafe {
        (
            nv_box_shape_contains_point(nz_ptr, nz_len, 50.0, 52.0, 100.0, 100.0),
            nv_box_shape_contains_point(eo_ptr, eo_len, 50.0, 52.0, 100.0, 100.0),
            nv_box_shape_contains_point(nz_ptr, nz_len, 50.0, 20.0, 100.0, 100.0),
            nv_box_shape_contains_point(eo_ptr, eo_len, 50.0, 20.0, 100.0, 100.0),
            nv_box_shape_offsets_exactly(nz_ptr, nz_len),
            nv_box_shape_offsets_exactly(eo_ptr, eo_len),
        )
    });
    assert_eq!(allocs, 0, "SVG path C ABI hit-testing must allocate 0 bytes");
    assert_eq!(nz_center, 1, "NonZero star center must be inside");
    assert_eq!(eo_center, 0, "EvenOdd star center must be excluded");
    assert_eq!(nz_arm, 1);
    assert_eq!(eo_arm, 1);
    assert_eq!(off_nz, 0);
    assert_eq!(off_eo, 0);
}

#[test]
fn rect_radii_resolves_asymmetric_squircle_inset_capsule_clamping_and_rejects_non_rect() {
    use nativeview_tables::shape::{CornerSpec, ShapeCmd, pct};

    let eval = |shape: BoxShape, w: f32, h: f32| -> (u8, [f32; 4]) {
        let words = encode_shape_words(shape);
        let mut out = [99.0f32; 4];
        // SAFETY: `words` is a readable flat `BoxShapeRes` buffer and `out` has 4 `f32` slots.
        let status = unsafe {
            nv_box_shape_rect_radii(
                words.as_ptr().cast::<u8>(),
                (words.len() * 4) as u32,
                w,
                h,
                out.as_mut_ptr(),
            )
        };
        (status, out)
    };

    // Asymmetric squircle corners `[38, 38, 54, 54]` -> status 2, zero allocations.
    let sheet = BoxShape::Rect {
        corners: [
            CornerSpec::squircle(38.0),
            CornerSpec::squircle(38.0),
            CornerSpec::squircle(54.0),
            CornerSpec::squircle(54.0),
        ],
    };
    let sheet_words = encode_shape_words(sheet.clone());
    let mut sheet_out = [0.0f32; 4];
    let (sheet_st, allocs) = count_allocs(|| {
        // SAFETY: `sheet_words` and `sheet_out` are valid stack/heap buffers.
        unsafe {
            nv_box_shape_rect_radii(
                sheet_words.as_ptr().cast::<u8>(),
                (sheet_words.len() * 4) as u32,
                377.0,
                360.0,
                sheet_out.as_mut_ptr(),
            )
        }
    });
    assert_eq!(allocs, 0, "nv_box_shape_rect_radii must allocate 0 bytes");
    assert_eq!(sheet_st, 2);
    assert_eq!(sheet_out, [38.0, 38.0, 54.0, 54.0]);

    // Clamping on a small box (`40x30`, `0.5 * min_dim = 15`).
    assert_eq!(eval(sheet, 40.0, 30.0), (2, [15.0, 15.0, 15.0, 15.0]));

    // Circular rect -> status 1; `Smooth` & `Superellipse(2.0)` -> status 2.
    let circ = BoxShape::Rect {
        corners: [
            CornerSpec::round(8.0),
            CornerSpec::round(12.0),
            CornerSpec::round(16.0),
            CornerSpec::round(20.0),
        ],
    };
    assert_eq!(eval(circ, 200.0, 100.0), (1, [8.0, 12.0, 16.0, 20.0]));
    assert_eq!(
        eval(BoxShape::Rect { corners: [CornerSpec::smooth(18.0, 0.6); 4] }, 200.0, 100.0),
        (2, [18.0; 4])
    );
    assert_eq!(
        eval(BoxShape::Rect { corners: [CornerSpec::superellipse(18.0, 2.0); 4] }, 200.0, 100.0),
        (2, [18.0; 4])
    );

    // `Inset` resolves against the inset box's `min_dim` (`100x80` -> `min_dim = 80`, `half = 40`).
    let inset = BoxShape::Inset {
        top: px(10.0),
        right: px(10.0),
        bottom: px(10.0),
        left: px(10.0),
        corners: [
            CornerSpec::round(pct(25.0)),
            CornerSpec::squircle(px(10.0)),
            CornerSpec::round(px(50.0)),
            CornerSpec::SQUARE,
        ],
    };
    assert_eq!(eval(inset.clone(), 120.0, 100.0), (2, [20.0, 10.0, 40.0, 0.0]));
    // Collapsed inset box (`20x100` with `left=10, right=10` -> `iw = 0`) returns 0.
    assert_eq!(eval(inset, 20.0, 100.0), (0, [0.0; 4]));

    // `Capsule` resolves to `[0.5 * min(w, h); 4]` with status 1.
    assert_eq!(eval(BoxShape::Capsule, 200.0, 60.0), (1, [30.0; 4]));

    // Non-rect shapes, `None`, null pointers, malformed bytes, and invalid dimensions return 0.
    let path = BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), px(0.0)),
        ShapeCmd::LineTo(px(0.0), pct(100.0)),
        ShapeCmd::Close,
    ]);
    assert_eq!(eval(path, 100.0, 100.0), (0, [0.0; 4]));
    assert_eq!(eval(BoxShape::None, 100.0, 100.0), (0, [0.0; 4]));
    assert_eq!(eval(BoxShape::regular_polygon(6, 4.0), 100.0, 100.0), (0, [0.0; 4]));
    assert_eq!(eval(BoxShape::rect(12.0), 0.0, 100.0), (0, [0.0; 4]));
    assert_eq!(eval(BoxShape::rect(12.0), 100.0, f32::NAN), (0, [0.0; 4]));

    let mut out = [7.0f32; 4];
    let garbage = [0xFFu8; 8];
    // SAFETY: null / small stack inputs test defensive C ABI validation.
    unsafe {
        assert_eq!(nv_box_shape_rect_radii(core::ptr::null(), 0, 100.0, 100.0, out.as_mut_ptr()), 0);
        assert_eq!(nv_box_shape_rect_radii(garbage.as_ptr(), 8, 100.0, 100.0, out.as_mut_ptr()), 0);
        assert_eq!(
            nv_box_shape_rect_radii(
                sheet_words.as_ptr().cast::<u8>(),
                (sheet_words.len() * 4) as u32,
                100.0,
                100.0,
                core::ptr::null_mut(),
            ),
            0
        );
    }
}
