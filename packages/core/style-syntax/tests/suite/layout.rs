use nativeview_style_syntax::{
    parse_classes, AlignItemsKind, AlignSelfKind, AspectValue, Axis2D, ContainerKind, CssLength,
    DisplayKind, FlexDir, FlexShorthand, FlexWrapKind, GridLineValue, GridSpan, GridTemplate, InsetEdge,
    JustifyContentKind, LengthUnit, NamedSizeToken, PositionKind, SizeProperty, SizeValue, SpacingEdge,
    SpacingValue, UtilityDecl, ZIndexValue,
};

#[test]
fn group_container_display_position_inset_zindex() {
    let src = "group group/card @container @container/sidebar @container-size @container-size/main \
        flex inline-flex grid block contents hidden \
        relative absolute fixed sticky static \
        inset-0 inset-x-4 -inset-y-2 top-1/2 -top-2 right-auto bottom-[12px] left-px start-2 -end-3 \
        z-0 z-50 -z-10 z-auto z-[999]";
    let parsed = parse_classes(src).unwrap();
    let utils: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();

    assert_eq!(utils[0], &UtilityDecl::Group(None));
    assert_eq!(utils[1], &UtilityDecl::Group(Some("card".into())));
    assert_eq!(
        utils[2],
        &UtilityDecl::Container {
            kind: ContainerKind::InlineSize,
            name: None
        }
    );
    assert_eq!(
        utils[3],
        &UtilityDecl::Container {
            kind: ContainerKind::InlineSize,
            name: Some("sidebar".into())
        }
    );
    assert_eq!(
        utils[4],
        &UtilityDecl::Container {
            kind: ContainerKind::Size,
            name: None
        }
    );
    assert_eq!(
        utils[5],
        &UtilityDecl::Container {
            kind: ContainerKind::Size,
            name: Some("main".into())
        }
    );
    assert_eq!(utils[6], &UtilityDecl::Display(DisplayKind::Flex));
    assert_eq!(utils[7], &UtilityDecl::Display(DisplayKind::InlineFlex));
    assert_eq!(utils[8], &UtilityDecl::Display(DisplayKind::Grid));
    assert_eq!(utils[9], &UtilityDecl::Display(DisplayKind::Block));
    assert_eq!(utils[10], &UtilityDecl::Display(DisplayKind::Contents));
    assert_eq!(utils[11], &UtilityDecl::Display(DisplayKind::Hidden));
    assert_eq!(utils[12], &UtilityDecl::Position(PositionKind::Relative));
    assert_eq!(utils[16], &UtilityDecl::Position(PositionKind::Static));

    assert_eq!(
        utils[17],
        &UtilityDecl::Inset {
            edge: InsetEdge::All,
            value: SizeValue::Scale(0.0),
            negative: false,
        }
    );
    assert_eq!(
        utils[19],
        &UtilityDecl::Inset {
            edge: InsetEdge::Y,
            value: SizeValue::Scale(2.0),
            negative: true,
        }
    );
    assert_eq!(
        utils[20],
        &UtilityDecl::Inset {
            edge: InsetEdge::Top,
            value: SizeValue::Fraction(1, 2),
            negative: false,
        }
    );
    assert_eq!(
        utils[21],
        &UtilityDecl::Inset {
            edge: InsetEdge::Top,
            value: SizeValue::Scale(2.0),
            negative: true,
        }
    );
    assert_eq!(
        utils[23],
        &UtilityDecl::Inset {
            edge: InsetEdge::Bottom,
            value: SizeValue::Length(CssLength::new(12.0, LengthUnit::Px)),
            negative: false,
        }
    );
    assert_eq!(
        utils[26],
        &UtilityDecl::Inset {
            edge: InsetEdge::End,
            value: SizeValue::Scale(3.0),
            negative: true,
        }
    );
    assert_eq!(utils[27], &UtilityDecl::ZIndex(ZIndexValue::Int(0)));
    assert_eq!(utils[28], &UtilityDecl::ZIndex(ZIndexValue::Int(50)));
    assert_eq!(utils[29], &UtilityDecl::ZIndex(ZIndexValue::Int(-10)));
    assert_eq!(utils[30], &UtilityDecl::ZIndex(ZIndexValue::Auto));
    assert_eq!(utils[31], &UtilityDecl::ZIndex(ZIndexValue::Int(999)));
}

#[test]
fn flex_grid_sizing_aspect_and_spacing() {
    let src = "flex-row flex-col flex-row-reverse flex-col-reverse \
        flex-wrap flex-nowrap flex-wrap-reverse \
        flex-1 flex-auto flex-initial flex-none \
        grow grow-0 grow-2 shrink shrink-0 basis-1/3 \
        items-center self-stretch justify-between \
        gap-4 gap-x-2.5 gap-y-[10px] \
        grid-cols-3 grid-cols-none grid-cols-subgrid grid-cols-[200px_1fr] grid-rows-2 \
        col-span-2 col-span-full row-span-3 col-start-1 col-end-4 -col-end-1 row-start-auto row-end-2";
    let parsed = parse_classes(src).unwrap();
    let u: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();

    assert_eq!(u[0], &UtilityDecl::FlexDirection(FlexDir::Row));
    assert_eq!(u[3], &UtilityDecl::FlexDirection(FlexDir::ColReverse));
    assert_eq!(u[4], &UtilityDecl::FlexWrap(FlexWrapKind::Wrap));
    assert_eq!(u[6], &UtilityDecl::FlexWrap(FlexWrapKind::WrapReverse));
    assert_eq!(u[7], &UtilityDecl::FlexShorthand(FlexShorthand::One));
    assert_eq!(u[10], &UtilityDecl::FlexShorthand(FlexShorthand::None));
    assert_eq!(u[11], &UtilityDecl::FlexGrow(1.0));
    assert_eq!(u[12], &UtilityDecl::FlexGrow(0.0));
    assert_eq!(u[13], &UtilityDecl::FlexGrow(2.0));
    assert_eq!(u[14], &UtilityDecl::FlexShrink(1.0));
    assert_eq!(u[15], &UtilityDecl::FlexShrink(0.0));
    assert_eq!(
        u[16],
        &UtilityDecl::Size {
            property: SizeProperty::FlexBasis,
            value: SizeValue::Fraction(1, 3),
        }
    );
    assert_eq!(u[17], &UtilityDecl::AlignItems(AlignItemsKind::Center));
    assert_eq!(u[18], &UtilityDecl::AlignSelf(AlignSelfKind::Stretch));
    assert_eq!(u[19], &UtilityDecl::JustifyContent(JustifyContentKind::Between));
    assert_eq!(
        u[20],
        &UtilityDecl::Gap {
            axis: Axis2D::Both,
            value: SpacingValue::Scale(4.0),
        }
    );
    assert_eq!(
        u[21],
        &UtilityDecl::Gap {
            axis: Axis2D::X,
            value: SpacingValue::Scale(2.5),
        }
    );
    assert_eq!(
        u[22],
        &UtilityDecl::Gap {
            axis: Axis2D::Y,
            value: SpacingValue::Length(CssLength::new(10.0, LengthUnit::Px)),
        }
    );
    assert_eq!(u[23], &UtilityDecl::GridCols(GridTemplate::Count(3)));
    assert_eq!(u[24], &UtilityDecl::GridCols(GridTemplate::None));
    assert_eq!(u[25], &UtilityDecl::GridCols(GridTemplate::Subgrid));
    assert_eq!(
        u[26],
        &UtilityDecl::GridCols(GridTemplate::Arbitrary("200px 1fr".into()))
    );
    assert_eq!(u[27], &UtilityDecl::GridRows(GridTemplate::Count(2)));
    assert_eq!(u[28], &UtilityDecl::ColSpan(GridSpan::Count(2)));
    assert_eq!(u[29], &UtilityDecl::ColSpan(GridSpan::Full));
    assert_eq!(u[30], &UtilityDecl::RowSpan(GridSpan::Count(3)));
    assert_eq!(u[31], &UtilityDecl::ColStart(GridLineValue::Line(1)));
    assert_eq!(u[32], &UtilityDecl::ColEnd(GridLineValue::Line(4)));
    assert_eq!(u[33], &UtilityDecl::ColEnd(GridLineValue::Line(-1)));
    assert_eq!(u[34], &UtilityDecl::RowStart(GridLineValue::Auto));
    assert_eq!(u[35], &UtilityDecl::RowEnd(GridLineValue::Line(2)));
}

#[test]
fn sizing_aspect_spacing_and_uniwind_safe_area_tokens() {
    let src = "w-full h-screen size-10 min-w-0 max-w-2xl max-w-none min-h-fit max-h-[80vh] \
        w-2/3 h-[280px] w-[50%] h-safe \
        aspect-square aspect-video aspect-auto aspect-[4/3] \
        p-4 px-6 py-2 pt-safe pb-safe pl-safe pr-safe px-safe py-safe p-safe pb-kb \
        ps-3 pe-3 p-[13px] m-auto mx-auto -mt-4 -mx-2 ms-1 me-1 -m-px";
    let parsed = parse_classes(src).unwrap();
    let u: Vec<&UtilityDecl> = parsed.classes.iter().map(|c| &c.utility).collect();

    assert_eq!(
        u[0],
        &UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::Full,
        }
    );
    assert_eq!(
        u[1],
        &UtilityDecl::Size {
            property: SizeProperty::Height,
            value: SizeValue::Screen,
        }
    );
    assert_eq!(
        u[2],
        &UtilityDecl::Size {
            property: SizeProperty::Size,
            value: SizeValue::Scale(10.0),
        }
    );
    assert_eq!(
        u[4],
        &UtilityDecl::Size {
            property: SizeProperty::MaxWidth,
            value: SizeValue::Named(NamedSizeToken::TwoXl),
        }
    );
    assert_eq!(
        u[5],
        &UtilityDecl::Size {
            property: SizeProperty::MaxWidth,
            value: SizeValue::None,
        }
    );
    assert_eq!(
        u[6],
        &UtilityDecl::Size {
            property: SizeProperty::MinHeight,
            value: SizeValue::Fit,
        }
    );
    assert_eq!(
        u[8],
        &UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::Fraction(2, 3),
        }
    );
    assert_eq!(
        u[9],
        &UtilityDecl::Size {
            property: SizeProperty::Height,
            value: SizeValue::Length(CssLength::new(280.0, LengthUnit::Px)),
        }
    );
    assert_eq!(
        u[10],
        &UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::Length(CssLength::new(50.0, LengthUnit::Percent)),
        }
    );
    assert_eq!(
        u[11],
        &UtilityDecl::Size {
            property: SizeProperty::Height,
            value: SizeValue::Safe,
        }
    );
    assert_eq!(u[12], &UtilityDecl::AspectRatio(AspectValue::Square));
    assert_eq!(u[13], &UtilityDecl::AspectRatio(AspectValue::Video));
    assert_eq!(u[14], &UtilityDecl::AspectRatio(AspectValue::Auto));
    assert_eq!(u[15], &UtilityDecl::AspectRatio(AspectValue::Ratio(4.0, 3.0)));

    assert_eq!(
        u[19],
        &UtilityDecl::Padding {
            edge: SpacingEdge::Top,
            value: SpacingValue::SafeArea,
        }
    );
    assert_eq!(
        u[26],
        &UtilityDecl::Padding {
            edge: SpacingEdge::Bottom,
            value: SpacingValue::Keyboard,
        }
    );
    assert_eq!(
        u[29],
        &UtilityDecl::Padding {
            edge: SpacingEdge::All,
            value: SpacingValue::Length(CssLength::new(13.0, LengthUnit::Px)),
        }
    );
    assert_eq!(
        u[30],
        &UtilityDecl::Margin {
            edge: SpacingEdge::All,
            value: SpacingValue::Auto,
        }
    );
    assert_eq!(
        u[32],
        &UtilityDecl::Margin {
            edge: SpacingEdge::Top,
            value: SpacingValue::Scale(-4.0),
        }
    );
    assert_eq!(
        u[36],
        &UtilityDecl::Margin {
            edge: SpacingEdge::All,
            value: SpacingValue::OnePx { negative: true },
        }
    );

    // Invalid spacing constraints
    assert!(parse_classes("-p-4").is_err());
    assert!(parse_classes("p-auto").is_err());
}

#[test]
fn parses_s5_viewport_intrinsic_calc_and_dynamic_grid_utilities() {
    use nativeview_style_syntax::{GridAutoFlowKind, GridAutoTrack};
    use nativeview_tables::tables::CalcOp;

    let list = parse_classes(
        "w-screen h-screen min-h-screen h-dvh h-svh h-lvh w-fit w-min w-max h-fit \
         w-[100vw] h-[50dvh] w-[25vmin] h-[75vmax] w-[fit-content(240px)] \
         w-[calc(100%-24px)] h-[clamp(12px,4vw,32px)] w-[min(240px,100%)] \
         p-[calc(env(safe-area-inset-top)+8px)] \
         auto-cols-auto auto-cols-min auto-cols-max auto-cols-fr auto-rows-[minmax(60px,auto)] \
         grid-flow-row grid-flow-col grid-flow-dense grid-flow-row-dense grid-flow-col-dense \
         grid-cols-[repeat(auto-fill,minmax(min(240px,100%),1fr))]",
    )
    .expect("valid S5 utilities");
    let u: Vec<&UtilityDecl> = list.classes.iter().map(|c| &c.utility).collect();
    assert_eq!(u[3], &UtilityDecl::Size { property: SizeProperty::Height, value: SizeValue::Dvh });
    assert_eq!(u[4], &UtilityDecl::Size { property: SizeProperty::Height, value: SizeValue::Svh });
    assert_eq!(u[5], &UtilityDecl::Size { property: SizeProperty::Height, value: SizeValue::Lvh });
    assert_eq!(
        u[12],
        &UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::Length(CssLength::new(25.0, LengthUnit::Vmin)),
        }
    );
    assert_eq!(
        u[14],
        &UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::FitContent(CssLength::new(240.0, LengthUnit::Px)),
        }
    );
    assert_eq!(
        u[15],
        &UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::Calc(vec![CalcOp::Pct(100.0), CalcOp::Px(24.0), CalcOp::Sub]),
        }
    );
    assert_eq!(
        u[16],
        &UtilityDecl::Size {
            property: SizeProperty::Height,
            value: SizeValue::Calc(vec![
                CalcOp::Px(12.0),
                CalcOp::Vw(4.0),
                CalcOp::Px(32.0),
                CalcOp::Clamp,
            ]),
        }
    );
    assert_eq!(
        u[18],
        &UtilityDecl::Padding {
            edge: SpacingEdge::All,
            value: SpacingValue::Calc(vec![CalcOp::SafeTop, CalcOp::Px(8.0), CalcOp::Add]),
        }
    );
    assert_eq!(u[19], &UtilityDecl::GridAutoCols(GridAutoTrack::Auto));
    assert_eq!(u[22], &UtilityDecl::GridAutoCols(GridAutoTrack::Fr));
    assert_eq!(
        u[23],
        &UtilityDecl::GridAutoRows(GridAutoTrack::Arbitrary("minmax(60px,auto)".to_owned()))
    );
    assert_eq!(u[25], &UtilityDecl::GridAutoFlow(GridAutoFlowKind::Column));
    assert_eq!(u[26], &UtilityDecl::GridAutoFlow(GridAutoFlowKind::RowDense));
    assert_eq!(u[28], &UtilityDecl::GridAutoFlow(GridAutoFlowKind::ColumnDense));

    // Unitless `0` becomes `CalcOp::Number(0.0)` and unary minus uses `* -1` (no `0px` injection!).
    let math = parse_classes("w-[calc(100px*0)] h-[calc(100px*-(1+2))]").expect("valid math");
    assert_eq!(
        math.classes[0].utility,
        UtilityDecl::Size {
            property: SizeProperty::Width,
            value: SizeValue::Calc(vec![CalcOp::Px(100.0), CalcOp::Number(0.0), CalcOp::Mul]),
        }
    );
    assert_eq!(
        math.classes[1].utility,
        UtilityDecl::Size {
            property: SizeProperty::Height,
            value: SizeValue::Calc(vec![
                CalcOp::Px(100.0),
                CalcOp::Number(1.0),
                CalcOp::Number(2.0),
                CalcOp::Add,
                CalcOp::Number(-1.0),
                CalcOp::Mul,
                CalcOp::Mul,
            ]),
        }
    );

    // Invalid math expressions and negative intrinsic sizing keywords rejected at parse time.
    assert!(parse_classes("w-[calc(100%/0)]").is_err());
    assert!(parse_classes("w-[clamp(10px,20px)]").is_err());
    assert!(parse_classes("grid-flow-invalid").is_err());
    assert!(parse_classes("-top-[fit-content(200px)]").is_err());
    assert!(parse_classes("-top-fit").is_err());
    assert!(parse_classes("-top-min").is_err());
    assert!(parse_classes("-top-max").is_err());
}

#[test]
fn parses_fading_edge_utilities_and_rejects_invalid_forms() {
    let list = parse_classes(
        "fading-edge-none fading-edge-0 fading-edge-px fading-edge-4 fading-edge-6 \
         fading-edge-2.5 fading-edge-[24px] fading-edge-[1.5rem] \
         fading-edge-(--fade) fading-edge-[--fade] fading-edge-[var(--fade)]",
    )
    .expect("valid fading-edge utilities");
    let u: Vec<&UtilityDecl> = list.classes.iter().map(|c| &c.utility).collect();
    assert_eq!(u[0], &UtilityDecl::FadingEdge(SpacingValue::Scale(0.0)));
    assert_eq!(u[1], &UtilityDecl::FadingEdge(SpacingValue::Scale(0.0)));
    assert_eq!(u[2], &UtilityDecl::FadingEdge(SpacingValue::OnePx { negative: false }));
    assert_eq!(u[3], &UtilityDecl::FadingEdge(SpacingValue::Scale(4.0)));
    assert_eq!(u[4], &UtilityDecl::FadingEdge(SpacingValue::Scale(6.0)));
    assert_eq!(u[5], &UtilityDecl::FadingEdge(SpacingValue::Scale(2.5)));
    assert_eq!(
        u[6],
        &UtilityDecl::FadingEdge(SpacingValue::Length(CssLength::new(24.0, LengthUnit::Px)))
    );
    assert_eq!(
        u[7],
        &UtilityDecl::FadingEdge(SpacingValue::Length(CssLength::new(1.5, LengthUnit::Rem)))
    );
    assert_eq!(
        u[8],
        &UtilityDecl::FadingEdge(SpacingValue::CustomVar {
            name: "--fade".to_owned(),
            negative: false,
        })
    );
    assert_eq!(u[9], u[8]);
    assert_eq!(u[10], u[8]);

    let neg = parse_classes("-fading-edge-4").expect_err("negative fading-edge must fail");
    assert!(
        neg.message.contains("cannot be negative"),
        "expected negative-length error, got: {}",
        neg.message
    );
    for bad in [
        "-fading-edge-none",
        "-fading-edge-[16px]",
        "fading-edge-[-8px]",
        "fading-edge-auto",
        "fading-edge-safe",
        "fading-edge-kb",
        "fading-edge-[calc(10px+4px)]",
        "fading-edge-[50%]",
        "fading-edge-[10vw]",
        "fading-edge-foo",
    ] {
        assert!(
            parse_classes(bad).is_err(),
            "expected `{bad}` to be rejected"
        );
    }
}
