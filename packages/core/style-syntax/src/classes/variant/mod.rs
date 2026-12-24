//! Variant prefix AST and parser for Tailwind CSS v4 + Uniwind composable variant stacks.

mod custom;
mod parse;

pub use custom::parse_custom_variant_condition;
pub(crate) use parse::{is_valid_scope_name, parse_variant_with_custom};
pub use parse::classify_static_variant;

use crate::span::ByteSpan;

/// One parsed variant prefix (the segment before `:`) with its exact byte span.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedVariant {
    /// Structured variant condition.
    pub kind: Variant,
    /// Exact byte span of this variant prefix inside the input class string.
    pub span: ByteSpan,
}

/// Composable variant prefix condition.
#[derive(Debug, Clone, PartialEq)]
pub enum Variant {
    /// Interactive / live pointer, focus, or drag state (`hover`, `focus-visible`, `drag-over`, ...).
    Interactive(InteractiveVariant),
    /// Semantic ARIA / disclosure / form control state (`open`, `checked`, `aria-pressed`, ...).
    SemanticState(SemanticStateVariant),
    /// Ancestor group state (`group-hover`, `group-checked`, `group-hover/card`, ...).
    Group(GroupVariant),
    /// Preceding-sibling peer state (`peer-hover`, `peer-checked`, `peer-hover/toggle`, ...).
    Peer(PeerVariant),
    /// Custom `data-*` attribute matcher (`data-[active]`, `data-[state=open]`, ...).
    DataAttr(DataAttrVariant),
    /// Bounded `:has(...)` child/descendant matcher (`has-[:checked]`, `has-[> data-state=open]`).
    Has(HasVariant),
    /// Color scheme or contrast preference (`dark`, `light`, `hc` / `high-contrast`).
    ColorScheme(ColorSchemeVariant),
    /// Viewport width breakpoint (`sm`..`2xl`, `max-sm`..`max-2xl`, `min-[Npx]`, `max-[Npx]`).
    Breakpoint(BreakpointVariant),
    /// Ancestor `@container` size or anchored fallback query (`@md`, `@4xl`, `@md/sidebar`,
    /// `@[420px]/card`, `@max-[500px]/panel`, `@anchored-flip-block`, ...).
    Container(ContainerVariant),
    /// Uniwind target platform selector (`ios`, `android`, `macos`, `web`, `desktop`, `mobile`, ...).
    Platform(PlatformVariant),
    /// Direction, print, orientation, contrast, forced-colors, motion, or pointer media/env query.
    Environment(EnvironmentVariant),
    /// Entry-transition `@starting-style` variant (`starting:opacity-0`, `starting:scale-95`).
    Starting,
    /// List item markers (`marker:text-sky-500`, CSS `::marker`); only marker colors apply.
    Marker,
}

/// Live interactive pseudo-state variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InteractiveVariant {
    /// `hover`
    Hover,
    /// `focus`
    Focus,
    /// `focus-visible`
    FocusVisible,
    /// `focus-within`
    FocusWithin,
    /// `active`
    Active,
    /// `disabled` or `aria-disabled`
    Disabled,
    /// `drag-over`
    DragOver,
}

/// Semantic UI / ARIA / form-control state variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticStateVariant {
    /// `open` or `aria-expanded`
    Open,
    /// `checked` or `aria-checked`
    Checked,
    /// `indeterminate`
    Indeterminate,
    /// `selected` or `aria-selected`
    Selected,
    /// `invalid` or `aria-invalid`
    Invalid,
    /// `read-only` or `aria-readonly`
    ReadOnly,
    /// `aria-pressed`
    Pressed,
    /// `aria-busy`
    Busy,
    /// `required` or `aria-required`
    Required,
    /// `aria-current`
    Current,
    /// `aria-haspopup`
    HasPopup,
}

/// Ancestor group pseudo-state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupState {
    /// `group-hover`
    Hover,
    /// `group-focus`
    Focus,
    /// `group-focus-visible`
    FocusVisible,
    /// `group-focus-within`
    FocusWithin,
    /// `group-active`
    Active,
    /// `group-open` / `group-aria-expanded` / `group-data-[state=open]`
    Open,
    /// `group-checked` / `group-aria-checked`
    Checked,
    /// `group-selected` / `group-aria-selected`
    Selected,
    /// `group-invalid` / `group-aria-invalid`
    Invalid,
    /// `group-disabled` / `group-aria-disabled`
    Disabled,
}

/// Ancestor group variant, optionally scoped to a named group (`group-hover/card`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GroupVariant {
    /// State observed on the ancestor group node.
    pub state: GroupState,
    /// Optional named group suffix after `/`.
    pub name: Option<String>,
}

impl GroupVariant {
    /// Creates an unnamed [`GroupVariant`] for `state`.
    #[inline]
    pub const fn unnamed(state: GroupState) -> Self {
        Self { state, name: None }
    }
}

/// Preceding-sibling peer pseudo-state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PeerState {
    /// `peer-hover`
    Hover,
    /// `peer-focus`
    Focus,
    /// `peer-focus-visible`
    FocusVisible,
    /// `peer-focus-within`
    FocusWithin,
    /// `peer-active`
    Active,
    /// `peer-checked` / `peer-aria-checked`
    Checked,
    /// `peer-indeterminate`
    Indeterminate,
    /// `peer-selected` / `peer-aria-selected`
    Selected,
    /// `peer-invalid` / `peer-aria-invalid`
    Invalid,
    /// `peer-disabled` / `peer-aria-disabled`
    Disabled,
    /// `peer-open` / `peer-aria-expanded` / `peer-data-[state=open]`
    Open,
}

/// Preceding-sibling peer variant, optionally scoped to a named peer (`peer-checked/toggle`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PeerVariant {
    /// State observed on a preceding sibling peer node.
    pub state: PeerState,
    /// Optional named peer suffix after `/`.
    pub name: Option<String>,
}

impl PeerVariant {
    /// Creates an unnamed [`PeerVariant`] for `state`.
    #[inline]
    pub const fn unnamed(state: PeerState) -> Self {
        Self { state, name: None }
    }
}

/// Custom `data-*` attribute selector variant (`data-[key]` or `data-[key=val]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DataAttrVariant {
    /// Lowercase attribute key without the `data-` prefix (`[a-z0-9_-]`, 1..=64 bytes).
    pub key: String,
    /// Optional required exact attribute value (`None` = attribute presence check).
    pub value: Option<String>,
}

/// State pseudo-class / ARIA state matched inside a bounded `has-[...]` variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HasStateKind {
    /// `:hover`
    Hover,
    /// `:focus`
    Focus,
    /// `:focus-visible`
    FocusVisible,
    /// `:focus-within`
    FocusWithin,
    /// `:active`
    Active,
    /// `:disabled` / `aria-disabled`
    Disabled,
    /// `aria-expanded`
    Open,
    /// `:checked` / `aria-checked`
    Checked,
    /// `:indeterminate`
    Indeterminate,
    /// `aria-selected`
    Selected,
    /// `:invalid` / `aria-invalid`
    Invalid,
    /// `:read-only` / `aria-readonly`
    ReadOnly,
    /// `aria-pressed`
    Pressed,
    /// `aria-busy`
    Busy,
    /// `:required` / `aria-required`
    Required,
    /// `aria-current`
    Current,
    /// `aria-haspopup`
    HasPopup,
}

/// Bounded `:has(...)` child/descendant variant (`has-[:checked]`, `has-[data-state=open]`,
/// `has-[> :focus]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HasVariant {
    /// `true` when scoped to direct children (`has-[> ...]`).
    pub direct_only: bool,
    /// Optional required state on a matching child/descendant.
    pub state: Option<HasStateKind>,
    /// Optional required `data-*` attribute on a matching child/descendant.
    pub attr: Option<DataAttrVariant>,
}

/// Color scheme and contrast media variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorSchemeVariant {
    /// `dark`
    Dark,
    /// `light`
    Light,
    /// `hc` or `high-contrast`
    HighContrast,
}

/// Responsive viewport width breakpoint variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BreakpointVariant {
    /// `sm` (`>= 640px`)
    Sm,
    /// `md` (`>= 768px`)
    Md,
    /// `lg` (`>= 1024px`)
    Lg,
    /// `xl` (`>= 1280px`)
    Xl,
    /// `2xl` (`>= 1536px`)
    TwoXl,
    /// `max-sm` (`< 640px`)
    MaxSm,
    /// `max-md` (`< 768px`)
    MaxMd,
    /// `max-lg` (`< 1024px`)
    MaxLg,
    /// `max-xl` (`< 1280px`)
    MaxXl,
    /// `max-2xl` (`< 1536px`)
    MaxTwoXl,
    /// Arbitrary `min-[Npx]` minimum viewport width in logical pixels.
    MinPx(f32),
    /// Arbitrary `max-[Npx]` maximum viewport width in logical pixels.
    MaxPx(f32),
}

impl BreakpointVariant {
    /// Returns the threshold width in logical pixels.
    #[inline]
    pub const fn width_px(self) -> f32 {
        match self {
            Self::Sm | Self::MaxSm => 640.0,
            Self::Md | Self::MaxMd => 768.0,
            Self::Lg | Self::MaxLg => 1024.0,
            Self::Xl | Self::MaxXl => 1280.0,
            Self::TwoXl | Self::MaxTwoXl => 1536.0,
            Self::MinPx(px) | Self::MaxPx(px) => px,
        }
    }

    /// Returns `true` when this breakpoint is an upper bound (`max-*`).
    #[inline]
    pub const fn is_max(self) -> bool {
        matches!(
            self,
            Self::MaxSm
                | Self::MaxMd
                | Self::MaxLg
                | Self::MaxXl
                | Self::MaxTwoXl
                | Self::MaxPx(_)
        )
    }
}

/// Container width threshold inside a `@container` query variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContainerSizeQuery {
    /// `@xs` (`>= 320px`)
    Xs,
    /// `@sm` (`>= 384px`)
    Sm,
    /// `@md` (`>= 448px`)
    Md,
    /// `@lg` (`>= 512px`)
    Lg,
    /// `@xl` (`>= 576px`)
    Xl,
    /// `@2xl` (`>= 672px`)
    TwoXl,
    /// `@3xl` (`>= 768px`)
    ThreeXl,
    /// `@4xl` (`>= 896px`)
    FourXl,
    /// `@5xl` (`>= 1024px`)
    FiveXl,
    /// `@6xl` (`>= 1152px`)
    SixXl,
    /// `@7xl` (`>= 1280px`)
    SevenXl,
    /// `@max-xs` (`< 320px`)
    MaxXs,
    /// `@max-sm` (`< 384px`)
    MaxSm,
    /// `@max-md` (`< 448px`)
    MaxMd,
    /// `@max-lg` (`< 512px`)
    MaxLg,
    /// `@max-xl` (`< 576px`)
    MaxXl,
    /// `@max-2xl` (`< 672px`)
    MaxTwoXl,
    /// `@max-3xl` (`< 768px`)
    MaxThreeXl,
    /// `@max-4xl` (`< 896px`)
    MaxFourXl,
    /// `@max-5xl` (`< 1024px`)
    MaxFiveXl,
    /// `@max-6xl` (`< 1152px`)
    MaxSixXl,
    /// `@max-7xl` (`< 1280px`)
    MaxSevenXl,
    /// Arbitrary `@[Npx]` minimum container width in logical pixels.
    MinPx(f32),
    /// Arbitrary `@max-[Npx]` maximum container width in logical pixels.
    MaxPx(f32),
}

impl ContainerSizeQuery {
    /// Returns the container width threshold in logical pixels.
    #[inline]
    pub const fn width_px(self) -> f32 {
        match self {
            Self::Xs | Self::MaxXs => 320.0,
            Self::Sm | Self::MaxSm => 384.0,
            Self::Md | Self::MaxMd => 448.0,
            Self::Lg | Self::MaxLg => 512.0,
            Self::Xl | Self::MaxXl => 576.0,
            Self::TwoXl | Self::MaxTwoXl => 672.0,
            Self::ThreeXl | Self::MaxThreeXl => 768.0,
            Self::FourXl | Self::MaxFourXl => 896.0,
            Self::FiveXl | Self::MaxFiveXl => 1024.0,
            Self::SixXl | Self::MaxSixXl => 1152.0,
            Self::SevenXl | Self::MaxSevenXl => 1280.0,
            Self::MinPx(px) | Self::MaxPx(px) => px,
        }
    }

    /// Returns `true` when this container query is an upper bound (`@max-*`).
    #[inline]
    pub const fn is_max(self) -> bool {
        matches!(
            self,
            Self::MaxXs
                | Self::MaxSm
                | Self::MaxMd
                | Self::MaxLg
                | Self::MaxXl
                | Self::MaxTwoXl
                | Self::MaxThreeXl
                | Self::MaxFourXl
                | Self::MaxFiveXl
                | Self::MaxSixXl
                | Self::MaxSevenXl
                | Self::MaxPx(_)
        )
    }
}

/// Anchored positioning fallback query (`@anchored-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnchoredFallback {
    /// `@anchored-flip-block`
    FlipBlock,
    /// `@anchored-flip-inline`
    FlipInline,
    /// `@anchored-flip-both`
    FlipBoth,
    /// `@anchored-any`
    Any,
    /// `@anchored-none`
    None,
}

/// Container query variant (`@md`, `@4xl`, `@md/sidebar`, `@[420px]/card`, `@max-[500px]/panel`,
/// `@anchored-flip-block`).
#[derive(Debug, Clone, PartialEq)]
pub enum ContainerVariant {
    /// Ancestor container size query with optional `/<name>` scope.
    Size {
        /// Container size bound.
        query: ContainerSizeQuery,
        /// Optional named container suffix after `/`.
        name: Option<String>,
    },
    /// Anchored fallback state query.
    Anchored(AnchoredFallback),
}

/// Uniwind platform selector variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlatformVariant {
    /// `ios`
    Ios,
    /// `android`
    Android,
    /// `macos`
    Macos,
    /// `windows`
    Windows,
    /// `linux`
    Linux,
    /// `web`
    Web,
    /// `desktop`
    Desktop,
    /// `mobile`
    Mobile,
    /// `tv`
    Tv,
}

/// Environment, direction, print, orientation, contrast, forced-colors, motion, and pointer variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnvironmentVariant {
    /// `rtl`
    Rtl,
    /// `ltr`
    Ltr,
    /// `motion-reduce`
    MotionReduce,
    /// `motion-safe`
    MotionSafe,
    /// `pointer-coarse`
    PointerCoarse,
    /// `pointer-fine`
    PointerFine,
    /// `print` (`@media print`)
    Print,
    /// `not-print` (`@media not print`)
    NotPrint,
    /// `portrait` (`@media (orientation: portrait)`)
    Portrait,
    /// `landscape` (`@media (orientation: landscape)`)
    Landscape,
    /// `contrast-more` (`@media (prefers-contrast: more)`)
    ContrastMore,
    /// `contrast-less` (`@media (prefers-contrast: less)`)
    ContrastLess,
    /// `forced-colors` (`@media (forced-colors: active)`)
    ForcedColors,
}
