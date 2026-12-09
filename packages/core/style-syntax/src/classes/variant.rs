//! Variant prefix AST and parser for Tailwind CSS v4 + Uniwind composable variant stacks.

use crate::classes::parse_util::parse_strict_non_neg_f32;
use crate::classes::suggest::suggest_variant;
use crate::error::StyleSyntaxError;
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
    /// Semantic ARIA / disclosure / form control state (`open`, `checked`, `invalid`, ...).
    SemanticState(SemanticStateVariant),
    /// Ancestor group state (`group-hover`, `group-data-[state=open]`, `group-hover/card`, ...).
    Group(GroupVariant),
    /// Color scheme or contrast preference (`dark`, `light`, `hc` / `high-contrast`).
    ColorScheme(ColorSchemeVariant),
    /// Viewport width breakpoint (`sm`..`2xl`, `max-sm`..`max-2xl`, `min-[Npx]`, `max-[Npx]`).
    Breakpoint(BreakpointVariant),
    /// Ancestor `@container` size or anchored fallback query (`@md`, `@md/sidebar`, `@[420px]/card`,
    /// `@anchored-flip-block`, ...).
    Container(ContainerVariant),
    /// Uniwind target platform selector (`ios`, `android`, `macos`, `web`, `desktop`, `mobile`, ...).
    Platform(PlatformVariant),
    /// Direction, motion, or pointer precision environment query (`rtl`, `motion-reduce`, ...).
    Environment(EnvironmentVariant),
    /// Entry-transition `@starting-style` variant (`starting:opacity-0`, `starting:scale-95`).
    Starting,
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
    /// `disabled`
    Disabled,
    /// `drag-over`
    DragOver,
}

/// Semantic UI / ARIA / data-state variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticStateVariant {
    /// `open` or `data-[state=open]`
    Open,
    /// `checked` or `aria-checked`
    Checked,
    /// `indeterminate`
    Indeterminate,
    /// `selected` or `aria-selected`
    Selected,
    /// `invalid` or `aria-invalid`
    Invalid,
    /// `read-only`
    ReadOnly,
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
    /// `group-open` or `group-data-[state=open]`
    Open,
    /// `group-disabled`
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

/// Container query variant (`@md`, `@md/sidebar`, `@[420px]/card`, `@anchored-flip-block`).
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

/// Environment, direction, motion, and pointer capability variant.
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
}

/// Classifies a non-parameterized, non-named variant prefix with zero heap allocations.
pub fn classify_static_variant(raw: &str) -> Option<Variant> {
    let v = match raw {
        // Interactive
        "hover" => Variant::Interactive(InteractiveVariant::Hover),
        "focus" => Variant::Interactive(InteractiveVariant::Focus),
        "focus-visible" => Variant::Interactive(InteractiveVariant::FocusVisible),
        "focus-within" => Variant::Interactive(InteractiveVariant::FocusWithin),
        "active" => Variant::Interactive(InteractiveVariant::Active),
        "disabled" => Variant::Interactive(InteractiveVariant::Disabled),
        "drag-over" => Variant::Interactive(InteractiveVariant::DragOver),
        // Semantic UI states
        "open"
        | "data-[state=open]"
        | "data-[state=\"open\"]"
        | "data-[state='open']"
        | "aria-expanded" => Variant::SemanticState(SemanticStateVariant::Open),
        "checked"
        | "aria-checked"
        | "data-[state=checked]"
        | "data-[state=\"checked\"]"
        | "data-[state='checked']" => Variant::SemanticState(SemanticStateVariant::Checked),
        "indeterminate" | "data-[state=indeterminate]" => {
            Variant::SemanticState(SemanticStateVariant::Indeterminate)
        }
        "selected" | "aria-selected" | "data-[state=selected]" => {
            Variant::SemanticState(SemanticStateVariant::Selected)
        }
        "invalid" | "aria-invalid" => Variant::SemanticState(SemanticStateVariant::Invalid),
        "read-only" | "aria-readonly" => Variant::SemanticState(SemanticStateVariant::ReadOnly),
        // Ancestor group states (unnamed)
        "group-hover" => Variant::Group(GroupVariant::unnamed(GroupState::Hover)),
        "group-focus" => Variant::Group(GroupVariant::unnamed(GroupState::Focus)),
        "group-focus-visible" => Variant::Group(GroupVariant::unnamed(GroupState::FocusVisible)),
        "group-focus-within" => Variant::Group(GroupVariant::unnamed(GroupState::FocusWithin)),
        "group-active" => Variant::Group(GroupVariant::unnamed(GroupState::Active)),
        "group-open"
        | "group-data-[state=open]"
        | "group-data-[state=\"open\"]"
        | "group-data-[state='open']"
        | "group-aria-expanded" => Variant::Group(GroupVariant::unnamed(GroupState::Open)),
        "group-disabled" => Variant::Group(GroupVariant::unnamed(GroupState::Disabled)),
        // Color scheme & contrast
        "dark" => Variant::ColorScheme(ColorSchemeVariant::Dark),
        "light" => Variant::ColorScheme(ColorSchemeVariant::Light),
        "hc" | "high-contrast" => Variant::ColorScheme(ColorSchemeVariant::HighContrast),
        // Breakpoints
        "sm" => Variant::Breakpoint(BreakpointVariant::Sm),
        "md" => Variant::Breakpoint(BreakpointVariant::Md),
        "lg" => Variant::Breakpoint(BreakpointVariant::Lg),
        "xl" => Variant::Breakpoint(BreakpointVariant::Xl),
        "2xl" => Variant::Breakpoint(BreakpointVariant::TwoXl),
        "max-sm" => Variant::Breakpoint(BreakpointVariant::MaxSm),
        "max-md" => Variant::Breakpoint(BreakpointVariant::MaxMd),
        "max-lg" => Variant::Breakpoint(BreakpointVariant::MaxLg),
        "max-xl" => Variant::Breakpoint(BreakpointVariant::MaxXl),
        "max-2xl" => Variant::Breakpoint(BreakpointVariant::MaxTwoXl),
        // Anchored container fallbacks
        "@anchored-flip-block" => {
            Variant::Container(ContainerVariant::Anchored(AnchoredFallback::FlipBlock))
        }
        "@anchored-flip-inline" => {
            Variant::Container(ContainerVariant::Anchored(AnchoredFallback::FlipInline))
        }
        "@anchored-flip-both" => {
            Variant::Container(ContainerVariant::Anchored(AnchoredFallback::FlipBoth))
        }
        "@anchored-any" => Variant::Container(ContainerVariant::Anchored(AnchoredFallback::Any)),
        "@anchored-none" => Variant::Container(ContainerVariant::Anchored(AnchoredFallback::None)),
        // Platforms
        "ios" => Variant::Platform(PlatformVariant::Ios),
        "android" => Variant::Platform(PlatformVariant::Android),
        "macos" => Variant::Platform(PlatformVariant::Macos),
        "windows" => Variant::Platform(PlatformVariant::Windows),
        "linux" => Variant::Platform(PlatformVariant::Linux),
        "web" => Variant::Platform(PlatformVariant::Web),
        "desktop" => Variant::Platform(PlatformVariant::Desktop),
        "mobile" => Variant::Platform(PlatformVariant::Mobile),
        "tv" => Variant::Platform(PlatformVariant::Tv),
        // Environment
        "rtl" => Variant::Environment(EnvironmentVariant::Rtl),
        "ltr" => Variant::Environment(EnvironmentVariant::Ltr),
        "motion-reduce" => Variant::Environment(EnvironmentVariant::MotionReduce),
        "motion-safe" => Variant::Environment(EnvironmentVariant::MotionSafe),
        "pointer-coarse" => Variant::Environment(EnvironmentVariant::PointerCoarse),
        "pointer-fine" => Variant::Environment(EnvironmentVariant::PointerFine),
        // Entry transition (@starting-style)
        "starting" => Variant::Starting,
        _ => return None,
    };
    Some(v)
}

/// Parses one variant prefix segment (the text before `:`).
pub(crate) fn parse_variant(raw: &str, span: ByteSpan) -> Result<ParsedVariant, StyleSyntaxError> {
    if raw.is_empty() {
        return Err(StyleSyntaxError::new(span, "empty variant prefix"));
    }

    if let Some(kind) = classify_static_variant(raw) {
        return Ok(ParsedVariant { kind, span });
    }

    // Arbitrary breakpoints: `min-[Npx]` / `max-[Npx]`
    if let Some(inner) = strip_bracket_prefix(raw, "min-") {
        let px = parse_px_or_rem(inner).ok_or_else(|| {
            StyleSyntaxError::new(
                span,
                format!("invalid breakpoint width `{inner}` in `{raw}` (expected e.g. `min-[768px]`)"),
            )
        })?;
        return Ok(ParsedVariant {
            kind: Variant::Breakpoint(BreakpointVariant::MinPx(px)),
            span,
        });
    }
    if let Some(inner) = strip_bracket_prefix(raw, "max-") {
        let px = parse_px_or_rem(inner).ok_or_else(|| {
            StyleSyntaxError::new(
                span,
                format!("invalid breakpoint width `{inner}` in `{raw}` (expected e.g. `max-[768px]`)"),
            )
        })?;
        return Ok(ParsedVariant {
            kind: Variant::Breakpoint(BreakpointVariant::MaxPx(px)),
            span,
        });
    }

    // Named group variant: `group-hover/card`, `group-data-[state=open]/menu`, etc.
    if raw.starts_with("group-")
        && let Some((head, name)) = split_named_suffix(raw)
        && let Some(Variant::Group(mut g)) = classify_static_variant(head)
    {
        if !is_valid_scope_name(name) {
            return Err(StyleSyntaxError::new(
                span,
                format!("invalid group name `{name}` in `{raw}`"),
            ));
        }
        g.name = Some(name.to_owned());
        return Ok(ParsedVariant {
            kind: Variant::Group(g),
            span,
        });
    }

    // Container queries: `@md`, `@md/sidebar`, `@max-lg`, `@[420px]`, `@[420px]/card`, `@max-[420px]/card`
    if let Some(rest) = raw.strip_prefix('@')
        && let Some(cv) = parse_container_variant(rest, raw, span)?
    {
        return Ok(ParsedVariant {
            kind: Variant::Container(cv),
            span,
        });
    }

    Err(StyleSyntaxError::with_candidate(
        span,
        format!("unknown variant `{raw}`"),
        suggest_variant(raw),
    ))
}

fn parse_container_variant(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<Option<ContainerVariant>, StyleSyntaxError> {
    let (query_raw, name_opt) = match split_named_suffix(rest) {
        Some((q, n)) => (q, Some(n)),
        None => (rest, None),
    };
    if let Some(name) = name_opt
        && !is_valid_scope_name(name)
    {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid container name `{name}` in `{full}`"),
        ));
    }

    let query = match query_raw {
        "xs" => ContainerSizeQuery::Xs,
        "sm" => ContainerSizeQuery::Sm,
        "md" => ContainerSizeQuery::Md,
        "lg" => ContainerSizeQuery::Lg,
        "xl" => ContainerSizeQuery::Xl,
        "2xl" => ContainerSizeQuery::TwoXl,
        "3xl" => ContainerSizeQuery::ThreeXl,
        "max-xs" => ContainerSizeQuery::MaxXs,
        "max-sm" => ContainerSizeQuery::MaxSm,
        "max-md" => ContainerSizeQuery::MaxMd,
        "max-lg" => ContainerSizeQuery::MaxLg,
        "max-xl" => ContainerSizeQuery::MaxXl,
        "max-2xl" => ContainerSizeQuery::MaxTwoXl,
        "max-3xl" => ContainerSizeQuery::MaxThreeXl,
        _ => {
            if let Some(inner) = query_raw
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .or_else(|| strip_bracket_prefix(query_raw, "min-"))
            {
                let px = parse_px_or_rem(inner).ok_or_else(|| {
                    StyleSyntaxError::new(
                        span,
                        format!("invalid container width `{inner}` in `{full}` (expected e.g. `@[420px]`)"),
                    )
                })?;
                ContainerSizeQuery::MinPx(px)
            } else if let Some(inner) = strip_bracket_prefix(query_raw, "max-") {
                let px = parse_px_or_rem(inner).ok_or_else(|| {
                    StyleSyntaxError::new(
                        span,
                        format!("invalid container width `{inner}` in `{full}` (expected e.g. `@max-[420px]`)"),
                    )
                })?;
                ContainerSizeQuery::MaxPx(px)
            } else {
                return Ok(None);
            }
        }
    };

    Ok(Some(ContainerVariant::Size {
        query,
        name: name_opt.map(str::to_owned),
    }))
}

fn strip_bracket_prefix<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = raw.strip_prefix(prefix)?;
    rest.strip_prefix('[')?.strip_suffix(']')
}

fn split_named_suffix(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'[' | b'(' => depth += 1,
            b']' | b')' => depth = depth.saturating_sub(1),
            b'/' if depth == 0 => return Some((&s[..i], &s[i + 1..])),
            _ => {}
        }
    }
    None
}

pub(crate) fn is_valid_scope_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn parse_px_or_rem(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if let Some(num) = s.strip_suffix("px") {
        return parse_strict_non_neg_f32(num);
    }
    if let Some(num) = s.strip_suffix("rem") {
        return parse_strict_non_neg_f32(num).map(|v| v * 16.0);
    }
    None
}
