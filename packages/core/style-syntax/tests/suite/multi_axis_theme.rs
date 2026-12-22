//! Regression tests for 2D multi-axis `css_theme!` cascade precedence, `@property` Level 1
//! validation & security sanitization, and relative `oklch(from ...)` Color 4/5 rules.

use nativeview_style_syntax::eval::{
    collect_scope_buckets, eval_color_expr, oklch_to_srgb, resolve_value, ResolvedVal,
};
use nativeview_style_syntax::{parse_color_expr, parse_css_theme, CssPropertySyntax, Polarity, Rgba8};

#[test]
fn cascade_precedence_multi_selector_nesting_and_property_dedup() {
    let css = r#"
@property --accent {
    syntax: "<color>";
    inherits: true;
    initial-value: #111111;
}
@property --accent {
    syntax: "<color>";
    inherits: false;
    initial-value: #2255aa;
}
:root {
    --background: #ffffff;
    --primary: var(--accent);
}
[data-skin="editorial"] {
    --background: #f0ede6;
    --radius: 4px;
}
.dark {
    --background: #121212;
}
[data-polarity="high-contrast-dark"] {
    --background: #000000;
}
[data-skin="a"], [data-skin="b"] {
    --radius: 10px;
    .dark {
        --background: #050607;
    }
}
"#;
    let sheet = parse_css_theme(css).expect("valid multi-axis CSS");
    let buckets = collect_scope_buckets(&sheet);

    // Duplicate @property deduplicates with last-wins semantics.
    assert_eq!(buckets.properties.len(), 1);
    assert!(!buckets.properties[0].inherits);
    assert_eq!(buckets.properties[0].initial_raw.as_deref(), Some("#2255aa"));

    // Polarity (.dark and [data-polarity="high-contrast-dark"]) beats skin base ([data-skin])
    // when no explicit 2D [data-skin][data-polarity] override exists.
    let resolve_bg = |skin: Option<&str>, pol: Polarity| -> Rgba8 {
        let env = buckets.env_for(skin, pol);
        let (val, span) = env.get("--background").expect("--background");
        let mut visiting = Vec::new();
        match resolve_value(val, *span, &env, pol.is_dark(), 0, &mut visiting)
            .expect("resolve --background")
            .expect("some value")
        {
            ResolvedVal::Color(c) => c,
            other => panic!("expected color, got {other:?}"),
        }
    };
    assert_eq!(
        resolve_bg(Some("editorial"), Polarity::Light),
        Rgba8::new(0xf0, 0xed, 0xe6, 255)
    );
    assert_eq!(
        resolve_bg(Some("editorial"), Polarity::Dark),
        Rgba8::new(0x12, 0x12, 0x12, 255)
    );
    assert_eq!(
        resolve_bg(Some("editorial"), Polarity::HighContrastDark),
        Rgba8::new(0x00, 0x00, 0x00, 255)
    );

    // Multi-selector list `[data-skin="a"], [data-skin="b"] { .dark { ... } }` propagates to ALL skins.
    assert_eq!(
        resolve_bg(Some("a"), Polarity::Dark),
        Rgba8::new(0x05, 0x06, 0x07, 255)
    );
    assert_eq!(
        resolve_bg(Some("b"), Polarity::Dark),
        Rgba8::new(0x05, 0x06, 0x07, 255)
    );
}

#[test]
fn property_initial_value_security_sanitization_and_level1_validation() {
    // 1. Unsafe CSS/HTML injection payloads rejected even under `syntax: "*"`.
    for bad in [
        "</style><script>alert(1)</script>",
        "red; color: blue",
        "red } body { display: none",
        "1 < 2",
        "url(https://evil.example/x.css)",
        "URL(javascript:alert(1))",
        "env(safe-area-inset-top)",
        "var(--x)",
        "\"unterminated",
        "calc(1px + (2px)",
        "foo\x00bar",
        "foo\x07bar",
    ] {
        let css = format!(
            "@property --inj {{ syntax: \"*\"; inherits: false; initial-value: {bad}; }}"
        );
        assert!(parse_css_theme(&css).is_err(), "expected rejection for `{bad}`");
    }

    // Quoted string containing `var(` or `env(` under `*` must NOT false-positive.
    let quoted_ok = parse_css_theme(
        "@property --label { syntax: \"*\"; inherits: true; initial-value: \"example var(--ok) env(x)\"; }",
    )
    .expect("quoted var()/env() in universal syntax is safe");
    assert_eq!(quoted_ok.properties[0].syntax, CssPropertySyntax::Universal);

    // 2. Non-computationally-independent `<color>` values rejected.
    for bad_color in [
        "light-dark(#fff, #000)",
        "currentcolor",
        "CurrentColor",
        "inherit",
        "initial",
        "unset",
        "revert",
    ] {
        let css = format!(
            "@property --c {{ syntax: \"<color>\"; inherits: true; initial-value: {bad_color}; }}"
        );
        assert!(
            parse_css_theme(&css).is_err(),
            "expected `<color>` rejection for `{bad_color}`"
        );
    }

    // 3. Relative `<length>` units rejected; absolute units & zero variants accepted.
    for bad_len in ["1rem", "2em", "10ch", "50vw", "100vh", "100dvh", "25cqw", "50%"] {
        let css = format!(
            "@property --l {{ syntax: \"<length>\"; inherits: false; initial-value: {bad_len}; }}"
        );
        assert!(
            parse_css_theme(&css).is_err(),
            "expected `<length>` rejection for `{bad_len}`"
        );
    }
    for ok_len in ["0", "0.0", "-0", "16px", "16PX", "1in", "2.54cm", "10mm", "12pt", "1pc", "4Q"] {
        let css = format!(
            "@property --l {{ syntax: \"<length>\"; inherits: false; initial-value: {ok_len}; }}"
        );
        assert!(
            parse_css_theme(&css).is_ok(),
            "expected `<length>` acceptance for `{ok_len}`"
        );
    }

    // 4. `<custom-ident>` rejects CSS-wide keywords and digit-leading / `--` tokens.
    for bad_ident in [
        "initial",
        "inherit",
        "unset",
        "revert",
        "revert-layer",
        "123",
        "-1px",
        "--foo",
    ] {
        let css = format!(
            "@property --id {{ syntax: \"<custom-ident>\"; inherits: false; initial-value: {bad_ident}; }}"
        );
        assert!(
            parse_css_theme(&css).is_err(),
            "expected `<custom-ident>` rejection for `{bad_ident}`"
        );
    }
    assert!(
        parse_css_theme(
            "@property --id { syntax: \"<custom-ident>\"; inherits: false; initial-value: smooth-fade; }"
        )
        .is_ok()
    );

    // 5. Case-insensitive angle & time units and zero variants (`0.0`, `-0`).
    for ok_angle in ["0", "0.0", "-0", "180DEG", "0.5TURN", "200GRAD", "3.14RAD"] {
        let css = format!(
            "@property --a {{ syntax: \"<angle>\"; inherits: false; initial-value: {ok_angle}; }}"
        );
        assert!(
            parse_css_theme(&css).is_ok(),
            "expected `<angle>` acceptance for `{ok_angle}`"
        );
    }
    for ok_time in ["0", "0.0", "-0", "250MS", "1.5S"] {
        let css = format!(
            "@property --t {{ syntax: \"<time>\"; inherits: false; initial-value: {ok_time}; }}"
        );
        assert!(
            parse_css_theme(&css).is_ok(),
            "expected `<time>` acceptance for `{ok_time}`"
        );
    }
}

#[test]
fn relative_oklch_calc_rules_scientific_notation_and_fp_origin_preservation() {
    let no_vars = |_: &str, _: usize| None;

    // 1. Scientific notation in calc().
    let sci = parse_color_expr(
        "oklch(from oklch(0.5 0.1 200deg) calc(l + 1e-1) calc(c + 5E-2) calc(h + 1e2deg))",
    )
    .expect("scientific notation parses");
    assert_eq!(
        eval_color_expr(&sci, false, &no_vars, 0).unwrap(),
        oklch_to_srgb(0.6, 0.15, 300.0, Some(1.0))
    );

    // 2. Preserves floating-point explicit hue on achromatic `oklch(0.6 0 240)` origin instead of
    //    quantizing through 8-bit sRGB and losing hue `240` to powerless `0`.
    let from_achromatic_hue =
        parse_color_expr("oklch(from oklch(0.6 0 240) l 0.18 h)").expect("achromatic origin");
    let expected_blue = oklch_to_srgb(0.6, 0.18, 240.0, Some(1.0));
    let got = eval_color_expr(&from_achromatic_hue, false, &no_vars, 0).unwrap();
    assert_eq!(
        got, expected_blue,
        "must preserve origin hue 240deg when c == 0"
    );

    // 3. CSS Color 4/5 unit rules: `%` forbidden on H, angles forbidden on L/C/Alpha, `none` forbidden in calc().
    assert!(parse_color_expr("oklch(from #3b82f6 l c calc(h + 50%))").is_err());
    assert!(parse_color_expr("oklch(from #3b82f6 calc(l + 10deg) c h)").is_err());
    assert!(parse_color_expr("oklch(from #3b82f6 l calc(c + 0.5turn) h)").is_err());
    assert!(parse_color_expr("oklch(from #3b82f6 l c h / calc(alpha + 1rad))").is_err());
    assert!(parse_color_expr("oklch(from #3b82f6 calc(none + 0.5) c h)").is_err());

    // 4. Case-insensitive angle units on direct H channel.
    let upper_deg = parse_color_expr("oklch(from oklch(0.6 0.15 60) l c 180DEG)").unwrap();
    assert_eq!(
        eval_color_expr(&upper_deg, false, &no_vars, 0).unwrap(),
        oklch_to_srgb(0.6, 0.15, 180.0, Some(1.0))
    );
}
