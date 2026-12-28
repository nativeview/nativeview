//! Unit tests for `MaskImageKind::Cutout`, `BoxBorders` `DashPattern`, `ResolvedBoxBorders::uniform_width`,
//! `CornerRadiusMode`, and `IndexedViewIter: DoubleEndedIterator`.

use nativeview_abi::{
    ColorRgba, NV_BOX_BORDERS_MAX_WORDS, NV_MASK_CUTOUT_MAX_SHAPES, NV_MASK_IMAGE_TAG_CUTOUT,
    SEMANTIC_COLOR_COUNT,
};
use nativeview_store::{
    ChangeSet, FlatResource, NodeStore, Rgba, RowPatch, RowPatchView, SemanticColorSlot,
    ValidatedWords,
};
use nativeview_tables::shape::{BoxShape, CornerSpec, DimCoord};
use nativeview_tables::tables::{
    register_core_tables, BorderStyle, BoxBorders, CornerRadiusMode, DashAlign, DashPattern,
    MaskImage, MaskImageKind, MaskImageRes, MaskImageView, MaskMode, StrokeCap, Visual,
};
use nativeview_tables::StylePatchExt;

#[test]
fn cutout_mask_roundtrip_constructors_and_adversarial_validation() {
    let hole_a = BoxShape::Circle {
        cx: DimCoord::pct(50.0),
        cy: DimCoord::pct(50.0),
        radius: DimCoord::px(16.0),
    };
    let hole_b = BoxShape::Rect {
        corners: [CornerSpec::round(8.0); 4],
    };

    let m_one = MaskImage::cutout_one(hole_a.clone());
    assert!(matches!(m_one.kind, MaskImageKind::Cutout { clip_to_box: false, .. }));
    let m_multi = MaskImage::cutout([hole_a.clone(), hole_b.clone()]);
    assert!(matches!(m_multi.kind, MaskImageKind::Cutout { clip_to_box: false, .. }));
    let m_clip = MaskImage::cutout_clipped([hole_a.clone(), BoxShape::Capsule])
        .with_mode(MaskMode::Luminance);
    assert!(matches!(m_clip.kind, MaskImageKind::Cutout { clip_to_box: true, .. }));

    for mask in [&m_one, &m_multi, &m_clip] {
        let mut words = Vec::new();
        assert!(MaskImageRes(mask.clone()).write_words(&mut words));
        assert!(MaskImageRes::validate(&words));
        let vw = MaskImageRes::view(ValidatedWords::try_new(&words).expect("valid cutout"));
        assert_eq!(vw.mode(), mask.mode);
        assert_eq!(vw.to_owned(), *mask);
        if let MaskImageView::Cutout { shapes, .. } = vw {
            // DoubleEndedIterator works in reverse and matches forward order reversed.
            let fwd: Vec<_> = shapes.iter().map(|s| s.to_owned()).collect();
            let mut rev: Vec<_> = shapes.iter().rev().map(|s| s.to_owned()).collect();
            rev.reverse();
            assert_eq!(fwd, rev);
            assert!(shapes.get(shapes.len()).is_none());
        } else {
            panic!("expected Cutout view");
        }
    }

    // Invalid cutouts: empty, > 64 shapes, BoxShape::None, NaN circle radius — zero reserve on invalid.
    let too_many: Vec<BoxShape> = vec![BoxShape::Capsule; NV_MASK_CUTOUT_MAX_SHAPES as usize + 1];
    let bad_circle = BoxShape::Circle {
        cx: DimCoord { pct: 0.0, px: f32::NAN },
        cy: DimCoord::px(0.0),
        radius: DimCoord::px(10.0),
    };
    for bad in [
        MaskImage::cutout(Vec::<BoxShape>::new()),
        MaskImage::cutout(too_many),
        MaskImage::cutout_one(BoxShape::None),
        MaskImage::cutout([BoxShape::Capsule, BoxShape::None]),
        MaskImage::cutout_one(bad_circle),
    ] {
        let mut empty = Vec::new();
        assert!(!MaskImageRes(bad.clone()).write_words(&mut empty));
        assert_eq!(empty.capacity(), 0, "must not reserve on invalid cutout");
        let mut sentinel = vec![0xABCD_1234u32];
        assert!(!MaskImageRes(bad).write_words(&mut sentinel));
        assert_eq!(sentinel, vec![0xABCD_1234]);
    }

    // Wire-level adversarial rejections.
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 0, 0])); // 0 shapes
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 2, 1, 5, 3])); // invalid flag bit 1
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 0, 1, 4, 3])); // zero-len slice
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 0, 1, 5, 0])); // BoxShape::None (tag 0)
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 0, 1, 5, 99])); // unknown BoxShape tag
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 0, 2, 7, 6, 3, 3])); // non-monotonic ends
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 0, 1, 5, 3, 0])); // trailing word
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CUTOUT, 0, 1, 6, 3])); // end past len
}

#[test]
fn box_borders_dash_pattern_wire_merge_palette_and_uniform_width() {
    // 1. Dash-only payload (flags == 0, 4 words total = 1 header + 3 dash words).
    let mut dash_only = BoxBorders::EMPTY;
    assert!(dash_only.is_empty());
    let pat = DashPattern::rounded_even(8.0, 4.0);
    assert_eq!(pat.cap, StrokeCap::Round);
    assert_eq!(pat.align, DashAlign::Even);
    dash_only.set_dash(pat);
    assert!(!dash_only.is_empty());
    assert!(dash_only.has_dash());

    let (buf, len) = dash_only.to_words_buf();
    assert_eq!(len, 4);
    assert_eq!(buf[0], 0);
    assert!(BoxBorders::validate(&buf[..len]));
    let vw = BoxBorders::view(ValidatedWords::try_new(&buf[..len]).expect("valid dash-only"));
    assert!(vw.has_dash());
    assert_eq!(vw.dash(), Some(pat));
    assert_eq!(vw.to_owned(), dash_only);

    // 2. Full 19-word payload: sides (8) + ring (4) + semantic slots (3) + dash (3) + header (1).
    let mut full = BoxBorders::EMPTY;
    full.set_side_width(0, 2.0);
    full.set_side_color_semantic(0, Rgba::WHITE, SemanticColorSlot::role(1));
    full.set_side_style(0, BorderStyle::Dashed);
    full.set_ring_width(3.0);
    full.set_ring_color_semantic(Rgba::BLACK, SemanticColorSlot::role(2));
    full.set_dash(DashPattern::new(6.0, 3.0).cap(StrokeCap::Square));
    let (fbuf, flen) = full.to_words_buf();
    assert_eq!(flen, NV_BOX_BORDERS_MAX_WORDS as usize);
    assert_eq!(flen, 19);
    assert!(BoxBorders::validate(&fbuf[..flen]));
    let fvw = BoxBorders::view(ValidatedWords::try_new(&fbuf[..flen]).unwrap());
    assert_eq!(fvw.to_owned(), full);

    // Palette resolution with strip_slots=true drops 3 semantic words and preserves dash pattern.
    let palette = [ColorRgba::rgb(10, 20, 30); SEMANTIC_COLOR_COUNT];
    let mut stripped = full;
    assert!(stripped.resolve_palette(&palette, true));
    let (sbuf, slen) = stripped.to_words_buf();
    assert_eq!(slen, 16);
    assert!(BoxBorders::validate(&sbuf[..slen]));
    let svw = BoxBorders::view(ValidatedWords::try_new(&sbuf[..slen]).unwrap());
    assert_eq!(svw.dash(), full.dash);

    // Merge preserves/overrides dash.
    let mut base = BoxBorders::EMPTY;
    base.set_side_width(0, 1.0);
    base.merge_from(&dash_only, false);
    assert_eq!(base.dash, Some(pat));

    // Malformed wire payloads for dash section.
    let zero_bits = 0.0f32.to_bits();
    let neg_zero = (-0.0f32).to_bits();
    let four = 4.0f32.to_bits();
    assert!(!BoxBorders::validate(&[0])); // empty flags without dash
    assert!(!BoxBorders::validate(&[0, zero_bits, zero_bits, 0])); // 0+0 period
    assert!(!BoxBorders::validate(&[0, neg_zero, four, 0])); // -0.0 on
    assert!(!BoxBorders::validate(&[0, four, neg_zero, 0])); // -0.0 off
    assert!(!BoxBorders::validate(&[0, f32::NAN.to_bits(), four, 0]));
    assert!(!BoxBorders::validate(&[0, four, f32::INFINITY.to_bits(), 0]));
    assert!(!BoxBorders::validate(&[0, (-1.0f32).to_bits(), four, 0]));
    assert!(!BoxBorders::validate(&[0, four, four, 3])); // cap = 3 > max 2
    assert!(!BoxBorders::validate(&[0, four, four, 1 << 3])); // reserved bit 3 set
    assert!(!BoxBorders::validate(&[0, four, four])); // truncated dash (only 2 words)
    assert!(!BoxBorders::validate(&[0, four, four, 0, 0])); // trailing word
    // Round-capped dots (on == 0, off > 0) are valid!
    assert!(BoxBorders::validate(&[0, zero_bits, four, 1]));

    // ResolvedBoxBorders::uniform_width respects BorderStyle::None -> 0.0 and min for non-uniform.
    let mut non_uniform = BoxBorders::EMPTY;
    non_uniform.set_side_width(0, 4.0);
    non_uniform.set_side_width(1, 2.0);
    non_uniform.set_side_width(2, 6.0);
    non_uniform.set_side_width(3, 3.0);
    let r1 = BoxBorders::resolve(4.0, Rgba::BLACK, BorderStyle::Solid, Some(&non_uniform), false, None);
    assert_eq!(r1.uniform_width(), 2.0);

    let r_none = BoxBorders::resolve(4.0, Rgba::BLACK, BorderStyle::None, None, false, None);
    assert_eq!(r_none.uniform_width(), 0.0);

    let mut one_none = BoxBorders::EMPTY;
    one_none.set_side_style(2, BorderStyle::None);
    let r_mixed = BoxBorders::resolve(4.0, Rgba::BLACK, BorderStyle::Solid, Some(&one_none), false, None);
    assert_eq!(r_mixed.uniform_width(), 0.0);

    let r_dash = BoxBorders::resolve(2.0, Rgba::BLACK, BorderStyle::Dashed, Some(&dash_only), false, None);
    assert_eq!(r_dash.uniform_width(), 2.0);
    assert_eq!(r_dash.dash, Some(pat));
}

#[test]
fn corner_radius_mode_roundtrips_via_row_patch_and_visual_table() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let patch = RowPatch::new().corner_radius_mode(CornerRadiusMode::Concentric);
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let pv = RowPatchView::from_words(&words).expect("valid patch");

    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.apply_row_patch(n, pv);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(store.row::<Visual>(n).corner_radius_mode(), CornerRadiusMode::Concentric);
    assert!(nativeview_tables::usage::concentric_corners_used());
}

#[test]
fn invalid_dash_patterns_are_ignored_without_dropping_borders_or_ring() {
    let invalid_patterns = [
        DashPattern::new(0.0, 0.0),
        DashPattern::new(f32::NAN, f32::NAN),
        DashPattern::new(f32::NAN, 0.0),
        DashPattern { on: f32::INFINITY, off: 4.0, cap: StrokeCap::Round, align: DashAlign::Even },
        DashPattern { on: f32::MAX, off: f32::MAX, cap: StrokeCap::Butt, align: DashAlign::Raw },
    ];

    for bad in invalid_patterns {
        let mut bb = BoxBorders::EMPTY;
        bb.set_side_width(0, 2.0);
        bb.set_side_color(0, Rgba::rgb(20, 30, 40));
        bb.set_side_style(0, BorderStyle::Dashed);
        bb.set_ring_width(3.0);
        bb.set_ring_color(Rgba::rgb(59, 130, 246));
        bb.set_dash(bad);
        assert_eq!(bb.dash, None, "set_dash must clear invalid pattern {bad:?}");
        assert!(!bb.has_dash());

        let (buf, len) = bb.to_words_buf();
        assert!(len > 0, "valid borders and ring must survive invalid set_dash");
        assert!(BoxBorders::validate(&buf[..len]));
        let vw = BoxBorders::view(ValidatedWords::try_new(&buf[..len]).expect("valid wire"));
        assert!(!vw.has_dash());
        assert_eq!(vw.dash(), None);
        let decoded = vw.to_owned();
        assert_eq!(decoded.widths[0], 2.0);
        assert_eq!(decoded.colors[0], Rgba::rgb(20, 30, 40));
        assert_eq!(decoded.ring_width, 3.0);
        assert_eq!(decoded.ring_color, Rgba::rgb(59, 130, 246));

        // Even if the `pub dash` field is overwritten directly with an invalid pattern,
        // `to_words_buf` and `resolve` ignore the bad dash instead of returning `len == 0`.
        bb.dash = Some(bad);
        assert!(!bb.has_dash());
        let (raw_buf, raw_len) = bb.to_words_buf();
        assert_eq!(raw_len, len);
        assert!(BoxBorders::validate(&raw_buf[..raw_len]));
        let resolved = BoxBorders::resolve(1.0, Rgba::BLACK, BorderStyle::Solid, Some(&bb), false, None);
        assert_eq!(resolved.dash, None);
        assert_eq!(resolved.sides[0].width, 2.0);
        assert!(resolved.ring.is_some());

        // An otherwise empty `BoxBorders` with only an invalid dash encodes to `len == 0`.
        let mut empty = BoxBorders::EMPTY;
        empty.dash = Some(bad);
        assert!(empty.is_empty());
        assert_eq!(empty.to_words_buf().1, 0);
    }
}
