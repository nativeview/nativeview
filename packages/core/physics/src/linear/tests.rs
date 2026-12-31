use super::*;

#[test]
fn css_linear_parser_canonicalizes_all_spec_forms() {
    let simple = parse_css_linear_easing("linear(0, 1)").unwrap();
    assert_eq!(simple, vec![LinearStop::new(0.0, 0.0), LinearStop::new(1.0, 1.0)]);

    let case = parse_css_linear_easing("  LINEAR( 0 , 0.25 75% , 1 )  ").unwrap();
    assert_eq!(
        case,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.75, 0.25),
            LinearStop::new(1.0, 1.0),
        ]
    );

    let reversed_order = parse_css_linear_easing("linear(0, 75% 0.25, 1)").unwrap();
    assert_eq!(reversed_order, case);

    let plateau = parse_css_linear_easing("linear(0, 0.5 25% 75%, 1)").unwrap();
    assert_eq!(
        plateau,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.25, 0.5),
            LinearStop::new(0.75, 0.5),
            LinearStop::new(1.0, 1.0),
        ]
    );

    let reversed_plateau = parse_css_linear_easing("linear(0, 25% 75% 0.5, 1)").unwrap();
    assert_eq!(reversed_plateau, plateau);

    let distributed = parse_css_linear_easing("linear(0, 0.2, 0.8, 1)").unwrap();
    assert_eq!(distributed.len(), 4);
    assert!((distributed[1].input - 1.0 / 3.0).abs() < 1e-6);
    assert!((distributed[2].input - 2.0 / 3.0).abs() < 1e-6);

    let clamped = parse_css_linear_easing("linear(0 20%, 0.5 10%, 1)").unwrap();
    assert_eq!(
        clamped,
        vec![
            LinearStop::new(0.2, 0.0),
            LinearStop::new(0.2, 0.5),
            LinearStop::new(1.0, 1.0),
        ]
    );

    let over_100 = parse_css_linear_easing("linear(0, 0.5 150%, 1)").unwrap();
    assert_eq!(
        over_100,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(1.5, 0.5),
            LinearStop::new(1.5, 1.0),
        ]
    );

    let sci = parse_css_linear_easing("linear(-.1 -20%, +.5e0 5e1%, 1.2e0 120%)").unwrap();
    assert_eq!(
        sci,
        vec![
            LinearStop::new(-0.2, -0.1),
            LinearStop::new(0.5, 0.5),
            LinearStop::new(1.2, 1.2),
        ]
    );
}

#[test]
fn css_linear_parser_rejects_malformed_inputs() {
    for bad in [
        "",
        "linear()",
        "linear(0)",
        "linear(0 0% 100%)",
        "linear(0, 1",
        "linear (0, 1)",
        "linear(,0,1)",
        "linear(0,1,)",
        "linear(0,,1)",
        "linear(0, 0.5 25px, 1)",
        "linear(0, 25% 0.5 75%, 1)",
        "linear(0, 0.5 25% 50% 75%, 1)",
        "linear(0, NaN, 1)",
        "linear(0, inf, 1)",
        "linear(0, 1., 1)",
        "linear(0, 1e, 1)",
        "linear(0%, 100%)",
        "cubic-bezier(0,0,1,1)",
    ] {
        assert!(parse_css_linear_easing(bad).is_err(), "expected `{bad}` to be rejected");
    }
}

#[test]
fn evaluate_matches_css_easing_l2_edge_cases() {
    let c = LinearCurve::parse_css("linear(0.2, 0.8)").unwrap();
    assert_eq!(c.evaluate(0.0), 0.2);
    assert!((c.evaluate(0.5) - 0.5).abs() < 1e-6);
    assert_eq!(c.evaluate(1.0), 0.8);
    assert_eq!(c.evaluate(f32::NAN), 0.0);
    assert_eq!(c.evaluate(f32::INFINITY), 0.0);

    let o = LinearCurve::parse_css("linear(0, -0.1 20%, 1.2 80%, 1)").unwrap();
    assert!((o.evaluate(0.2) - (-0.1)).abs() < 1e-6);
    assert!((o.evaluate(0.5) - 0.55).abs() < 1e-6);
    assert!((o.evaluate(0.8) - 1.2).abs() < 1e-6);

    let p = LinearCurve::parse_css("linear(0, 0.5 25% 75%, 1)").unwrap();
    assert!((p.evaluate(0.125) - 0.25).abs() < 1e-6);
    assert_eq!(p.evaluate(0.25), 0.5);
    assert_eq!(p.evaluate(0.5), 0.5);
    assert_eq!(p.evaluate(0.75), 0.5);
    assert!((p.evaluate(0.875) - 0.75).abs() < 1e-6);

    let j = LinearCurve::parse_css("linear(0, 0.2 50%, 0.8 50%, 1)").unwrap();
    assert!((j.evaluate(0.49) - 0.196).abs() < 1e-5);
    assert_eq!(j.evaluate(0.5), 0.8);
    assert!((j.evaluate(0.51) - 0.804).abs() < 1e-5);

    let e = LinearCurve::parse_css("linear(0 20%, 0.5 50%, 1 80%)").unwrap();
    assert!((e.evaluate(0.0) - (-1.0 / 3.0)).abs() < 1e-5);
    assert!((e.evaluate(1.0) - (4.0 / 3.0)).abs() < 1e-5);

    let d1 = LinearCurve::parse_css("linear(0 20%, 0.5 20%, 1 100%)").unwrap();
    assert_eq!(d1.evaluate(0.0), 0.5);
    assert_eq!(d1.evaluate(0.1), 0.5);
    assert_eq!(d1.evaluate(0.2), 0.5);
    assert!((d1.evaluate(0.6) - 0.75).abs() < 1e-6);

    let d2 = LinearCurve::parse_css("linear(0 50%, 0.5 50%, 1 50%)").unwrap();
    assert_eq!(d2.evaluate(0.0), 0.5);
    assert_eq!(d2.evaluate(0.25), 0.5);
    assert_eq!(d2.evaluate(0.5), 1.0);
    assert_eq!(d2.evaluate(0.75), 1.0);
    assert_eq!(d2.evaluate(1.0), 1.0);
}

#[test]
fn static_and_interned_curves_compare_equal_and_deduplicate() {
    static S: [LinearStop; 3] = [
        LinearStop::new(0.0, 0.0),
        LinearStop::new(0.75, 0.25),
        LinearStop::new(1.0, 1.0),
    ];
    let a = LinearCurve::from_static(&S);
    let b = LinearCurve::intern(&S);
    let c = LinearCurve::intern(&S);
    assert_eq!(a, b);
    assert_eq!(b, c);
    assert!(core::ptr::eq(b.stops().as_ptr(), c.stops().as_ptr()));
}

#[test]
fn malformed_slices_are_safely_normalized() {
    assert_eq!(LinearCurve::intern(&[]), LinearCurve::IDENTITY);
    let one = LinearCurve::intern(&[LinearStop::new(0.3, 0.7)]);
    assert_eq!(one.evaluate(0.0), 0.7);
    assert_eq!(one.evaluate(1.0), 0.7);
    let bad = LinearCurve::intern(&[
        LinearStop::new(0.8, 0.2),
        LinearStop::new(0.2, f32::NAN),
        LinearStop::new(1.0, 1.0),
    ]);
    assert!(bad.is_valid());
    assert_eq!(bad.stops()[0].input, 0.8);
    assert_eq!(bad.stops()[1].input, 0.8);
    assert_eq!(bad.stops()[1].output, 0.0);
}
