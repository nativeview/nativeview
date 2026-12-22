//! Variant prefix parsers: static lookup, named `group`/`peer`, arbitrary `data-[*]`,
//! bounded `has-[*]`, `@container`, breakpoints, and `@custom-variant` condition lowering.

use nativeview_tables::container::is_valid_container_name;
use nativeview_tables::rules::{
    is_valid_data_attr_key, is_valid_data_attr_val, is_valid_selector_ident,
};

use crate::classes::parse_util::{parse_strict_non_neg_f32, strip_bracket_prefix};
use crate::classes::suggest::suggest_variant;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

use super::{
    AnchoredFallback, BreakpointVariant, ColorSchemeVariant, ContainerSizeQuery, ContainerVariant,
    DataAttrVariant, EnvironmentVariant, GroupState, GroupVariant, HasStateKind, HasVariant,
    InteractiveVariant, ParsedVariant, PeerState, PeerVariant, PlatformVariant,
    SemanticStateVariant, Variant,
};

/// Classifies a non-parameterized, non-named variant prefix with zero heap allocations.
pub fn classify_static_variant(raw: &str) -> Option<Variant> {
    let v = match raw {
        // Interactive
        "hover" => Variant::Interactive(InteractiveVariant::Hover),
        "focus" => Variant::Interactive(InteractiveVariant::Focus),
        "focus-visible" => Variant::Interactive(InteractiveVariant::FocusVisible),
        "focus-within" => Variant::Interactive(InteractiveVariant::FocusWithin),
        "active" => Variant::Interactive(InteractiveVariant::Active),
        "disabled" | "aria-disabled" => Variant::Interactive(InteractiveVariant::Disabled),
        "drag-over" => Variant::Interactive(InteractiveVariant::DragOver),
        // Semantic UI & ARIA states
        "open" | "aria-expanded" => Variant::SemanticState(SemanticStateVariant::Open),
        "checked" | "aria-checked" => Variant::SemanticState(SemanticStateVariant::Checked),
        "indeterminate" => Variant::SemanticState(SemanticStateVariant::Indeterminate),
        "selected" | "aria-selected" => Variant::SemanticState(SemanticStateVariant::Selected),
        "invalid" | "aria-invalid" => Variant::SemanticState(SemanticStateVariant::Invalid),
        "read-only" | "aria-readonly" => Variant::SemanticState(SemanticStateVariant::ReadOnly),
        "aria-pressed" => Variant::SemanticState(SemanticStateVariant::Pressed),
        "aria-busy" => Variant::SemanticState(SemanticStateVariant::Busy),
        "required" | "aria-required" => Variant::SemanticState(SemanticStateVariant::Required),
        "aria-current" => Variant::SemanticState(SemanticStateVariant::Current),
        "aria-haspopup" => Variant::SemanticState(SemanticStateVariant::HasPopup),
        // Ancestor group states (unnamed)
        "group-hover" => Variant::Group(GroupVariant::unnamed(GroupState::Hover)),
        "group-focus" => Variant::Group(GroupVariant::unnamed(GroupState::Focus)),
        "group-focus-visible" => Variant::Group(GroupVariant::unnamed(GroupState::FocusVisible)),
        "group-focus-within" => Variant::Group(GroupVariant::unnamed(GroupState::FocusWithin)),
        "group-active" => Variant::Group(GroupVariant::unnamed(GroupState::Active)),
        "group-open" | "group-aria-expanded" => Variant::Group(GroupVariant::unnamed(GroupState::Open)),
        "group-checked" | "group-aria-checked" => {
            Variant::Group(GroupVariant::unnamed(GroupState::Checked))
        }
        "group-selected" | "group-aria-selected" => {
            Variant::Group(GroupVariant::unnamed(GroupState::Selected))
        }
        "group-invalid" | "group-aria-invalid" => {
            Variant::Group(GroupVariant::unnamed(GroupState::Invalid))
        }
        "group-disabled" | "group-aria-disabled" => {
            Variant::Group(GroupVariant::unnamed(GroupState::Disabled))
        }
        // Preceding-sibling peer states (unnamed)
        "peer-hover" => Variant::Peer(PeerVariant::unnamed(PeerState::Hover)),
        "peer-focus" => Variant::Peer(PeerVariant::unnamed(PeerState::Focus)),
        "peer-focus-visible" => Variant::Peer(PeerVariant::unnamed(PeerState::FocusVisible)),
        "peer-focus-within" => Variant::Peer(PeerVariant::unnamed(PeerState::FocusWithin)),
        "peer-active" => Variant::Peer(PeerVariant::unnamed(PeerState::Active)),
        "peer-checked" | "peer-aria-checked" => {
            Variant::Peer(PeerVariant::unnamed(PeerState::Checked))
        }
        "peer-indeterminate" => Variant::Peer(PeerVariant::unnamed(PeerState::Indeterminate)),
        "peer-selected" | "peer-aria-selected" => {
            Variant::Peer(PeerVariant::unnamed(PeerState::Selected))
        }
        "peer-invalid" | "peer-aria-invalid" => {
            Variant::Peer(PeerVariant::unnamed(PeerState::Invalid))
        }
        "peer-disabled" | "peer-aria-disabled" => {
            Variant::Peer(PeerVariant::unnamed(PeerState::Disabled))
        }
        "peer-open" | "peer-aria-expanded" => Variant::Peer(PeerVariant::unnamed(PeerState::Open)),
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
        // Environment & extended media features
        "rtl" => Variant::Environment(EnvironmentVariant::Rtl),
        "ltr" => Variant::Environment(EnvironmentVariant::Ltr),
        "motion-reduce" => Variant::Environment(EnvironmentVariant::MotionReduce),
        "motion-safe" => Variant::Environment(EnvironmentVariant::MotionSafe),
        "pointer-coarse" => Variant::Environment(EnvironmentVariant::PointerCoarse),
        "pointer-fine" => Variant::Environment(EnvironmentVariant::PointerFine),
        "print" => Variant::Environment(EnvironmentVariant::Print),
        "not-print" => Variant::Environment(EnvironmentVariant::NotPrint),
        "portrait" => Variant::Environment(EnvironmentVariant::Portrait),
        "landscape" => Variant::Environment(EnvironmentVariant::Landscape),
        "contrast-more" => Variant::Environment(EnvironmentVariant::ContrastMore),
        "contrast-less" => Variant::Environment(EnvironmentVariant::ContrastLess),
        "forced-colors" => Variant::Environment(EnvironmentVariant::ForcedColors),
        // Entry transition (@starting-style) & list marker
        "starting" => Variant::Starting,
        "marker" => Variant::Marker,
        _ => return None,
    };
    Some(v)
}

/// Parses one variant prefix segment, consulting `custom_variants` (`@custom-variant` names)
/// before rejecting an unknown variant.
pub(crate) fn parse_variant_with_custom<S: AsRef<str>>(
    raw: &str,
    span: ByteSpan,
    custom_variants: &[(S, Variant)],
) -> Result<ParsedVariant, StyleSyntaxError> {
    if raw.is_empty() {
        return Err(StyleSyntaxError::new(span, "empty variant prefix"));
    }

    if let Some(kind) = classify_static_variant(raw) {
        return Ok(ParsedVariant { kind, span });
    }

    // Arbitrary `data-[key]` / `data-[key=val]`
    if let Some(inner) = strip_bracket_prefix(raw, "data-") {
        let attr = parse_data_attr_inner(inner, raw, span)?;
        return Ok(ParsedVariant {
            kind: Variant::DataAttr(attr),
            span,
        });
    }

    // Bounded `has-[...]`
    if let Some(inner) = strip_bracket_prefix(raw, "has-") {
        let hv = parse_has_inner(inner, raw, span)?;
        return Ok(ParsedVariant {
            kind: Variant::Has(hv),
            span,
        });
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

    // Explicitly reject `group-data-[...]` / `peer-data-[...]` so they never silently alias
    // `InteractionState::OPEN` while `data-[state=open]:` matches `data_attr("state", "open")`.
    if raw.starts_with("group-data-[") {
        return Err(StyleSyntaxError::new(
            span,
            format!(
                "`{raw}` is not supported; use `group-open:` / `group-aria-expanded:` for semantic open state or `data-[...]:` on the target node"
            ),
        ));
    }
    if raw.starts_with("peer-data-[") {
        return Err(StyleSyntaxError::new(
            span,
            format!(
                "`{raw}` is not supported; use `peer-open:` / `peer-aria-expanded:` for semantic open state or `data-[...]:` on the target node"
            ),
        ));
    }

    // Named group variant: `group-hover/card`, `group-checked/row`, `group-open/menu`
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

    // Named peer variant: `peer-hover/toggle`, `peer-checked/chk`, etc.
    if raw.starts_with("peer-")
        && let Some((head, name)) = split_named_suffix(raw)
        && let Some(Variant::Peer(mut p)) = classify_static_variant(head)
    {
        if !is_valid_scope_name(name) {
            return Err(StyleSyntaxError::new(
                span,
                format!("invalid peer name `{name}` in `{raw}`"),
            ));
        }
        p.name = Some(name.to_owned());
        return Ok(ParsedVariant {
            kind: Variant::Peer(p),
            span,
        });
    }

    // Container queries: `@md`, `@4xl`, `@md/sidebar`, `@max-lg`, `@[420px]/card`, `@max-[500px]/panel`
    if let Some(rest) = raw.strip_prefix('@')
        && let Some(cv) = parse_container_variant(rest, raw, span)?
    {
        return Ok(ParsedVariant {
            kind: Variant::Container(cv),
            span,
        });
    }

    // Registered `@custom-variant` names
    if let Some((_, custom)) = custom_variants.iter().find(|(n, _)| n.as_ref() == raw) {
        return Ok(ParsedVariant {
            kind: custom.clone(),
            span,
        });
    }

    Err(StyleSyntaxError::with_candidate(
        span,
        format!("unknown variant `{raw}`"),
        suggest_variant(raw),
    ))
}

pub(super) fn parse_data_attr_inner(
    inner: &str,
    full: &str,
    span: ByteSpan,
) -> Result<DataAttrVariant, StyleSyntaxError> {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return Err(StyleSyntaxError::new(
            span,
            format!("empty `data-[...]` attribute selector in `{full}`"),
        ));
    }
    let (raw_key, raw_val) = match trimmed.split_once('=') {
        Some((k, v)) => (k.trim(), Some(strip_matching_quotes(v.trim()))),
        None => (trimmed, None),
    };
    if !is_valid_data_attr_key(raw_key) {
        return Err(StyleSyntaxError::new(
            span,
            format!(
                "invalid `data-*` attribute key `{raw_key}` in `{full}` (expected 1..=64 lowercase `[a-z0-9_-]` starting with `[a-z]`, excluding reserved `nv`/`nv-*`)"
            ),
        ));
    }
    if let Some(val) = raw_val
        && !is_valid_data_attr_val(val)
    {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid `data-*` attribute value `{val}` in `{full}`"),
        ));
    }
    Ok(DataAttrVariant {
        key: raw_key.to_owned(),
        value: raw_val.map(str::to_owned),
    })
}

fn parse_has_inner(
    inner: &str,
    full: &str,
    span: ByteSpan,
) -> Result<HasVariant, StyleSyntaxError> {
    let mut s = inner.trim();
    let direct_only = if let Some(rest) = s.strip_prefix('>') {
        s = rest.trim_start_matches([' ', '_']).trim();
        true
    } else {
        false
    };
    if s.is_empty() {
        return Err(StyleSyntaxError::new(
            span,
            format!("empty `has-[...]` selector in `{full}`"),
        ));
    }

    // Unwrap optional nested `[...]` (e.g. `has-[[data-state=open]]` or `has-[[aria-invalid=true]]`).
    let unwrapped = s
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .map(str::trim)
        .unwrap_or(s);

    // 1. Bounded `data-*` child selector (`has-[data-state=open]`, `has-[> data-active]`).
    if let Some(data_body) = unwrapped.strip_prefix("data-") {
        let attr = parse_data_attr_inner(data_body, full, span)?;
        return Ok(HasVariant {
            direct_only,
            state: None,
            attr: Some(attr),
        });
    }

    // 2. Bounded state / ARIA selector (`has-[:checked]`, `has-[aria-invalid]`, ...).
    let state = match unwrapped {
        ":hover" => Some(HasStateKind::Hover),
        ":focus" => Some(HasStateKind::Focus),
        ":focus-visible" => Some(HasStateKind::FocusVisible),
        ":focus-within" => Some(HasStateKind::FocusWithin),
        ":active" => Some(HasStateKind::Active),
        ":disabled" | "aria-disabled" | "aria-disabled=true" | "aria-disabled=\"true\""
        | "aria-disabled='true'" => Some(HasStateKind::Disabled),
        ":checked" | "aria-checked" | "aria-checked=true" | "aria-checked=\"true\""
        | "aria-checked='true'" => Some(HasStateKind::Checked),
        ":indeterminate" | "aria-checked=mixed" | "aria-checked=\"mixed\""
        | "aria-checked='mixed'" => Some(HasStateKind::Indeterminate),
        "aria-selected" | "aria-selected=true" | "aria-selected=\"true\""
        | "aria-selected='true'" => Some(HasStateKind::Selected),
        "aria-expanded" | "aria-expanded=true" | "aria-expanded=\"true\""
        | "aria-expanded='true'" => Some(HasStateKind::Open),
        ":invalid" | "aria-invalid" | "aria-invalid=true" | "aria-invalid=\"true\""
        | "aria-invalid='true'" => Some(HasStateKind::Invalid),
        ":read-only" | "aria-readonly" | "aria-readonly=true" | "aria-readonly=\"true\""
        | "aria-readonly='true'" => Some(HasStateKind::ReadOnly),
        "aria-pressed" | "aria-pressed=true" | "aria-pressed=\"true\""
        | "aria-pressed='true'" => Some(HasStateKind::Pressed),
        "aria-busy" | "aria-busy=true" | "aria-busy=\"true\"" | "aria-busy='true'" => {
            Some(HasStateKind::Busy)
        }
        ":required" | "aria-required" | "aria-required=true" | "aria-required=\"true\""
        | "aria-required='true'" => Some(HasStateKind::Required),
        "aria-current" => Some(HasStateKind::Current),
        "aria-haspopup" => Some(HasStateKind::HasPopup),
        _ => None,
    };

    if let Some(st) = state {
        return Ok(HasVariant {
            direct_only,
            state: Some(st),
            attr: None,
        });
    }

    Err(StyleSyntaxError::new(
        span,
        format!(
            "unsupported `has-[...]` selector `{inner}` in `{full}` (expected e.g. `has-[:checked]`, `has-[:focus]`, `has-[aria-invalid]`, or `has-[data-state=open]`)"
        ),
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
        && !is_valid_container_name(name)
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
        "4xl" => ContainerSizeQuery::FourXl,
        "5xl" => ContainerSizeQuery::FiveXl,
        "6xl" => ContainerSizeQuery::SixXl,
        "7xl" => ContainerSizeQuery::SevenXl,
        "max-xs" => ContainerSizeQuery::MaxXs,
        "max-sm" => ContainerSizeQuery::MaxSm,
        "max-md" => ContainerSizeQuery::MaxMd,
        "max-lg" => ContainerSizeQuery::MaxLg,
        "max-xl" => ContainerSizeQuery::MaxXl,
        "max-2xl" => ContainerSizeQuery::MaxTwoXl,
        "max-3xl" => ContainerSizeQuery::MaxThreeXl,
        "max-4xl" => ContainerSizeQuery::MaxFourXl,
        "max-5xl" => ContainerSizeQuery::MaxFiveXl,
        "max-6xl" => ContainerSizeQuery::MaxSixXl,
        "max-7xl" => ContainerSizeQuery::MaxSevenXl,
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

pub(super) fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

#[inline]
pub(crate) fn is_valid_scope_name(name: &str) -> bool {
    is_valid_selector_ident(name)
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
