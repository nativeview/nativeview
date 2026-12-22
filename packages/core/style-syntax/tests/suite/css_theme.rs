use nativeview_style_syntax::{
    parse_css_theme, CssColorExpr, CssColorMixSpace, CssLength, CssValue, HueInterpolation, LengthUnit,
    LineCol, Rgba8, ThemePropKind, ThemeScope,
};

#[test]
fn parses_realistic_shadcn_tailwind_v4_theme_sheet() {
    let css = r#"
/* shadcn + Tailwind CSS v4 theme sheet */
@import "tailwindcss";
@custom-variant dark (&:is(.dark *));

@theme inline {
    --color-background: var(--background);
    --color-foreground: var(--foreground, #0f172a);
    --color-primary: var(--primary);
    --color-accent: light-dark(#2563eb, oklch(0.75 0.19 260));
    --color-hover: color-mix(in oklch, var(--primary) 85%, white);
    --color-tint: color-mix(in srgb, #ff0000 30%, #0000ff 70%);
    --color-lab-mix: color-mix(in oklab, oklab(0.65 0.1 -0.1) 60%, transparent);
    --color-hue-mix: color-mix(in oklch longer hue, oklch(0.6 0.2 30) 50%, oklch(0.6 0.2 210));
    --radius-sm: calc(var(--radius) - 4px);
    --radius-md: 0.5rem;
    --spacing-card: 16px;
    --font-sans: "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    --text-body: 0.9375rem;
    --shadow-sm: 0 1px 2px 0 rgb(0 0 0 / 0.05);
}

:root {
    --background: oklch(1 0 0);
    --foreground: #09090b;
    --primary: oklch(0.205 0 0);
    --radius: 0.625rem;
    --hex3: #f0a;
    --hex4: #f0a8;
    --hex8: #1e293bcc;
    --rgb-legacy: rgba(30, 41, 59, 0.5);
    --rgb-modern: rgb(30 41 59 / 80%);
    --hsl-modern: hsl(210deg 40% 98% / 0.9);
    --oklab-val: oklab(0.65 0.12 -0.08 / 75%);
    --oklch-none: oklch(0.98 0 none / 50%);
}

.dark {
    --background: oklch(0.145 0 0);
    --foreground: oklch(0.985 0 0);
    --primary: oklch(0.922 0 0);
}

[data-theme="ocean"] {
    --primary: oklch(0.62 0.18 235);
    --accent: #0ea5e9;
}

@layer theme {
    :root {
        @variant light {
            --surface: #ffffff;
        }
        @variant dark {
            --surface: #0b1120;
        }
        @variant midnight {
            --surface: #020617;
        }
    }
}
"#;

    let sheet = parse_css_theme(css).expect("valid shadcn/Tailwind v4 theme CSS");
    assert_eq!(sheet.imports, vec!["tailwindcss"]);
    assert_eq!(sheet.custom_variants.len(), 1);
    assert_eq!(sheet.custom_variants[0].name, "dark");

    assert_eq!(sheet.rules.len(), 5);
    assert_eq!(sheet.rules[0].scope, ThemeScope::Theme { inline: true });
    assert_eq!(sheet.rules[1].scope, ThemeScope::Root);
    assert_eq!(sheet.rules[2].scope, ThemeScope::DarkClass);
    assert_eq!(sheet.rules[3].scope, ThemeScope::DataTheme("ocean".into()));
    assert_eq!(sheet.rules[4].scope, ThemeScope::LayerTheme);

    // Check @theme inline declarations
    let t = &sheet.rules[0].declarations;
    assert_eq!(t[0].kind, ThemePropKind::Color);
    assert_eq!(
        t[0].value,
        CssValue::Var {
            name: "--background".into(),
            fallback: None,
        }
    );
    assert_eq!(
        t[1].value,
        CssValue::Var {
            name: "--foreground".into(),
            fallback: Some(Box::new(CssValue::Color(CssColorExpr::Hex(Rgba8::new(
                0x0f, 0x17, 0x2a, 0xff
            ))))),
        }
    );
    assert!(matches!(
        t[3].value,
        CssValue::Color(CssColorExpr::LightDark { .. })
    ));
    assert!(matches!(
        t[4].value,
        CssValue::Color(CssColorExpr::ColorMix {
            space: CssColorMixSpace::Oklch,
            hue: None,
            ..
        })
    ));
    assert!(matches!(
        t[5].value,
        CssValue::Color(CssColorExpr::ColorMix {
            space: CssColorMixSpace::Srgb,
            ..
        })
    ));
    assert!(matches!(
        t[6].value,
        CssValue::Color(CssColorExpr::ColorMix {
            space: CssColorMixSpace::Oklab,
            ..
        })
    ));
    assert!(matches!(
        t[7].value,
        CssValue::Color(CssColorExpr::ColorMix {
            space: CssColorMixSpace::Oklch,
            hue: Some(HueInterpolation::Longer),
            ..
        })
    ));
    assert_eq!(t[8].kind, ThemePropKind::Radius);
    assert!(matches!(t[8].value, CssValue::Calc(ref s) if s == "calc(var(--radius) - 4px)"));
    assert_eq!(
        t[9].value,
        CssValue::Length(CssLength::new(0.5, LengthUnit::Rem))
    );
    assert_eq!(t[10].kind, ThemePropKind::Spacing);
    assert_eq!(
        t[10].value,
        CssValue::Length(CssLength::new(16.0, LengthUnit::Px))
    );
    assert_eq!(t[11].kind, ThemePropKind::Font);
    assert_eq!(
        t[11].value,
        CssValue::FontStack(vec![
            "Inter".into(),
            "-apple-system".into(),
            "BlinkMacSystemFont".into(),
            "Segoe UI".into(),
            "sans-serif".into(),
        ])
    );
    assert_eq!(t[12].kind, ThemePropKind::Text);
    assert_eq!(t[13].kind, ThemePropKind::Shadow);

    // Check :root color formats
    let r = &sheet.rules[1].declarations;
    assert_eq!(
        r[4].value,
        CssValue::Color(CssColorExpr::Hex(Rgba8::new(0xff, 0x00, 0xaa, 0xff)))
    );
    assert_eq!(
        r[5].value,
        CssValue::Color(CssColorExpr::Hex(Rgba8::new(0xff, 0x00, 0xaa, 0x88)))
    );
    assert_eq!(
        r[6].value,
        CssValue::Color(CssColorExpr::Hex(Rgba8::new(0x1e, 0x29, 0x3b, 0xcc)))
    );
    assert_eq!(
        r[7].value,
        CssValue::Color(CssColorExpr::Rgb {
            r: 30.0,
            g: 41.0,
            b: 59.0,
            alpha: Some(0.5),
        })
    );
    assert_eq!(
        r[8].value,
        CssValue::Color(CssColorExpr::Rgb {
            r: 30.0,
            g: 41.0,
            b: 59.0,
            alpha: Some(0.8),
        })
    );
    assert_eq!(
        r[9].value,
        CssValue::Color(CssColorExpr::Hsl {
            h: 210.0,
            s: 40.0,
            l: 98.0,
            alpha: Some(0.9),
        })
    );
    assert_eq!(
        r[10].value,
        CssValue::Color(CssColorExpr::Oklab {
            l: 0.65,
            a: 0.12,
            b: -0.08,
            alpha: Some(0.75),
        })
    );
    assert_eq!(
        r[11].value,
        CssValue::Color(CssColorExpr::Oklch {
            l: 0.98,
            c: 0.0,
            h: 0.0,
            alpha: Some(0.5),
        })
    );

    // Check nested @layer theme -> :root -> @variant light/dark/midnight
    let layer_root = &sheet.rules[4].nested[0];
    assert_eq!(layer_root.scope, ThemeScope::Root);
    assert_eq!(layer_root.nested.len(), 3);
    assert_eq!(layer_root.nested[0].scope, ThemeScope::Variant("light".into()));
    assert_eq!(layer_root.nested[1].scope, ThemeScope::Variant("dark".into()));
    assert_eq!(
        layer_root.nested[2].scope,
        ThemeScope::Variant("midnight".into())
    );
}

#[test]
fn css_errors_report_exact_line_and_column() {
    // Line 3, col 15: invalid 5-digit hex
    let bad_hex = "@theme {\n  --a: #fff;\n  --color-bad: #12345;\n}\n";
    let err = parse_css_theme(bad_hex).unwrap_err();
    assert_eq!(err.location, LineCol::new(3, 16));
    assert!(err.message.contains("invalid hex"), "got: {err}");

    // Unterminated block comment on line 2 col 1
    let bad_comment = "@theme {}\n/* unclosed comment";
    let err = parse_css_theme(bad_comment).unwrap_err();
    assert_eq!(err.location, LineCol::new(2, 1));
    assert!(err.message.contains("comment"), "got: {err}");

    // Missing colon on line 2
    let bad_decl = ":root {\n  --primary #fff;\n}";
    let err = parse_css_theme(bad_decl).unwrap_err();
    assert_eq!(err.location.line, 2);
    assert!(err.message.contains("expected `:`"), "got: {err}");

    // Unclosed brace
    let unclosed = ":root {\n  --a: 10px;\n";
    let err = parse_css_theme(unclosed).unwrap_err();
    assert_eq!(err.location, LineCol::new(1, 7));
    assert!(err.message.contains("unclosed `{`"), "got: {err}");

    // Bad oklch channel count
    let bad_oklch = "@theme {\n  --color-x: oklch(0.5 0.2);\n}";
    let err = parse_css_theme(bad_oklch).unwrap_err();
    assert_eq!(err.location.line, 2);
    assert!(err.message.contains("expects 3 channels"), "got: {err}");

    // Bad color-mix arguments
    let bad_mix = "@theme {\n  --color-x: color-mix(in oklch, red);\n}";
    let err = parse_css_theme(bad_mix).unwrap_err();
    assert_eq!(err.location.line, 2);
    assert!(err.message.contains("expects 3"), "got: {err}");

    // Unsupported selector
    let bad_sel = "div.card { --a: 1px; }";
    let err = parse_css_theme(bad_sel).unwrap_err();
    assert_eq!(err.location, LineCol::new(1, 1));
    assert!(err.message.contains("unsupported theme selector"), "got: {err}");
}

#[test]
fn css_selector_lists_inline_comments_and_color_units() {
    let css = r#"
.dark, [data-theme="dark"] {
    --a: rgb(100% /* red */ 0% 50% / 50%);
    --b: hsl(0.5turn 50% 25%);
    --c: oklch(65% 50% 0.5turn / 50%);
    --d: color-mix(in oklch, 70% #ff0000, #0000ff);
}
:root.dark {
    --e: 0;
}
"#;
    let sheet = parse_css_theme(css).expect("valid advanced CSS theme");
    assert_eq!(sheet.rules.len(), 2);
    assert_eq!(
        sheet.rules[0].scope,
        ThemeScope::SelectorList(vec![
            ThemeScope::DarkClass,
            ThemeScope::DataTheme("dark".into()),
        ])
    );
    assert_eq!(sheet.rules[1].scope, ThemeScope::DarkClass);

    let d = &sheet.rules[0].declarations;
    assert_eq!(
        d[0].value,
        CssValue::Color(CssColorExpr::Rgb {
            r: 255.0,
            g: 0.0,
            b: 127.5,
            alpha: Some(0.5),
        })
    );
    assert_eq!(
        d[1].value,
        CssValue::Color(CssColorExpr::Hsl {
            h: 180.0,
            s: 50.0,
            l: 25.0,
            alpha: None,
        })
    );
    assert_eq!(
        d[2].value,
        CssValue::Color(CssColorExpr::Oklch {
            l: 0.65,
            c: 0.2,
            h: 180.0,
            alpha: Some(0.5),
        })
    );
    assert!(matches!(
        d[3].value,
        CssValue::Color(CssColorExpr::ColorMix {
            space: CssColorMixSpace::Oklch,
            ref first,
            ..
        }) if first.percent == Some(70.0)
    ));
    assert_eq!(
        sheet.rules[1].declarations[0].value,
        CssValue::Length(CssLength::new(0.0, LengthUnit::Unitless))
    );
}

#[test]
fn css_relative_oklch_parse_eval_clamping_and_errors() {
    use nativeview_style_syntax::eval::{
        color_expr_is_dynamic, color_expr_uses_light_dark, eval_color_expr, oklch_to_srgb,
    };
    use nativeview_style_syntax::{parse_color_expr, OklchChannel, RelativeChannelExpr, Rgba8};

    // 1. Identity roundtrip preserves RGB and origin alpha when `/ alpha` is omitted.
    let origin = Rgba8::new(59, 130, 246, 180);
    let expr = parse_color_expr("oklch(from rgb(59 130 246 / 70.588%) l c h)").unwrap();
    let evaluated = eval_color_expr(&expr, false, &|_, _| None, 0).unwrap();
    assert_eq!(evaluated, origin);

    // 2. Relative channel calc with var(--primary), percentages, angle units, and explicit alpha.
    let rel = parse_color_expr("oklch(from var(--primary) calc(l + 0.08) calc(c * 0.85) calc(h + 0.5turn) / 80%)")
        .unwrap();
    assert!(color_expr_is_dynamic(&rel));
    assert!(!color_expr_uses_light_dark(&rel));
    assert!(matches!(
        rel,
        CssColorExpr::RelativeOklch {
            l: RelativeChannelExpr::Calc(_),
            c: RelativeChannelExpr::Calc(_),
            h: RelativeChannelExpr::Calc(_),
            alpha: Some(RelativeChannelExpr::Literal(_)),
            ..
        }
    ));
    let primary = CssValue::Color(CssColorExpr::Oklch {
        l: 0.60,
        c: 0.20,
        h: 40.0,
        alpha: None,
    });
    let derived = eval_color_expr(
        &rel,
        false,
        &|name, _| (name == "--primary").then(|| Ok(primary.clone())),
        0,
    )
    .unwrap();
    // Compare against direct oklch_to_srgb from the sRGB-roundtripped origin.
    let base_rgba = oklch_to_srgb(0.60, 0.20, 40.0, None);
    let [bl, bc, bh] = nativeview_abi::oklch::srgb_to_oklch(base_rgba.r, base_rgba.g, base_rgba.b);
    let expected = oklch_to_srgb(bl + 0.08, bc * 0.85, bh + 180.0, Some(0.8));
    assert_eq!(derived, expected);

    // 3. `calc()` with division `/` inside channels must not confuse the top-level `/ alpha` split.
    let with_div = parse_color_expr("oklch(from #3b82f6 clamp(0.1, l + 0.1, 0.9) calc(c / 2) h / calc(alpha * 0.5))")
        .unwrap();
    let div_res = eval_color_expr(&with_div, false, &|_, _| None, 0).unwrap();
    assert_eq!(div_res.a, 128);

    // 4. Out-of-bounds clamping (L > 1, L < 0, negative C, out-of-gamut chroma, alpha > 1).
    let clamped_hi = parse_color_expr("oklch(from #3b82f6 calc(l + 2.0) calc(c * 10) h / calc(alpha + 5))")
        .unwrap();
    assert_eq!(
        eval_color_expr(&clamped_hi, false, &|_, _| None, 0).unwrap(),
        Rgba8::new(255, 255, 255, 255)
    );
    let clamped_lo = parse_color_expr("oklch(from #3b82f6 calc(l - 2.0) calc(c - 1.0) none / calc(alpha - 2))")
        .unwrap();
    assert_eq!(
        eval_color_expr(&clamped_lo, false, &|_, _| None, 0).unwrap(),
        Rgba8::new(0, 0, 0, 0)
    );

    // 5. LightDark propagation inside RelativeOklch.
    let ld_rel = parse_color_expr("oklch(from light-dark(#222222, #eeeeee) l c h)").unwrap();
    assert!(color_expr_uses_light_dark(&ld_rel));
    assert_eq!(
        eval_color_expr(&ld_rel, false, &|_, _| None, 0).unwrap(),
        Rgba8::new(0x22, 0x22, 0x22, 255)
    );
    assert_eq!(
        eval_color_expr(&ld_rel, true, &|_, _| None, 0).unwrap(),
        Rgba8::new(0xee, 0xee, 0xee, 255)
    );

    // 6. Malformed relative oklch expressions fail at parse time.
    assert!(parse_color_expr("oklch(from #3b82f6 l c)").is_err());
    assert!(parse_color_expr("oklch(from #3b82f6 calc(l + ) c h)").is_err());
    assert!(parse_color_expr("oklch(from #3b82f6 calc(bogus + 1) c h)").is_err());
    assert!(parse_color_expr("oklch(from #3b82f6 l c h / 50% / 20%)").is_err());
    assert_eq!(
        parse_color_expr("oklch(from #3b82f6 l c h)").unwrap(),
        CssColorExpr::RelativeOklch {
            origin: Box::new(CssColorExpr::Hex(Rgba8::new(0x3b, 0x82, 0xf6, 255))),
            l: RelativeChannelExpr::Channel(OklchChannel::L),
            c: RelativeChannelExpr::Channel(OklchChannel::C),
            h: RelativeChannelExpr::Channel(OklchChannel::H),
            alpha: None,
        }
    );
}

#[test]
fn css_2d_multi_axis_selectors_and_property_rules_parse_and_validate() {
    use nativeview_style_syntax::eval::collect_scope_buckets;
    use nativeview_style_syntax::{CssPropertySyntax, Polarity};

    let css = r#"
@property --brand-accent {
    syntax: "<color>";
    inherits: true;
    initial-value: #2563eb;
}
@property --card-pad {
    syntax: "<length>";
    inherits: false;
    initial-value: 16px;
}
@property --spin-angle {
    syntax: "<angle>";
    inherits: false;
    initial-value: 45deg;
}
@property --free-form {
    syntax: "*";
    inherits: true;
}

:root {
    --radius: 8px;
    --primary: var(--brand-accent);
}
[data-polarity="high-contrast-dark"] {
    --background: #000000;
}
[data-skin="editorial"] {
    --radius: 4px;
    --primary: #171614;
}
[data-skin="editorial"].dark {
    --primary: #e8e4dc;
}
[data-skin="editorial"][data-polarity="high-contrast-dark"] {
    --primary: #f4f2ec;
    --background: #000000;
}
"#;

    let sheet = parse_css_theme(css).expect("2D CSS theme with @property must parse");
    assert_eq!(sheet.properties.len(), 4);
    assert_eq!(sheet.properties[0].name, "--brand-accent");
    assert_eq!(sheet.properties[0].syntax, CssPropertySyntax::Color);
    assert!(sheet.properties[0].inherits);
    assert_eq!(sheet.properties[0].initial_raw.as_deref(), Some("#2563eb"));
    assert_eq!(sheet.properties[1].syntax, CssPropertySyntax::Length);
    assert!(!sheet.properties[1].inherits);
    assert_eq!(sheet.properties[2].syntax, CssPropertySyntax::Angle);
    assert_eq!(sheet.properties[3].syntax, CssPropertySyntax::Universal);
    assert!(sheet.properties[3].initial_value.is_none());

    assert_eq!(
        sheet.rules[1].scope,
        ThemeScope::Axis {
            skin: None,
            polarity: Some(Polarity::HighContrastDark),
        }
    );
    assert_eq!(
        sheet.rules[2].scope,
        ThemeScope::Axis {
            skin: Some("editorial".into()),
            polarity: None,
        }
    );
    assert_eq!(
        sheet.rules[3].scope,
        ThemeScope::Axis {
            skin: Some("editorial".into()),
            polarity: Some(Polarity::Dark),
        }
    );
    assert_eq!(
        sheet.rules[4].scope,
        ThemeScope::Axis {
            skin: Some("editorial".into()),
            polarity: Some(Polarity::HighContrastDark),
        }
    );

    let buckets = collect_scope_buckets(&sheet);
    assert_eq!(
        buckets.skin_names().into_iter().collect::<Vec<_>>(),
        vec!["editorial"]
    );
    let ed_hc_dark = buckets.env_for(Some("editorial"), Polarity::HighContrastDark);
    assert!(ed_hc_dark.contains_key("--brand-accent"));
    assert!(ed_hc_dark.contains_key("--radius"));

    // Span-accurate @property & selector validation errors.
    let err_missing_init = parse_css_theme(
        "@property --x {\n  syntax: \"<color>\";\n  inherits: true;\n}",
    )
    .unwrap_err();
    assert!(err_missing_init.message.contains("initial-value"));

    let err_bad_init = parse_css_theme(
        "@property --x {\n  syntax: \"<color>\";\n  inherits: true;\n  initial-value: 12px;\n}",
    )
    .unwrap_err();
    assert_eq!(err_bad_init.location.line, 4);
    assert!(err_bad_init.message.contains("<color>"));

    let err_var_init = parse_css_theme(
        "@property --x {\n  syntax: \"<color>\";\n  inherits: true;\n  initial-value: var(--other);\n}",
    )
    .unwrap_err();
    assert!(err_var_init.message.contains("var("));

    let err_bad_syntax = parse_css_theme(
        "@property --x {\n  syntax: \"<bogus>\";\n  inherits: false;\n  initial-value: 0;\n}",
    )
    .unwrap_err();
    assert_eq!(err_bad_syntax.location.line, 2);

    let err_bad_polarity = parse_css_theme("[data-polarity=\"neon\"] { --a: 1px; }").unwrap_err();
    assert!(err_bad_polarity.message.contains("data-polarity"));

    let err_dup_pol = parse_css_theme(".light.dark { --a: 1px; }").unwrap_err();
    assert!(err_dup_pol.message.contains("duplicate polarity"));
}
