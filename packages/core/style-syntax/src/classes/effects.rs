//! Visual, border, typography, shadow, overflow, interaction, transform, and motion value types.

use crate::css::CssLength;

/// Border, outline, or ring stroke width value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StrokeWidth {
    /// Explicit width in logical pixels (`0.0`, `1.0`, `2.0`, `4.0`, ...).
    Px(f32),
    /// `border-hairline` (1 physical device pixel).
    Hairline,
    /// `outline-none`.
    None,
    /// Arbitrary CSS length (`border-[3px]`, `ring-[0.25rem]`).
    Length(CssLength),
}

/// Border radius scale or arbitrary length (`rounded-*`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadiusValue {
    /// `rounded-none` (`0px`)
    None,
    /// `rounded-xs` (`2px`)
    Xs,
    /// `rounded-sm` (`4px`)
    Sm,
    /// `rounded` / `rounded-md` (`6px`)
    Md,
    /// `rounded-lg` (`8px`)
    Lg,
    /// `rounded-xl` (`12px`)
    Xl,
    /// `rounded-2xl` (`16px`)
    TwoXl,
    /// `rounded-3xl` (`24px`)
    ThreeXl,
    /// `rounded-full` (`9999px`)
    Full,
    /// Arbitrary CSS length (`rounded-[10px]`).
    Length(CssLength),
}

/// Target box corner for per-corner radius/shape utilities (`rounded-tl-*`, `corner-tr-*`, ...).
pub use nativeview_tables::shape::Corner;

/// Border / outline stroke style (`solid`, `dashed`, `dotted`, `double`, `none`; alias of canonical
/// [`nativeview_tables::tables::BorderStyle`]).
pub use nativeview_tables::tables::BorderStyle as BorderStyleKind;

/// Corner join behavior for isolated single-sided solid borders (`border-flat-clip` vs
/// `border-follow-curve`; alias of canonical [`nativeview_tables::tables::BorderCornerJoin`]).
pub use nativeview_tables::tables::BorderCornerJoin as BorderCornerJoinKind;

/// Target edge for layout-neutral accent edge stripes (`stripe-{t,r,b,l,s,e}-*`; alias of
/// canonical [`nativeview_tables::tables::EdgeStripeSide`]).
pub use nativeview_tables::tables::EdgeStripeSide as StripeSide;

/// Target side or axis for per-side border utilities (`border-t-*`, `border-x-*`, `border-s-*`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BorderSide {
    /// `border-t-*` (top)
    Top,
    /// `border-r-*` (right)
    Right,
    /// `border-b-*` (bottom)
    Bottom,
    /// `border-l-*` (left)
    Left,
    /// `border-x-*` (left + right)
    X,
    /// `border-y-*` (top + bottom)
    Y,
    /// `border-s-*` (logical inline-start)
    Start,
    /// `border-e-*` (logical inline-end)
    End,
}

/// Target edge or logical corner for `rounded-{t,r,b,l,s,e,ss,se,ee,es}-*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoundedSideTarget {
    /// `rounded-t-*` (top-left + top-right)
    Top,
    /// `rounded-r-*` (top-right + bottom-right)
    Right,
    /// `rounded-b-*` (bottom-right + bottom-left)
    Bottom,
    /// `rounded-l-*` (top-left + bottom-left)
    Left,
    /// `rounded-s-*` (logical inline-start: `start-start` + `end-start`)
    Start,
    /// `rounded-e-*` (logical inline-end: `start-end` + `end-end`)
    End,
    /// `rounded-ss-*` (logical start-start)
    StartStart,
    /// `rounded-se-*` (logical start-end)
    StartEnd,
    /// `rounded-ee-*` (logical end-end)
    EndEnd,
    /// `rounded-es-*` (logical end-start)
    EndStart,
}

/// Corner curve / shape geometry (`corner-squircle`, `corner-round`, `corner-bevel`,
/// `corner-scoop`, `corner-notch`, `corner-square`), unified onto [`nativeview_tables::CornerShapeKind`].
pub use nativeview_tables::CornerShapeKind as CornerCurveKind;

/// Font size scale or arbitrary length (`text-xs`..`text-9xl`, `text-[14px]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FontSizeValue {
    /// `text-xs` (12px)
    Xs,
    /// `text-sm` (14px)
    Sm,
    /// `text-base` (16px)
    Base,
    /// `text-lg` (18px)
    Lg,
    /// `text-xl` (20px)
    Xl,
    /// `text-2xl` (24px)
    TwoXl,
    /// `text-3xl` (30px)
    ThreeXl,
    /// `text-4xl` (36px)
    FourXl,
    /// `text-5xl` (48px)
    FiveXl,
    /// `text-6xl` (60px)
    SixXl,
    /// `text-7xl` (72px)
    SevenXl,
    /// `text-8xl` (96px)
    EightXl,
    /// `text-9xl` (128px)
    NineXl,
    /// Arbitrary length (`text-[15px]`, `text-[1.125rem]`).
    Length(CssLength),
}

/// Generic font family token (`font-sans`, `font-serif`, `font-mono`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontFamilyKind {
    /// `font-sans`
    Sans,
    /// `font-serif`
    Serif,
    /// `font-mono`
    Mono,
}

/// Line height value (`leading-*`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineHeightValue {
    /// `leading-none` (1.0)
    None,
    /// `leading-tight` (1.25)
    Tight,
    /// `leading-snug` (1.375)
    Snug,
    /// `leading-normal` (1.5)
    Normal,
    /// `leading-relaxed` (1.625)
    Relaxed,
    /// `leading-loose` (2.0)
    Loose,
    /// Fixed spacing scale step (`leading-6` -> `24px`).
    Scale(f32),
    /// Arbitrary unitless ratio (`leading-[1.4]`).
    Ratio(f32),
    /// Arbitrary length (`leading-[22px]`).
    Length(CssLength),
}

/// Letter spacing value (`tracking-*`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackingValue {
    /// `tracking-tighter` (`-0.05em`)
    Tighter,
    /// `tracking-tight` (`-0.025em`)
    Tight,
    /// `tracking-normal` (`0em`)
    Normal,
    /// `tracking-wide` (`0.025em`)
    Wide,
    /// `tracking-wider` (`0.05em`)
    Wider,
    /// `tracking-widest` (`0.1em`)
    Widest,
    /// Arbitrary length (`tracking-[0.04em]`, `tracking-[1px]`).
    Length(CssLength),
}

/// Horizontal text alignment (`text-*`, alias of canonical [`nativeview_tables::tables::TextAlign`]).
pub use nativeview_tables::tables::TextAlign as TextAlignKind;

/// Text decoration line (`underline`, `line-through`, `no-underline`, `overline`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextDecorationKind {
    /// `underline`
    Underline,
    /// `line-through`
    LineThrough,
    /// `no-underline`
    None,
    /// `overline`
    Overline,
}

/// Text decoration line stroke style (`decoration-solid`, `decoration-double`,
/// `decoration-dotted`, `decoration-dashed`, `decoration-wavy`; alias of canonical
/// [`nativeview_tables::tables::TextDecorationStyle`]).
pub use nativeview_tables::tables::TextDecorationStyle as TextDecorationStyleKind;

/// Text case transformation (`uppercase`, `lowercase`, `capitalize`, `normal-case`, alias of
/// canonical [`nativeview_tables::tables::TextTransform`]).
pub use nativeview_tables::tables::TextTransform as TextTransformKind;

/// Whitespace handling policy (`whitespace-*`, alias of canonical [`nativeview_tables::tables::WhiteSpace`]).
pub use nativeview_tables::tables::WhiteSpace as WhiteSpaceKind;

/// Line-wrapping algorithm (`text-wrap`, `text-nowrap`, `text-balance`, `text-pretty`, alias of
/// canonical [`nativeview_tables::tables::TextWrap`]).
pub use nativeview_tables::tables::TextWrap as TextWrapKind;

/// Word-breaking / overflow-wrap policy (`break-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WordBreakKind {
    /// `break-normal`
    Normal,
    /// `break-words`
    Words,
    /// `break-all`
    All,
    /// `break-keep`
    Keep,
}

/// Mark at the line clamp's cut (`text-ellipsis`, `text-clip`, `text-overflow-[…_more]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TextOverflowValue {
    /// `text-ellipsis`
    Ellipsis,
    /// `text-clip`
    Clip,
    /// `text-overflow-[<token>]` (`_` is a space, `\_` an underscore; optional quotes).
    Token(String),
}

/// Text selection policy (`select-*`, alias of canonical [`nativeview_tables::tables::UserSelect`]).
pub use nativeview_tables::tables::UserSelect as UserSelectKind;

/// Box shadow scale token (`shadow-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShadowKind {
    /// `shadow-none`
    None,
    /// `shadow-2xs`
    TwoXs,
    /// `shadow-xs`
    Xs,
    /// `shadow-sm`
    Sm,
    /// `shadow` / `shadow-md`
    Md,
    /// `shadow-lg`
    Lg,
    /// `shadow-xl`
    Xl,
    /// `shadow-2xl`
    TwoXl,
}

/// Overflow mode (`overflow-*`, alias of canonical [`nativeview_tables::tables::Overflow`]).
pub use nativeview_tables::tables::Overflow as OverflowKind;
/// Scrollbar visibility mode (`scrollbar-auto`, `scrollbar-always`, `scrollbar-none`, alias of
/// canonical [`nativeview_tables::tables::Scrollbars`]).
pub use nativeview_tables::tables::Scrollbars as ScrollbarsKind;
/// Scroll-snap container axis (`snap-none`, `snap-x`, `snap-y`, `snap-both`).
pub use nativeview_tables::tables::ScrollSnapAxis;
/// Scroll-snap container strictness (`snap-proximity`, `snap-mandatory`).
pub use nativeview_tables::tables::ScrollSnapStrictness;
/// Scroll-snap child alignment (`snap-align-none`, `snap-start`, `snap-center`, `snap-end`).
pub use nativeview_tables::tables::ScrollSnapAlign;
/// Scroll-snap child stop behavior (`snap-normal`, `snap-always`).
pub use nativeview_tables::tables::ScrollSnapStop;

/// Overscroll behavior (`overscroll-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverscrollKind {
    /// `auto`
    Auto,
    /// `contain`
    Contain,
    /// `none`
    None,
}

/// Pointer cursor keyword (`cursor-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorValue {
    /// `cursor-auto`
    Auto,
    /// `cursor-default`
    Default,
    /// `cursor-pointer`
    Pointer,
    /// `cursor-wait`
    Wait,
    /// `cursor-text`
    Text,
    /// `cursor-move`
    Move,
    /// `cursor-help`
    Help,
    /// `cursor-not-allowed`
    NotAllowed,
    /// `cursor-none`
    None,
    /// `cursor-context-menu`
    ContextMenu,
    /// `cursor-progress`
    Progress,
    /// `cursor-cell`
    Cell,
    /// `cursor-crosshair`
    Crosshair,
    /// `cursor-vertical-text`
    VerticalText,
    /// `cursor-alias`
    Alias,
    /// `cursor-copy`
    Copy,
    /// `cursor-no-drop`
    NoDrop,
    /// `cursor-grab`
    Grab,
    /// `cursor-grabbing`
    Grabbing,
    /// `cursor-all-scroll`
    AllScroll,
    /// `cursor-col-resize`
    ColResize,
    /// `cursor-row-resize`
    RowResize,
    /// `cursor-n-resize`
    NResize,
    /// `cursor-e-resize`
    EResize,
    /// `cursor-s-resize`
    SResize,
    /// `cursor-w-resize`
    WResize,
    /// `cursor-ne-resize`
    NeResize,
    /// `cursor-nw-resize`
    NwResize,
    /// `cursor-se-resize`
    SeResize,
    /// `cursor-sw-resize`
    SwResize,
    /// `cursor-ew-resize`
    EwResize,
    /// `cursor-ns-resize`
    NsResize,
    /// `cursor-nesw-resize`
    NeswResize,
    /// `cursor-nwse-resize`
    NwseResize,
    /// `cursor-zoom-in`
    ZoomIn,
    /// `cursor-zoom-out`
    ZoomOut,
}

/// Touch action policy (`touch-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TouchActionKind {
    /// `touch-auto`
    Auto,
    /// `touch-none`
    None,
    /// `touch-pan-x`
    PanX,
    /// `touch-pan-y`
    PanY,
    /// `touch-manipulation`
    Manipulation,
    /// `touch-pinch-zoom`
    PinchZoom,
}

/// Transform origin keyword (`origin-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransformOrigin {
    /// `origin-center`
    Center,
    /// `origin-top`
    Top,
    /// `origin-top-right`
    TopRight,
    /// `origin-right`
    Right,
    /// `origin-bottom-right`
    BottomRight,
    /// `origin-bottom`
    Bottom,
    /// `origin-bottom-left`
    BottomLeft,
    /// `origin-left`
    Left,
    /// `origin-top-left`
    TopLeft,
}

/// Element visibility (`visible`, `invisible`, `collapse`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VisibilityKind {
    /// `visible`
    Visible,
    /// `invisible`
    Invisible,
    /// `collapse`
    Collapse,
}

/// Transition property group (`transition-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransitionPreset {
    /// `transition` (default color/bg/border/opacity/shadow/transform)
    Default,
    /// `transition-colors`
    Colors,
    /// `transition-opacity`
    Opacity,
    /// `transition-transform`
    Transform,
    /// `transition-shadow`
    Shadow,
    /// `transition-shape` (corner radii and corner shapes)
    Shape,
    /// `transition-filter` (`filter` and `backdrop-filter`)
    Filter,
    /// `transition-all`
    All,
    /// `transition-none`
    None,
}

/// Built-in looping keyframe animation preset (`animate-*`).
pub use nativeview_tables::AnimationPreset;

/// Transition easing curve (`ease-*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EasingKind {
    /// `ease-linear`
    Linear,
    /// `ease-in`
    In,
    /// `ease-out`
    Out,
    /// `ease-in-out`
    InOut,
    /// Arbitrary timing function (`ease-[cubic-bezier(0.4,0,0.2,1)]`).
    Arbitrary(String),
}
