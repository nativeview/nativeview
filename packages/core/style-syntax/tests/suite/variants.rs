use nativeview_style_syntax::{
    parse_classes, AnchoredFallback, BreakpointVariant, ByteSpan, ColorAlpha, ColorSchemeVariant,
    ColorValue, ContainerSizeQuery, ContainerVariant, DisplayKind, EnvironmentVariant,
    GridTemplate, GroupState, GroupVariant, InteractiveVariant, PlatformVariant, SemanticColor,
    SemanticStateVariant, SpacingEdge, SpacingValue, UtilityDecl, Variant,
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
            Variant::SemanticState(SemanticStateVariant::Open),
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
            "group-data-[state=open]:hidden",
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
