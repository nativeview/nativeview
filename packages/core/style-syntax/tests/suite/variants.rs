use nativeview_style_syntax::{
    parse_classes, AnchoredFallback, BreakpointVariant, ByteSpan, ColorAlpha, ColorSchemeVariant,
    ColorValue, ContainerSizeQuery, ContainerVariant, DataAttrVariant, DisplayKind,
    EnvironmentVariant, GridTemplate, GroupState, GroupVariant, InteractiveVariant,
    PlatformVariant, SemanticColor, SemanticStateVariant, SpacingEdge, SpacingValue, UtilityDecl,
    Variant,
};

#[test]
fn interactive_and_semantic_state_variants() {
    let cases = [
        ("hover:flex", Variant::Interactive(InteractiveVariant::Hover)),
        ("focus:flex", Variant::Interactive(InteractiveVariant::Focus)),
        (
            "focus-visible:flex",
            Variant::Interactive(InteractiveVariant::FocusVisible),
        ),
        (
            "focus-within:flex",
            Variant::Interactive(InteractiveVariant::FocusWithin),
        ),
        ("active:flex", Variant::Interactive(InteractiveVariant::Active)),
        (
            "disabled:flex",
            Variant::Interactive(InteractiveVariant::Disabled),
        ),
        (
            "drag-over:flex",
            Variant::Interactive(InteractiveVariant::DragOver),
        ),
        ("open:flex", Variant::SemanticState(SemanticStateVariant::Open)),
        (
            "data-[state=open]:flex",
            Variant::DataAttr(DataAttrVariant {
                key: "state".into(),
                value: Some("open".into()),
            }),
        ),
        (
            "checked:flex",
            Variant::SemanticState(SemanticStateVariant::Checked),
        ),
        (
            "aria-checked:flex",
            Variant::SemanticState(SemanticStateVariant::Checked),
        ),
        (
            "indeterminate:flex",
            Variant::SemanticState(SemanticStateVariant::Indeterminate),
        ),
        (
            "selected:flex",
            Variant::SemanticState(SemanticStateVariant::Selected),
        ),
        (
            "aria-selected:flex",
            Variant::SemanticState(SemanticStateVariant::Selected),
        ),
        (
            "invalid:flex",
            Variant::SemanticState(SemanticStateVariant::Invalid),
        ),
        (
            "aria-invalid:flex",
            Variant::SemanticState(SemanticStateVariant::Invalid),
        ),
        (
            "read-only:flex",
            Variant::SemanticState(SemanticStateVariant::ReadOnly),
        ),
    ];

    for (input, expected) in cases {
        let parsed = parse_classes(input).unwrap_or_else(|e| panic!("failed on {input}: {e}"));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed.classes[0].variants.len(), 1);
        assert_eq!(parsed.classes[0].variants[0].kind, expected);
        assert_eq!(parsed.classes[0].utility, UtilityDecl::Display(DisplayKind::Flex));
    }
}

#[test]
fn group_color_scheme_platform_and_environment_variants() {
    let cases = [
        (
            "group-hover:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::Hover)),
        ),
        (
            "group-focus:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::Focus)),
        ),
        (
            "group-focus-visible:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::FocusVisible)),
        ),
        (
            "group-focus-within:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::FocusWithin)),
        ),
        (
            "group-active:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::Active)),
        ),
        (
            "group-open:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::Open)),
        ),
        (
            "group-aria-expanded:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::Open)),
        ),
        (
            "group-disabled:hidden",
            Variant::Group(GroupVariant::unnamed(GroupState::Disabled)),
        ),
        (
            "group-hover/card:hidden",
            Variant::Group(GroupVariant {
                state: GroupState::Hover,
                name: Some("card".into()),
            }),
        ),
        ("dark:hidden", Variant::ColorScheme(ColorSchemeVariant::Dark)),
        ("light:hidden", Variant::ColorScheme(ColorSchemeVariant::Light)),
        (
            "hc:hidden",
            Variant::ColorScheme(ColorSchemeVariant::HighContrast),
        ),
        (
            "high-contrast:hidden",
            Variant::ColorScheme(ColorSchemeVariant::HighContrast),
        ),
        ("ios:hidden", Variant::Platform(PlatformVariant::Ios)),
        ("android:hidden", Variant::Platform(PlatformVariant::Android)),
        ("macos:hidden", Variant::Platform(PlatformVariant::Macos)),
        ("windows:hidden", Variant::Platform(PlatformVariant::Windows)),
        ("linux:hidden", Variant::Platform(PlatformVariant::Linux)),
        ("web:hidden", Variant::Platform(PlatformVariant::Web)),
        ("desktop:hidden", Variant::Platform(PlatformVariant::Desktop)),
        ("mobile:hidden", Variant::Platform(PlatformVariant::Mobile)),
        ("tv:hidden", Variant::Platform(PlatformVariant::Tv)),
        ("rtl:hidden", Variant::Environment(EnvironmentVariant::Rtl)),
        ("ltr:hidden", Variant::Environment(EnvironmentVariant::Ltr)),
        (
            "motion-reduce:hidden",
            Variant::Environment(EnvironmentVariant::MotionReduce),
        ),
        (
            "motion-safe:hidden",
            Variant::Environment(EnvironmentVariant::MotionSafe),
        ),
        (
            "pointer-coarse:hidden",
            Variant::Environment(EnvironmentVariant::PointerCoarse),
        ),
        (
            "pointer-fine:hidden",
            Variant::Environment(EnvironmentVariant::PointerFine),
        ),
    ];

    for (input, expected) in cases {
        let parsed = parse_classes(input).unwrap_or_else(|e| panic!("failed on {input}: {e}"));
        assert_eq!(parsed.classes[0].variants[0].kind, expected);
    }
}

#[test]
fn breakpoints_and_container_queries() {
    let bp_cases = [
        ("sm:flex", BreakpointVariant::Sm, 640.0, false),
        ("md:flex", BreakpointVariant::Md, 768.0, false),
        ("lg:flex", BreakpointVariant::Lg, 1024.0, false),
        ("xl:flex", BreakpointVariant::Xl, 1280.0, false),
        ("2xl:flex", BreakpointVariant::TwoXl, 1536.0, false),
        ("max-sm:flex", BreakpointVariant::MaxSm, 640.0, true),
        ("max-md:flex", BreakpointVariant::MaxMd, 768.0, true),
        ("max-lg:flex", BreakpointVariant::MaxLg, 1024.0, true),
        ("max-xl:flex", BreakpointVariant::MaxXl, 1280.0, true),
        ("max-2xl:flex", BreakpointVariant::MaxTwoXl, 1536.0, true),
        ("min-[900px]:flex", BreakpointVariant::MinPx(900.0), 900.0, false),
        ("max-[480px]:flex", BreakpointVariant::MaxPx(480.0), 480.0, true),
    ];
    for (input, expected, px, is_max) in bp_cases {
        let parsed = parse_classes(input).unwrap();
        assert_eq!(parsed.classes[0].variants[0].kind, Variant::Breakpoint(expected));
        assert_eq!(expected.width_px(), px);
        assert_eq!(expected.is_max(), is_max);
    }

    let cq_cases = [
        ("@xs:flex", ContainerSizeQuery::Xs, 320.0, false, None),
        ("@sm:flex", ContainerSizeQuery::Sm, 384.0, false, None),
        ("@md:flex", ContainerSizeQuery::Md, 448.0, false, None),
        ("@lg:flex", ContainerSizeQuery::Lg, 512.0, false, None),
        ("@xl:flex", ContainerSizeQuery::Xl, 576.0, false, None),
        ("@2xl:flex", ContainerSizeQuery::TwoXl, 672.0, false, None),
        ("@3xl:flex", ContainerSizeQuery::ThreeXl, 768.0, false, None),
        ("@max-md:flex", ContainerSizeQuery::MaxMd, 448.0, true, None),
        ("@max-3xl:flex", ContainerSizeQuery::MaxThreeXl, 768.0, true, None),
        ("@md/sidebar:flex", ContainerSizeQuery::Md, 448.0, false, Some("sidebar")),
        ("@[420px]/card:flex", ContainerSizeQuery::MinPx(420.0), 420.0, false, Some("card")),
        ("@max-[300px]/nav:flex", ContainerSizeQuery::MaxPx(300.0), 300.0, true, Some("nav")),
    ];
    for (input, q, px, is_max, name) in cq_cases {
        let parsed = parse_classes(input).unwrap();
        assert_eq!(
            parsed.classes[0].variants[0].kind,
            Variant::Container(ContainerVariant::Size {
                query: q,
                name: name.map(str::to_owned),
            })
        );
        assert_eq!(q.width_px(), px);
        assert_eq!(q.is_max(), is_max);
    }

    let anchored = [
        ("@anchored-flip-block:flex", AnchoredFallback::FlipBlock),
        ("@anchored-flip-inline:flex", AnchoredFallback::FlipInline),
        ("@anchored-flip-both:flex", AnchoredFallback::FlipBoth),
        ("@anchored-any:flex", AnchoredFallback::Any),
        ("@anchored-none:flex", AnchoredFallback::None),
    ];
    for (input, fb) in anchored {
        let parsed = parse_classes(input).unwrap();
        assert_eq!(
            parsed.classes[0].variants[0].kind,
            Variant::Container(ContainerVariant::Anchored(fb))
        );
    }
}

#[test]
fn composable_variant_stacks_preserve_exact_spans() {
    let src = "dark:md:group-hover:bg-primary/80  @md/sidebar:grid-cols-3\tios:pt-safe";
    let parsed = parse_classes(src).unwrap();
    assert_eq!(parsed.len(), 3);

    let c0 = &parsed.classes[0];
    assert_eq!(c0.span.slice(src), "dark:md:group-hover:bg-primary/80");
    assert_eq!(c0.variants.len(), 3);
    assert_eq!(c0.variants[0].span, ByteSpan::new(0, 4));
    assert_eq!(c0.variants[0].span.slice(src), "dark");
    assert_eq!(c0.variants[1].span.slice(src), "md");
    assert_eq!(c0.variants[2].span.slice(src), "group-hover");
    assert_eq!(c0.utility_span.slice(src), "bg-primary/80");
    assert!(matches!(
        c0.utility,
        UtilityDecl::BgColor(ref spec)
            if spec.color == ColorValue::Semantic(SemanticColor::Primary)
            && spec.alpha == Some(ColorAlpha::Percent(80.0))
    ));

    let c1 = &parsed.classes[1];
    assert_eq!(c1.span.slice(src), "@md/sidebar:grid-cols-3");
    assert_eq!(c1.variants[0].span.slice(src), "@md/sidebar");
    assert_eq!(c1.utility, UtilityDecl::GridCols(GridTemplate::Count(3)));

    let c2 = &parsed.classes[2];
    assert_eq!(c2.span.slice(src), "ios:pt-safe");
    assert_eq!(c2.variants[0].kind, Variant::Platform(PlatformVariant::Ios));
    assert_eq!(
        c2.utility,
        UtilityDecl::Padding {
            edge: SpacingEdge::Top,
            value: SpacingValue::SafeArea,
        }
    );
}

#[test]
fn s2_expanded_selectors_media_peer_data_has_container_and_custom_variants() {
    use nativeview_style_syntax::{
        parse_classes_with_custom_variants, parse_css_theme, parse_custom_variant_condition,
        HasStateKind, HasVariant, PeerState, PeerVariant,
    };

    // Extended media & environment variants
    for (input, expected) in [
        ("print:hidden", Variant::Environment(EnvironmentVariant::Print)),
        ("not-print:flex", Variant::Environment(EnvironmentVariant::NotPrint)),
        ("portrait:flex", Variant::Environment(EnvironmentVariant::Portrait)),
        ("landscape:flex", Variant::Environment(EnvironmentVariant::Landscape)),
        ("contrast-more:flex", Variant::Environment(EnvironmentVariant::ContrastMore)),
        ("contrast-less:flex", Variant::Environment(EnvironmentVariant::ContrastLess)),
        ("forced-colors:flex", Variant::Environment(EnvironmentVariant::ForcedColors)),
        ("aria-pressed:flex", Variant::SemanticState(SemanticStateVariant::Pressed)),
        ("aria-busy:flex", Variant::SemanticState(SemanticStateVariant::Busy)),
        ("aria-required:flex", Variant::SemanticState(SemanticStateVariant::Required)),
        ("aria-current:flex", Variant::SemanticState(SemanticStateVariant::Current)),
        ("aria-haspopup:flex", Variant::SemanticState(SemanticStateVariant::HasPopup)),
        ("aria-disabled:flex", Variant::Interactive(InteractiveVariant::Disabled)),
        ("group-checked:flex", Variant::Group(GroupVariant::unnamed(GroupState::Checked))),
        ("group-selected:flex", Variant::Group(GroupVariant::unnamed(GroupState::Selected))),
        ("peer-hover:flex", Variant::Peer(PeerVariant::unnamed(PeerState::Hover))),
        ("peer-focus:flex", Variant::Peer(PeerVariant::unnamed(PeerState::Focus))),
        ("peer-focus-visible:flex", Variant::Peer(PeerVariant::unnamed(PeerState::FocusVisible))),
        ("peer-checked:flex", Variant::Peer(PeerVariant::unnamed(PeerState::Checked))),
        ("peer-invalid:flex", Variant::Peer(PeerVariant::unnamed(PeerState::Invalid))),
        ("peer-disabled:flex", Variant::Peer(PeerVariant::unnamed(PeerState::Disabled))),
        ("peer-open:flex", Variant::Peer(PeerVariant::unnamed(PeerState::Open))),
        (
            "peer-hover/toggle:flex",
            Variant::Peer(PeerVariant {
                state: PeerState::Hover,
                name: Some("toggle".into()),
            }),
        ),
        (
            "data-[active]:flex",
            Variant::DataAttr(DataAttrVariant {
                key: "active".into(),
                value: None,
            }),
        ),
        (
            "data-[size=lg]:flex",
            Variant::DataAttr(DataAttrVariant {
                key: "size".into(),
                value: Some("lg".into()),
            }),
        ),
        (
            "has-[:checked]:flex",
            Variant::Has(HasVariant {
                direct_only: false,
                state: Some(HasStateKind::Checked),
                attr: None,
            }),
        ),
        (
            "has-[>:focus]:flex",
            Variant::Has(HasVariant {
                direct_only: true,
                state: Some(HasStateKind::Focus),
                attr: None,
            }),
        ),
        (
            "has-[>_:focus]:flex",
            Variant::Has(HasVariant {
                direct_only: true,
                state: Some(HasStateKind::Focus),
                attr: None,
            }),
        ),
        (
            "has-[aria-invalid]:flex",
            Variant::Has(HasVariant {
                direct_only: false,
                state: Some(HasStateKind::Invalid),
                attr: None,
            }),
        ),
        (
            "has-[data-state=open]:flex",
            Variant::Has(HasVariant {
                direct_only: false,
                state: None,
                attr: Some(DataAttrVariant {
                    key: "state".into(),
                    value: Some("open".into()),
                }),
            }),
        ),
    ] {
        let parsed = parse_classes(input).unwrap_or_else(|e| panic!("failed `{input}`: {e}"));
        assert_eq!(parsed.classes[0].variants[0].kind, expected, "`{input}`");
    }

    // Peer & named group marker utilities
    let markers = parse_classes("group group/card peer peer/toggle").unwrap();
    assert_eq!(markers.classes[0].utility, UtilityDecl::Group(None));
    assert_eq!(markers.classes[1].utility, UtilityDecl::Group(Some("card".into())));
    assert_eq!(markers.classes[2].utility, UtilityDecl::Peer(None));
    assert_eq!(markers.classes[3].utility, UtilityDecl::Peer(Some("toggle".into())));

    // Container breakpoints beyond @3xl + @max-4xl..@max-7xl + @max-[500px]/panel
    for (input, q, name, px, is_max) in [
        ("@4xl:flex", ContainerSizeQuery::FourXl, None, 896.0, false),
        ("@5xl:flex", ContainerSizeQuery::FiveXl, None, 1024.0, false),
        ("@6xl:flex", ContainerSizeQuery::SixXl, None, 1152.0, false),
        ("@7xl:flex", ContainerSizeQuery::SevenXl, None, 1280.0, false),
        ("@max-4xl:flex", ContainerSizeQuery::MaxFourXl, None, 896.0, true),
        ("@max-7xl/shell:flex", ContainerSizeQuery::MaxSevenXl, Some("shell"), 1280.0, true),
        ("@max-[500px]/panel:hidden", ContainerSizeQuery::MaxPx(500.0), Some("panel"), 500.0, true),
    ] {
        let parsed = parse_classes(input).unwrap_or_else(|e| panic!("failed `{input}`: {e}"));
        assert_eq!(
            parsed.classes[0].variants[0].kind,
            Variant::Container(ContainerVariant::Size {
                query: q,
                name: name.map(str::to_owned),
            })
        );
        assert_eq!(q.width_px(), px);
        assert_eq!(q.is_max(), is_max);
    }

    // `@custom-variant` condition parsing + resolution
    let sheet = parse_css_theme(
        "@custom-variant active-row (&:where([data-active=\"true\"]));\n@custom-variant paper (@media print);",
    )
    .unwrap();
    assert_eq!(sheet.custom_variants.len(), 2);
    let custom: Vec<(String, Variant)> = sheet
        .custom_variants
        .iter()
        .filter_map(|cv| {
            parse_custom_variant_condition(&cv.condition).map(|v| (cv.name.clone(), v))
        })
        .collect();
    assert_eq!(custom.len(), 2);
    let resolved = parse_classes_with_custom_variants("active-row:flex paper:hidden", &custom).unwrap();
    assert_eq!(
        resolved.classes[0].variants[0].kind,
        Variant::DataAttr(DataAttrVariant {
            key: "active".into(),
            value: Some("true".into()),
        })
    );
    assert_eq!(
        resolved.classes[1].variants[0].kind,
        Variant::Environment(EnvironmentVariant::Print)
    );
}

#[test]
fn review_regressions_validators_group_data_and_custom_variant_parsing() {
    use nativeview_style_syntax::parse_custom_variant_condition;
    // Blocker 2: strict parity with `tables/rules/wire.rs` validators at parse time.
    for bad in [
        "data-[nv]:hidden",
        "data-[nv-id=1]:hidden",
        "data-[1bad]:hidden",
        "data-[-bad]:hidden",
        "data-[_bad]:hidden",
        "data-[key=a\tb]:hidden",
        "group/1bad:hidden",
        "group/--bad:hidden",
        "group/-1:hidden",
        "group-hover/1bad:hidden",
        "peer-checked/--bad:hidden",
    ] {
        assert!(parse_classes(bad).is_err(), "must reject invalid selector `{bad}`");
    }
    let long_ident = "a".repeat(65);
    assert!(parse_classes(&format!("data-[{long_ident}]:hidden")).is_err());
    assert!(parse_classes(&format!("group-hover/{long_ident}:hidden")).is_err());
    let long_val = "x".repeat(129);
    assert!(parse_classes(&format!("data-[state={long_val}]:hidden")).is_err());

    // Important 7: `group-data-[*]` and `peer-data-[*]` are rejected cleanly (never silently alias OPEN).
    let g_err = parse_classes("group-data-[state=open]:hidden").unwrap_err();
    assert!(g_err.message.contains("group-open:"), "unexpected diagnostic: {g_err}");
    let p_err = parse_classes("peer-data-[state=open]:hidden").unwrap_err();
    assert!(p_err.message.contains("peer-open:"), "unexpected diagnostic: {p_err}");

    // Important 9: balanced outer paren unwrapping + strict CSS pseudo-class lookup.
    assert!(
        parse_custom_variant_condition("((orientation: portrait) and (pointer: coarse))").is_none(),
        "compound media inside outer parens must not be mangled into a bogus match"
    );
    assert!(parse_custom_variant_condition("(&:md)").is_none(), "must reject breakpoint &:md");
    assert!(parse_custom_variant_condition("(&:ios)").is_none(), "must reject platform &:ios");
    assert!(parse_custom_variant_condition("(&:print)").is_none(), "must reject media &:print");
    assert!(parse_custom_variant_condition("(&:dark)").is_none(), "must reject &:dark");
    assert_eq!(
        parse_custom_variant_condition("(&:hover)"),
        Some(Variant::Interactive(InteractiveVariant::Hover))
    );
    assert_eq!(
        parse_custom_variant_condition("(&:where(:focus-visible))"),
        Some(Variant::Interactive(InteractiveVariant::FocusVisible))
    );
}
