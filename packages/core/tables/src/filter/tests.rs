//! Spec matrices against an independent f64 reference, folding, interpolation, sanitizing and the
//! resource encoding.

use nativeview_store::{FlatResource, Rgba};

use super::*;

/// Reference `feColorMatrix` / `feComponentTransfer` matrices computed in f64 straight from the
/// Filter Effects §13.1 formulas.
fn reference(f: Filter) -> [f64; 20] {
    let rgb = |m: [f64; 9]| {
        [m[0], m[1], m[2], 0., 0., m[3], m[4], m[5], 0., 0., m[6], m[7], m[8], 0., 0., 0., 0., 0., 1., 0.]
    };
    let lin = |s: f64, i: f64| [s, 0., 0., 0., i, 0., s, 0., 0., i, 0., 0., s, 0., i, 0., 0., 0., 1., 0.];
    match f {
        Filter::Brightness(a) => lin(f64::from(a), 0.),
        Filter::Contrast(a) => lin(f64::from(a), -(0.5 * f64::from(a)) + 0.5),
        Filter::Invert(a) => lin(1. - 2. * f64::from(a), f64::from(a)),
        Filter::Opacity(a) => {
            let mut m = lin(1., 0.);
            m[18] = f64::from(a);
            m
        }
        Filter::Saturate(s) => {
            let s = f64::from(s);
            rgb([
                0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s,
                0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s,
                0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s,
            ])
        }
        Filter::HueRotate(deg) => {
            let r = f64::from(deg).to_radians();
            let (c, s) = (r.cos(), r.sin());
            rgb([
                0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928,
                0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283,
                0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072,
            ])
        }
        Filter::Grayscale(a) => {
            let k = 1. - f64::from(a);
            rgb([
                0.2126 + 0.7874 * k, 0.7152 - 0.7152 * k, 0.0722 - 0.0722 * k,
                0.2126 - 0.2126 * k, 0.7152 + 0.2848 * k, 0.0722 - 0.0722 * k,
                0.2126 - 0.2126 * k, 0.7152 - 0.7152 * k, 0.0722 + 0.9278 * k,
            ])
        }
        Filter::Sepia(a) => {
            let k = 1. - f64::from(a);
            rgb([
                0.393 + 0.607 * k, 0.769 - 0.769 * k, 0.189 - 0.189 * k,
                0.349 - 0.349 * k, 0.686 + 0.314 * k, 0.168 - 0.168 * k,
                0.272 - 0.272 * k, 0.534 - 0.534 * k, 0.131 + 0.869 * k,
            ])
        }
        _ => unreachable!(),
    }
}

fn assert_close(a: &ColorMatrix, b: &[f64; 20], eps: f64) {
    for (i, (x, y)) in a.0.iter().zip(b).enumerate() {
        assert!((f64::from(*x) - y).abs() <= eps, "coefficient {i}: {x} vs {y}\n{a:?}");
    }
}

#[test]
fn spec_matrices_match_the_f64_reference() {
    let amounts = [0.0, 0.25, 0.5, 0.75, 1.0];
    for a in amounts {
        for f in [
            Filter::Brightness(a * 3.0),
            Filter::Contrast(a * 3.0),
            Filter::Invert(a),
            Filter::Opacity(a),
            Filter::Saturate(a * 4.0),
            Filter::Grayscale(a),
            Filter::Sepia(a),
        ] {
            assert_close(&f.color_matrix().unwrap(), &reference(f), 1e-6);
        }
    }
    for deg in [0.0, 45.0, 90.0, 180.0, 270.0, 359.0, 720.0, -90.0] {
        let f = Filter::HueRotate(deg);
        assert_close(&f.color_matrix().unwrap(), &reference(f), 2e-6);
    }
}

#[test]
fn known_pixel_values() {
    let red = [1.0, 0.0, 0.0, 1.0];
    let g = ColorMatrix::grayscale(1.0).apply(red);
    assert!((g[0] - 0.2126).abs() < 1e-6 && (g[1] - 0.2126).abs() < 1e-6 && (g[2] - 0.2126).abs() < 1e-6);
    assert_eq!(ColorMatrix::invert(1.0).apply([0.2, 0.4, 1.0, 0.5]), [0.8, 0.6, 0.0, 0.5]);
    assert_eq!(ColorMatrix::opacity(0.5).apply([1.0, 1.0, 1.0, 0.8]), [1.0, 1.0, 1.0, 0.4]);
    // contrast(0) is mid gray; brightness(2) clamps.
    assert_eq!(ColorMatrix::contrast(0.0).apply([0.1, 0.9, 0.3, 1.0]), [0.5, 0.5, 0.5, 1.0]);
    assert_eq!(ColorMatrix::brightness(2.0).apply([0.75, 0.25, 0.0, 1.0]), [1.0, 0.5, 0.0, 1.0]);
    // hue-rotate(180) of gray is gray; luma weights sum to one.
    let h = ColorMatrix::hue_rotate(180.0).apply([0.5, 0.5, 0.5, 1.0]);
    assert!(h.iter().take(3).all(|c| (c - 0.5).abs() < 1e-5), "{h:?}");
}

#[test]
fn identities_lower_to_nothing() {
    let list = FilterList::from_slice(&[
        Filter::Blur(0.0),
        Filter::Brightness(1.0),
        Filter::Contrast(1.0),
        Filter::Grayscale(0.0),
        Filter::HueRotate(0.0),
        Filter::Invert(0.0),
        Filter::Opacity(1.0),
        Filter::Saturate(1.0),
    ]);
    assert!(list.lower().is_empty());
    let shadow = FilterList::from_slice(&[Filter::DropShadow { x: 4.0, y: 4.0, blur: 2.0, spread: 0.0, color: Rgba::TRANSPARENT }]);
    assert!(shadow.lower().is_empty());
    assert!(FilterList::NONE.lower().is_empty());
    for k in 1..=14 {
        let kind = FilterKind::try_from_u32(k).unwrap();
        assert!(FilterList::from_slice(&[kind.identity()]).lower().is_empty(), "{kind:?}");
        assert_eq!(kind.identity().kind(), kind);
    }
    assert_eq!(FilterKind::try_from_u32(0), None);
    assert_eq!(FilterKind::try_from_u32(15), None);
}

#[test]
fn matrix_composition_laws() {
    let a = ColorMatrix::sepia(0.6);
    let b = ColorMatrix::hue_rotate(33.0);
    let c = ColorMatrix::contrast(0.7);
    let id = ColorMatrix::IDENTITY;
    assert_eq!(a.then(&id), a);
    assert_eq!(id.then(&a), a);
    let left = a.then(&b).then(&c);
    let right = a.then(&b.then(&c));
    for (x, y) in left.0.iter().zip(right.0) {
        assert!((x - y).abs() < 1e-5);
    }
    // `then` applies self first.
    let px = [0.3, 0.6, 0.9, 0.7];
    let seq = ColorMatrix::invert(1.0).apply(ColorMatrix::opacity(0.5).apply(px));
    let folded = ColorMatrix::opacity(0.5).then(&ColorMatrix::invert(1.0)).apply(px);
    for (x, y) in seq.iter().zip(folded) {
        assert!((x - y).abs() < 1e-6);
    }
}

#[test]
fn folding_keeps_the_intermediate_clamp() {
    // grayscale, opacity and invert preserve the unit cube: one stage.
    let s = FilterList::from_slice(&[Filter::Grayscale(1.0), Filter::Opacity(0.5), Filter::Invert(1.0)]).lower();
    assert_eq!(s.len(), 1);
    // sepia maps white above 1 (row sums 1.351 / 1.203 / 0.937), so what follows it is a new stage.
    let s = FilterList::from_slice(&[Filter::Grayscale(1.0), Filter::Sepia(0.5), Filter::Invert(1.0)]).lower();
    assert_eq!(s.len(), 2);
    assert!(ColorMatrix::grayscale(1.0).preserves_unit_cube());
    assert!(!ColorMatrix::sepia(0.3).preserves_unit_cube());
    assert!(ColorMatrix::invert(0.4).preserves_unit_cube());
    assert!(ColorMatrix::contrast(0.5).preserves_unit_cube());
    assert!(!ColorMatrix::brightness(2.0).preserves_unit_cube());
    assert!(!ColorMatrix::saturate(3.0).preserves_unit_cube());
    assert!(!ColorMatrix::contrast(1.5).preserves_unit_cube());
    // brightness(2) overflows, so contrast must see the clamped value: two stages.
    let s = FilterList::from_slice(&[Filter::Brightness(2.0), Filter::Contrast(0.5)]).lower();
    assert_eq!(s.len(), 2);
    let px = [0.75, 0.25, 0.0, 1.0];
    let mut out = px;
    for st in s.as_slice() {
        let FilterStage::Matrix(m) = st else { panic!() };
        out = m.apply(out);
    }
    // CSS: brightness clamps 1.5 -> 1, then contrast(0.5): 0.5 * 1 + 0.25 = 0.75.
    assert!((out[0] - 0.75).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6, "{out:?}");
    // The opposite order folds (contrast(.5) stays in the cube).
    assert_eq!(FilterList::from_slice(&[Filter::Contrast(0.5), Filter::Brightness(2.0)]).lower().len(), 1);
    // A blur breaks a run of matrices.
    let s = FilterList::from_slice(&[Filter::Grayscale(1.0), Filter::Blur(3.0), Filter::Invert(1.0)]).lower();
    assert_eq!(s.len(), 3);
    // Matrices that fold back to the identity vanish.
    assert!(FilterList::from_slice(&[Filter::Invert(1.0), Filter::Invert(1.0)]).lower().is_empty());
}

#[test]
fn folded_chain_matches_sequential_application_on_a_grid() {
    let lists = [
        FilterList::from_slice(&[Filter::Sepia(0.8), Filter::Grayscale(0.4), Filter::Opacity(0.7), Filter::Invert(0.3)]),
        FilterList::from_slice(&[Filter::Saturate(2.5), Filter::HueRotate(120.0), Filter::Contrast(1.4), Filter::Brightness(0.6)]),
        FilterList::from_slice(&[Filter::Brightness(1.8), Filter::Saturate(0.2), Filter::Sepia(1.0)]),
    ];
    for list in lists {
        let stages = list.lower();
        for r in 0..=4 {
            for g in 0..=4 {
                for b in 0..=4 {
                    let px = [r as f32 / 4.0, g as f32 / 4.0, b as f32 / 4.0, 0.8];
                    let seq = list.as_slice().iter().fold(px, |c, f| f.color_matrix().unwrap().apply(c));
                    let low = stages.as_slice().iter().fold(px, |c, s| match s {
                        FilterStage::Matrix(m) => m.apply(c),
                        _ => panic!(),
                    });
                    for (x, y) in seq.iter().zip(low) {
                        assert!((x - y).abs() < 1e-5, "{list:?} at {px:?}: {seq:?} vs {low:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn sanitizing() {
    let s = |f: Filter| f.sanitized();
    assert_eq!(s(Filter::Blur(-3.0)), Filter::Blur(0.0));
    assert_eq!(s(Filter::Blur(f32::NAN)), Filter::Blur(0.0));
    assert_eq!(s(Filter::Brightness(f32::INFINITY)), Filter::Brightness(1.0));
    assert_eq!(s(Filter::Contrast(-1.0)), Filter::Contrast(0.0));
    assert_eq!(s(Filter::Saturate(f32::NEG_INFINITY)), Filter::Saturate(1.0));
    assert_eq!(s(Filter::Grayscale(1.5)), Filter::Grayscale(1.0));
    assert_eq!(s(Filter::Invert(-0.2)), Filter::Invert(0.0));
    assert_eq!(s(Filter::Opacity(f32::NAN)), Filter::Opacity(1.0));
    assert_eq!(s(Filter::Sepia(3.0)), Filter::Sepia(1.0));
    assert_eq!(s(Filter::HueRotate(725.0)), Filter::HueRotate(725.0));
    assert_eq!(s(Filter::HueRotate(f32::NAN)), Filter::HueRotate(0.0));
    let mut bad = ColorMatrix::IDENTITY;
    bad.0[3] = f32::NAN;
    assert_eq!(s(Filter::Matrix(bad)), Filter::Matrix(ColorMatrix::IDENTITY));
    assert_eq!(
        s(Filter::DropShadow { x: f32::NAN, y: 2.0, blur: -1.0, spread: 0.0, color: Rgba::BLACK }),
        Filter::DropShadow { x: 0.0, y: 2.0, blur: 0.0, spread: 0.0, color: Rgba::BLACK }
    );
    // Lowering sanitizes: a NaN blur and an out-of-range grayscale still lower to finite stages.
    let st = FilterList::from_slice(&[Filter::Blur(f32::NAN), Filter::Grayscale(9.0)]).lower();
    assert_eq!(st.len(), 1);
    assert!(matches!(st.as_slice()[0], FilterStage::Matrix(m) if m == ColorMatrix::grayscale(1.0)));
}

#[test]
fn list_capacity_and_upsert_order() {
    let mut list = FilterList::NONE;
    for i in 0..FilterList::CAPACITY {
        assert!(list.push(Filter::Blur(i as f32)));
    }
    assert!(!list.push(Filter::Blur(99.0)));
    assert_eq!(list.len(), FilterList::CAPACITY);
    let from_iter: FilterList = (0..20).map(|i| Filter::Brightness(i as f32)).collect();
    assert_eq!(from_iter.len(), FilterList::CAPACITY);

    let a = FilterList::NONE
        .with(Filter::Sepia(1.0))
        .with(Filter::Blur(4.0))
        .with(Filter::DropShadow { x: 1.0, y: 2.0, blur: 3.0, spread: 0.0, color: Rgba::BLACK })
        .with(Filter::HueRotate(90.0))
        .with(Filter::Blur(8.0));
    let kinds: Vec<_> = a.as_slice().iter().map(Filter::kind).collect();
    assert_eq!(kinds, [FilterKind::Blur, FilterKind::HueRotate, FilterKind::Sepia, FilterKind::DropShadow]);
    assert_eq!(a.as_slice()[0], Filter::Blur(8.0));
    let b = FilterList::NONE.with(Filter::HueRotate(0.0)).with(Filter::Blur(0.0));
    assert!(b.interpolates_with(&a));
}

#[test]
fn interpolation_rules() {
    let a = FilterList::from([Filter::Blur(0.0), Filter::Saturate(1.0)]);
    let b = FilterList::from([Filter::Blur(10.0), Filter::Saturate(3.0)]);
    let mid = a.interpolate(&b, 0.5).unwrap();
    assert_eq!(mid.as_slice(), &[Filter::Blur(5.0), Filter::Saturate(2.0)]);
    // Endpoints are exact.
    assert_eq!(a.interpolate(&b, 0.0).unwrap(), a);
    assert_eq!(a.interpolate(&b, 1.0).unwrap(), b);

    // Padding: the shorter list takes the longer one's remaining functions at their identity.
    let short = FilterList::from([Filter::Blur(4.0)]);
    let long = FilterList::from([Filter::Blur(8.0), Filter::Grayscale(1.0), Filter::Opacity(0.0)]);
    let m = short.interpolate(&long, 0.5).unwrap();
    assert_eq!(m.as_slice(), &[Filter::Blur(6.0), Filter::Grayscale(0.5), Filter::Opacity(0.5)]);
    let m = long.interpolate(&short, 0.25).unwrap();
    assert_eq!(m.as_slice(), &[Filter::Blur(7.0), Filter::Grayscale(0.75), Filter::Opacity(0.25)]);

    // none <-> list.
    let none = FilterList::NONE;
    let m = none.interpolate(&long, 0.5).unwrap();
    assert_eq!(m.as_slice(), &[Filter::Blur(4.0), Filter::Grayscale(0.5), Filter::Opacity(0.5)]);
    assert_eq!(none.interpolate(&none, 0.3).unwrap(), none);

    // Mismatched kinds are discrete.
    let x = FilterList::from([Filter::Blur(4.0), Filter::Sepia(1.0)]);
    let y = FilterList::from([Filter::Blur(4.0), Filter::Invert(1.0)]);
    assert!(x.interpolate(&y, 0.5).is_none());
    assert!(FilterList::from([Filter::Sepia(1.0)]).interpolate(&FilterList::from([Filter::Blur(1.0), Filter::Sepia(0.0)]), 0.5).is_none());

    // Hue angles mix linearly, without shortest-path wrapping.
    let h = FilterList::from([Filter::HueRotate(350.0)]).interpolate(&FilterList::from([Filter::HueRotate(10.0)]), 0.5).unwrap();
    assert_eq!(h.as_slice(), &[Filter::HueRotate(180.0)]);
    let h = FilterList::from([Filter::HueRotate(0.0)]).interpolate(&FilterList::from([Filter::HueRotate(720.0)]), 0.75).unwrap();
    assert_eq!(h.as_slice(), &[Filter::HueRotate(540.0)]);

    // Extrapolation (spring overshoot) is allowed; lowering clamps it.
    let over = FilterList::from([Filter::Grayscale(0.0)]).interpolate(&FilterList::from([Filter::Grayscale(1.0)]), 1.2).unwrap();
    assert!(matches!(over.as_slice()[0], Filter::Grayscale(v) if (v - 1.2).abs() < 1e-6));
    assert!(matches!(over.lower().as_slice()[0], FilterStage::Matrix(m) if m == ColorMatrix::grayscale(1.0)));
    let under = FilterList::from([Filter::Blur(0.0)]).interpolate(&FilterList::from([Filter::Blur(10.0)]), -0.1).unwrap();
    assert!(under.lower().is_empty());

    // Shadows: offsets and deviation mix, colors mix premultiplied (fading from transparent keeps
    // the hue).
    let s0 = FilterList::NONE;
    let s1 = FilterList::from([Filter::DropShadow { x: 4.0, y: 8.0, blur: 2.0, spread: 0.0, color: Rgba::new(255, 0, 0, 200) }]);
    let Filter::DropShadow { x, y, blur, color, .. } = s0.interpolate(&s1, 0.5).unwrap().as_slice()[0] else { panic!() };
    assert_eq!((x, y, blur), (2.0, 4.0, 1.0));
    assert_eq!((color.r(), color.g(), color.b()), (255, 0, 0));
    assert!((99..=101).contains(&color.a()));

    // Matrices mix per element.
    let m = FilterList::from([Filter::Matrix(ColorMatrix::IDENTITY)])
        .interpolate(&FilterList::from([Filter::Matrix(ColorMatrix::grayscale(1.0))]), 0.5)
        .unwrap();
    let Filter::Matrix(mm) = m.as_slice()[0] else { panic!() };
    assert_close(&mm, &reference(Filter::Grayscale(0.5)), 1e-6);
}

#[test]
fn paint_outset() {
    let s = FilterList::from([
        Filter::Blur(2.0),
        Filter::DropShadow { x: -4.0, y: 1.0, blur: 1.0, spread: 0.0, color: Rgba::BLACK },
    ])
    .lower();
    assert_eq!(s.paint_outset(), 6.0 + 4.0 + 3.0);
    assert_eq!(FilterList::from([Filter::Sepia(1.0)]).lower().paint_outset(), 0.0);
}

#[test]
fn resource_round_trip_and_validation() {
    let list = FilterList::from([
        Filter::Blur(3.0),
        Filter::HueRotate(-45.0),
        Filter::DropShadow { x: 1.0, y: -2.0, blur: 4.0, spread: 0.0, color: Rgba::new(1, 2, 3, 4) },
        Filter::Matrix(ColorMatrix::sepia(0.5)),
        Filter::Opacity(0.5),
    ]);
    let mut words = Vec::new();
    assert!(FilterListRes(list).write_words(&mut words));
    assert!(FilterListRes::validate(&words));
    let view = FilterListView::new(&words).unwrap();
    assert_eq!(view.functions(), list);
    assert_eq!(view.stages(), list.lower());
    assert_eq!(words.len(), 4 + (2 + 2 + 6 + 21 + 2) + list.lower().len() * 22);

    // Corruptions.
    assert!(!FilterListRes::validate(&words[..words.len() - 1]));
    assert!(!FilterListRes::validate(&[]));
    assert!(!FilterListRes::validate(&[9, 0, 4, 0]));
    let mut w = words.clone();
    w[3] = nativeview_abi::NV_BLUR_MATERIAL_MAX + 1; // out-of-range material hint
    assert!(!FilterListRes::validate(&w));
    let mut w = words.clone();
    w[4] = 99; // unknown tag
    assert!(!FilterListRes::validate(&w));
    let mut w = words.clone();
    w[5] = f32::INFINITY.to_bits(); // blur value
    assert!(!FilterListRes::validate(&w));
    let mut w = words.clone();
    let off = w[2] as usize;
    w[off] = 7; // unknown stage kind
    assert!(!FilterListRes::validate(&w));
    let mut w = words.clone();
    w[2] += 1;
    assert!(!FilterListRes::validate(&w));

    // The empty list.
    let mut empty = Vec::new();
    assert!(FilterListRes(FilterList::NONE).write_words(&mut empty));
    assert_eq!(empty, [0, 0, 4, 0]);
    assert!(FilterListRes::validate(&empty));

    // The largest payload fits MAX_WORDS.
    let big: FilterList = (0..8).map(|i| Filter::Matrix(ColorMatrix::hue_rotate(i as f32 * 40.0 + 10.0))).collect();
    let mut w = Vec::new();
    FilterListRes::encode(&big, &mut w);
    assert!(w.len() <= FilterListRes::MAX_WORDS);
    assert!(FilterListRes::validate(&w));

    // Raw material hint byte round-trips alongside filter stages.
    let mat_list = FilterList::from_slice(&[Filter::Blur(12.0), Filter::Saturate(1.275)])
        .with_material_hint(nativeview_abi::NV_BLUR_MATERIAL_THICK as u8);
    assert_eq!(mat_list.material_hint(), nativeview_abi::NV_BLUR_MATERIAL_THICK as u8);
    assert_eq!(mat_list.as_slice()[0], Filter::Blur(12.0));
    let mut mw = Vec::new();
    FilterListRes::encode(&mat_list, &mut mw);
    assert!(FilterListRes::validate(&mw));
    let mv = FilterListView::new(&mw).unwrap();
    assert_eq!(mv.material_hint(), nativeview_abi::NV_BLUR_MATERIAL_THICK as u8);
    assert_eq!(mv.functions(), mat_list);
    assert_eq!(mv.stages().len(), 2);
}

#[test]
fn morphology_and_directional_blur() {
    // Identities lower to nothing; zero-radius morphology and zero-deviation blurs drop out.
    assert!(FilterList::from([Filter::Dilate { x: 0.0, y: 0.0 }, Filter::DirectionalBlur { angle: 90.0, blur: 0.0 }])
        .lower()
        .is_empty());
    let s = FilterList::from([
        Filter::Dilate { x: 3.0, y: 1.0 },
        Filter::Erode { x: 1.0, y: 1.0 },
        Filter::DirectionalBlur { angle: 90.0, blur: 4.0 },
    ])
    .lower();
    assert_eq!(
        s.as_slice(),
        &[
            FilterStage::Morphology { erode: false, rx: 3.0, ry: 1.0 },
            FilterStage::Morphology { erode: true, rx: 1.0, ry: 1.0 },
            FilterStage::DirectionalBlur { sigma: 4.0, angle_deg: 90.0 },
        ]
    );
    // Dilate radius and directional spill count toward the paint outset; erode does not.
    assert_eq!(s.paint_outset(), 3.0 + 12.0);
    // Sanitizing: negative radii and deviations floor at 0, a NaN angle becomes 0.
    assert_eq!(Filter::Dilate { x: -1.0, y: f32::NAN }.sanitized(), Filter::Dilate { x: 0.0, y: 0.0 });
    assert_eq!(
        Filter::DirectionalBlur { angle: f32::NAN, blur: -2.0 }.sanitized(),
        Filter::DirectionalBlur { angle: 0.0, blur: 0.0 }
    );
    // Padding keeps the directional angle and fades the deviation in.
    let mid = FilterList::NONE.interpolate(&FilterList::from([Filter::DirectionalBlur { angle: 90.0, blur: 8.0 }]), 0.5).unwrap();
    assert_eq!(mid.as_slice(), &[Filter::DirectionalBlur { angle: 90.0, blur: 4.0 }]);
    // Dilate and erode are different kinds: discrete.
    assert!(FilterList::from([Filter::Dilate { x: 1.0, y: 1.0 }])
        .interpolate(&FilterList::from([Filter::Erode { x: 1.0, y: 1.0 }]), 0.5)
        .is_none());
}

#[test]
fn sticker_outline_is_a_spread_shadow() {
    let sticker = FilterList::from([
        Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 6.0, color: Rgba::WHITE },
        Filter::DropShadow { x: 0.0, y: 4.0, blur: 6.0, spread: 0.0, color: Rgba::new(0, 0, 0, 80) },
    ]);
    let s = sticker.lower();
    assert!(matches!(s.as_slice()[0], FilterStage::DropShadow { spread, sigma, .. } if spread == 6.0 && sigma == 0.0));
    assert_eq!(s.paint_outset(), 6.0 + 4.0 + 18.0);
    let mut words = Vec::new();
    FilterListRes::encode(&sticker, &mut words);
    let v = FilterListView::new(&words).unwrap();
    assert_eq!(v.functions(), sticker);
    assert_eq!(v.stages(), s);
    // Spread interpolates like the other shadow lengths.
    let grown = FilterList::from([Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: Rgba::WHITE }])
        .interpolate(&FilterList::from([sticker.as_slice()[0]]), 0.5)
        .unwrap();
    assert!(matches!(grown.as_slice()[0], Filter::DropShadow { spread, .. } if spread == 3.0));
}

#[test]
fn every_stage_kind_round_trips() {
    let list = FilterList::from([
        Filter::Dilate { x: 2.0, y: 3.0 },
        Filter::Erode { x: 1.0, y: 0.5 },
        Filter::DirectionalBlur { angle: 30.0, blur: 5.0 },
        Filter::Grayscale(1.0),
        Filter::DropShadow { x: 1.0, y: 1.0, blur: 1.0, spread: -1.0, color: Rgba::BLACK },
    ]);
    let mut words = Vec::new();
    FilterListRes::encode(&list, &mut words);
    assert!(FilterListRes::validate(&words));
    let v = FilterListView::new(&words).unwrap();
    assert_eq!(v.functions(), list);
    assert_eq!(v.stages(), list.lower());
}

#[test]
fn identity_detection_keeps_the_directional_angle() {
    assert!(Filter::DirectionalBlur { angle: 37.0, blur: 0.0 }.is_identity());
    assert!(!Filter::DirectionalBlur { angle: 37.0, blur: 0.5 }.is_identity());
    assert!(Filter::Brightness(1.0).is_identity() && !Filter::Brightness(0.99).is_identity());
    assert!(Filter::Matrix(ColorMatrix::IDENTITY).is_identity());
    assert!(!Filter::Dilate { x: 0.0, y: 1.0 }.is_identity());
}

#[test]
fn stage_hash_is_deterministic_canonical_and_order_sensitive() {
    let a = FilterList::from([Filter::Blur(4.0), Filter::Grayscale(0.5)]).lower();
    let b = FilterList::from([Filter::Blur(4.0), Filter::Grayscale(0.5)]).lower();
    let swapped = FilterList::from([Filter::Grayscale(0.5), Filter::Blur(4.0)]).lower();
    assert_eq!(a.stage_hash(), b.stage_hash());
    assert_ne!(a.stage_hash(), swapped.stage_hash());
    assert_ne!(a.stage_hash(), FilterStages::EMPTY.stage_hash());

    // Canonicalizes -0.0 to +0.0 so equivalent shadows share cache entries.
    let neg_zero = FilterList::from([Filter::DropShadow {
        x: -0.0,
        y: -0.0,
        blur: 4.0,
        spread: -0.0,
        color: Rgba::BLACK,
    }])
    .lower();
    let pos_zero = FilterList::from([Filter::DropShadow {
        x: 0.0,
        y: 0.0,
        blur: 4.0,
        spread: 0.0,
        color: Rgba::BLACK,
    }])
    .lower();
    assert_eq!(neg_zero.stage_hash(), pos_zero.stage_hash());

    // Dilate vs erode with identical radii must not collide.
    let dilate = FilterList::from([Filter::Dilate { x: 2.0, y: 2.0 }]).lower();
    let erode = FilterList::from([Filter::Erode { x: 2.0, y: 2.0 }]).lower();
    assert_ne!(dilate.stage_hash(), erode.stage_hash());
}

#[test]
fn filter_sanitized_and_resource_validate_enforce_upper_bounds() {
    use super::{MAX_FILTER_BLUR_SIGMA, MAX_FILTER_MORPHOLOGY_RADIUS};
    assert_eq!(Filter::Blur(1e6).sanitized(), Filter::Blur(MAX_FILTER_BLUR_SIGMA));
    assert_eq!(Filter::Dilate { x: 500.0, y: 999.0 }.sanitized(), Filter::Dilate { x: MAX_FILTER_MORPHOLOGY_RADIUS, y: MAX_FILTER_MORPHOLOGY_RADIUS });
    assert_eq!(
        Filter::DropShadow { x: 1.0, y: 2.0, blur: 1e5, spread: -999.0, color: Rgba::BLACK }.sanitized(),
        Filter::DropShadow { x: 1.0, y: 2.0, blur: MAX_FILTER_BLUR_SIGMA, spread: -MAX_FILTER_MORPHOLOGY_RADIUS, color: Rgba::BLACK },
    );
    let mut words = Vec::new();
    FilterListRes::encode(&FilterList::from([Filter::Blur(4.0)]), &mut words);
    assert!(FilterListRes::validate(&words));
    words[5] = (MAX_FILTER_BLUR_SIGMA + 1.0).to_bits();
    assert!(!FilterListRes::validate(&words), "oversized function blur sigma must fail validate");
}
