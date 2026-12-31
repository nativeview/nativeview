//! Programs of builder calls, and what is refused.

use nativeview_codec::{NvDecode, NvEncode};
use nativeview_style::__macro_support::*;
use nativeview_style::{SemanticColor, StyleEnv, ThemeValues, TypedStyle};
use nativeview_style_live::{call_program, class_program, CompileError, Expr, STYLE};

fn apply(program: &Expr) -> Result<TypedStyle, String> {
    program
        .apply(TypedStyle::new(), &ThemeValues::light(), &StyleEnv::default())
        .map_err(|e| e.to_string())
}

fn call(source: &str) -> TypedStyle {
    let program = call_program(source).expect(source);
    apply(&program).expect(source)
}

#[test]
fn a_builder_call_sets_what_it_sets_in_the_source() {
    let style = TypedStyle::new;
    let shadow = || BoxShadow::new(0.0, 2.0, 6.0, Rgba::new(0, 0, 0, 44));
    let cases: Vec<(&str, TypedStyle)> = vec![
        ("padding(8.0)", style().padding(8.0)),
        ("margin_left(-8.5)", style().margin_left(-8.5)),
        ("flex_row()", style().flex_row()),
        ("font_weight(600)", style().font_weight(600)),
        ("z_index(-1)", style().z_index(-1)),
        ("is_group(true)", style().is_group(true)),
        ("font_family(\"Inter\")", style().font_family("Inter")),
        ("width(Dimension::Percent(50.0))", style().width(Dimension::Percent(50.0))),
        ("width(nativeview::style::Dimension::Auto)", style().width(Dimension::Auto)),
        ("overflow(Overflow::Hidden)", style().overflow(Overflow::Hidden)),
        ("background(ColorRgba::rgb(1, 2, 3))", style().background(ColorRgba::rgb(1, 2, 3))),
        ("bg(ColorRgba::WHITE.with_alpha(20))", style().bg(ColorRgba::WHITE.with_alpha(20))),
        ("bg_semantic(SemanticColor::Primary)", style().bg_semantic(SemanticColor::Primary)),
        (
            "bind_bg_semantic(SemanticColor::Card, Some(0.5))",
            style().bind_bg_semantic(SemanticColor::Card, Some(0.5)),
        ),
        (
            "bind_bg_semantic(SemanticColor::Card, core::option::Option::None)",
            style().bind_bg_semantic(SemanticColor::Card, None),
        ),
        ("bind_bg_semantic(SemanticColor::Card, None)", style().bind_bg_semantic(SemanticColor::Card, None)),
        (
            "padding_insets(style::EdgeInsets { top: 1.0, right: 2.0, bottom: 3.0, left: 4.0 })",
            style().padding_insets(EdgeInsets { top: 1.0, right: 2.0, bottom: 3.0, left: 4.0 }),
        ),
        (
            "box_shadows([BoxShadow::new(0.0, 2.0, 6.0, Rgba::new(0, 0, 0, 44))])",
            style().box_shadows([shadow()]),
        ),
        (
            "grid_cols(vec![GridTrack::from(GridSingleTrack::fr(1.0))])",
            style().grid_cols(vec![GridTrack::from(GridSingleTrack::fr(1.0))]),
        ),
        (
            "on_state_with(InteractionState::HOVER | InteractionState::FOCUS, |p| p.opacity(0.5).scale(1.1))",
            style().on_state_with(InteractionState::HOVER | InteractionState::FOCUS, |p| p.opacity(0.5).scale(1.1)),
        ),
        ("on_hover_with(|p| p.scale(1.1))", style().on_hover_with(|p| p.scale(1.1))),
        ("print_with(|p: PendingStylePatch| { p.display(Display::None) })", style().print_with(|p| p.display(Display::None))),
    ];
    for (source, expected) in cases {
        assert_eq!(call(source), expected, "{source}");
    }
}

#[test]
fn what_only_the_compiler_can_do_needs_a_build() {
    for (source, part) in [
        ("padding(width * 2.0 - 1.0)", "width * 2.0 - 1.0"),
        ("padding(if wide { 1.0 } else { 2.0 }?)", "?"),
        ("padding(4.0 as f32)", "4.0 as f32"),
        ("padding(sizes[0])", "sizes[0]"),
        ("padding(match size { _ => 1.0 })", "match"),
        ("padding(size!())", "size!()"),
        ("on_state_with(InteractionState::HOVER, |p, q| p)", "on_state_with"),
        ("padding_insets(EdgeInsets { top: 1.0, ..insets })", "..insets"),
        ("padding((|| async {})())", "async"),
        ("font_family('a')", "'a'"),
        ("padding(gap)", "gap"),
        ("padding(self.gap)", "self"),
        ("padding({ let a = 1.0; { let b = a; }; b })", "b"),
    ] {
        match call_program(source) {
            Err(CompileError::NeedsBuild(what)) => assert!(what.contains(part), "{source}: {what}"),
            other => panic!("{source}: {other:?}"),
        }
    }
    let error = call_program("padding(sizes[0])").unwrap_err();
    assert_eq!(error.to_string(), "`sizes[0]` needs a build");
}

#[test]
fn what_means_nothing_is_invalid() {
    for source in ["padding(", "padding(1.0) }", "", "padding", "1.0", "padding(1.0) = 2.0"] {
        assert!(matches!(call_program(source), Err(CompileError::Invalid(_))), "{source}: {:?}", call_program(source));
    }
    for classes in ["p-four", "hoover:p-4", "p-[", "hover:"] {
        assert!(matches!(class_program(classes), Err(CompileError::Invalid(_))), "{classes}");
    }
    let error = class_program("p-4 roundet").unwrap_err().to_string();
    assert!(error.contains("roundet"), "{error}");
}

#[test]
fn no_classes_set_nothing() {
    for classes in ["", "  \n "] {
        assert_eq!(apply(&class_program(classes).unwrap()).unwrap(), TypedStyle::new());
    }
}

/// `nv` and the app may be of different versions, and a call may name what the app defines itself.
#[test]
fn an_unknown_name_or_a_wrong_argument_is_an_error_with_a_reason() {
    for (source, reason) in [
        ("paddinng(1.0)", "`TypedStyle::paddinng` needs a build"),
        ("padding(1)", "`TypedStyle::padding`: expected f32, found integer"),
        ("padding()", "`TypedStyle::padding`: expected f32, found nothing"),
        ("padding(1.0, 2.0)", "`TypedStyle::padding`: expected nothing more, found f32"),
        ("font_weight(-1)", "`TypedStyle::font_weight`: expected u16, found integer"),
        ("padding(GAP)", "`GAP` needs a build"),
        ("padding(theme::GAP)", "`GAP` needs a build"),
        ("padding(theme::gap(2))", "`theme::gap` needs a build"),
        ("width(Dimension::Points)", "`Dimension::Points`: expected f32, found nothing"),
        ("margin_insets(EdgeInsets { top: 1.0 })", "`EdgeInsets` needs `right`"),
        ("margin_insets(Insets { top: 1.0 })", "`Insets { .. }` needs a build"),
    ] {
        assert_eq!(apply(&call_program(source).unwrap()), Err(reason.into()), "{source}");
    }
    let extra = "margin_insets(EdgeInsets { top: 1.0, right: 2.0, bottom: 3.0, left: 4.0, middle: 5.0 })";
    assert_eq!(apply(&call_program(extra).unwrap()), Err("`EdgeInsets` has no `middle`".into()));
}

/// The app says yes or no when it gets the edit, not when somebody switches to the dark theme.
#[test]
fn a_branch_that_is_not_taken_is_checked_too() {
    let check = |source: &str| call_program(source).unwrap().check().map_err(|e| e.to_string());
    assert_eq!(check("padding(if __nv_theme.is_dark { 4.0 } else { 8.0 })"), Ok(()));
    for unknown in [
        "padding(if __nv_theme.is_dark { theme::GAP } else { 8.0 })",
        "padding(if __nv_theme.is_dark { 8.0 } else { theme::GAP })",
        "padding(if __nv_env.is_rtl && true { if false { theme::GAP } else { 1.0 } } else { 8.0 })",
    ] {
        assert_eq!(check(unknown), Err("`GAP` needs a build".into()), "{unknown}");
    }
    assert_eq!(class_program("p-4 dark:p-2 rtl:pl-1 ios:p-3").unwrap().check(), Ok(()));
}

#[test]
fn a_type_can_be_named_by_its_other_names() {
    for (a, b) in [
        ("position(Position::Fixed)", "position(PositionMode::Fixed)"),
        ("align(FlexAlign::Center)", "align(AlignItems::Center)"),
        ("justify(FlexJustify::Center)", "justify(layout::JustifyContent::Center)"),
    ] {
        assert_eq!(call(a), call(b));
        assert_ne!(call(a), TypedStyle::new());
    }
}

/// `None` of somebody else is not that of Rust.
#[test]
fn an_item_of_the_app_is_not_mistaken_for_a_known_one() {
    let program = call_program("bind_bg_semantic(SemanticColor::Card, my::None)").unwrap();
    assert_eq!(apply(&program), Err("`None` needs a build".into()));
}

#[test]
fn a_program_that_loses_the_style_is_an_error() {
    let lost = Expr::Set(STYLE.into(), Box::new(Expr::Float(1.0)));
    assert_eq!(apply(&lost), Err("expected TypedStyle, found f32".into()));
    let read_twice = Expr::Block(vec![Expr::Var(STYLE.into()), Expr::Var(STYLE.into())]);
    assert_eq!(apply(&read_twice), Err("expected TypedStyle, found ()".into()));
}

/// What a block declares ends with it, and an outer variable can be set from inside.
#[test]
fn variables_live_as_long_as_their_block() {
    let let_ = |name: &str, value| Expr::Let(name.into(), Box::new(value));
    let inner = Expr::Block(vec![let_("a", Expr::Float(1.0))]);
    assert_eq!(apply(&Expr::Block(vec![inner, Expr::Var("a".into())])), Err("there is no variable `a`".into()));
    let program = "padding({ let a = 1.0; let b = { let a = 5.0; a }; a + b })";
    assert_eq!(call(program), TypedStyle::new().padding(6.0));
}

#[test]
fn a_long_style_is_not_nested() {
    let calls = "opacity(0.5).".repeat(5_000) + "padding(1.0)";
    let program = call_program(&calls).unwrap();
    let program = Expr::decode_exact(&program.encode_to_vec().unwrap()).unwrap();
    assert_eq!(apply(&program).unwrap(), TypedStyle::new().opacity(0.5).padding(1.0));
}

/// A program comes over the network. Whatever arrives, the app keeps running.
#[test]
fn damaged_programs_are_errors() {
    let whole = class_program("md:hover:bg-primary/50 p-safe grid-cols-[1fr_2fr] shadow-md dark:text-lg").unwrap();
    let whole = whole.encode_to_vec().unwrap();
    for end in 0..whole.len() {
        assert!(Expr::decode_exact(&whole[..end]).is_err(), "cut at {end}");
    }
    let mut state = 0x9e37_79b9_u32;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize
    };
    for _ in 0..20_000 {
        let mut bytes = whole.clone();
        for _ in 0..=random() % 4 {
            let at = random() % bytes.len();
            bytes[at] = random() as u8;
        }
        if let Ok(program) = Expr::decode_exact(&bytes) {
            let _ = apply(&program);
        }
    }
}

#[test]
fn concentric_radius_classes_and_builders_live_eval() {
    let conc = apply(&class_program("rounded-concentric").unwrap()).unwrap();
    assert_eq!(conc, TypedStyle::new().rounded_concentric());

    let conc_min = apply(&class_program("rounded-concentric-[8px]").unwrap()).unwrap();
    assert_eq!(conc_min, TypedStyle::new().rounded_concentric_min(8.0));

    let conc_hover = apply(&class_program("hover:rounded-concentric-[6px]").unwrap()).unwrap();
    assert_eq!(conc_hover, TypedStyle::new().on_hover_with(|p| p.rounded_concentric_min(6.0)));

    assert_eq!(
        call("corner_radius_mode(CornerRadiusMode::Concentric)"),
        TypedStyle::new().corner_radius_mode(CornerRadiusMode::Concentric)
    );
}

#[test]
fn clip_path_svg_live_eval_accepts_valid_and_rejects_malformed() {
    assert_eq!(
        call("clip_path_svg(\"M 0 0 L 80 0 L 40 60 Z\")"),
        TypedStyle::new().clip_path_svg("M 0 0 L 80 0 L 40 60 Z")
    );
    assert_eq!(
        call("on_hover_with(|p| p.clip_path_svg(\"evenodd,M 0 0 L 10 0 L 5 10 Z\"))"),
        TypedStyle::new().on_hover_with(|p| p.clip_path_svg("evenodd,M 0 0 L 10 0 L 5 10 Z"))
    );
    assert_eq!(
        apply(&class_program("clip-[path('M0_0_L10_0_L5_10_Z')] hover:clip-none").unwrap()).unwrap(),
        TypedStyle::new()
            .clip_path_svg("M0 0 L10 0 L5 10 Z")
            .on_hover_with(|p| p.clip_path_none())
    );
    for bad in [
        "clip_path_svg(\"not-a-path\")",
        "clip_path_svg(\"\")",
        "on_hover_with(|p| p.clip_path_svg(\"L 10 10\"))",
    ] {
        let program = call_program(bad).unwrap();
        let err = apply(&program).unwrap_err();
        assert!(err.contains("invalid SVG path"), "{bad}: {err}");
        assert!(program.check().is_err(), "{bad} must fail check()");
    }
}

#[test]
fn fading_edge_classes_and_conditional_rules_live_eval() {
    let program = class_program("overflow-x-auto fading-edge-6 md:fading-edge-[24px] hover:fading-edge-none")
        .expect("compile fading-edge class program");
    program.check().expect("check fading-edge class program");
    let style = apply(&program).expect("eval fading-edge class program");
    assert_eq!(
        style.extra.as_deref().and_then(|e| e.fading_edge_length),
        Some(24.0)
    );
    assert_eq!(
        apply(&class_program("fading-edge-none").unwrap()).unwrap(),
        TypedStyle::new().fading_edge_length(0.0)
    );
}

#[test]
fn linear_easing_classes_and_builder_calls_live_eval() {
    use nativeview_style::LinearStop;

    let via_call = call(
        "ease_linear_stops(&[LinearStop::new(0.0, 0.0), LinearStop::new(0.75, 0.25), LinearStop::new(1.0, 1.0)])",
    );
    let expected = TypedStyle::new().ease_linear_stops([
        LinearStop::new(0.0, 0.0),
        LinearStop::new(0.75, 0.25),
        LinearStop::new(1.0, 1.0),
    ]);
    assert_eq!(via_call, expected);

    let via_class = apply(
        &class_program("ease-[linear(0,_0.25_75%,_1)] hover:ease-[linear(0,0.5_25%_75%,1)] motion-reduce:ease-[linear(0,_1)]")
            .expect("compile linear easing class program"),
    )
    .expect("eval linear easing class program");
    assert_eq!(via_class.motion_style().and_then(|m| m.easing), expected.motion_style().and_then(|m| m.easing));
    assert_eq!(via_class.style_rules().len(), 2);

    // Multi-byte UTF-8 arbitrary easings must reject cleanly without char-boundary panics.
    assert!(class_program("ease-[abc🎉def]").is_err());
    assert!(class_program("ease-[aéééé]").is_err());
}
