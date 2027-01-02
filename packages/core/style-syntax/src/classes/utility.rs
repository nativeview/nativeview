//! Canonical utility declaration AST (`UtilityDecl`) and parser dispatcher.

use crate::classes::color::ColorSpec;
use crate::classes::layout::try_parse_layout;
use crate::classes::suggest::suggest_utility;
use crate::classes::transform::try_parse_transform_or_effect;
use crate::classes::visual::try_parse_visual;
use crate::css::CssLength;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

pub use crate::classes::effects::{
    AnimationPreset, BorderCornerJoinKind, BorderSide, BorderStyleKind, Corner, CornerCurveKind,
    CursorValue, EasingKind, FontFamilyKind, FontSizeValue, LineHeightValue, OverflowKind,
    OverscrollKind, RadiusValue, RoundedSideTarget, ScrollSnapAlign, ScrollSnapAxis,
    ScrollSnapStop, ScrollSnapStrictness, ScrollbarsKind, ShadowKind, StripeSide, StrokeWidth,
    TextAlignKind, TextDecorationKind, TextDecorationStyleKind,
    TextOverflowValue, TextTransformKind, TextWrapKind, TouchActionKind, TrackingValue,
    TransformOrigin, TransitionPreset, UserSelectKind, VisibilityKind, WhiteSpaceKind,
    WordBreakKind,
};
pub use crate::classes::gradient::{
    BgConicSpec, ConicGradientStopSpec, GradientStopDecl, GradientStopSlot,
};
pub use crate::classes::mask::{MaskEdge, MaskStopBound, MaskStopValue};
pub use nativeview_tables::tables::{BlendMode as BlendModeKind, MaskMode as MaskModeKind};
pub use crate::classes::types::{
    AlignItemsKind, AlignSelfKind, AspectValue, Axis2D, ContainerKind, DisplayKind, FlexDir,
    FlexShorthand, FlexWrapKind, GridAutoFlowKind, GridAutoTrack, GridLineValue, GridSpan,
    GridTemplate, InsetEdge, JustifyContentKind, NamedSizeToken, PositionKind, SizeProperty,
    SizeValue, SpacingEdge, SpacingValue, ZIndexValue,
};

/// Canonical AST node for a single parsed Tailwind CSS v4 / Uniwind utility class.
#[derive(Debug, Clone, PartialEq)]
pub enum UtilityDecl {
    /// Group ancestor marker (`group` or `group/<name>`).
    Group(Option<String>),
    /// Preceding-sibling peer marker (`peer` or `peer/<name>`).
    Peer(Option<String>),
    /// Container query host (`@container`, `@container/<name>`, `@container-size`, `@container-size/<name>`).
    Container {
        /// Container query mode.
        kind: ContainerKind,
        /// Optional container name after `/`.
        name: Option<String>,
    },
    /// Display mode (`flex`, `inline-flex`, `grid`, `block`, `contents`, `hidden`).
    Display(DisplayKind),
    /// Positioning mode (`relative`, `absolute`, `fixed`, `sticky`, `static`).
    Position(PositionKind),
    /// Edge inset (`inset-*`, `top-*`, `right-*`, `bottom-*`, `left-*`, `start-*`, `end-*`).
    Inset {
        /// Target edge or axis.
        edge: InsetEdge,
        /// Inset offset value.
        value: SizeValue,
        /// `true` for negated utilities such as `-top-2`.
        negative: bool,
    },
    /// Z-index (`z-*`, `-z-*`).
    ZIndex(ZIndexValue),
    /// CSS Flex/Grid item visual & paint order (`order-*`, `-order-*`, `order-first`, `order-last`, `order-none`).
    Order(i32),
    /// Flex direction (`flex-row`, `flex-col`, `flex-row-reverse`, `flex-col-reverse`).
    FlexDirection(FlexDir),
    /// Flex wrap (`flex-wrap`, `flex-nowrap`, `flex-wrap-reverse`).
    FlexWrap(FlexWrapKind),
    /// Flex shorthand (`flex-1`, `flex-auto`, `flex-initial`, `flex-none`).
    FlexShorthand(FlexShorthand),
    /// Flex grow factor (`grow`, `grow-0`, `grow-[2]`).
    FlexGrow(f32),
    /// Flex shrink factor (`shrink`, `shrink-0`, `shrink-[2]`).
    FlexShrink(f32),
    /// Cross-axis alignment (`items-*`).
    AlignItems(AlignItemsKind),
    /// Self cross-axis alignment (`self-*`).
    AlignSelf(AlignSelfKind),
    /// Main-axis distribution (`justify-*`).
    JustifyContent(JustifyContentKind),
    /// Flex/grid gap (`gap-*`, `gap-x-*`, `gap-y-*`).
    Gap {
        /// Target axis (`Both`, `X`, or `Y`).
        axis: Axis2D,
        /// Gap length value.
        value: SpacingValue,
    },
    /// Grid column template (`grid-cols-*`).
    GridCols(GridTemplate),
    /// Grid row template (`grid-rows-*`).
    GridRows(GridTemplate),
    /// Grid auto-column sizing (`auto-cols-*`).
    GridAutoCols(GridAutoTrack),
    /// Grid auto-row sizing (`auto-rows-*`).
    GridAutoRows(GridAutoTrack),
    /// Grid auto-placement flow (`grid-flow-*`).
    GridAutoFlow(GridAutoFlowKind),
    /// Grid column span (`col-span-*`).
    ColSpan(GridSpan),
    /// Grid row span (`row-span-*`).
    RowSpan(GridSpan),
    /// Grid column start line (`col-start-*`).
    ColStart(GridLineValue),
    /// Grid column end line (`col-end-*`).
    ColEnd(GridLineValue),
    /// Grid row start line (`row-start-*`).
    RowStart(GridLineValue),
    /// Grid row end line (`row-end-*`).
    RowEnd(GridLineValue),
    /// Sizing or flex-basis (`w-*`, `h-*`, `size-*`, `min-w-*`, `max-w-*`, `min-h-*`, `max-h-*`, `basis-*`).
    Size {
        /// Target dimension property.
        property: SizeProperty,
        /// Dimension value.
        value: SizeValue,
    },
    /// Aspect ratio (`aspect-square`, `aspect-video`, `aspect-auto`, `aspect-[w/h]`).
    AspectRatio(AspectValue),
    /// Padding (`p-*`, `px-*`, `pt-safe`, `pb-kb`, ...).
    Padding {
        /// Target side or axis.
        edge: SpacingEdge,
        /// Padding value.
        value: SpacingValue,
    },
    /// Margin (`m-*`, `mx-auto`, `-mt-4`, ...).
    Margin {
        /// Target side or axis.
        edge: SpacingEdge,
        /// Margin value.
        value: SpacingValue,
    },
    /// Background color (`bg-*`).
    BgColor(ColorSpec),
    /// Conic background gradient (`bg-conic`, `bg-conic-<deg>`, `bg-conic/increasing`, `bg-conic-[...]`).
    BgConic(BgConicSpec),
    /// Gradient color stop or position (`from-*`, `via-*`, `to-*`).
    GradientStop {
        /// Target gradient stop slot (`From`, `Via`, `To`).
        slot: GradientStopSlot,
        /// Stop color or normalized position.
        value: GradientStopDecl,
    },
    /// Text foreground color (`text-*`).
    TextColor(ColorSpec),
    /// Border color (`border-*`).
    BorderColor(ColorSpec),
    /// Border stroke style (`border-solid`, `border-dashed`, `border-dotted`, `border-double`, `border-none`).
    BorderStyle(BorderStyleKind),
    /// Corner join policy for isolated 1-sided solid borders (`border-flat-clip`, `border-follow-curve`).
    BorderCornerJoin(BorderCornerJoinKind),
    /// Layout-neutral accent edge stripe side and thickness (`stripe-{t,r,b,l,s,e}`, `stripe-s-4`, `stripe-l-[3px]`).
    StripeWidth {
        /// Target physical or logical edge.
        side: StripeSide,
        /// Stripe thickness (`0` clears the stripe).
        width: StrokeWidth,
    },
    /// Layout-neutral accent edge stripe color (`stripe-primary`, `stripe-blue-500/80`, `stripe-[#2563eb]`).
    StripeColor(ColorSpec),
    /// Clears any accent edge stripe (`stripe-none`).
    StripeNone,
    /// Per-side or axis border width (`border-{t,r,b,l,x,y,s,e}`, `border-{t,r,b,l,x,y,s,e}-2`, ...).
    SideBorderWidth {
        /// Target side or axis.
        side: BorderSide,
        /// Border stroke width.
        width: StrokeWidth,
    },
    /// Per-side or axis border color (`border-{t,r,b,l,x,y,s,e}-<color>`).
    SideBorderColor {
        /// Target side or axis.
        side: BorderSide,
        /// Border color specification.
        color: ColorSpec,
    },
    /// Per-side or axis border style (`border-{t,r,b,l,x,y,s,e}-{solid,dashed,dotted,double,none}`).
    SideBorderStyle {
        /// Target side or axis.
        side: BorderSide,
        /// Border stroke style.
        style: BorderStyleKind,
    },
    /// Outline color (`outline-*`).
    OutlineColor(ColorSpec),
    /// Outline stroke style (`outline-solid`, `outline-dashed`, `outline-dotted`, `outline-double`).
    OutlineStyle(BorderStyleKind),
    /// Ring color (`ring-*`).
    RingColor(ColorSpec),
    /// Ring offset color (`ring-offset-<color>`).
    RingOffsetColor(ColorSpec),
    /// Ring inset polarity (`ring-inset`).
    RingInset,
    /// Border width (`border`, `border-0`, `border-2`, `border-4`, `border-hairline`, `border-[Npx]`).
    BorderWidth(StrokeWidth),
    /// Child divider width (`divide-x`, `divide-y`, `divide-x-2`, `divide-y-[3px]`).
    DivideWidth {
        /// Axis (`Axis2D::X` or `Axis2D::Y`).
        axis: Axis2D,
        /// Divider stroke width.
        width: StrokeWidth,
    },
    /// Reverses which edge receives the child divider (`divide-x-reverse`, `divide-y-reverse`).
    DivideReverse(Axis2D),
    /// Child divider color (`divide-<color>`).
    DivideColor(ColorSpec),
    /// Child divider stroke style (`divide-solid`, `divide-dashed`, `divide-dotted`, `divide-double`, `divide-none`).
    DivideStyle(BorderStyleKind),
    /// Corner radius (`rounded`, `rounded-none`, `rounded-xs`..`rounded-full`, `rounded-[Npx]`).
    BorderRadius(RadiusValue),
    /// Concentric corner radius (`rounded-concentric`, `rounded-concentric-[<len>]`).
    CornerRadiusConcentric(Option<CssLength>),
    /// Per-corner border radius (`rounded-tl-*`, `rounded-tr-*`, `rounded-br-*`, `rounded-bl-*`).
    CornerBorderRadius {
        /// Target corner (`TopLeft`, `TopRight`, `BottomRight`, `BottomLeft`).
        corner: Corner,
        /// Corner radius value.
        value: RadiusValue,
    },
    /// Per-edge or logical corner border radius (`rounded-{t,r,b,l,s,e,ss,se,ee,es}-*`).
    SideBorderRadius {
        /// Target side or logical corner.
        target: RoundedSideTarget,
        /// Corner radius value.
        value: RadiusValue,
    },
    /// Uniform corner curve/shape geometry (`corner-round`, `corner-squircle`, `corner-bevel`,
    /// `corner-scoop`, `corner-notch`).
    CornerCurve(CornerCurveKind),
    /// Per-corner shape geometry (`corner-tl-{round,squircle,bevel,scoop,notch}`, etc.).
    CornerShape {
        /// Target corner (`TopLeft`, `TopRight`, `BottomRight`, `BottomLeft`).
        corner: Corner,
        /// Corner shape kind.
        kind: CornerCurveKind,
    },
    /// Outline width (`outline`, `outline-none`, `outline-0`, `outline-1`, `outline-2`, `outline-[Npx]`).
    OutlineWidth(StrokeWidth),
    /// Outline offset (`outline-offset-*`, `-outline-offset-*`).
    OutlineOffset(CssLength),
    /// Ring width (`ring`, `ring-0`, `ring-1`, `ring-2`, `ring-4`, `ring-[Npx]`).
    RingWidth(StrokeWidth),
    /// Ring offset width (`ring-offset-0`, `ring-offset-2`, `ring-offset-[3px]`).
    RingOffsetWidth(CssLength),
    /// Font size (`text-xs`..`text-9xl`, `text-[Npx]`) with optional `/<line-height>` shorthand
    /// (for example `text-sm/6`, `text-base/relaxed`, `text-[15px]/[22px]`).
    FontSize {
        /// Font size token or arbitrary length.
        size: FontSizeValue,
        /// Optional inline line-height modifier after `/`.
        line_height: Option<LineHeightValue>,
    },
    /// Numeric font weight (`font-thin`..`font-black`, `font-[450]`).
    FontWeight(u16),
    /// Font family (`font-sans`, `font-serif`, `font-mono`).
    FontFamily(FontFamilyKind),
    /// Font style italic flag (`italic` = `true`, `not-italic` = `false`).
    Italic(bool),
    /// Line height (`leading-*`).
    LineHeight(LineHeightValue),
    /// Letter spacing (`tracking-*`).
    LetterSpacing(TrackingValue),
    /// Horizontal text alignment (`text-left`, `text-center`, `text-right`, ...).
    TextAlign(TextAlignKind),
    /// Text decoration (`underline`, `line-through`, `no-underline`).
    TextDecoration(TextDecorationKind),
    /// Text decoration stroke style (`decoration-solid`, `decoration-double`, `decoration-dotted`,
    /// `decoration-dashed`, `decoration-wavy`).
    TextDecorationStyle(TextDecorationStyleKind),
    /// Text decoration color (`decoration-sky-500`, `decoration-primary/40`, `decoration-current`).
    TextDecorationColor(ColorSpec),
    /// Text decoration thickness (`decoration-2`, `decoration-[0.1em]`; `decoration-auto` = `None`).
    TextDecorationThickness(Option<CssLength>),
    /// Underline offset (`underline-offset-4`, `-underline-offset-1`, `underline-offset-[10%]`;
    /// `underline-offset-auto` = `None`).
    TextUnderlineOffset(Option<CssLength>),
    /// Text case transformation (`uppercase`, `lowercase`, `capitalize`, `normal-case`).
    TextTransform(TextTransformKind),
    /// List marker counter style (`list-none`, `list-disc`, `list-decimal`, `list-[upper-roman]`).
    ListStyleType(nativeview_tables::tables::ListStyleType),
    /// List marker placement (`list-inside`, `list-outside`).
    ListStylePosition(nativeview_tables::tables::ListStylePosition),
    /// Whitespace handling (`whitespace-*`).
    WhiteSpace(WhiteSpaceKind),
    /// Word break (`break-normal`, `break-words`, `break-all`).
    WordBreak(WordBreakKind),
    /// Single-line ellipsis truncation (`truncate`: `line-clamp-1` + `whitespace-nowrap` +
    /// `overflow-hidden` + `text-ellipsis`).
    Truncate,
    /// Line clamp (`line-clamp-3`, `line-clamp-[12]`; `line-clamp-none` = `0`).
    LineClamp(u16),
    /// Mark at the line clamp's cut (`text-ellipsis`, `text-clip`, `text-overflow-[…_more]`).
    TextOverflow(TextOverflowValue),
    /// User text selection policy (`select-*`).
    UserSelect(UserSelectKind),
    /// `font-variant-numeric` keyword (`tabular-nums`, `slashed-zero`, `ordinal`, ...).
    FontNumeric(nativeview_tables::font_settings::FontNumeric),
    /// Arbitrary OpenType features (`font-features-['ss01','cv02'_3]`; a bare tag is on).
    FontFeatures(Vec<nativeview_tables::font_settings::FontFeature>),
    /// Inline alignment (`align-baseline`, `align-super`, `align-sub`, ...).
    VerticalAlign(nativeview_tables::tables::VerticalAlign),
    /// Element opacity normalized to `0.0..=1.0` (`opacity-80` -> `0.8`, `opacity-[0.45]` -> `0.45`).
    Opacity(f32),
    /// Box shadow (`shadow`, `shadow-none`, `shadow-xs`..`shadow-2xl`).
    Shadow(ShadowKind),
    /// One `filter` / `backdrop-filter` function (`blur-sm`, `backdrop-saturate-150`, …), or the
    /// whole list cleared (`filter-none`, `backdrop-filter-none`: `func` is `None`).
    Filter {
        /// `backdrop-` utility.
        backdrop: bool,
        /// The function, upserted into the list in Tailwind slot order.
        func: Option<nativeview_tables::filter::Filter>,
    },
    /// Overflow clipping/scrolling (`overflow-*`, `overflow-x-*`, `overflow-y-*`).
    Overflow {
        /// Target axis (`Both`, `X`, or `Y`).
        axis: Axis2D,
        /// Overflow mode.
        kind: OverflowKind,
    },
    /// Overscroll behavior (`overscroll-*`, `overscroll-x-*`, `overscroll-y-*`).
    Overscroll {
        /// Target axis (`Both`, `X`, or `Y`).
        axis: Axis2D,
        /// Overscroll mode.
        kind: OverscrollKind,
    },
    /// Scrollbar visibility (`scrollbar-auto`, `scrollbar-always`, `scrollbar-none`).
    Scrollbars(ScrollbarsKind),
    /// Scroll-snap container axis (`snap-none`, `snap-x`, `snap-y`, `snap-both`).
    ScrollSnapAxis(ScrollSnapAxis),
    /// Scroll-snap container strictness (`snap-mandatory`, `snap-proximity`).
    ScrollSnapStrictness(ScrollSnapStrictness),
    /// Scroll-snap child alignment (`snap-start`, `snap-center`, `snap-end`, `snap-align-none`).
    ScrollSnapAlign(ScrollSnapAlign),
    /// Scroll-snap child stop behavior (`snap-normal`, `snap-always`).
    ScrollSnapStop(ScrollSnapStop),
    /// Scroll-snap container snapport padding (`scroll-p-*`, `scroll-px-*`, `scroll-py-*`, `scroll-pt/pr/pb/pl-*`).
    ScrollPadding {
        /// Target edge(s) (`All`, `X`, `Y`, `Top`, `Right`, `Bottom`, `Left`).
        edge: SpacingEdge,
        /// Spacing magnitude.
        value: SpacingValue,
    },
    /// Scroll container fading-edge mask length (`fading-edge-none`, `fading-edge-6`,
    /// `fading-edge-[24px]`, `fading-edge-(--fade)`).
    FadingEdge(SpacingValue),
    /// Pointer cursor (`cursor-*`).
    Cursor(CursorValue),
    /// Pointer hit-testing (`pointer-events-auto` = `true`, `pointer-events-none` = `false`).
    PointerEvents(bool),
    /// Touch gesture action (`touch-*`).
    TouchAction(TouchActionKind),
    /// Pointer hit area grown past the box without changing layout (`hit-outset-*`,
    /// `hit-outset-x-*`, `hit-outset-y-*`), in logical px.
    HitOutset {
        /// Sides: `Both` (all four), `X` (left/right) or `Y` (top/bottom).
        axis: Axis2D,
        /// Outset in logical px (`hit-outset-2` -> `8.0`, `hit-outset-px` -> `1.0`).
        px: f32,
    },
    /// 2D scale transform (`scale-*`, `scale-x-*`, `scale-y-*`, `-scale-*`).
    Scale {
        /// Target axis (`Both`, `X`, or `Y`).
        axis: Axis2D,
        /// Scale multiplier (`scale-95` -> `0.95`, `scale-110` -> `1.1`).
        factor: f32,
    },
    /// 2D/Z-axis rotation in degrees (`rotate-*`, `-rotate-*`, `rotate-z-*`, `-rotate-z-*`).
    Rotate(f32),
    /// 3D X-axis rotation in degrees (`rotate-x-*`, `-rotate-x-*`).
    RotateX(f32),
    /// 3D Y-axis rotation in degrees (`rotate-y-*`, `-rotate-y-*`).
    RotateY(f32),
    /// 2D horizontal shear in degrees (`skew-x-*`, `-skew-x-*`, `skew-x-[15deg]`).
    SkewX(f32),
    /// 2D vertical shear in degrees (`skew-y-*`, `-skew-y-*`, `skew-y-[15deg]`).
    SkewY(f32),
    /// 2D translation (`translate-x-*`, `translate-y-*`, `-translate-x-*`, `-translate-y-*`).
    Translate {
        /// Axis (`Axis2D::X` or `Axis2D::Y`).
        axis: Axis2D,
        /// Translation magnitude.
        value: SizeValue,
        /// `true` for `-translate-x-*` / `-translate-y-*`.
        negative: bool,
    },
    /// 3D Z-axis translation (`translate-z-*`, `-translate-z-*`).
    TranslateZ {
        /// Translation magnitude.
        value: SizeValue,
        /// `true` for `-translate-z-*`.
        negative: bool,
    },
    /// 3D perspective distance in pixels (`perspective-dramatic`, `perspective-near`,
    /// `perspective-normal`, `perspective-midrange`, `perspective-distant`, `perspective-none`,
    /// `perspective-*`, `perspective-[<len>]`). `0.0` = `none`.
    Perspective(f32),
    /// Perspective origin (`perspective-origin-*`).
    PerspectiveOrigin(TransformOrigin),
    /// 3D transform style (`transform-3d` = `true`, `transform-flat` = `false`).
    TransformStyle3d(bool),
    /// Backface visibility (`backface-hidden` = `true`, `backface-visible` = `false`).
    BackfaceHidden(bool),
    /// Transform origin (`origin-*`).
    TransformOrigin(TransformOrigin),
    /// Stacking context isolation (`isolate` = `true`, `isolation-auto` = `false`).
    Isolate(bool),
    /// CSS `mix-blend-mode` compositing mode (`mix-blend-*`).
    MixBlendMode(BlendModeKind),
    /// Clears `mask-image` (`mask-none`).
    MaskNone,
    /// Sets `mask-mode` (`mask-alpha`, `mask-luminance`).
    MaskMode(MaskModeKind),
    /// Linear mask gradient angle in degrees (`mask-linear-<deg>`, `-mask-linear-<deg>`).
    MaskLinearAngle(f32),
    /// Radial mask gradient (`mask-radial`, `mask-radial-[<rx>_<ry>]`).
    MaskRadial {
        /// Normalized horizontal radius relative to half-width.
        rx: f32,
        /// Normalized vertical radius relative to half-height.
        ry: f32,
    },
    /// Radial mask center (`mask-radial-at-*`).
    MaskRadialAt {
        /// Normalized horizontal center (`0.5` = center).
        cx: f32,
        /// Normalized vertical center (`0.5` = center).
        cy: f32,
    },
    /// Conic mask gradient start angle in degrees (`mask-conic`, `mask-conic-<deg>`).
    MaskConicAngle(f32),
    /// Directional or gradient mask stop (`mask-{t,b,l,r,x,y,linear,radial,conic}-{from,to}-*`).
    MaskEdgeStop {
        /// Target edge or gradient kind.
        edge: MaskEdge,
        /// `From` or `To` bound.
        bound: MaskStopBound,
        /// Stop position or color.
        value: MaskStopValue,
    },
    /// Validated external/asset mask URI (`mask-[url(...)]`).
    MaskUrl(String),
    /// Arbitrary SVG `clip-path: path('<d>')` (`clip-[path('...')]`, `[clip-path:path('...')]`).
    ClipPathSvg(String),
    /// Clears `clip-path` to `none` (`clip-none`, `[clip-path:none]`).
    ClipPathNone,
    /// CSS `text-wrap` (`text-wrap`, `text-nowrap`, `text-balance`, `text-pretty`).
    TextWrap(TextWrapKind),
    /// Visibility (`visible`, `invisible`, `collapse`).
    Visibility(VisibilityKind),
    /// Transition property set (`transition`, `transition-colors`, `transition-none`, ...).
    Transition(TransitionPreset),
    /// Transition duration in milliseconds (`duration-150` -> `150.0`, `duration-[0.25s]` -> `250.0`).
    DurationMs(f32),
    /// Transition start delay in milliseconds (`delay-150` -> `150.0`, `delay-[0.25s]` -> `250.0`).
    DelayMs(f32),
    /// Transition timing function (`ease-linear`, `ease-in`, `ease-out`, `ease-in-out`, `ease-[...]`).
    Ease(EasingKind),
    /// Built-in looping keyframe animation (`animate-none`, `animate-spin`, `animate-pulse`,
    /// `animate-bounce`, `animate-ping`).
    Animate(AnimationPreset),
}

/// Parses a single utility segment (with variant prefixes already stripped).
pub(crate) fn parse_utility(raw: &str, span: ByteSpan) -> Result<UtilityDecl, StyleSyntaxError> {
    if raw.is_empty() {
        return Err(StyleSyntaxError::new(span, "missing utility class name"));
    }
    if let Some(decl) = crate::classes::filter::try_parse_filter(raw, span)? {
        return Ok(decl);
    }
    if let Some(decl) = crate::classes::mask::try_parse_blend_or_mask(raw, span)? {
        return Ok(decl);
    }
    if let Some(decl) = crate::classes::gradient::try_parse_gradient(raw, span)? {
        return Ok(decl);
    }
    if let Some(decl) = try_parse_layout(raw, span)? {
        return Ok(decl);
    }
    if let Some(decl) = try_parse_visual(raw, span)? {
        return Ok(decl);
    }
    if let Some(decl) = try_parse_transform_or_effect(raw, span)? {
        return Ok(decl);
    }
    Err(StyleSyntaxError::with_candidate(
        span,
        format!("unknown utility `{raw}`"),
        suggest_utility(raw),
    ))
}
