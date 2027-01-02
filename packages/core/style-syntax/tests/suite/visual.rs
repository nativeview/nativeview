use nativeview_style_syntax::{
    parse_class_token, parse_classes, AnimationPreset, Axis2D, BorderCornerJoinKind, ColorAlpha,
    ColorSpec, ColorValue, CornerCurveKind, CssColorExpr, CssLength, CursorValue, EasingKind,
    FontFamilyKind, FontSizeValue, LengthUnit, LineHeightValue, OverflowKind, OverscrollKind,
    PaletteFamily, PaletteShade, RadiusValue, Rgba8, ScrollbarsKind, SemanticColor, ShadowKind,
    SizeValue, StripeSide, StrokeWidth, TextAlignKind, TextDecorationKind, TextOverflowValue,
    TouchActionKind, TrackingValue, TransformOrigin, TransitionPreset, UserSelectKind, UtilityDecl,
    VisibilityKind, WhiteSpaceKind, WordBreakKind,
};

#[test]
fn decoration_color_thickness_and_underline_offset() {
    let one = |class: &str| parse_class_token(class, 0).map(|c| c.utility);
    let px = |v| CssLength::new(v, LengthUnit::Px);
    let color = |color, alpha| UtilityDecl::TextDecorationColor(ColorSpec { color, alpha });
    for (class, expected) in [
        ("decoration-2", UtilityDecl::TextDecorationThickness(Some(px(2.0)))),
        ("decoration-0", UtilityDecl::TextDecorationThickness(Some(px(0.0)))),
        ("decoration-[1.5px]", UtilityDecl::TextDecorationThickness(Some(px(1.5)))),
        ("decoration-[0.1em]", UtilityDecl::TextDecorationThickness(Some(CssLength::new(0.1, LengthUnit::Em)))),
        ("decoration-[10%]", UtilityDecl::TextDecorationThickness(Some(CssLength::new(10.0, LengthUnit::Percent)))),
        ("decoration-auto", UtilityDecl::TextDecorationThickness(None)),
        ("underline-offset-4", UtilityDecl::TextUnderlineOffset(Some(px(4.0)))),
        ("-underline-offset-1", UtilityDecl::TextUnderlineOffset(Some(px(-1.0)))),
        ("underline-offset-[-2px]", UtilityDecl::TextUnderlineOffset(Some(px(-2.0)))),
        ("underline-offset-auto", UtilityDecl::TextUnderlineOffset(None)),
        ("decoration-current", color(ColorValue::Current, None)),
        ("decoration-transparent", color(ColorValue::Transparent, None)),
        ("decoration-primary", color(ColorValue::Semantic(SemanticColor::Primary), None)),
        (
            "decoration-sky-500",
            color(ColorValue::Palette { family: PaletteFamily::Sky, shade: PaletteShade::S500 }, None),
        ),
    ] {
        assert_eq!(one(class).as_ref(), Ok(&expected), "{class}");
    }
    assert!(matches!(
        one("decoration-[#ff0000]/50"),
        Ok(UtilityDecl::TextDecorationColor(ColorSpec { color: ColorValue::Arbitrary(_), alpha: Some(_) }))
    ));
    for bad in [
        "decoration-[-1px]",
        "decoration-[2vw]",
        "decoration-2px",
        "decoration-inherit",
        "decoration-current/50",
        "decoration-nope",
        "decoration-from-font",
        "underline-offset-",
        "underline-offset-x",
        "underline-offset-[1vh]",
        "-underline-offset-auto",
    ] {
        assert!(one(bad).is_err(), "{bad} must be an error");
    }
}

#[test]
fn all_semantic_colors_and_alpha_modifiers() {
    let semantic_names = [
        ("background", SemanticColor::Background),
        ("foreground", SemanticColor::Foreground),
        ("surface", SemanticColor::Surface),
        ("surface-foreground", SemanticColor::SurfaceForeground),
        ("card", SemanticColor::Card),
        ("card-foreground", SemanticColor::CardForeground),
        ("popover", SemanticColor::Popover),
        ("popover-foreground", SemanticColor::PopoverForeground),
        ("sunken", SemanticColor::Sunken),
        ("muted", SemanticColor::Muted),
        ("muted-foreground", SemanticColor::MutedForeground),
        ("subtle", SemanticColor::Subtle),
        ("subtle-foreground", SemanticColor::SubtleForeground),
        ("primary", SemanticColor::Primary),
        ("primary-foreground", SemanticColor::PrimaryForeground),
        ("secondary", SemanticColor::Secondary),
        ("secondary-foreground", SemanticColor::SecondaryForeground),
        ("accent", SemanticColor::Accent),
        ("accent-foreground", SemanticColor::AccentForeground),
        ("destructive", SemanticColor::Destructive),
        ("destructive-foreground", SemanticColor::DestructiveForeground),
        ("success", SemanticColor::Success),
        ("warning", SemanticColor::Warning),
        ("info", SemanticColor::Info),
        ("border", SemanticColor::Border),
        ("border-subtle", SemanticColor::BorderSubtle),
        ("border-strong", SemanticColor::BorderStrong),
        ("input", SemanticColor::Input),
        ("ring", SemanticColor::Ring),
    ];

    for (name, expected) in semantic_names {
        let cls = format!("bg-{name} text-{name}/80 border-{name}/[0.45] outline-{name} ring-{name}");
        let parsed = parse_classes(&cls).unwrap_or_else(|e| panic!("failed on {cls}: {e}"));
        assert_eq!(parsed.len(), 5);
        assert_eq!(
            parsed.classes[0].utility,
            UtilityDecl::BgColor(ColorSpec {
                color: ColorValue::Semantic(expected),
                alpha: None,
            })
        );
        assert_eq!(
            parsed.classes[1].utility,
            UtilityDecl::TextColor(ColorSpec {
                color: ColorValue::Semantic(expected),
                alpha: Some(ColorAlpha::Percent(80.0)),
            })
        );
        assert_eq!(
            parsed.classes[2].utility,
            UtilityDecl::BorderColor(ColorSpec {
                color: ColorValue::Semantic(expected),
                alpha: Some(ColorAlpha::Fraction(0.45)),
            })
        );
        assert_eq!(
            parsed.classes[3].utility,
            UtilityDecl::OutlineColor(ColorSpec {
                color: ColorValue::Semantic(expected),
                alpha: None,
            })
        );
        assert_eq!(
            parsed.classes[4].utility,
            UtilityDecl::RingColor(ColorSpec {
                color: ColorValue::Semantic(expected),
                alpha: None,
            })
        );
    }
}

#[test]
fn palette_arbitrary_and_custom_var_colors() {
    let src = "bg-transparent bg-white bg-black \
        bg-slate-500 text-zinc-900 border-blue-600 bg-red-500 bg-emerald-500 bg-amber-500 \
        bg-neutral-200 bg-gray-700 bg-indigo-400 bg-violet-600 bg-cyan-300 bg-rose-950 \
        bg-[#1e293b] bg-[oklch(0.65_0.22_260)] bg-[oklch(0.65_0.22_260/0.8)] \
        bg-[--sidebar] bg-(--sidebar)/50 text-[var(--fg)]";
    let parsed = parse_classes(src).unwrap();
    let u: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();

    assert_eq!(
        u[0],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Transparent,
            alpha: None
        })
    );
    assert_eq!(
        u[3],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Palette {
                family: PaletteFamily::Slate,
                shade: PaletteShade::S500
            },
            alpha: None
        })
    );
    assert_eq!(
        u[14],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Palette {
                family: PaletteFamily::Rose,
                shade: PaletteShade::S950
            },
            alpha: None
        })
    );
    assert_eq!(
        u[15],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Hex(Rgba8::new(0x1e, 0x29, 0x3b, 0xff))),
            alpha: None
        })
    );
    assert_eq!(
        u[16],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Oklch {
                l: 0.65,
                c: 0.22,
                h: 260.0,
                alpha: None
            }),
            alpha: None
        })
    );
    assert_eq!(
        u[17],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Oklch {
                l: 0.65,
                c: 0.22,
                h: 260.0,
                alpha: Some(0.8)
            }),
            alpha: None
        })
    );
    assert_eq!(
        u[18],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::CustomVar("--sidebar".into()),
            alpha: None
        })
    );
    assert_eq!(
        u[19],
        &UtilityDecl::BgColor(ColorSpec {
            color: ColorValue::CustomVar("--sidebar".into()),
            alpha: Some(ColorAlpha::Percent(50.0))
        })
    );
    assert_eq!(
        u[20],
        &UtilityDecl::TextColor(ColorSpec {
            color: ColorValue::CustomVar("--fg".into()),
            alpha: None
        })
    );
}

#[test]
fn borders_radius_outline_ring_and_typography() {
    let src = "border border-0 border-2 border-4 border-hairline border-[3px] \
        rounded rounded-none rounded-xs rounded-sm rounded-md rounded-lg rounded-xl rounded-2xl rounded-3xl rounded-full rounded-[10px] \
        corner-squircle corner-round \
        outline outline-none outline-0 outline-1 outline-2 outline-offset-2 -outline-offset-1 \
        ring ring-0 ring-1 ring-2 ring-4 ring-offset-2 ring-offset-background \
        text-xs text-sm text-base text-lg text-xl text-2xl text-3xl text-4xl text-[15px] \
        font-thin font-normal font-semibold font-black font-[450] font-sans font-serif font-mono \
        italic not-italic leading-tight leading-6 leading-[1.4] tracking-wide tracking-[0.04em] \
        text-left text-center text-right underline line-through no-underline \
        whitespace-normal whitespace-nowrap whitespace-pre whitespace-pre-wrap \
        break-normal break-words break-all truncate select-none select-text select-all select-auto";
    let parsed = parse_classes(src).unwrap();
    let u: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();

    assert_eq!(u[0], &UtilityDecl::BorderWidth(StrokeWidth::Px(1.0)));
    assert_eq!(u[4], &UtilityDecl::BorderWidth(StrokeWidth::Hairline));
    assert_eq!(
        u[5],
        &UtilityDecl::BorderWidth(StrokeWidth::Length(CssLength::new(3.0, LengthUnit::Px)))
    );
    assert_eq!(u[6], &UtilityDecl::BorderRadius(RadiusValue::Md));
    assert_eq!(u[15], &UtilityDecl::BorderRadius(RadiusValue::Full));
    assert_eq!(
        u[16],
        &UtilityDecl::BorderRadius(RadiusValue::Length(CssLength::new(10.0, LengthUnit::Px)))
    );
    assert_eq!(u[17], &UtilityDecl::CornerCurve(CornerCurveKind::Squircle));
    assert_eq!(u[18], &UtilityDecl::CornerCurve(CornerCurveKind::Round));
    assert_eq!(u[20], &UtilityDecl::OutlineWidth(StrokeWidth::None));
    assert_eq!(
        u[24],
        &UtilityDecl::OutlineOffset(CssLength::new(2.0, LengthUnit::Px))
    );
    assert_eq!(
        u[25],
        &UtilityDecl::OutlineOffset(CssLength::new(-1.0, LengthUnit::Px))
    );
    assert_eq!(u[29], &UtilityDecl::RingWidth(StrokeWidth::Px(2.0)));
    assert_eq!(
        u[31],
        &UtilityDecl::RingOffsetWidth(CssLength::new(2.0, LengthUnit::Px))
    );
    assert_eq!(
        u[32],
        &UtilityDecl::RingOffsetColor(ColorSpec {
            color: ColorValue::Semantic(SemanticColor::Background),
            alpha: None,
        })
    );
    assert_eq!(
        u[33],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Xs,
            line_height: None,
        }
    );
    assert_eq!(
        u[41],
        &UtilityDecl::FontSize {
            size: FontSizeValue::Length(CssLength::new(15.0, LengthUnit::Px)),
            line_height: None,
        }
    );
    assert_eq!(u[42], &UtilityDecl::FontWeight(100));
    assert_eq!(u[45], &UtilityDecl::FontWeight(900));
    assert_eq!(u[46], &UtilityDecl::FontWeight(450));
    assert_eq!(u[49], &UtilityDecl::FontFamily(FontFamilyKind::Mono));
    assert_eq!(u[50], &UtilityDecl::Italic(true));
    assert_eq!(u[51], &UtilityDecl::Italic(false));
    assert_eq!(u[52], &UtilityDecl::LineHeight(LineHeightValue::Tight));
    assert_eq!(u[53], &UtilityDecl::LineHeight(LineHeightValue::Scale(6.0)));
    assert_eq!(u[54], &UtilityDecl::LineHeight(LineHeightValue::Ratio(1.4)));
    assert_eq!(u[55], &UtilityDecl::LetterSpacing(TrackingValue::Wide));
    assert_eq!(
        u[56],
        &UtilityDecl::LetterSpacing(TrackingValue::Length(CssLength::new(0.04, LengthUnit::Em)))
    );
    assert_eq!(u[58], &UtilityDecl::TextAlign(TextAlignKind::Center));
    assert_eq!(u[60], &UtilityDecl::TextDecoration(TextDecorationKind::Underline));
    assert_eq!(u[61], &UtilityDecl::TextDecoration(TextDecorationKind::LineThrough));
    assert_eq!(u[62], &UtilityDecl::TextDecoration(TextDecorationKind::None));
    assert_eq!(u[64], &UtilityDecl::WhiteSpace(WhiteSpaceKind::NoWrap));
    assert_eq!(u[68], &UtilityDecl::WordBreak(WordBreakKind::Words));
    assert_eq!(u[70], &UtilityDecl::Truncate);
    assert_eq!(u[71], &UtilityDecl::UserSelect(UserSelectKind::None));
    assert_eq!(u[74], &UtilityDecl::UserSelect(UserSelectKind::Auto));
}

#[test]
fn effects_overflow_transform_interaction_and_transitions() {
    let src = "opacity-0 opacity-80 opacity-[0.45] \
        shadow shadow-none shadow-xs shadow-sm shadow-md shadow-lg shadow-xl \
        overflow-auto overflow-hidden overflow-clip overflow-visible overflow-scroll \
        overflow-x-auto overflow-y-hidden overscroll-contain overscroll-y-none \
        cursor-pointer cursor-not-allowed pointer-events-none pointer-events-auto \
        touch-auto touch-none touch-pan-x touch-pan-y touch-manipulation \
        scale-95 scale-x-110 -scale-100 scale-[1.25] rotate-45 -rotate-90 rotate-[17deg] \
        translate-x-4 -translate-y-1/2 origin-center origin-top-left \
        isolate isolation-auto visible invisible \
        transition transition-colors transition-opacity transition-transform transition-all transition-none \
        duration-150 duration-[0.25s] ease-linear ease-in ease-out ease-in-out ease-[cubic-bezier(0.4,0,0.2,1)]";
    let parsed = parse_classes(src).unwrap();
    let u: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();

    assert_eq!(u[0], &UtilityDecl::Opacity(0.0));
    assert_eq!(u[1], &UtilityDecl::Opacity(0.8));
    assert_eq!(u[2], &UtilityDecl::Opacity(0.45));
    assert_eq!(u[3], &UtilityDecl::Shadow(ShadowKind::Md));
    assert_eq!(u[4], &UtilityDecl::Shadow(ShadowKind::None));
    assert_eq!(u[9], &UtilityDecl::Shadow(ShadowKind::Xl));
    assert_eq!(
        u[10],
        &UtilityDecl::Overflow {
            axis: Axis2D::Both,
            kind: OverflowKind::Auto,
        }
    );
    assert_eq!(
        u[16],
        &UtilityDecl::Overflow {
            axis: Axis2D::Y,
            kind: OverflowKind::Hidden,
        }
    );
    assert_eq!(
        u[17],
        &UtilityDecl::Overscroll {
            axis: Axis2D::Both,
            kind: OverscrollKind::Contain,
        }
    );
    assert_eq!(
        u[18],
        &UtilityDecl::Overscroll {
            axis: Axis2D::Y,
            kind: OverscrollKind::None,
        }
    );
    assert_eq!(u[19], &UtilityDecl::Cursor(CursorValue::Pointer));
    assert_eq!(u[21], &UtilityDecl::PointerEvents(false));
    assert_eq!(u[22], &UtilityDecl::PointerEvents(true));
    assert_eq!(u[27], &UtilityDecl::TouchAction(TouchActionKind::Manipulation));
    assert_eq!(
        u[28],
        &UtilityDecl::Scale {
            axis: Axis2D::Both,
            factor: 0.95,
        }
    );
    assert_eq!(
        u[30],
        &UtilityDecl::Scale {
            axis: Axis2D::Both,
            factor: -1.0,
        }
    );
    assert_eq!(u[32], &UtilityDecl::Rotate(45.0));
    assert_eq!(u[33], &UtilityDecl::Rotate(-90.0));
    assert_eq!(u[34], &UtilityDecl::Rotate(17.0));
    assert_eq!(
        u[35],
        &UtilityDecl::Translate {
            axis: Axis2D::X,
            value: SizeValue::Scale(4.0),
            negative: false,
        }
    );
    assert_eq!(
        u[36],
        &UtilityDecl::Translate {
            axis: Axis2D::Y,
            value: SizeValue::Fraction(1, 2),
            negative: true,
        }
    );
    assert_eq!(u[37], &UtilityDecl::TransformOrigin(TransformOrigin::Center));
    assert_eq!(u[38], &UtilityDecl::TransformOrigin(TransformOrigin::TopLeft));
    assert_eq!(u[39], &UtilityDecl::Isolate(true));
    assert_eq!(u[40], &UtilityDecl::Isolate(false));
    assert_eq!(u[41], &UtilityDecl::Visibility(VisibilityKind::Visible));
    assert_eq!(u[42], &UtilityDecl::Visibility(VisibilityKind::Invisible));
    assert_eq!(u[43], &UtilityDecl::Transition(TransitionPreset::Default));
    assert_eq!(u[44], &UtilityDecl::Transition(TransitionPreset::Colors));
    assert_eq!(u[48], &UtilityDecl::Transition(TransitionPreset::None));
    assert_eq!(u[49], &UtilityDecl::DurationMs(150.0));
    assert_eq!(u[50], &UtilityDecl::DurationMs(250.0));
    assert_eq!(u[54], &UtilityDecl::Ease(EasingKind::InOut));
    assert_eq!(
        u[55],
        &UtilityDecl::Ease(EasingKind::Arbitrary("cubic-bezier(0.4,0,0.2,1)".into()))
    );
}

#[test]
fn keyframe_animation_presets_parse_with_variants_and_reject_unknown_forms() {
    let parsed =
        parse_classes("animate-none animate-spin animate-pulse animate-bounce animate-ping").unwrap();
    let u: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();
    let expected: Vec<UtilityDecl> =
        AnimationPreset::ALL.iter().map(|p| UtilityDecl::Animate(*p)).collect();
    assert_eq!(u, expected.iter().collect::<Vec<_>>());

    // Variant stacks parse at the syntax layer (the `tw!` lowering decides what each supports).
    for (token, preset) in [
        ("hover:animate-spin", AnimationPreset::Spin),
        ("motion-reduce:animate-none", AnimationPreset::None),
        ("dark:md:animate-bounce", AnimationPreset::Bounce),
        ("ios:animate-ping", AnimationPreset::Ping),
    ] {
        let cls = parse_class_token(token, 0).unwrap_or_else(|e| panic!("`{token}`: {e:?}"));
        assert_eq!(cls.utility, UtilityDecl::Animate(preset), "`{token}`");
        assert!(!cls.variants.is_empty(), "`{token}` keeps its variants");
        assert_eq!(cls.utility_span.slice(token), token.rsplit(':').next().unwrap());
    }

    // Non-preset forms are rejected with an exact span.
    for bad in [
        "animate",
        "animate-",
        "animate-wiggle",
        "animate-[wiggle_1s_ease-in-out_infinite]",
        "animate-spin/50",
        "-animate-spin",
        "animate-SPIN",
    ] {
        let err = parse_classes(bad).expect_err(bad);
        assert_eq!(err.span.slice(bad), bad, "`{bad}` error span");
    }
}

#[test]
fn line_clamp_and_text_overflow_parse_and_reject_bad_counts() {
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;
    assert_eq!(parse("line-clamp-1"), UtilityDecl::LineClamp(1));
    assert_eq!(parse("line-clamp-[65535]"), UtilityDecl::LineClamp(65535));
    assert_eq!(parse("line-clamp-none"), UtilityDecl::LineClamp(0));
    assert_eq!(parse("text-ellipsis"), UtilityDecl::TextOverflow(TextOverflowValue::Ellipsis));
    assert_eq!(parse("text-clip"), UtilityDecl::TextOverflow(TextOverflowValue::Clip));
    assert_eq!(
        parse("text-overflow-[\"…_more\"]"),
        UtilityDecl::TextOverflow(TextOverflowValue::Token("… more".into()))
    );
    assert_eq!(parse("truncate"), UtilityDecl::Truncate);
    for bad in ["line-clamp-0", "line-clamp-", "line-clamp-[0]", "line-clamp-65536", "line-clamp-x", "line-clamp-[-1]"] {
        assert!(parse_class_token(bad, 0).is_err(), "`{bad}` must be rejected");
    }
}

#[test]
fn filter_utilities_parse_and_reject_out_of_range_values() {
    use nativeview_style_syntax::Filter;
    let ok = |raw: &str| match parse_class_token(raw, 0).expect(raw).utility {
        UtilityDecl::Filter { backdrop, func } => (backdrop, func),
        other => panic!("{raw}: {other:?}"),
    };
    assert_eq!(ok("blur-sm"), (false, Some(Filter::Blur(8.0))));
    assert_eq!(ok("backdrop-blur-sm"), (true, Some(Filter::Blur(8.0))));
    assert_eq!(ok("filter-none"), (false, None));
    assert_eq!(ok("backdrop-filter-none"), (true, None));
    assert_eq!(ok("hue-rotate-[1.5rad]").1, Some(Filter::HueRotate(1.5f32.to_degrees())));
    for bad in [
        "blur-4xl",
        "blur-[-2px]",
        "grayscale-150",
        "invert-[2]",
        "sepia-[x]",
        "brightness-[-1]",
        "hue-rotate-[abc]",
        "drop-shadow-3xl",
    ] {
        assert!(parse_class_token(bad, 0).is_err(), "{bad} must be rejected");
    }
    // Filter-opacity and drop-shadow only exist where Tailwind defines them.
    assert!(!matches!(parse_class_token("backdrop-drop-shadow-md", 0).map(|t| t.utility), Ok(UtilityDecl::Filter { .. })));
    assert!(matches!(parse_class_token("opacity-50", 0).unwrap().utility, UtilityDecl::Opacity(_)));
}

#[test]
fn font_features_numeric_and_vertical_align_parse_and_reject_malformed_tags() {
    use nativeview_tables::font_settings::{FontFeature, FontNumeric, FontTag};
    use nativeview_tables::tables::VerticalAlign;
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;
    assert_eq!(parse("tabular-nums"), UtilityDecl::FontNumeric(FontNumeric::Tabular));
    assert_eq!(parse("normal-nums"), UtilityDecl::FontNumeric(FontNumeric::Normal));
    assert_eq!(parse("stacked-fractions"), UtilityDecl::FontNumeric(FontNumeric::StackedFractions));
    assert_eq!(parse("ordinal"), UtilityDecl::FontNumeric(FontNumeric::Ordinal));
    assert_eq!(parse("align-super"), UtilityDecl::VerticalAlign(VerticalAlign::Super));
    assert_eq!(parse("align-sub"), UtilityDecl::VerticalAlign(VerticalAlign::Sub));
    assert_eq!(parse("align-text-bottom"), UtilityDecl::VerticalAlign(VerticalAlign::TextBottom));
    let ss01 = FontTag::stylistic_set(1).unwrap();
    let cv02 = FontTag::character_variant(2).unwrap();
    assert_eq!(
        parse("font-features-['ss01','cv02'_3,\"liga\"_off,'smcp'_on]"),
        UtilityDecl::FontFeatures(vec![
            FontFeature::on(ss01),
            FontFeature::new(cv02, 3).unwrap(),
            FontFeature::off(FontTag::LIGA),
            FontFeature::on(FontTag::SMCP),
        ])
    );
    for bad in [
        "font-features-[ss01]",
        "font-features-['ss1']",
        "font-features-['ss01'_x]",
        "font-features-['ss01'_70000]",
        "font-features-[]",
        "font-features-['ss01',]",
    ] {
        assert!(parse_class_token(bad, 0).is_err(), "`{bad}` must be rejected");
    }
}

#[test]
fn hit_outset_parses_scale_px_arbitrary_and_axes_and_rejects_bad_values() {
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;
    let ho = |axis, px| UtilityDecl::HitOutset { axis, px };
    assert_eq!(parse("hit-outset-3"), ho(Axis2D::Both, 12.0));
    assert_eq!(parse("hit-outset-0.5"), ho(Axis2D::Both, 2.0));
    assert_eq!(parse("hit-outset-px"), ho(Axis2D::Both, 1.0));
    assert_eq!(parse("hit-outset-[10px]"), ho(Axis2D::Both, 10.0));
    assert_eq!(parse("hit-outset-x-2"), ho(Axis2D::X, 8.0));
    assert_eq!(parse("hit-outset-y-[6px]"), ho(Axis2D::Y, 6.0));
    assert_eq!(parse("hover:hit-outset-1").clone(), ho(Axis2D::Both, 4.0));
    for bad in ["hit-outset-", "hit-outset-abc", "hit-outset-[-4px]", "hit-outset-[4rem]", "hit-outset-64", "hit-outset-[300px]", "-hit-outset-2"] {
        assert!(parse_class_token(bad, 0).is_err(), "`{bad}` must be rejected");
    }
}

#[test]
fn transform_3d_utilities_parse_and_reject_invalid() {
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;
    assert_eq!(parse("rotate-x-45"), UtilityDecl::RotateX(45.0));
    assert_eq!(parse("-rotate-x-12"), UtilityDecl::RotateX(-12.0));
    assert_eq!(parse("rotate-x-[0.5turn]"), UtilityDecl::RotateX(180.0));
    assert_eq!(parse("rotate-y-180"), UtilityDecl::RotateY(180.0));
    assert_eq!(parse("-rotate-y-[30deg]"), UtilityDecl::RotateY(-30.0));
    assert_eq!(parse("rotate-z-90"), UtilityDecl::Rotate(90.0));
    assert_eq!(
        parse("translate-z-4"),
        UtilityDecl::TranslateZ { value: SizeValue::Scale(4.0), negative: false }
    );
    assert_eq!(
        parse("-translate-z-[24px]"),
        UtilityDecl::TranslateZ { value: SizeValue::Length(CssLength::new(24.0, LengthUnit::Px)), negative: true }
    );
    assert_eq!(parse("perspective-dramatic"), UtilityDecl::Perspective(100.0));
    assert_eq!(parse("perspective-near"), UtilityDecl::Perspective(300.0));
    assert_eq!(parse("perspective-normal"), UtilityDecl::Perspective(500.0));
    assert_eq!(parse("perspective-midrange"), UtilityDecl::Perspective(800.0));
    assert_eq!(parse("perspective-distant"), UtilityDecl::Perspective(1200.0));
    assert_eq!(parse("perspective-none"), UtilityDecl::Perspective(0.0));
    assert_eq!(parse("perspective-900"), UtilityDecl::Perspective(900.0));
    assert_eq!(parse("perspective-[1000px]"), UtilityDecl::Perspective(1000.0));
    assert_eq!(parse("perspective-[50rem]"), UtilityDecl::Perspective(800.0));
    assert_eq!(
        parse("perspective-origin-top-left"),
        UtilityDecl::PerspectiveOrigin(TransformOrigin::TopLeft)
    );
    assert_eq!(parse("transform-3d"), UtilityDecl::TransformStyle3d(true));
    assert_eq!(parse("transform-flat"), UtilityDecl::TransformStyle3d(false));
    assert_eq!(parse("backface-hidden"), UtilityDecl::BackfaceHidden(true));
    assert_eq!(parse("backface-visible"), UtilityDecl::BackfaceHidden(false));
    for bad in ["perspective-", "perspective-foo", "perspective-[-10px]", "-perspective-500", "rotate-x-abc"] {
        assert!(parse_class_token(bad, 0).is_err(), "`{bad}` must be rejected");
    }
}

#[test]
fn scrollbar_utilities_parse_suggest_and_reject_invalid() {
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;
    assert_eq!(parse("scrollbar-none"), UtilityDecl::Scrollbars(ScrollbarsKind::Never));
    assert_eq!(parse("scrollbar-auto"), UtilityDecl::Scrollbars(ScrollbarsKind::Auto));
    assert_eq!(parse("scrollbar-always"), UtilityDecl::Scrollbars(ScrollbarsKind::Always));
    assert_eq!(parse("hover:scrollbar-none"), UtilityDecl::Scrollbars(ScrollbarsKind::Never));
    assert_eq!(parse("md:scrollbar-always"), UtilityDecl::Scrollbars(ScrollbarsKind::Always));

    for bad in ["scrollbar-", "scrollbar-hidden", "scrollbar-foo", "scrollbar-x-none"] {
        assert!(parse_class_token(bad, 0).is_err(), "`{bad}` must be rejected");
    }
    let err = parse_class_token("scrollbar-non", 0).unwrap_err();
    assert_eq!(err.suggestion.as_deref(), Some("Did you mean 'scrollbar-none'?"));
}

#[test]
fn concentric_radius_utilities_parse_suggest_and_reject_invalid() {
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;
    assert_eq!(parse("rounded-concentric"), UtilityDecl::CornerRadiusConcentric(None));
    assert_eq!(
        parse("rounded-concentric-[6px]"),
        UtilityDecl::CornerRadiusConcentric(Some(CssLength::new(6.0, LengthUnit::Px)))
    );
    assert_eq!(
        parse("rounded-concentric-[0.5rem]"),
        UtilityDecl::CornerRadiusConcentric(Some(CssLength::new(0.5, LengthUnit::Rem)))
    );
    assert_eq!(parse("hover:rounded-concentric"), UtilityDecl::CornerRadiusConcentric(None));

    for bad in [
        "rounded-concentric-",
        "rounded-concentric-foo",
        "rounded-concentric-[-4px]",
        "rounded-concentric-[abc]",
        "rounded-concentric-[50%]",
        "rounded-concentric-[10vw]",
        "rounded-concentric-[2cqw]",
        "rounded-tl-concentric",
    ] {
        assert!(parse_class_token(bad, 0).is_err(), "`{bad}` must be rejected");
    }
    let err = parse_class_token("rounded-concentrc", 0).unwrap_err();
    assert_eq!(err.suggestion.as_deref(), Some("Did you mean 'rounded-concentric'?"));
}

#[test]
fn svg_clip_path_utilities_parse_validate_and_reject_malformed() {
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;
    assert_eq!(parse("clip-none"), UtilityDecl::ClipPathNone);
    assert_eq!(parse("hover:clip-none"), UtilityDecl::ClipPathNone);
    assert_eq!(parse("clip-[none]"), UtilityDecl::ClipPathNone);
    assert_eq!(parse("[clip-path:none]"), UtilityDecl::ClipPathNone);
    assert_eq!(
        parse("clip-[path('M0_0_L80_0_L40_60_Z')]"),
        UtilityDecl::ClipPathSvg("M0 0 L80 0 L40 60 Z".into())
    );
    assert_eq!(
        parse("clip-[path(evenodd,_'M0_0_L80_0_L40_60_Z')]"),
        UtilityDecl::ClipPathSvg("evenodd,M0 0 L80 0 L40 60 Z".into())
    );
    assert_eq!(
        parse("[clip-path:path(nonzero,_\"M0_0_H60_v20_Q60_50_30_50_T0_30_C0_20_5_10_10_5_S20_0_30_0_A10_10_0_0_1_0_0_Z\")]"),
        UtilityDecl::ClipPathSvg("nonzero,M0 0 H60 v20 Q60 50 30 50 T0 30 C0 20 5 10 10 5 S20 0 30 0 A10 10 0 0 1 0 0 Z".into())
    );
    assert_eq!(parse("clip-[path(M0_0_L10_10_Z)]"), UtilityDecl::ClipPathSvg("M0 0 L10 10 Z".into()));
    assert_eq!(parse("clip-[path(M0,0_L10,0_L5,10_Z)]"), UtilityDecl::ClipPathSvg("M0,0 L10,0 L5,10 Z".into()));
    assert_eq!(parse("clip-[Path('M0,0_L10,0_L5,10_Z')]"), UtilityDecl::ClipPathSvg("M0,0 L10,0 L5,10 Z".into()));
    assert_eq!(parse("[clip-path:PaTh(EvenOdd,'M0,0_L10,0_L5,10_Z')]"), UtilityDecl::ClipPathSvg("evenodd,M0,0 L10,0 L5,10 Z".into()));
    for bad in [
        "clip-[circle(50%)]",
        "clip-[path('')]",
        "clip-[path('not-a-path')]",
        "clip-[path('L_10_20')]",
        "clip-[path('M_0_0')]",
        "clip-[path('M_0_0_L_20')]",
        "clip-[path('M_0_0_L_20_20_@bad')]",
        "clip-[path(bogus,'M0_0_L10_10_Z')]",
        "clip-[path('M0_0_L10_10_Z)]",
        "[clip-path:path('L10_10')]",
    ] {
        assert!(parse_class_token(bad, 0).is_err(), "`{bad}` must be rejected at parse time");
    }
}

#[test]
fn border_corner_join_and_stripe_utilities_parse_and_suggest_without_accent_collision() {
    let parse = |t: &str| parse_class_token(t, 0).unwrap_or_else(|e| panic!("`{t}`: {e:?}")).utility;

    assert_eq!(
        parse("border-flat-clip"),
        UtilityDecl::BorderCornerJoin(BorderCornerJoinKind::FlatClip)
    );
    assert_eq!(
        parse("border-follow-curve"),
        UtilityDecl::BorderCornerJoin(BorderCornerJoinKind::FollowCurve)
    );
    assert_eq!(
        parse("hover:border-follow-curve"),
        UtilityDecl::BorderCornerJoin(BorderCornerJoinKind::FollowCurve)
    );

    // Default 4px stripes on all 6 sides.
    for (kw, side) in [
        ("stripe-t", StripeSide::Top),
        ("stripe-r", StripeSide::Right),
        ("stripe-b", StripeSide::Bottom),
        ("stripe-l", StripeSide::Left),
        ("stripe-s", StripeSide::Start),
        ("stripe-e", StripeSide::End),
    ] {
        assert_eq!(
            parse(kw),
            UtilityDecl::StripeWidth { side, width: StrokeWidth::Px(4.0) },
            "bare `{kw}` must default to 4px"
        );
    }

    // Numeric width scale + arbitrary px/rem + hairline + stripe-none.
    assert_eq!(
        parse("stripe-s-0"),
        UtilityDecl::StripeWidth { side: StripeSide::Start, width: StrokeWidth::Px(0.0) }
    );
    assert_eq!(
        parse("stripe-l-1"),
        UtilityDecl::StripeWidth { side: StripeSide::Left, width: StrokeWidth::Px(1.0) }
    );
    assert_eq!(
        parse("stripe-t-2"),
        UtilityDecl::StripeWidth { side: StripeSide::Top, width: StrokeWidth::Px(2.0) }
    );
    assert_eq!(
        parse("stripe-r-3"),
        UtilityDecl::StripeWidth { side: StripeSide::Right, width: StrokeWidth::Px(3.0) }
    );
    assert_eq!(
        parse("stripe-b-4"),
        UtilityDecl::StripeWidth { side: StripeSide::Bottom, width: StrokeWidth::Px(4.0) }
    );
    assert_eq!(
        parse("stripe-e-6"),
        UtilityDecl::StripeWidth { side: StripeSide::End, width: StrokeWidth::Px(6.0) }
    );
    assert_eq!(
        parse("stripe-s-8"),
        UtilityDecl::StripeWidth { side: StripeSide::Start, width: StrokeWidth::Px(8.0) }
    );
    assert_eq!(
        parse("stripe-s-hairline"),
        UtilityDecl::StripeWidth { side: StripeSide::Start, width: StrokeWidth::Hairline }
    );
    assert_eq!(
        parse("stripe-s-[3px]"),
        UtilityDecl::StripeWidth {
            side: StripeSide::Start,
            width: StrokeWidth::Length(CssLength::new(3.0, LengthUnit::Px)),
        }
    );
    assert_eq!(
        parse("stripe-e-[0.25rem]"),
        UtilityDecl::StripeWidth {
            side: StripeSide::End,
            width: StrokeWidth::Length(CssLength::new(0.25, LengthUnit::Rem)),
        }
    );
    assert_eq!(parse("stripe-none"), UtilityDecl::StripeNone);
    assert_eq!(parse("hover:stripe-none"), UtilityDecl::StripeNone);

    // Stripe colors (semantic, palette, alpha, arbitrary, with variants).
    assert_eq!(
        parse("stripe-primary"),
        UtilityDecl::StripeColor(ColorSpec {
            color: ColorValue::Semantic(SemanticColor::Primary),
            alpha: None,
        })
    );
    assert_eq!(
        parse("hover:stripe-destructive"),
        UtilityDecl::StripeColor(ColorSpec {
            color: ColorValue::Semantic(SemanticColor::Destructive),
            alpha: None,
        })
    );
    assert_eq!(
        parse("dark:stripe-primary/60"),
        UtilityDecl::StripeColor(ColorSpec {
            color: ColorValue::Semantic(SemanticColor::Primary),
            alpha: Some(ColorAlpha::Percent(60.0)),
        })
    );
    assert_eq!(
        parse("stripe-blue-500/80"),
        UtilityDecl::StripeColor(ColorSpec {
            color: ColorValue::Palette {
                family: PaletteFamily::Blue,
                shade: PaletteShade::S500,
            },
            alpha: Some(ColorAlpha::Percent(80.0)),
        })
    );
    assert_eq!(
        parse("stripe-[#2563eb]"),
        UtilityDecl::StripeColor(ColorSpec {
            color: ColorValue::Arbitrary(CssColorExpr::Hex(Rgba8::new(0x25, 0x63, 0xeb, 0xff))),
            alpha: None,
        })
    );

    // Zero collision with `accent-*` (still rejected as unknown / reserved for CSS accent-color).
    assert!(parse_class_token("accent-primary", 0).is_err());
    assert!(parse_class_token("accent-s-4", 0).is_err());

    // Malformed stripe widths rejected; typos suggest cleanly.
    assert!(parse_class_token("stripe-s-[-2px]", 0).is_err());
    assert!(parse_class_token("stripe-x-4", 0).is_err());
    assert_eq!(
        parse_class_token("border-follow-crve", 0).unwrap_err().suggestion.as_deref(),
        Some("Did you mean 'border-follow-curve'?")
    );
    assert_eq!(
        parse_class_token("stripe-primry/80", 0).unwrap_err().suggestion.as_deref(),
        Some("Did you mean 'stripe-primary/80'?")
    );
}
