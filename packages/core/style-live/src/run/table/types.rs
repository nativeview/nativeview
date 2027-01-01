//! The types that builders take, and what the class translation asks of the theme.

use std::ops::BitOr as _;

use nativeview_style::__macro_support::*;
use nativeview_style::{
    color, BlurMaterial, ColorExpr, ColorRef, LengthExpr, PlatformKind, SafeAreaEdge, SemanticColor,
    SemanticRadius, SemanticShadow, SemanticTextSize, TokenId,
};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, AnimationPreset, ColorSchemeHint, OverflowAnchor, PointerCaptureMode,
};

use super::{functions, Around, Args, Function, Run, Value};

pub(super) const CONSTANTS: &[&[Function]] = functions! {
    AlignSelf { const: Auto Stretch FlexStart Center FlexEnd Baseline; }
    AnchorPlacement {
        const: Inset Top TopStart TopEnd Bottom BottomStart BottomEnd Left LeftStart LeftEnd Right
            RightStart RightEnd Stack;
    }
    AnchorSizeMatch { const: None Width Height Both; }
    AnchoredFallbackQuery {
        const: None Any FlipBlock FlipInline FlipBoth SideTop SideBottom SideLeft SideRight;
    }
    AnimationPreset { const: None Spin Pulse Bounce Ping; }
    BackfaceVisibility { const: Visible Hidden; }
    BlendMode {
        const: Normal Multiply Screen Overlay Darken Lighten ColorDodge ColorBurn HardLight SoftLight
            Difference Exclusion Hue Saturation Color Luminosity PlusLighter;
    }
    BlurMaterial { const: UltraThin Thin Regular Thick Chrome SystemMaterial; }
    BorderCornerJoin { const: FlatClip FollowCurve; }
    BorderStyle { const: Solid Dashed Dotted Double None; }
    CalcOp {
        const: SafeTop SafeRight SafeBottom SafeLeft KbBottom Add Sub Mul Div Min Max Clamp;
    }
    ColorRgba { const: TRANSPARENT WHITE BLACK; }
    ColorSchemeHint { const: Auto Light Dark; }
    ContainerQuery { const: EMPTY; }
    ContainerType { const: Normal InlineSize Size; }
    Corner { const: TopLeft TopRight BottomRight BottomLeft; }
    CornerCurve { const: Circular Continuous; }
    CornerKind { const: Round Squircle Bevel Scoop Notch; }
    CornerRadiusMode { const: Explicit Concentric; }
    CornerShapeKind { const: Round Squircle Bevel Scoop Notch Square; }
    CursorKind {
        const: Auto Default Pointer Text Grab Grabbing NotAllowed ColResize RowResize Move Crosshair
            Progress Wait Copy Alias;
    }
    Dimension { const: Auto MinContent MaxContent; }
    Display { const: Flex None Grid Block Inline InlineBlock InlineFlex Contents; }
    EdgeStripeSide { const: Top Right Bottom Left Start End; }
    FilterList { const: NONE; }
    FlexAlign { const: Stretch FlexStart Center FlexEnd Baseline; }
    FlexDirection { const: Column Row ColumnReverse RowReverse; }
    FlexJustify { const: FlexStart Center FlexEnd SpaceBetween SpaceAround SpaceEvenly; }
    FlexWrap { const: NoWrap Wrap WrapReverse; }
    FontNumeric {
        const: Normal Tabular Proportional Lining Oldstyle SlashedZero DiagonalFractions
            StackedFractions Ordinal;
    }
    FontStyle { const: Normal Italic Oblique; }
    GridAutoFlow { const: Row Column RowDense ColumnDense; }
    GridLine { const: Auto; }
    GridSingleTrack { const: Auto MinContent MaxContent; }
    GridTrack { const: Auto MinContent MaxContent; }
    GridTrackPlacement { const: AUTO; }
    GridTrackUnit { const: Auto MinContent MaxContent; }
    InteractionState {
        const: NONE GROUP_OPEN GROUP_HOVER GROUP_FOCUS_WITHIN GROUP_FOCUS GROUP_FOCUS_VISIBLE
            GROUP_ACTIVE GROUP_DISABLED READ_ONLY REQUIRED BUSY HAS_POPUP CURRENT PRESSED CHECKED
            INDETERMINATE SELECTED OPEN INVALID FOCUS_WITHIN HOVER FOCUS FOCUS_VISIBLE ACTIVE
            DRAG_OVER DISABLED;
    }
    Isolation { const: Auto Isolate; }
    LayoutDirection { const: Ltr Rtl; }
    Length { const: AUTO ZERO MIN_CONTENT MAX_CONTENT FIT_CONTENT; }
    LengthExpr { const: KeyboardBottom Hairline; }
    ListStylePosition { const: Outside Inside; }
    ListStyleType {
        const: None Disc Circle Square Decimal DecimalLeadingZero LowerAlpha UpperAlpha LowerRoman
            UpperRoman;
    }
    MaskMode { const: Alpha Luminance; }
    MediaContrast { const: More Less Custom; }
    MediaOrientation { const: Portrait Landscape; }
    MediaPointer { const: Fine Coarse; }
    MediaQuery { const: EMPTY; }
    Overflow { const: Visible Hidden Scroll Auto Clip; }
    OverflowAnchor { const: Auto None; }
    OverflowWrap { const: Normal Anywhere BreakWord; }
    OverscrollBehavior { const: Auto Contain None; }
    PlatformKind { const: Ios Android Macos Windows Linux Web Tv; }
    PointerCaptureMode { const: None OnPrimaryDown; }
    PointerEvents { const: Auto None; }
    Position { const: Static Relative Absolute Fixed Sticky; }
    RepeatCount { const: AutoFill AutoFit; }
    SafeAreaEdge { const: Top Right Bottom Left; }
    ScrollSnapAlign { const: None Start Center End; }
    ScrollSnapAxis { const: None X Y Both; }
    ScrollSnapStop { const: Normal Always; }
    ScrollSnapStrictness { const: Proximity Mandatory; }
    Scrollbars { const: Auto Always Never; }
    SemanticColor {
        const: Background Foreground Surface SurfaceForeground Card CardForeground Popover
            PopoverForeground Sunken Muted MutedForeground Subtle SubtleForeground Primary
            PrimaryForeground Secondary SecondaryForeground Accent AccentForeground Destructive
            DestructiveForeground DestructiveSubtle DestructiveBorder DestructiveText Success
            SuccessForeground SuccessSubtle SuccessBorder SuccessText Warning WarningForeground
            WarningSubtle WarningBorder WarningText Info InfoForeground InfoSubtle InfoBorder
            InfoText Border BorderSubtle BorderStrong Input Ring AccentBorder;
    }
    SemanticRadius { const: None Xs Sm Md Lg Xl Xl2 Xl3 Full; }
    SemanticShadow { const: None Xs Sm Md Lg Xl; }
    SemanticTextSize { const: Xs Sm Base Lg Xl Xl2 Xl3 Xl4; }
    StructuralFlags { const: CHILDREN_NOT_FIRST; }
    TextAlign { const: Start End Left Right Center Justify; }
    TextDecoration { const: NONE UNDERLINE OVERLINE LINE_THROUGH; }
    TextDecorationStyle { const: Solid Double Dotted Dashed Wavy; }
    TextOverflow { const: Ellipsis Clip Token; }
    TextTransform { const: None Uppercase Lowercase Capitalize; }
    TextWrap { const: Wrap NoWrap Balance Pretty; }
    TouchAction { const: NONE AUTO MANIPULATION PAN_X PAN_Y PINCH_ZOOM DOUBLE_TAP_ZOOM; }
    TransformStyle { const: Flat Preserve3d; }
    UserSelect { const: Auto None Text All; }
    VerticalAlign { const: Baseline Top Middle Bottom Sub Super TextTop TextBottom; }
    Visibility { const: Inherit Visible Hidden; }
    WhiteSpace { const: Normal NoWrap Pre PreWrap PreLine BreakSpaces; }
};

pub(super) const FUNCTIONS: &[&[Function]] = functions! {
    AttrMatch { (String): exists; (String, String): equals; }
    BoxShadow { (_, _, _, _): new; }
    CalcExpr { (Vec<CalcOp>): new; }
    CalcOp { (_): Px Pct Vw Vh Dvh Svh Lvh Vmin Vmax Cqw Cqh Cqi Cqb Number; }
    ColorExpr { (_): Base; }
    ColorRef { (_): semantic Semantic fixed Fixed; (_, _): custom light_dark; }
    ColorRgba { (_): from_u32; (_, _): with_alpha; (_, _, _): rgb; (_, _, _, _): rgba; }
    ContainerAtom { (_): unnamed; (String, _): named; }
    ContainerQuery {
        (_, _): and_min_width and_max_width and_min_height and_max_height and_anchored_fallback;
    }
    CornerKind { (_): Superellipse Smooth; }
    Dimension { (_): Points Percent Cqw Cqh Cqi Cqb Vw Vh Dvh Svh Lvh Vmin Vmax FitContent; }
    EdgeInsets { (_): all; (_, _): symmetric; }
    FontTag { (_): new; }
    GradientStop { (_, _): new; }
    GridLine { (_): Line Span; }
    GridSingleTrack {
        (): auto min_content max_content;
        (_): Px Percent Fr FitContentPx FitContentPercent;
        (_, _): Min Max MinMax;
        (_): px percent fr fit_content_px fit_content_percent minmax_zero_fr;
        (_, _): min max minmax;
    }
    GridTrack {
        (_): Px Percent Fr FitContentPx FitContentPercent;
        (_, _): Min Max MinMax;
        (GridSingleTrack): from;
        (_): repeat_minmax_zero_fr;
        (_, Vec<GridSingleTrack>): repeat_many;
    }
    GridTrackPlacement { (_, _): range; }
    GridTrackUnit { (_): Px Percent Fr; (_, _): Min Max; }
    InteractionState { (_, _): bitor; }
    Length {
        (_): points percent cqw cqh cqi cqb vw vh dvh svh lvh vmin vmax fit_content;
    }
    LengthExpr { (_): Px Pct Rem SpaceStep Radius TextSize SafeArea; }
    LinearStop { (_, _): new; }
    MaskImage {
        (String): image;
        (_, Vec<GradientStop>): linear;
        (_, _): with_mode;
        (_, _, _, Vec<GradientStop>): conic;
        (_, _, _, _, Vec<GradientStop>): radial;
    }
    MediaQuery {
        (): compact medium expanded not_compact dark light reduced_motion coarse_pointer print not_print
            portrait landscape;
        (_): min_width max_width contrast forced_colors and_print and_not_print;
        (_, _): width_range and_min_width and_max_width and_reduced_motion and_pointer and_orientation
            and_contrast and_forced_colors;
    }
    PlatformKind { (_): is_desktop is_mobile; }
    RepeatCount { (_): Fixed; }
    Rgba { (ColorRgba): from; (_, _, _, _): new; }
    RulePredicate {
        (): default;
        (_, _): with_media with_container with_self_state with_group with_peer with_attr
            with_has_child with_structural;
    }
    StructuralFlags { (_, _): bitor; }
    TargetStateMatch { (_): unnamed; (String, _): named; }
    TextDecoration { (_, _): bitor; }
    TouchAction { (_, _): bitor; }
    color { (_, _): scale_alpha; (_, _, _): mix_oklab mix_srgb; }
};

const fn other(of: &'static str, name: &'static str, run: Run) -> Function {
    Function { of, name, run }
}

/// Takes the theme or the environment, which stay outside of the program.
fn outside(args: &mut Args, expected: &'static str) -> Result<(), super::RunError> {
    let found = args.next::<Value>()?;
    if found.kind() == expected { Ok(()) } else { Err(super::super::value::unexpected(expected, &found)) }
}

macro_rules! of_theme {
    ($($name:ident $(($($arg:ident),*))? => |$around:ident| $value:expr;)*) => {
        [$(other("ThemeValues", stringify!($name), |$around: &Around<'_>, args: &mut Args| {
            outside(args, "ThemeValues")?;
            $($(let $arg = args.next()?;)*)?
            Ok($value.into())
        })),*]
    };
}

macro_rules! of_env {
    ($($name:ident $(($($arg:ident),*))? => |$around:ident| $value:expr;)*) => {
        [$(other("StyleEnv", stringify!($name), |$around: &Around<'_>, args: &mut Args| {
            outside(args, "StyleEnv")?;
            $($(let $arg = args.next()?;)*)?
            Ok($value.into())
        })),*]
    };
}

const THEME: &[Function] = &of_theme! {
    is_dark => |around| around.theme.is_dark;
    high_contrast => |around| around.theme.high_contrast;
    font_sans => |around| around.theme.font_sans.clone();
    font_serif => |around| around.theme.font_serif.clone();
    font_mono => |around| around.theme.font_mono.clone();
    radius(step) => |around| around.theme.radius(step);
    text_size(step) => |around| around.theme.text_size(step);
    shadow(step) => |around| Value::Shadows(around.theme.shadow(step).clone());
    custom_color(id) => |around| around.theme.custom_color(id);
};

const ENV: &[Function] = &of_env! {
    is_rtl => |around| around.env.is_rtl;
    platform => |around| around.env.platform;
    sanitized_text_scale => |around| around.env.sanitized_text_scale();
    safe_inset(edge) => |around| around.env.safe_inset(edge);
};

const REST: &[Function] = &[
    other("ColorExpr", "resolve", |around, args| {
        let color: ColorExpr = args.next()?;
        outside(args, "ThemeValues")?;
        Ok(color.resolve(around.theme).into())
    }),
    other("ColorRef", "resolve", |around, args| {
        let color: ColorRef = args.next()?;
        outside(args, "ThemeValues")?;
        Ok(color.resolve(around.theme).into())
    }),
    other("LengthExpr", "resolve_px", |around, args| {
        let length: LengthExpr = args.next()?;
        outside(args, "ThemeValues")?;
        outside(args, "StyleEnv")?;
        Ok(length.resolve_px(around.theme, around.env).into())
    }),
    other("PlatformKind", "eq", |_, args| {
        let (a, b): (PlatformKind, PlatformKind) = (args.next()?, args.next()?);
        Ok((a == b).into())
    }),
    other("TokenId", "of", |_, args| Ok(TokenId::from_str(&args.next::<String>()?).into())),
    other("Option", "None", |_, _| Ok(Value::Option(None))),
    other("Option", "Some", |_, args| Ok(Value::Option(Some(Box::new(args.next::<Value>()?))))),
    other("Option", "unwrap", |_, args| match args.next::<Value>()? {
        Value::Option(Some(value)) => Ok(*value),
        other => Err(super::super::value::unexpected("a value", &other)),
    }),
    other("Option", "unwrap_or_else", |_, args| match (args.next::<Value>()?, args.next::<Value>()?) {
        (Value::Option(Some(value)), _) => Ok(*value),
        (Value::Option(None), otherwise) => Ok(otherwise),
        (other, _) => Err(super::super::value::unexpected("Option", &other)),
    }),
    // The fields of a pair.
    other("Vec", "0", |_, args| item(args, 0)),
    other("Vec", "1", |_, args| item(args, 1)),
    other("Vec", "new", |_, _| Ok(Value::List(Vec::new()))),
    // A name reads a copy already.
    other("Arc", "clone", |_, args| args.next()),
    other("Clone", "clone", |_, args| args.next()),
    other("bool", "not", |_, args| Ok((!args.next::<bool>()?).into())),
    other("f32", "add", |_, args| Ok((args.next::<f32>()? + args.next::<f32>()?).into())),
    other("f32", "mul", |_, args| Ok((args.next::<f32>()? * args.next::<f32>()?).into())),
    other("f32", "div", |_, args| Ok((args.next::<f32>()? / args.next::<f32>()?).into())),
    other("f32", "neg", |_, args| Ok((-args.next::<f32>()?).into())),
];

fn item(args: &mut Args, at: usize) -> Result<Value, super::RunError> {
    let mut items: Vec<Value> = args.next()?;
    if at < items.len() { Ok(items.swap_remove(at)) } else { Err(super::RunError(format!("has no item {at}"))) }
}

pub(super) const OTHERS: &[&[Function]] = &[THEME, ENV, REST];

/// `of { fields }`.
pub(super) struct Record {
    pub(super) of: &'static str,
    pub(super) fields: &'static [&'static str],
    /// Gets the fields in the order they are listed in.
    pub(super) make: fn(&mut Args) -> Result<Value, super::RunError>,
}

macro_rules! records {
    ($($name:literal = $($of:ident)::+ { $($field:ident),* })*) => {
        &[$(Record {
            of: $name,
            fields: &[$(stringify!($field)),*],
            make: |args| {
                $(let $field = args.next()?;)*
                Ok($($of)::+ { $($field),* }.into())
            },
        }),*]
    };
}

pub(super) const RECORDS: &[Record] = records! {
    "ColorExpr::Alpha" = ColorExpr::Alpha { base, alpha }
    "EdgeInsets" = EdgeInsets { top, right, bottom, left }
    "HasChildPredicate" = HasChildPredicate { state, attr, direct_only }
    "LengthExpr::Custom" = LengthExpr::Custom { id, fallback_px }
    "LinearStop" = LinearStop { input, output }
};
