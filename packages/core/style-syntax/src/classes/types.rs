//! Layout, positioning, flex, grid, sizing, aspect-ratio, and spacing value types.

use nativeview_tables::tables::CalcOp;

use crate::css::CssLength;

/// Container query declaration mode (`@container` vs `@container-size`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerKind {
    /// `@container` (`container-type: inline-size`).
    InlineSize,
    /// `@container-size` (`container-type: size`).
    Size,
}

/// CSS `display` utility keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DisplayKind {
    /// `flex`
    Flex,
    /// `inline-flex`
    InlineFlex,
    /// `inline-block`
    InlineBlock,
    /// `inline`
    Inline,
    /// `grid`
    Grid,
    /// `block`
    Block,
    /// `contents`
    Contents,
    /// `hidden` (`display: none`)
    Hidden,
}

/// CSS `position` utility keyword (alias of canonical [`nativeview_tables::tables::Position`]).
pub use nativeview_tables::tables::Position as PositionKind;

/// Edge or axis targeted by inset (`top-*`, `inset-x-*`, `start-*`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InsetEdge {
    /// `inset-*` (all 4 edges)
    All,
    /// `inset-x-*` (left + right)
    X,
    /// `inset-y-*` (top + bottom)
    Y,
    /// `top-*`
    Top,
    /// `right-*`
    Right,
    /// `bottom-*`
    Bottom,
    /// `left-*`
    Left,
    /// `start-*` (inline-start)
    Start,
    /// `end-*` (inline-end)
    End,
}

/// CSS `z-index` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ZIndexValue {
    /// `z-auto`
    Auto,
    /// Numeric integer z-index (`z-10`, `-z-10`, `z-[100]`).
    Int(i32),
}

/// CSS `flex-direction` utility keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlexDir {
    /// `flex-row`
    Row,
    /// `flex-col`
    Col,
    /// `flex-row-reverse`
    RowReverse,
    /// `flex-col-reverse`
    ColReverse,
}

/// CSS `flex-wrap` utility keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlexWrapKind {
    /// `flex-wrap`
    Wrap,
    /// `flex-nowrap`
    NoWrap,
    /// `flex-wrap-reverse`
    WrapReverse,
}

/// CSS `flex` shorthand (`flex-1`, `flex-auto`, `flex-initial`, `flex-none`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlexShorthand {
    /// `flex-1` (`1 1 0%`)
    One,
    /// `flex-auto` (`1 1 auto`)
    Auto,
    /// `flex-initial` (`0 1 auto`)
    Initial,
    /// `flex-none` (`none`)
    None,
}

/// CSS `align-items` keyword (`items-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlignItemsKind {
    /// `items-start`
    Start,
    /// `items-end`
    End,
    /// `items-center`
    Center,
    /// `items-baseline`
    Baseline,
    /// `items-stretch`
    Stretch,
}

/// CSS `align-self` keyword (`self-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlignSelfKind {
    /// `self-auto`
    Auto,
    /// `self-start`
    Start,
    /// `self-end`
    End,
    /// `self-center`
    Center,
    /// `self-baseline`
    Baseline,
    /// `self-stretch`
    Stretch,
}

/// CSS `justify-content` keyword (`justify-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JustifyContentKind {
    /// `justify-start`
    Start,
    /// `justify-end`
    End,
    /// `justify-center`
    Center,
    /// `justify-between`
    Between,
    /// `justify-around`
    Around,
    /// `justify-evenly`
    Evenly,
    /// `justify-stretch`
    Stretch,
    /// `justify-normal`
    Normal,
}

/// Axis targeted by `gap-*`, `overflow-*`, `overscroll-*`, or `scale-*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis2D {
    /// Both X and Y axes.
    Both,
    /// Horizontal (`-x-*`) axis.
    X,
    /// Vertical (`-y-*`) axis.
    Y,
}

/// CSS `grid-template-columns` / `grid-template-rows` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridTemplate {
    /// Equal track count (`grid-cols-3` -> `repeat(3, minmax(0, 1fr))`).
    Count(u16),
    /// `grid-cols-none` / `grid-rows-none`.
    None,
    /// `grid-cols-subgrid` / `grid-rows-subgrid`.
    Subgrid,
    /// Arbitrary CSS track template (`grid-cols-[200px_1fr]`).
    Arbitrary(String),
}

/// CSS `grid-auto-columns` / `grid-auto-rows` utility value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridAutoTrack {
    /// `auto-cols-auto` / `auto-rows-auto` (`auto`).
    Auto,
    /// `auto-cols-min` / `auto-rows-min` (`min-content`).
    Min,
    /// `auto-cols-max` / `auto-rows-max` (`max-content`).
    Max,
    /// `auto-cols-fr` / `auto-rows-fr` (`minmax(0, 1fr)`).
    Fr,
    /// Arbitrary track list (`auto-cols-[minmax(0,2fr)]`).
    Arbitrary(String),
}

/// CSS `grid-auto-flow` utility keyword (alias of canonical [`nativeview_tables::tables::GridAutoFlow`]).
pub use nativeview_tables::tables::GridAutoFlow as GridAutoFlowKind;

/// CSS grid item span value (`col-span-*` / `row-span-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GridSpan {
    /// Numeric span (`col-span-2`).
    Count(u16),
    /// `col-span-full` (`1 / -1`).
    Full,
    /// `col-span-auto`.
    Auto,
}

/// CSS grid line value (`col-start-*`, `col-end-*`, `row-start-*`, `row-end-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GridLineValue {
    /// `*-auto`.
    Auto,
    /// Explicit grid line index (positive or negative).
    Line(i16),
}

/// Sizing property targeted by `w-*`, `h-*`, `size-*`, `min-w-*`, `max-w-*`, `min-h-*`, `max-h-*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SizeProperty {
    /// `w-*`
    Width,
    /// `h-*`
    Height,
    /// `size-*` (both width and height)
    Size,
    /// `min-w-*`
    MinWidth,
    /// `max-w-*`
    MaxWidth,
    /// `min-h-*`
    MinHeight,
    /// `max-h-*`
    MaxHeight,
    /// `basis-*`
    FlexBasis,
}

/// Named Tailwind container-width scale token (for example `max-w-md`, `max-w-2xl`, `w-xs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NamedSizeToken {
    /// `3xs` (256px)
    ThreeXs,
    /// `2xs` (288px)
    TwoXs,
    /// `xs` (320px)
    Xs,
    /// `sm` (384px)
    Sm,
    /// `md` (448px)
    Md,
    /// `lg` (512px)
    Lg,
    /// `xl` (576px)
    Xl,
    /// `2xl` (672px)
    TwoXl,
    /// `3xl` (768px)
    ThreeXl,
    /// `4xl` (896px)
    FourXl,
    /// `5xl` (1024px)
    FiveXl,
    /// `6xl` (1152px)
    SixXl,
    /// `7xl` (1280px)
    SevenXl,
    /// `prose` (65ch)
    Prose,
}

impl NamedSizeToken {
    /// Returns the canonical logical pixel width for container scale tokens (assuming 16px root).
    #[inline]
    pub const fn px(self) -> f32 {
        match self {
            Self::ThreeXs => 256.0,
            Self::TwoXs => 288.0,
            Self::Xs => 320.0,
            Self::Sm => 384.0,
            Self::Md => 448.0,
            Self::Lg => 512.0,
            Self::Xl => 576.0,
            Self::TwoXl => 672.0,
            Self::ThreeXl => 768.0,
            Self::FourXl => 896.0,
            Self::FiveXl => 1024.0,
            Self::SixXl => 1152.0,
            Self::SevenXl => 1280.0,
            Self::Prose => 1040.0,
        }
    }
}

/// Dimension value used by sizing, flex-basis, inset, and translate utilities.
#[derive(Debug, Clone, PartialEq)]
pub enum SizeValue {
    /// Tailwind spacing scale multiplier (1 unit = 4px; e.g. `w-4` -> `Scale(4.0)` = `16px`).
    Scale(f32),
    /// Literal 1 logical pixel (`w-px`, `top-px`).
    OnePx,
    /// `full` (`100%`).
    Full,
    /// `auto`.
    Auto,
    /// `screen` (`100vw` / `100vh`).
    Screen,
    /// `dvh` (`100dvh`).
    Dvh,
    /// `svh` (`100svh`).
    Svh,
    /// `lvh` (`100lvh`).
    Lvh,
    /// `dvw` (`100dvw` -> `100vw`).
    Dvw,
    /// `svw` (`100svw` -> `100vw`).
    Svw,
    /// `lvw` (`100lvw` -> `100vw`).
    Lvw,
    /// `fit` (`fit-content`).
    Fit,
    /// `fit-content(<length>)` (`w-[fit-content(240px)]`).
    FitContent(CssLength),
    /// `min` (`min-content`).
    Min,
    /// `max` (`max-content`).
    Max,
    /// `none` (`max-w-none`, `max-h-none`).
    None,
    /// `safe` (Uniwind safe-area size).
    Safe,
    /// Named Tailwind width scale (`sm`, `md`, `2xl`, `prose`, ...).
    Named(NamedSizeToken),
    /// Percentage fraction (`1/2`, `2/3`, `3/4`).
    Fraction(u16, u16),
    /// Arbitrary CSS length (`[280px]`, `[50%]`, `[10rem]`, `[25cqw]`, `[100vw]`, `[50dvh]`).
    Length(CssLength),
    /// Arbitrary CSS math expression compiled to RPN (`[calc(100%-24px)]`, `[clamp(12px,4vw,32px)]`).
    Calc(Vec<CalcOp>),
    /// Arbitrary custom variable (`[--panel-w]`).
    CustomVar(String),
}

/// CSS `aspect-ratio` value (`aspect-*`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AspectValue {
    /// `aspect-square` (`1 / 1`).
    Square,
    /// `aspect-video` (`16 / 9`).
    Video,
    /// `aspect-auto`.
    Auto,
    /// Explicit ratio `aspect-[w/h]` or `aspect-[n]`.
    Ratio(f32, f32),
}

/// Edge or axis targeted by padding (`p*`) or margin (`m*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpacingEdge {
    /// All four sides (`p-*` / `m-*`).
    All,
    /// Horizontal (`px-*` / `mx-*`).
    X,
    /// Vertical (`py-*` / `my-*`).
    Y,
    /// Top (`pt-*` / `mt-*`).
    Top,
    /// Right (`pr-*` / `mr-*`).
    Right,
    /// Bottom (`pb-*` / `mb-*`).
    Bottom,
    /// Left (`pl-*` / `ml-*`).
    Left,
    /// Inline-start (`ps-*` / `ms-*`).
    Start,
    /// Inline-end (`pe-*` / `me-*`).
    End,
}

/// Spacing value used by padding, margin, and gap utilities.
#[derive(Debug, Clone, PartialEq)]
pub enum SpacingValue {
    /// Tailwind spacing scale multiplier (1 unit = 4px; may be negative for `-m-*`).
    Scale(f32),
    /// Single logical pixel (`p-px`, `-m-px` -> `-1.0` when negated).
    OnePx {
        /// `true` for `-m-px`.
        negative: bool,
    },
    /// `auto` (valid on margin utilities).
    Auto,
    /// Uniwind safe-area inset token (`p-safe`, `pt-safe`, `pb-safe`, ...).
    SafeArea,
    /// Uniwind software keyboard inset token (`pb-kb`).
    Keyboard,
    /// Arbitrary CSS length (`[13px]`, `[1.5rem]`, `[5%]`).
    Length(CssLength),
    /// Arbitrary CSS math expression compiled to RPN (`[calc(100%-24px)]`, `[clamp(8px,2vw,24px)]`).
    Calc(Vec<CalcOp>),
    /// Arbitrary custom variable (`[--gutter]`, `-m-[--gutter]`).
    CustomVar {
        /// Custom property name including leading `--`.
        name: String,
        /// `true` for negated margin custom variables such as `-m-[--gutter]`.
        negative: bool,
    },
}
