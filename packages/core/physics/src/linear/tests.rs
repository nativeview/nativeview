use super::*;

static TEST_POOL_GUARD: std::sync::RwLock<()> = std::sync::RwLock::new(());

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
    let _g = TEST_POOL_GUARD.read().unwrap_or_else(|e| e.into_inner());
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
    let _g = TEST_POOL_GUARD.read().unwrap_or_else(|e| e.into_inner());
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
    assert_eq!(a.static_stops(), Some(S.as_slice()));
    assert_eq!(b.static_stops(), None);
    let ptr_b = b.with_stops(|s| s.as_ptr());
    let ptr_c = c.with_stops(|s| s.as_ptr());
    assert!(core::ptr::eq(ptr_b, ptr_c));
}

#[test]
fn malformed_slices_are_safely_normalized() {
    let _g = TEST_POOL_GUARD.read().unwrap_or_else(|e| e.into_inner());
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
    bad.with_stops(|stops| {
        assert_eq!(stops[0].input, 0.8);
        assert_eq!(stops[1].input, 0.8);
        assert_eq!(stops[1].output, 0.0);
    });
}

#[test]
fn multibyte_utf8_inputs_never_panic_on_char_boundaries() {
    for bad in [
        "abc🎉def",
        "aéééé",
        "🎉linear(0, 1)",
        "line🎉(0, 1)",
        "linear(🎉, 1)",
        "linear(0, 0.5🎉, 1)",
        "linear(0, 0.5 50%🎉, 1)",
    ] {
        assert!(parse_css_linear_easing(bad).is_err(), "expected `{bad}` to return Err cleanly");
    }
}

#[test]
fn css_syntax_l3_adjacent_tokens_comments_strict_ws_and_early_cap() {
    // Adjacent tokens without whitespace (verified against Chrome Blink).
    let adj = parse_css_linear_easing("linear(0, 50%0.25, 1)").unwrap();
    assert_eq!(
        adj,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.5, 0.25),
            LinearStop::new(1.0, 1.0),
        ]
    );
    let adj_plateau = parse_css_linear_easing("linear(0, 25%75%0.5, 1)").unwrap();
    assert_eq!(
        adj_plateau,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.25, 0.5),
            LinearStop::new(0.75, 0.5),
            LinearStop::new(1.0, 1.0),
        ]
    );
    assert_eq!(
        parse_css_linear_easing("linear(0, 0.5 25%75%, 1)").unwrap(),
        adj_plateau
    );
    let neg_adj = parse_css_linear_easing("linear(0, 0.5-50%, 1)").unwrap();
    assert_eq!(
        neg_adj,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.0, 0.5),
            LinearStop::new(1.0, 1.0),
        ]
    );
    let pos_adj = parse_css_linear_easing("linear(0, 0.5+50%, 1)").unwrap();
    assert_eq!(
        pos_adj,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.5, 0.5),
            LinearStop::new(1.0, 1.0),
        ]
    );
    let signed_plateau = parse_css_linear_easing("linear(0, 0.5-20% 80%, 1)").unwrap();
    assert_eq!(
        signed_plateau,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.0, 0.5),
            LinearStop::new(0.8, 0.5),
            LinearStop::new(1.0, 1.0),
        ]
    );

    // CSS comments (outer and inner, including commas/parens inside comments) and form-feed `\x0C`.
    let commented =
        parse_css_linear_easing("/* pre */ linear(0 /* a, b */, 0.5 /* mid ) */ 50%, 1) /* post */")
            .unwrap();
    assert_eq!(
        commented,
        vec![
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.5, 0.5),
            LinearStop::new(1.0, 1.0),
        ]
    );
    let ff = parse_css_linear_easing("\x0Clinear(0,\x0C0.5,1)\x0C").unwrap();
    assert_eq!(ff, commented);

    // Large percentage whose `/ 100.0` input still fits in `f32` (`1e39%` -> `1e37`) parses cleanly,
    // while bare `1e39` (non-finite `f32` output) and `1e41%` (`1e39` input) still reject.
    let huge_pct = parse_css_linear_easing("linear(0 0%, 1 1e39%)").unwrap();
    assert_eq!(huge_pct, vec![LinearStop::new(0.0, 0.0), LinearStop::new(1e37, 1.0)]);
    assert!(parse_css_linear_easing("linear(0, 1e39)").is_err());
    assert!(parse_css_linear_easing("linear(0 0%, 1 1e41%)").is_err());

    // Reject non-CSS whitespace (`\x0B`, `\u{00A0}`), unterminated outer/inner comments, and trailing junk.
    for bad in [
        "linear(0,\x0B0.5,1)",
        "\x0Blinear(0, 1)",
        "linear(0,\u{00A0}0.5,1)",
        "\u{00A0}linear(0, 1)",
        "linear(0, 1)\u{00A0}",
        "linear(0, 1 /*)",
        "linear(0, 0.5 /* unclosed, 1)",
        "/* unclosed linear(0, 1)",
        "linear(0, 1) /* unclosed",
        "linear(0, 1) extra",
        "linear(0, 1))",
    ] {
        assert!(parse_css_linear_easing(bad).is_err(), "expected `{bad}` to be rejected");
    }

    // Adversarial 1,000,000-stop input must reject early in O(1) memory at MAX_LINEAR_STOPS.
    let mut huge = String::with_capacity(20 + 4_000_000);
    huge.push_str("linear(0,");
    for _ in 0..1_000_000 {
        huge.push_str("0.5,");
    }
    huge.push_str("1)");
    assert!(parse_css_linear_easing(&huge).is_err());
}

#[test]
fn static_curve_partial_eq_is_consistent_on_nan() {
    static A: [LinearStop; 2] = [LinearStop::new(0.0, f32::NAN), LinearStop::new(1.0, 1.0)];
    static B: [LinearStop; 2] = [LinearStop::new(0.0, f32::NAN), LinearStop::new(1.0, 1.0)];
    let ca = LinearCurve::from_static(&A);
    let cb = LinearCurve::from_static(&B);
    assert_ne!(ca, ca, "self-comparison on NaN must match slice equality (false)");
    assert_ne!(ca, cb);
}

#[test]
fn linear_pool_stays_strictly_bounded_under_churn() {
    let _g = TEST_POOL_GUARD.write().unwrap_or_else(|e| e.into_inner());
    let first = LinearCurve::intern(&[
        LinearStop::new(0.0, 0.0),
        LinearStop::new(0.5, 0.12345),
        LinearStop::new(1.0, 1.0),
    ]);

    // Push 2,500 distinct curves (including wide 128-stop curves) to exercise both
    // MAX_POOL_ENTRIES and MAX_POOL_STOPS LRU eviction without leaking memory.
    let mut last = first;
    for i in 1..=2_500u32 {
        let mid = 0.01 + (i as f32) * 1e-4;
        if i % 10 == 0 {
            let mut wide = Vec::with_capacity(128);
            for k in 0..128u32 {
                let x = k as f32 / 127.0;
                wide.push(LinearStop::new(x, x + (i as f32) * 1e-5));
            }
            last = LinearCurve::intern(&wide);
        } else {
            last = LinearCurve::intern(&[
                LinearStop::new(0.0, 0.0),
                LinearStop::new(0.5, mid),
                LinearStop::new(1.0, 1.0),
            ]);
        }
        let (occupied, total_stops, bucket_refs) = pool_stats();
        assert!(occupied <= MAX_POOL_ENTRIES, "occupied {occupied} > {MAX_POOL_ENTRIES}");
        assert!(total_stops <= MAX_POOL_STOPS, "total_stops {total_stops} > {MAX_POOL_STOPS}");
        assert_eq!(bucket_refs, occupied, "by_hash index count must stay synced with occupied slots");
    }

    // Most recently inserted curve evaluates accurately.
    let expected_mid = 1.0 + 2_500.0 * 1e-5;
    assert!((last.evaluate(1.0) - expected_mid).abs() < 1e-4);

    // Evicted handle falls back cleanly to IDENTITY without panicking.
    assert_eq!(first.evaluate(0.5), 0.5);
}

#[test]
fn actively_evaluated_curve_survives_lru_churn_while_idle_curves_evict() {
    let _g = TEST_POOL_GUARD.write().unwrap_or_else(|e| e.into_inner());
    let hot = LinearCurve::intern(&[
        LinearStop::new(0.0, 0.0),
        LinearStop::new(0.25, 0.875),
        LinearStop::new(1.0, 1.0),
    ]);
    let idle = LinearCurve::intern(&[
        LinearStop::new(0.0, 0.0),
        LinearStop::new(0.25, 0.125),
        LinearStop::new(1.0, 1.0),
    ]);
    // Churn well past MAX_POOL_ENTRIES while actively evaluating `hot` on every step.
    for i in 0..(MAX_POOL_ENTRIES + 64) {
        let _ = LinearCurve::intern(&[
            LinearStop::new(0.0, 0.0),
            LinearStop::new(0.5, 0.2 + (i as f32) * 1e-4),
            LinearStop::new(1.0, 1.0),
        ]);
        assert!((hot.evaluate(0.25) - 0.875).abs() < 1e-6, "hot evicted at step {i}");
    }
    // `hot` remained resident throughout; `idle` was evicted and fell back to IDENTITY.
    assert!((hot.evaluate(0.25) - 0.875).abs() < 1e-6);
    assert_eq!(idle.evaluate(0.25), 0.25);
}
