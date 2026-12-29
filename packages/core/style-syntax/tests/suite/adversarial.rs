use nativeview_style_syntax::{
    parse_classes, parse_color_expr, parse_css_theme, AspectValue, BreakpointVariant, ColorAlpha,
    CssColorExpr, ColorSpec, ColorValue, ContainerSizeQuery, ContainerVariant, CssLength, CssValue,
    DisplayKind, FlexDir, FontSizeValue, GridTemplate, GroupState, GroupVariant, InsetEdge,
    InteractiveVariant, LengthUnit, LineCol, LineHeightValue, PlatformVariant, Rgba8,
    SemanticColor, SemanticStateVariant, SizeProperty, SizeValue, SpacingEdge, SpacingValue,
    StrokeWidth, TextTransformKind, ThemeScope, UtilityDecl, Variant,
};

#[test]
fn slash_disambiguation_opacity_line_height_fractions_and_aspect() {
    let src = "bg-primary/50 bg-[#ff00aa]/80 bg-[oklch(0.6_0.2_250)]/40 \
        text-sm/6 text-base/relaxed text-lg/[28px] text-[14px]/6 text-[14px]/[1.5] \
        text-[length:15px]/tight text-primary/50 text-[#ff00aa]/80 text-[oklch(0.6_0.2_250)]/40 \
        w-1/2 aspect-[16/9]";
    let parsed = parse_classes(src).expect("all slash forms must disambiguate cleanly");
    let u: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();

    assert_eq!(
        u[0],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Semantic(SemanticColor::Primary),
            alpha: Some(ColorAlpha::Percent(50.0)),
        })
    );
    assert_eq!(
        u[1],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Hex(Rgba8::new(0xff, 0x00, 0xaa, 0xff))),
            alpha: Some(ColorAlpha::Percent(80.0)),
        })
    );
    assert_eq!(
        u[2],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Oklch {
                l: 0.6,
                c: 0.2,
                h: 250.0,
                alpha: None,
            }),
            alpha: Some(ColorAlpha::Percent(40.0)),
        })
    );
    assert_eq!(
        u[3],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Sm,
            line_height: Some(LineHeightValue::Scale(6.0)),
        }
    );
    assert_eq!(
        u[4],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Base,
            line_height: Some(LineHeightValue::Relaxed),
        }
    );
    assert_eq!(
        u[5],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Lg,
            line_height: Some(LineHeightValue::Length(CssLength::new(28.0, LengthUnit::Px))),
        }
    );
    assert_eq!(
        u[6],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Length(CssLength::new(14.0, LengthUnit::Px)),
            line_height: Some(LineHeightValue::Scale(6.0)),
        }
    );
    assert_eq!(
        u[7],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Length(CssLength::new(14.0, LengthUnit::Px)),
            line_height: Some(LineHeightValue::Ratio(1.5)),
        }
    );
    assert_eq!(
        u[8],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Length(CssLength::new(15.0, LengthUnit::Px)),
            line_height: Some(LineHeightValue::Tight),
        }
    );
    assert_eq!(
        u[9],
        &UtilityDecl::TextColor(ColorSpec {
            color: ColorValue::Semantic(SemanticColor::Primary),
            alpha: Some(ColorAlpha::Percent(50.0)),
        })
    );
    assert_eq!(
        u[10],
        &UtilityDecl::TextColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Hex(Rgba8::new(0xff, 0x00, 0xaa, 0xff))),
            alpha: Some(ColorAlpha::Percent(80.0)),
        })
    );
    assert_eq!(
        u[11],
        &UtilityDecl::TextColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Oklch {
                l: 0.6,
                c: 0.2,
                h: 250.0,
                alpha: None,
            }),
            alpha: Some(ColorAlpha::Percent(40.0)),
        })
    );
    assert_eq!(
        u[12],
        &UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::Fraction(1, 2),
        }
    );
    assert_eq!(u[13], &UtilityDecl::AspectRatio(AspectValue::Ratio(16.0, 9.0)));

    // Explicit `length:` hint errors as length, not color.
    let err = parse_classes("border-[length:bad]").unwrap_err();
    assert!(err.message.contains("length"), "got: {err}");
}

#[test]
fn colons_inside_brackets_never_split_variants_and_checklist_stacks_parse() {
    // `:` inside `[url(https://...)]` must NOT split `https` as a variant!
    let url_src = "hover:bg-[url(https://example.com/hero.png)]";
    let err = parse_classes(url_src).unwrap_err();
    assert_eq!(
        err.span.slice(url_src),
        "bg-[url(https://example.com/hero.png)]"
    );
    assert!(
        !err.message.contains("unknown variant"),
        "must not split variant on `:` inside `[...]`, got: {err}"
    );

    // Checklist variant stacks + quoted data-state + starting + text-transform + design-doc tokens
    let src = "dark:md:group-hover:bg-primary/80 @md/sidebar:grid-cols-3 @min-[420px]/sidebar:grid-cols-4 \
        max-md:hidden min-[500px]:flex-row ios:pt-safe android:pb-kb focus-visible:ring-2 \
        data-[state=open]:rotate-90 data-[state=\"open\"]:bg-primary data-[state='open']:bg-accent \
        group-open:rotate-90 aria-expanded:rotate-180 \
        starting:opacity-0 starting:scale-95 uppercase lowercase capitalize normal-case \
        bg-[color:oklch(0.65_0.22_260)] bg-[color-mix(in_oklch,_var(--my\\_color)_80%,_transparent)]";
    let parsed = parse_classes(src).expect("all checklist stacks must parse");

    assert_eq!(parsed.classes[0].variants.len(), 3);
    assert_eq!(
        parsed.classes[1].variants[0].kind,
        Variant::Container(ContainerVariant::Size {
            query: ContainerSizeQuery::Md,
            name: Some("sidebar".into()),
        })
    );
    assert_eq!(parsed.classes[1].utility, UtilityDecl::GridCols(GridTemplate::Count(3)));
    assert_eq!(
        parsed.classes[2].variants[0].kind,
        Variant::Container(ContainerVariant::Size {
            query: ContainerSizeQuery::MinPx(420.0),
            name: Some("sidebar".into()),
        })
    );
    assert_eq!(
        parsed.classes[3].variants[0].kind,
        Variant::Breakpoint(BreakpointVariant::MaxMd)
    );
    assert_eq!(parsed.classes[3].utility, UtilityDecl::Display(DisplayKind::Hidden));
    assert_eq!(
        parsed.classes[4].variants[0].kind,
        Variant::Breakpoint(BreakpointVariant::MinPx(500.0))
    );
    assert_eq!(parsed.classes[4].utility, UtilityDecl::FlexDirection(FlexDir::Row));
    assert_eq!(parsed.classes[5].variants[0].kind, Variant::Platform(PlatformVariant::Ios));
    assert_eq!(
        parsed.classes[6].variants[0].kind,
        Variant::Platform(PlatformVariant::Android)
    );
    assert_eq!(
        parsed.classes[6].utility,
        UtilityDecl::Padding {
            edge: SpacingEdge::Bottom,
            value: SpacingValue::Keyboard,
        }
    );
    assert_eq!(
        parsed.classes[7].variants[0].kind,
        Variant::Interactive(InteractiveVariant::FocusVisible)
    );
    assert_eq!(parsed.classes[7].utility, UtilityDecl::RingWidth(StrokeWidth::Px(2.0)));
    let expected_data_open = Variant::DataAttr(nativeview_style_syntax::DataAttrVariant {
        key: "state".into(),
        value: Some("open".into()),
    });
    assert_eq!(parsed.classes[8].variants[0].kind, expected_data_open);
    assert_eq!(parsed.classes[8].utility, UtilityDecl::Rotate(90.0));
    assert_eq!(parsed.classes[9].variants[0].kind, expected_data_open);
    assert_eq!(parsed.classes[10].variants[0].kind, expected_data_open);
    assert_eq!(
        parsed.classes[11].variants[0].kind,
        Variant::Group(GroupVariant::unnamed(GroupState::Open))
    );
    assert_eq!(parsed.classes[11].utility, UtilityDecl::Rotate(90.0));
    assert_eq!(
        parsed.classes[12].variants[0].kind,
        Variant::SemanticState(SemanticStateVariant::Open)
    );
    assert_eq!(parsed.classes[13].variants[0].kind, Variant::Starting);
    assert_eq!(parsed.classes[13].utility, UtilityDecl::Opacity(0.0));
    assert_eq!(parsed.classes[14].variants[0].kind, Variant::Starting);
    assert_eq!(parsed.classes[15].utility, UtilityDecl::TextTransform(TextTransformKind::Uppercase));
    assert_eq!(parsed.classes[16].utility, UtilityDecl::TextTransform(TextTransformKind::Lowercase));
    assert_eq!(parsed.classes[17].utility, UtilityDecl::TextTransform(TextTransformKind::Capitalize));
    assert_eq!(parsed.classes[18].utility, UtilityDecl::TextTransform(TextTransformKind::None));
    assert!(matches!(
        parsed.classes[20].utility,
        UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::ColorMix { ref first, .. }),
            ..
        }) if matches!(&*first.color, CssColorExpr::Var { name, .. } if name == "--my_color")
    ));
}

#[test]
fn negative_arbitrary_values_overflow_guards_and_strict_rejection() {
    let valid = parse_classes(
        "-top-[13px] top-[-13px] -m-[--gutter] m-[var(--pad)] w-[var(--panel-w)] \
         max-w-[65ch] min-h-[100svh] rotate-[100grad]",
    )
    .expect("valid negative/arbitrary forms");
    assert_eq!(
        valid.classes[0].utility,
        UtilityDecl::Inset {
            edge: InsetEdge::Top,
            value: SizeValue::Length(CssLength::new(13.0, LengthUnit::Px)),
            negative: true,
        }
    );
    assert_eq!(
        valid.classes[1].utility,
        UtilityDecl::Inset {
            edge: InsetEdge::Top,
            value: SizeValue::Length(CssLength::new(-13.0, LengthUnit::Px)),
            negative: false,
        }
    );
    assert_eq!(
        valid.classes[2].utility,
        UtilityDecl::Margin {
            edge: SpacingEdge::All,
            value: SpacingValue::CustomVar {
                name: "--gutter".into(),
                negative: true,
            },
        }
    );
    assert_eq!(
        valid.classes[3].utility,
        UtilityDecl::Margin {
            edge: SpacingEdge::All,
            value: SpacingValue::CustomVar {
                name: "--pad".into(),
                negative: false,
            },
        }
    );
    assert_eq!(
        valid.classes[4].utility,
        UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::CustomVar("--panel-w".into()),
        }
    );
    assert_eq!(
        valid.classes[5].utility,
        UtilityDecl::Size {
            property: SizeProperty::MaxWidth,
            value: SizeValue::Length(CssLength::new(65.0, LengthUnit::Ch)),
        }
    );
    assert_eq!(
        valid.classes[6].utility,
        UtilityDecl::Size {
            property: SizeProperty::MinHeight,
            value: SizeValue::Length(CssLength::new(100.0, LengthUnit::Svh)),
        }
    );
    assert_eq!(valid.classes[7].utility, UtilityDecl::Rotate(90.0));

    // Hostile / invalid tokens: must return Err cleanly, NEVER panic (including integer overflow).
    let must_err = [
        "-[12px]",
        "-z-[-2147483648]",
        "-col-start-[-32768]",
        "-z--10",
        "-col-start--1",
        "grid-cols-+3",
        "col-span-+2",
        "w-+1/+2",
        "opacity-+50",
        "opacity-1e1",
        "bg-primary/+50",
        "bg-primary/1e1",
        "min-[+500px]:flex",
        "leading-+6",
        "p-1e2",
        "-top-auto",
        "-inset-auto",
        "translate-x-auto",
        "-translate-x-auto",
        "translate-x-fit",
        "p-[-4px]",
        "gap-[-4px]",
        "w-[-10px]",
        "h-[-10px]",
        "text-[-12px]",
        "border-[-2px]",
        "outline-[-2px]",
        "ring-[-2px]",
        "rounded-[-4px]",
        "ring-offset-[-2px]",
        "w-[--bad name]",
        "p-[--bad:name]",
        "bg-[oklch(0.5]0.2)",
        "hover:([)]:flex",
        "bg-[\"unclosed]",
        "text-sm/invalid",
    ];
    for bad in must_err {
        let res = parse_classes(bad);
        assert!(res.is_err(), "expected `{bad}` to return Err, got {res:?}");
    }
}

#[test]
fn utf8_char_boundaries_and_deep_nesting_never_panic_or_overflow_stack() {
    // Non-ASCII UTF-8 tokens and CSS errors preserve valid UTF-8 char-boundary slices.
    for utf8_bad in ["🔥", "hover:🔥", "é:flex", "bg-[🔥]", "text-日本語/50"] {
        let err = parse_classes(utf8_bad).unwrap_err();
        assert!(
            !err.span.slice(utf8_bad).is_empty(),
            "span must slice valid UTF-8 on `{utf8_bad}`, got {:?}",
            err.span
        );
    }

    let css_utf8_src = ":root { --a 🔥; }";
    let css_utf8_err = parse_css_theme(css_utf8_src).unwrap_err();
    assert_eq!(css_utf8_err.location, LineCol::new(1, 13));
    assert_eq!(css_utf8_err.span.slice(css_utf8_src), "🔥");

    let css_utf8_sym_src = ":root {\n  --a: 1px;\n  \u{3000}🔥\n}";
    let css_utf8_sym = parse_css_theme(css_utf8_sym_src).unwrap_err();
    assert_eq!(css_utf8_sym.location.line, 3);
    assert!(!css_utf8_sym.span.slice(css_utf8_sym_src).is_empty());

    // CSS `grad` angle unit in `hsl()` and `oklch()` (regression: `rad` previously shadowed `grad`).
    assert_eq!(
        parse_color_expr("hsl(100grad 50% 50%)").unwrap(),
        CssColorExpr::Hsl {
            h: 90.0,
            s: 50.0,
            l: 50.0,
            alpha: None,
        }
    );
    assert_eq!(
        parse_color_expr("oklch(0.6 0.2 200grad)").unwrap(),
        CssColorExpr::Oklch {
            l: 0.6,
            c: 0.2,
            h: 180.0,
            alpha: None,
        }
    );

    // Multi-byte UTF-8 spanning byte index 4 inside `oklch()` must return Err, never panic.
    assert!(parse_color_expr("oklch(ab€)").is_err());
    assert!(parse_color_expr("oklch(a🔥)").is_err());
    assert!(parse_color_expr("oklch(from/0.5)").is_err());
    // Negative subnormal percentage chroma must be rejected before `(v / 100.0) * 0.4` underflows.
    assert!(parse_color_expr("oklch(0.5 -1e-44% 120)").is_err());

    // Deeply nested brackets/parens in class token: bounded error, no stack overflow.
    let deep_class = format!("bg-{}#fff{}", "[".repeat(200), "]".repeat(200));
    assert!(parse_classes(&deep_class).is_err());

    // Deeply nested color-mix(), light-dark(), var(), and @variant: bounded error, no stack overflow.
    let deep_mix = format!(
        "{}red{}",
        "color-mix(in oklch, ".repeat(200),
        ", blue)".repeat(200)
    );
    assert!(parse_color_expr(&deep_mix).is_err());

    let deep_ld = format!("{}white{}", "light-dark(".repeat(200), ", black)".repeat(200));
    assert!(parse_color_expr(&deep_ld).is_err());

    let deep_var = format!(
        ":root {{ --x: {}#fff{}; }}",
        "var(--a, ".repeat(200),
        ")".repeat(200)
    );
    assert!(parse_css_theme(&deep_var).is_err());

    let deep_rules = format!(
        "{}--a: 1px;{}",
        "@variant x { ".repeat(200),
        " }".repeat(200)
    );
    assert!(parse_css_theme(&deep_rules).is_err());

    // Long input stress test (~20 KB class list & ~20 KB CSS sheet)
    let long_classes = "flex items-center gap-4 px-4 py-2 bg-primary/80 ".repeat(400);
    assert_eq!(parse_classes(&long_classes).unwrap().len(), 400 * 6);

    let mut long_css = String::from(":root {\n");
    for i in 0..500 {
        long_css.push_str(&format!("  --tok-{i}: oklch(0.65 0.15 260 / 80%);\n"));
    }
    long_css.push('}');
    assert_eq!(parse_css_theme(&long_css).unwrap().rules[0].declarations.len(), 500);
}

#[test]
fn real_world_verbatim_shadcn_v4_and_uniwind_css_with_edge_cases() {
    // Verbatim shadcn/ui Tailwind v4 globals.css (with leading UTF-8 BOM, import modifier,
    // wildcard namespace reset, named colors, !important, multi-layer shadow, escaped quotes, .light).
    let css = "\u{FEFF}@import \"tailwindcss\" source(\"../src\");\n\
@import \"tw-animate-css\";\n\
@custom-variant dark (&:is(.dark *));\n\
\n\
@theme inline {\n\
  --color-*: initial;\n\
  --color-background: var(--background);\n\
  --color-foreground: var(--foreground);\n\
  --color-canvas: white;\n\
  --color-clear: transparent;\n\
  --font-sans: var(--font-geist-sans);\n\
  --font-display: \"Foo\\\"Bar\", system-ui, sans-serif;\n\
  --radius-sm: calc(var(--radius) - 4px);\n\
  --radius-md: calc(var(--radius) - 2px);\n\
  --radius-lg: var(--radius);\n\
  --radius-xl: calc(var(--radius) + 4px);\n\
  --shadow-multi: rgb(0 0 0 / 0.1) 0 1px 2px, 0 2px 4px rgb(0 0 0 / 0.2);\n\
}\n\
\n\
:root, .light {\n\
  --radius: 0.625rem;\n\
  --background: oklch(1 0 0);\n\
  --foreground: oklch(0.145 0 0);\n\
  --primary: oklch(0.205 0 0) !important;\n\
  --destructive: oklch(0.577 0.245 27.325);\n\
}\n\
\n\
.dark {\n\
  --background: oklch(0.145 0 0);\n\
  --foreground: oklch(0.985 0 0);\n\
  --border: oklch(1 0 0 / 10%);\n\
  --input: oklch(1 0 0 / 15%);\n\
}\n\
\n\
@layer theme {\n\
  :root {\n\
    @variant light { --surface: #ffffff; }\n\
    @variant dark { --surface: #0b1120; }\n\
  }\n\
}\n";

    let sheet = parse_css_theme(css).expect("real-world shadcn + Uniwind CSS must parse");
    assert_eq!(sheet.imports, vec!["tailwindcss", "tw-animate-css"]);
    assert_eq!(sheet.rules.len(), 4);

    let theme_decls = &sheet.rules[0].declarations;
    assert_eq!(theme_decls[0].name, "--color-*");
    assert_eq!(theme_decls[0].value, CssValue::Raw("initial".into()));
    assert_eq!(
        theme_decls[3].value,
        CssValue::Color(CssColorExpr::Named("white".into()))
    );
    assert_eq!(
        theme_decls[4].value,
        CssValue::Color(CssColorExpr::Named("transparent".into()))
    );
    assert_eq!(
        theme_decls[6].value,
        CssValue::FontStack(vec![
            "Foo\\\"Bar".into(),
            "system-ui".into(),
            "sans-serif".into(),
        ])
    );
    assert_eq!(
        theme_decls[7].value,
        CssValue::Calc("calc(var(--radius) - 4px)".into())
    );
    assert!(matches!(theme_decls[11].value, CssValue::Raw(_)));

    assert_eq!(
        sheet.rules[1].scope,
        ThemeScope::SelectorList(vec![ThemeScope::Root, ThemeScope::LightClass])
    );
    assert_eq!(
        sheet.rules[1].declarations[3].value,
        CssValue::Color(CssColorExpr::Oklch {
            l: 0.205,
            c: 0.0,
            h: 0.0,
            alpha: None,
        })
    );
    assert_eq!(
        sheet.rules[2].declarations[2].value,
        CssValue::Color(CssColorExpr::Oklch {
            l: 1.0,
            c: 0.0,
            h: 0.0,
            alpha: Some(0.1),
        })
    );

    // Exact span on second selector in comma list (must point to `div.card`, not `.dark`).
    let bad_sel_list = ".dark, div.card { --a: 1px; }";
    let err = parse_css_theme(bad_sel_list).unwrap_err();
    assert_eq!(err.span.slice(bad_sel_list), "div.card");
    assert_eq!(err.location, LineCol::new(1, 8));

    // Malformed CSS values rejected cleanly.
    for bad_css in [
        ":root { --a: rgb(10, , 20, 30); }",
        ":root { --a: rgb(10, 20, 30, ); }",
        ":root { --a: calc(); }",
        ":root { --a: calc([1px)]; }",
        ":root, { --a: 1px; }",
        "[data-theme=\"x\" { --a: 1px; }",
    ] {
        assert!(
            parse_css_theme(bad_css).is_err(),
            "expected `{bad_css}` to return Err"
        );
    }
}

#[test]
fn all_design_doc_class_examples_parse_cleanly() {
    // Every utility class string from `docs/design/styling-system.md`.
    let examples = [
        "bg-background text-foreground p-4",
        "bg-background text-foreground rounded-lg p-4",
        "group flex-row items-center justify-between gap-3 px-4 py-2.5 \
         rounded-lg bg-card text-card-foreground border border-border \
         hover:bg-accent/50 focus-visible:ring-2 focus-visible:ring-ring \
         data-[state=open]:border-primary ios:pt-safe md:px-6 @md/sidebar:gap-4",
        "text-sm font-semibold text-foreground group-hover:text-primary",
        "flex-row items-center px-3 py-1.5 rounded-md",
        "bg-primary text-primary-foreground",
        "inline-flex flex-row items-center justify-center gap-2 rounded-md \
         cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 \
         disabled:opacity-50 disabled:pointer-events-none",
        "font-semibold text-center shrink min-w-0",
        "bg-primary hover:bg-primary/90 active:bg-primary/80",
        "bg-background border border-input hover:bg-accent",
        "min-h-8 px-3 py-1",
        "opacity-70 pointer-events-none",
        "uppercase tracking-wider",
        "starting:opacity-0 starting:scale-95",
    ];
    for cls in examples {
        parse_classes(cls).unwrap_or_else(|e| panic!("design doc example `{cls}` failed: {e}"));
    }
}
