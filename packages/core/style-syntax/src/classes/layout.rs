//! Layout, positioning, flex, grid, sizing, aspect-ratio, and spacing utility parsers.

use crate::classes::parse_util::{
    decode_tailwind_underscores, parse_strict_non_neg_f32, parse_strict_non_neg_i32,
    parse_strict_pos_i16, parse_strict_u16, strip_bracket_prefix, try_parse_custom_var_ref,
};
use crate::classes::suggest::suggest_utility;
use crate::classes::utility::{
    AlignItemsKind, AlignSelfKind, AspectValue, Axis2D, ContainerKind, DisplayKind, FlexDir,
    FlexShorthand, FlexWrapKind, GridLineValue, GridSpan, GridTemplate, InsetEdge, JustifyContentKind,
    NamedSizeToken, PositionKind, SizeProperty, SizeValue, SpacingEdge, SpacingValue, UtilityDecl,
    ZIndexValue,
};
use crate::classes::variant::is_valid_scope_name;
use crate::css::value::parse_css_length;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Attempts to parse `raw` as a layout, positioning, flex, grid, sizing, aspect, or spacing utility.
pub(crate) fn try_parse_layout(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    // 1. Group & @container declarations
    if raw == "group" {
        return Ok(Some(UtilityDecl::Group(None)));
    }
    if let Some(name) = raw.strip_prefix("group/") {
        if !is_valid_scope_name(name) {
            return Err(StyleSyntaxError::new(
                span,
                format!("invalid group name `{name}` in `{raw}`"),
            ));
        }
        return Ok(Some(UtilityDecl::Group(Some(name.to_owned()))));
    }
    if raw == "@container" {
        return Ok(Some(UtilityDecl::Container {
            kind: ContainerKind::InlineSize,
            name: None,
        }));
    }
    if let Some(name) = raw.strip_prefix("@container/") {
        if !is_valid_scope_name(name) {
            return Err(StyleSyntaxError::new(
                span,
                format!("invalid container name `{name}` in `{raw}`"),
            ));
        }
        return Ok(Some(UtilityDecl::Container {
            kind: ContainerKind::InlineSize,
            name: Some(name.to_owned()),
        }));
    }
    if raw == "@container-size" {
        return Ok(Some(UtilityDecl::Container {
            kind: ContainerKind::Size,
            name: None,
        }));
    }
    if let Some(name) = raw.strip_prefix("@container-size/") {
        if !is_valid_scope_name(name) {
            return Err(StyleSyntaxError::new(
                span,
                format!("invalid container name `{name}` in `{raw}`"),
            ));
        }
        return Ok(Some(UtilityDecl::Container {
            kind: ContainerKind::Size,
            name: Some(name.to_owned()),
        }));
    }

    // 2. Display, Position, Flex keywords, Alignment, Aspect keywords
    if let Some(decl) = match_static_layout_keyword(raw) {
        return Ok(Some(decl));
    }

    // 3. Grow / Shrink with factor (`grow-2`, `grow-[2]`, `shrink-2`, `shrink-[0.5]`)
    if let Some(rest) = raw.strip_prefix("grow-")
        && let Some(f) = parse_non_neg_factor(rest)
    {
        return Ok(Some(UtilityDecl::FlexGrow(f)));
    }
    if let Some(rest) = raw.strip_prefix("shrink-")
        && let Some(f) = parse_non_neg_factor(rest)
    {
        return Ok(Some(UtilityDecl::FlexShrink(f)));
    }

    // 4. Aspect arbitrary (`aspect-[4/3]`, `aspect-[1.5]`)
    if let Some(inner) = strip_bracket_prefix(raw, "aspect-") {
        let ratio = parse_aspect_ratio(inner).ok_or_else(|| {
            StyleSyntaxError::new(
                span,
                format!("invalid aspect ratio `[{inner}]` (expected e.g. `aspect-[4/3]`)"),
            )
        })?;
        return Ok(Some(UtilityDecl::AspectRatio(ratio)));
    }

    // 5. Z-index (`z-*`, `-z-*`)
    let (negative, unsigned) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    if let Some(rest) = unsigned.strip_prefix("z-") {
        return Ok(Some(UtilityDecl::ZIndex(parse_z_index(rest, negative, raw, span)?)));
    }

    // 6. Inset (`inset-*`, `inset-x-*`, `inset-y-*`, `top-*`, `right-*`, `bottom-*`, `left-*`, `start-*`, `end-*`)
    if let Some((edge, rest)) = split_inset_prefix(unsigned) {
        let val = parse_size_value(rest, false, true, span)?;
        if negative
            && matches!(
                val,
                SizeValue::Auto
                    | SizeValue::Fit
                    | SizeValue::Min
                    | SizeValue::Max
                    | SizeValue::Safe
                    | SizeValue::None
            )
        {
            return Err(StyleSyntaxError::new(
                span,
                format!("inset keyword `{rest}` cannot be negated (`{raw}`)"),
            ));
        }
        return Ok(Some(UtilityDecl::Inset {
            edge,
            value: val,
            negative,
        }));
    }

    // 7. Grid template & item placement
    if let Some(decl) = try_parse_grid(unsigned, negative, raw, span)? {
        return Ok(Some(decl));
    }

    // 8. Gap (`gap-*`, `gap-x-*`, `gap-y-*`)
    if !negative && let Some((axis, rest)) = split_gap_prefix(raw) {
        let val = parse_spacing_value(rest, false, false, raw, span)?;
        return Ok(Some(UtilityDecl::Gap { axis, value: val }));
    }

    // 9. Sizing & Flex Basis (`w-*`, `h-*`, `size-*`, `min-w-*`, `max-w-*`, `min-h-*`, `max-h-*`, `basis-*`)
    if !negative && let Some((property, rest)) = split_size_prefix(raw) {
        let allow_none = matches!(property, SizeProperty::MaxWidth | SizeProperty::MaxHeight);
        let val = parse_size_value(rest, allow_none, false, span)?;
        return Ok(Some(UtilityDecl::Size {
            property,
            value: val,
        }));
    }

    // 10. Scroll Padding (`scroll-p-*`, `scroll-px-*`, `scroll-py-*`, `scroll-pt/pr/pb/pl-*`)
    if !negative
        && let Some(scroll_rest) = raw.strip_prefix("scroll-")
        && let Some((false, edge, rest)) = split_spacing_prefix(scroll_rest)
        && !matches!(edge, SpacingEdge::Start | SpacingEdge::End)
    {
        let val = parse_spacing_value(rest, false, false, raw, span)?;
        return Ok(Some(UtilityDecl::ScrollPadding { edge, value: val }));
    }

    // 11. Padding & Margin (`p-*`, `px-*`, ..., `m-*`, `-mt-*`, `p-safe`, `pb-kb`)
    if let Some((is_margin, edge, rest)) = split_spacing_prefix(unsigned) {
        if !is_margin && negative {
            return Err(StyleSyntaxError::new(
                span,
                format!("padding cannot be negative (`{raw}`)"),
            ));
        }
        let val = parse_spacing_value(rest, is_margin, negative, raw, span)?;
        return Ok(Some(if is_margin {
            UtilityDecl::Margin { edge, value: val }
        } else {
            UtilityDecl::Padding { edge, value: val }
        }));
    }

    Ok(None)
}

fn match_static_layout_keyword(raw: &str) -> Option<UtilityDecl> {
    let d = match raw {
        // Display
        "flex" => UtilityDecl::Display(DisplayKind::Flex),
        "inline-flex" => UtilityDecl::Display(DisplayKind::InlineFlex),
        "grid" => UtilityDecl::Display(DisplayKind::Grid),
        "block" => UtilityDecl::Display(DisplayKind::Block),
        "contents" => UtilityDecl::Display(DisplayKind::Contents),
        "hidden" => UtilityDecl::Display(DisplayKind::Hidden),
        // Position
        "relative" => UtilityDecl::Position(PositionKind::Relative),
        "absolute" => UtilityDecl::Position(PositionKind::Absolute),
        "fixed" => UtilityDecl::Position(PositionKind::Fixed),
        "sticky" => UtilityDecl::Position(PositionKind::Sticky),
        "static" => UtilityDecl::Position(PositionKind::Static),
        // Flex direction
        "flex-row" => UtilityDecl::FlexDirection(FlexDir::Row),
        "flex-col" => UtilityDecl::FlexDirection(FlexDir::Col),
        "flex-row-reverse" => UtilityDecl::FlexDirection(FlexDir::RowReverse),
        "flex-col-reverse" => UtilityDecl::FlexDirection(FlexDir::ColReverse),
        // Flex wrap
        "flex-wrap" => UtilityDecl::FlexWrap(FlexWrapKind::Wrap),
        "flex-nowrap" => UtilityDecl::FlexWrap(FlexWrapKind::NoWrap),
        "flex-wrap-reverse" => UtilityDecl::FlexWrap(FlexWrapKind::WrapReverse),
        // Flex shorthand
        "flex-1" => UtilityDecl::FlexShorthand(FlexShorthand::One),
        "flex-auto" => UtilityDecl::FlexShorthand(FlexShorthand::Auto),
        "flex-initial" => UtilityDecl::FlexShorthand(FlexShorthand::Initial),
        "flex-none" => UtilityDecl::FlexShorthand(FlexShorthand::None),
        // Grow / Shrink defaults
        "grow" => UtilityDecl::FlexGrow(1.0),
        "grow-0" => UtilityDecl::FlexGrow(0.0),
        "shrink" => UtilityDecl::FlexShrink(1.0),
        "shrink-0" => UtilityDecl::FlexShrink(0.0),
        // Align items
        "items-start" => UtilityDecl::AlignItems(AlignItemsKind::Start),
        "items-end" => UtilityDecl::AlignItems(AlignItemsKind::End),
        "items-center" => UtilityDecl::AlignItems(AlignItemsKind::Center),
        "items-baseline" => UtilityDecl::AlignItems(AlignItemsKind::Baseline),
        "items-stretch" => UtilityDecl::AlignItems(AlignItemsKind::Stretch),
        // Align self
        "self-auto" => UtilityDecl::AlignSelf(AlignSelfKind::Auto),
        "self-start" => UtilityDecl::AlignSelf(AlignSelfKind::Start),
        "self-end" => UtilityDecl::AlignSelf(AlignSelfKind::End),
        "self-center" => UtilityDecl::AlignSelf(AlignSelfKind::Center),
        "self-baseline" => UtilityDecl::AlignSelf(AlignSelfKind::Baseline),
        "self-stretch" => UtilityDecl::AlignSelf(AlignSelfKind::Stretch),
        // Justify content
        "justify-start" => UtilityDecl::JustifyContent(JustifyContentKind::Start),
        "justify-end" => UtilityDecl::JustifyContent(JustifyContentKind::End),
        "justify-center" => UtilityDecl::JustifyContent(JustifyContentKind::Center),
        "justify-between" => UtilityDecl::JustifyContent(JustifyContentKind::Between),
        "justify-around" => UtilityDecl::JustifyContent(JustifyContentKind::Around),
        "justify-evenly" => UtilityDecl::JustifyContent(JustifyContentKind::Evenly),
        "justify-stretch" => UtilityDecl::JustifyContent(JustifyContentKind::Stretch),
        "justify-normal" => UtilityDecl::JustifyContent(JustifyContentKind::Normal),
        // Aspect
        "aspect-square" => UtilityDecl::AspectRatio(AspectValue::Square),
        "aspect-video" => UtilityDecl::AspectRatio(AspectValue::Video),
        "aspect-auto" => UtilityDecl::AspectRatio(AspectValue::Auto),
        _ => return None,
    };
    Some(d)
}

fn try_parse_grid(
    unsigned: &str,
    negative: bool,
    full: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if !negative && let Some(rest) = unsigned.strip_prefix("grid-cols-") {
        return Ok(Some(UtilityDecl::GridCols(parse_grid_template(rest, full, span)?)));
    }
    if !negative && let Some(rest) = unsigned.strip_prefix("grid-rows-") {
        return Ok(Some(UtilityDecl::GridRows(parse_grid_template(rest, full, span)?)));
    }
    if !negative && let Some(rest) = unsigned.strip_prefix("col-span-") {
        return Ok(Some(UtilityDecl::ColSpan(parse_grid_span(rest, full, span)?)));
    }
    if !negative && let Some(rest) = unsigned.strip_prefix("row-span-") {
        return Ok(Some(UtilityDecl::RowSpan(parse_grid_span(rest, full, span)?)));
    }
    if let Some(rest) = unsigned.strip_prefix("col-start-") {
        return Ok(Some(UtilityDecl::ColStart(parse_grid_line(rest, negative, full, span)?)));
    }
    if let Some(rest) = unsigned.strip_prefix("col-end-") {
        return Ok(Some(UtilityDecl::ColEnd(parse_grid_line(rest, negative, full, span)?)));
    }
    if let Some(rest) = unsigned.strip_prefix("row-start-") {
        return Ok(Some(UtilityDecl::RowStart(parse_grid_line(rest, negative, full, span)?)));
    }
    if let Some(rest) = unsigned.strip_prefix("row-end-") {
        return Ok(Some(UtilityDecl::RowEnd(parse_grid_line(rest, negative, full, span)?)));
    }
    Ok(None)
}

fn parse_grid_template(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<GridTemplate, StyleSyntaxError> {
    if rest == "none" {
        return Ok(GridTemplate::None);
    }
    if rest == "subgrid" {
        return Ok(GridTemplate::Subgrid);
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let trimmed = inner.trim();
        if trimmed.is_empty() {
            return Err(StyleSyntaxError::new(span, format!("empty grid template in `{full}`")));
        }
        return Ok(GridTemplate::Arbitrary(decode_tailwind_underscores(trimmed)));
    }
    if let Some(n) = parse_strict_u16(rest)
        && n >= 1
    {
        return Ok(GridTemplate::Count(n));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid grid template `{rest}` in `{full}` (expected positive integer, `none`, `subgrid`, or `[...]`)"),
    ))
}

fn parse_grid_span(rest: &str, full: &str, span: ByteSpan) -> Result<GridSpan, StyleSyntaxError> {
    if rest == "full" {
        return Ok(GridSpan::Full);
    }
    if rest == "auto" {
        return Ok(GridSpan::Auto);
    }
    let parsed = if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        parse_strict_u16(inner.trim())
    } else {
        parse_strict_u16(rest)
    };
    if let Some(n) = parsed
        && n >= 1
    {
        return Ok(GridSpan::Count(n));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid grid span `{rest}` in `{full}` (expected positive integer, `full`, or `auto`)"),
    ))
}

fn parse_grid_line(
    rest: &str,
    negative: bool,
    full: &str,
    span: ByteSpan,
) -> Result<GridLineValue, StyleSyntaxError> {
    if rest == "auto" && !negative {
        return Ok(GridLineValue::Auto);
    }
    let parsed = if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        inner.trim().parse::<i16>().ok()
    } else {
        parse_strict_pos_i16(rest)
    };
    if let Some(n) = parsed
        && n != 0
    {
        let signed = if negative {
            n.checked_neg().ok_or_else(|| {
                StyleSyntaxError::new(span, format!("grid line integer overflow in `{full}`"))
            })?
        } else {
            n
        };
        return Ok(GridLineValue::Line(signed));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid grid line `{rest}` in `{full}` (expected non-zero integer or `auto`)"),
    ))
}

fn parse_z_index(
    rest: &str,
    negative: bool,
    full: &str,
    span: ByteSpan,
) -> Result<ZIndexValue, StyleSyntaxError> {
    if rest == "auto" && !negative {
        return Ok(ZIndexValue::Auto);
    }
    let parsed = if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        inner.trim().parse::<i32>().ok()
    } else {
        parse_strict_non_neg_i32(rest)
    };
    if let Some(n) = parsed {
        let signed = if negative {
            n.checked_neg().ok_or_else(|| {
                StyleSyntaxError::new(span, format!("z-index integer overflow in `{full}`"))
            })?
        } else {
            n
        };
        return Ok(ZIndexValue::Int(signed));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid z-index `{rest}` in `{full}` (expected integer or `auto`)"),
    ))
}

fn split_inset_prefix(s: &str) -> Option<(InsetEdge, &str)> {
    if let Some(r) = s.strip_prefix("inset-x-") {
        Some((InsetEdge::X, r))
    } else if let Some(r) = s.strip_prefix("inset-y-") {
        Some((InsetEdge::Y, r))
    } else if let Some(r) = s.strip_prefix("inset-") {
        Some((InsetEdge::All, r))
    } else if let Some(r) = s.strip_prefix("top-") {
        Some((InsetEdge::Top, r))
    } else if let Some(r) = s.strip_prefix("right-") {
        Some((InsetEdge::Right, r))
    } else if let Some(r) = s.strip_prefix("bottom-") {
        Some((InsetEdge::Bottom, r))
    } else if let Some(r) = s.strip_prefix("left-") {
        Some((InsetEdge::Left, r))
    } else if let Some(r) = s.strip_prefix("start-") {
        Some((InsetEdge::Start, r))
    } else if let Some(r) = s.strip_prefix("end-") {
        Some((InsetEdge::End, r))
    } else {
        None
    }
}

fn split_gap_prefix(s: &str) -> Option<(Axis2D, &str)> {
    if let Some(r) = s.strip_prefix("gap-x-") {
        Some((Axis2D::X, r))
    } else if let Some(r) = s.strip_prefix("gap-y-") {
        Some((Axis2D::Y, r))
    } else if let Some(r) = s.strip_prefix("gap-") {
        Some((Axis2D::Both, r))
    } else {
        None
    }
}

fn split_size_prefix(s: &str) -> Option<(SizeProperty, &str)> {
    if let Some(r) = s.strip_prefix("min-w-") {
        Some((SizeProperty::MinWidth, r))
    } else if let Some(r) = s.strip_prefix("max-w-") {
        Some((SizeProperty::MaxWidth, r))
    } else if let Some(r) = s.strip_prefix("min-h-") {
        Some((SizeProperty::MinHeight, r))
    } else if let Some(r) = s.strip_prefix("max-h-") {
        Some((SizeProperty::MaxHeight, r))
    } else if let Some(r) = s.strip_prefix("size-") {
        Some((SizeProperty::Size, r))
    } else if let Some(r) = s.strip_prefix("basis-") {
        Some((SizeProperty::FlexBasis, r))
    } else if let Some(r) = s.strip_prefix("w-") {
        Some((SizeProperty::Width, r))
    } else if let Some(r) = s.strip_prefix("h-") {
        Some((SizeProperty::Height, r))
    } else {
        None
    }
}

fn split_spacing_prefix(s: &str) -> Option<(bool, SpacingEdge, &str)> {
    // Check two-character prefixes before one-character `p-` / `m-`.
    let table: &[(&str, bool, SpacingEdge)] = &[
        ("px-", false, SpacingEdge::X),
        ("py-", false, SpacingEdge::Y),
        ("pt-", false, SpacingEdge::Top),
        ("pr-", false, SpacingEdge::Right),
        ("pb-", false, SpacingEdge::Bottom),
        ("pl-", false, SpacingEdge::Left),
        ("ps-", false, SpacingEdge::Start),
        ("pe-", false, SpacingEdge::End),
        ("p-", false, SpacingEdge::All),
        ("mx-", true, SpacingEdge::X),
        ("my-", true, SpacingEdge::Y),
        ("mt-", true, SpacingEdge::Top),
        ("mr-", true, SpacingEdge::Right),
        ("mb-", true, SpacingEdge::Bottom),
        ("ml-", true, SpacingEdge::Left),
        ("ms-", true, SpacingEdge::Start),
        ("me-", true, SpacingEdge::End),
        ("m-", true, SpacingEdge::All),
    ];
    for &(prefix, is_margin, edge) in table {
        if let Some(rest) = s.strip_prefix(prefix) {
            return Some((is_margin, edge, rest));
        }
    }
    None
}

/// Parses a dimension value shared by sizing, inset, flex-basis, and translate utilities.
pub(crate) fn parse_size_value(
    raw: &str,
    allow_none: bool,
    allow_negative_len: bool,
    span: ByteSpan,
) -> Result<SizeValue, StyleSyntaxError> {
    match raw {
        "px" => return Ok(SizeValue::OnePx),
        "full" => return Ok(SizeValue::Full),
        "auto" => return Ok(SizeValue::Auto),
        "screen" => return Ok(SizeValue::Screen),
        "fit" => return Ok(SizeValue::Fit),
        "min" => return Ok(SizeValue::Min),
        "max" => return Ok(SizeValue::Max),
        "safe" => return Ok(SizeValue::Safe),
        "none" if allow_none => return Ok(SizeValue::None),
        "3xs" => return Ok(SizeValue::Named(NamedSizeToken::ThreeXs)),
        "2xs" => return Ok(SizeValue::Named(NamedSizeToken::TwoXs)),
        "xs" => return Ok(SizeValue::Named(NamedSizeToken::Xs)),
        "sm" => return Ok(SizeValue::Named(NamedSizeToken::Sm)),
        "md" => return Ok(SizeValue::Named(NamedSizeToken::Md)),
        "lg" => return Ok(SizeValue::Named(NamedSizeToken::Lg)),
        "xl" => return Ok(SizeValue::Named(NamedSizeToken::Xl)),
        "2xl" => return Ok(SizeValue::Named(NamedSizeToken::TwoXl)),
        "3xl" => return Ok(SizeValue::Named(NamedSizeToken::ThreeXl)),
        "4xl" => return Ok(SizeValue::Named(NamedSizeToken::FourXl)),
        "5xl" => return Ok(SizeValue::Named(NamedSizeToken::FiveXl)),
        "6xl" => return Ok(SizeValue::Named(NamedSizeToken::SixXl)),
        "7xl" => return Ok(SizeValue::Named(NamedSizeToken::SevenXl)),
        "prose" => return Ok(SizeValue::Named(NamedSizeToken::Prose)),
        _ => {}
    }

    if let Some((num_s, den_s)) = raw.split_once('/')
        && let (Some(num), Some(den)) = (parse_strict_u16(num_s), parse_strict_u16(den_s))
        && num >= 1
        && den >= 1
    {
        return Ok(SizeValue::Fraction(num, den));
    }

    if let Some(n) = parse_strict_non_neg_f32(raw) {
        return Ok(SizeValue::Scale(n));
    }

    match try_parse_custom_var_ref(raw) {
        Ok(Some(name)) => return Ok(SizeValue::CustomVar(name)),
        Err(msg) => return Err(StyleSyntaxError::new(span, msg)),
        Ok(None) => {}
    }

    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        if let Some(len) = parse_css_length(t) {
            if !allow_negative_len && len.value < 0.0 {
                return Err(StyleSyntaxError::new(
                    span,
                    format!("dimension `[{inner}]` cannot be negative"),
                ));
            }
            return Ok(SizeValue::Length(len));
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary dimension `[{inner}]` (expected e.g. `[280px]`, `[50%]`, `[10rem]`)"),
        ));
    }

    Err(StyleSyntaxError::new(
        span,
        format!("invalid dimension value `{raw}`"),
    ))
}

fn parse_spacing_value(
    raw: &str,
    allow_auto: bool,
    negative: bool,
    full: &str,
    span: ByteSpan,
) -> Result<SpacingValue, StyleSyntaxError> {
    if raw == "auto" {
        if allow_auto && !negative {
            return Ok(SpacingValue::Auto);
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("`auto` is not valid in `{full}`"),
        ));
    }
    if raw == "safe" && !negative {
        return Ok(SpacingValue::SafeArea);
    }
    if raw == "kb" && !negative {
        return Ok(SpacingValue::Keyboard);
    }
    if raw == "px" {
        return Ok(SpacingValue::OnePx { negative });
    }
    if let Some(n) = parse_strict_non_neg_f32(raw) {
        return Ok(SpacingValue::Scale(if negative { -n } else { n }));
    }
    match try_parse_custom_var_ref(raw) {
        Ok(Some(name)) => return Ok(SpacingValue::CustomVar { name, negative }),
        Err(msg) => return Err(StyleSyntaxError::new(span, msg)),
        Ok(None) => {}
    }
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        if let Some(mut len) = parse_css_length(t) {
            if !allow_auto && len.value < 0.0 {
                return Err(StyleSyntaxError::new(
                    span,
                    format!("spacing cannot be negative (`{full}`)"),
                ));
            }
            if negative {
                len.value = -len.value;
            }
            return Ok(SpacingValue::Length(len));
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary spacing `[{inner}]` in `{full}`"),
        ));
    }
    Err(StyleSyntaxError::with_candidate(
        span,
        format!("invalid spacing value `{raw}` in `{full}`"),
        suggest_utility(full),
    ))
}

fn parse_aspect_ratio(inner: &str) -> Option<AspectValue> {
    let t = inner.trim();
    if let Some((w_s, h_s)) = t.split_once('/') {
        let w: f32 = w_s.trim().parse().ok()?;
        let h: f32 = h_s.trim().parse().ok()?;
        return (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0)
            .then_some(AspectValue::Ratio(w, h));
    }
    let ratio: f32 = t.parse().ok()?;
    (ratio.is_finite() && ratio > 0.0).then_some(AspectValue::Ratio(ratio, 1.0))
}

fn parse_non_neg_factor(s: &str) -> Option<f32> {
    let raw = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')).unwrap_or(s);
    parse_strict_non_neg_f32(raw.trim())
}
