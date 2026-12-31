//! Border, per-side border, child divider (`divide-*`), border-radius, corner-shape, outline,
//! and focus-ring utility parsers for [`super::visual`].

use crate::classes::color::{looks_like_arbitrary_color, try_parse_color_spec};
use crate::classes::utility::{
    Axis2D, BorderSide, BorderStyleKind, Corner, CornerCurveKind, RadiusValue, RoundedSideTarget,
    StripeSide, StrokeWidth, UtilityDecl,
};
use crate::css::value::parse_css_length;
use crate::css::LengthUnit;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

use super::visual::{parse_stroke_width_keyword, try_parse_arbitrary_non_neg_length};

pub(crate) fn parse_border_style_keyword(s: &str) -> Option<BorderStyleKind> {
    match s {
        "solid" => Some(BorderStyleKind::Solid),
        "dashed" => Some(BorderStyleKind::Dashed),
        "dotted" => Some(BorderStyleKind::Dotted),
        "double" => Some(BorderStyleKind::Double),
        "none" => Some(BorderStyleKind::None),
        _ => None,
    }
}

fn try_parse_border_stroke(rest: &str, span: ByteSpan) -> Result<Option<StrokeWidth>, StyleSyntaxError> {
    if rest == "hairline" {
        return Ok(Some(StrokeWidth::Hairline));
    }
    if let Some(px) = parse_stroke_width_keyword(rest) {
        return Ok(Some(StrokeWidth::Px(px)));
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = try_parse_arbitrary_non_neg_length(inner, rest, span)?
    {
        return Ok(Some(StrokeWidth::Length(len)));
    }
    Ok(None)
}

fn strip_border_side_prefix(rest: &str) -> Option<(BorderSide, &str)> {
    const PREFIXES: [(&str, BorderSide); 8] = [
        ("t-", BorderSide::Top),
        ("r-", BorderSide::Right),
        ("b-", BorderSide::Bottom),
        ("l-", BorderSide::Left),
        ("x-", BorderSide::X),
        ("y-", BorderSide::Y),
        ("s-", BorderSide::Start),
        ("e-", BorderSide::End),
    ];
    for (p, side) in PREFIXES {
        if let Some(tail) = rest.strip_prefix(p) {
            return Some((side, tail));
        }
    }
    None
}

pub(crate) fn try_parse_border(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some((side, tail)) = strip_border_side_prefix(rest) {
        if let Some(style) = parse_border_style_keyword(tail) {
            return Ok(Some(UtilityDecl::SideBorderStyle { side, style }));
        }
        if let Some(width) = try_parse_border_stroke(tail, span)? {
            return Ok(Some(UtilityDecl::SideBorderWidth { side, width }));
        }
        if let Some(color) = try_parse_color_spec(tail, span)? {
            return Ok(Some(UtilityDecl::SideBorderColor { side, color }));
        }
        return Ok(None);
    }
    if let Some(width) = try_parse_border_stroke(rest, span)? {
        return Ok(Some(UtilityDecl::BorderWidth(width)));
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::BorderColor(spec)));
    }
    Ok(None)
}

fn strip_stripe_side_prefix(rest: &str) -> Option<(StripeSide, &str)> {
    const PREFIXES: [(&str, StripeSide); 6] = [
        ("t-", StripeSide::Top),
        ("r-", StripeSide::Right),
        ("b-", StripeSide::Bottom),
        ("l-", StripeSide::Left),
        ("s-", StripeSide::Start),
        ("e-", StripeSide::End),
    ];
    for (p, side) in PREFIXES {
        if let Some(tail) = rest.strip_prefix(p) {
            return Some((side, tail));
        }
    }
    None
}

pub(crate) fn try_parse_stripe(
    rest: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some((side, tail)) = strip_stripe_side_prefix(rest) {
        if let Some(width) = try_parse_border_stroke(tail, span)? {
            return Ok(Some(UtilityDecl::StripeWidth { side, width }));
        }
        return Ok(None);
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::StripeColor(spec)));
    }
    Ok(None)
}

pub(crate) fn try_parse_divide(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    for (prefix, axis) in [("x-", Axis2D::X), ("y-", Axis2D::Y)] {
        if let Some(tail) = rest.strip_prefix(prefix) {
            if let Some(width) = try_parse_border_stroke(tail, span)? {
                return Ok(Some(UtilityDecl::DivideWidth { axis, width }));
            }
            return Ok(None);
        }
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::DivideColor(spec)));
    }
    Ok(None)
}

fn parse_radius_value(
    rest: &str,
    full_prefix: &str,
    span: ByteSpan,
) -> Result<Option<RadiusValue>, StyleSyntaxError> {
    let val = match rest {
        "none" => RadiusValue::None,
        "xs" => RadiusValue::Xs,
        "sm" => RadiusValue::Sm,
        "md" => RadiusValue::Md,
        "lg" => RadiusValue::Lg,
        "xl" => RadiusValue::Xl,
        "2xl" => RadiusValue::TwoXl,
        "3xl" => RadiusValue::ThreeXl,
        "full" => RadiusValue::Full,
        _ => {
            if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let len = parse_css_length(inner).filter(|l| l.value >= 0.0).ok_or_else(|| {
                    StyleSyntaxError::new(
                        span,
                        format!("invalid border radius `{full_prefix}-[{inner}]`"),
                    )
                })?;
                RadiusValue::Length(len)
            } else {
                return Ok(None);
            }
        }
    };
    Ok(Some(val))
}

fn strip_corner_prefix(rest: &str) -> Option<(Corner, &'static str, &str)> {
    const PREFIXES: [(&str, Corner, &str); 4] = [
        ("tl-", Corner::TopLeft, "rounded-tl"),
        ("tr-", Corner::TopRight, "rounded-tr"),
        ("br-", Corner::BottomRight, "rounded-br"),
        ("bl-", Corner::BottomLeft, "rounded-bl"),
    ];
    for (p, corner, label) in PREFIXES {
        if let Some(tail) = rest.strip_prefix(p) {
            return Some((corner, label, tail));
        }
    }
    None
}

fn strip_rounded_side_prefix(rest: &str) -> Option<(RoundedSideTarget, &'static str, &str)> {
    const PREFIXES: [(&str, RoundedSideTarget, &str); 10] = [
        ("ss-", RoundedSideTarget::StartStart, "rounded-ss"),
        ("se-", RoundedSideTarget::StartEnd, "rounded-se"),
        ("ee-", RoundedSideTarget::EndEnd, "rounded-ee"),
        ("es-", RoundedSideTarget::EndStart, "rounded-es"),
        ("t-", RoundedSideTarget::Top, "rounded-t"),
        ("r-", RoundedSideTarget::Right, "rounded-r"),
        ("b-", RoundedSideTarget::Bottom, "rounded-b"),
        ("l-", RoundedSideTarget::Left, "rounded-l"),
        ("s-", RoundedSideTarget::Start, "rounded-s"),
        ("e-", RoundedSideTarget::End, "rounded-e"),
    ];
    for (p, target, label) in PREFIXES {
        if let Some(tail) = rest.strip_prefix(p) {
            return Some((target, label, tail));
        }
    }
    None
}

pub(crate) fn try_parse_rounded(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if rest == "concentric" {
        return Ok(Some(UtilityDecl::CornerRadiusConcentric(None)));
    }
    if let Some(tail) = rest.strip_prefix("concentric-") {
        if let Some(inner) = tail.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let len = parse_css_length(inner)
                .filter(|l| {
                    l.value >= 0.0
                        && matches!(
                            l.unit,
                            LengthUnit::Px
                                | LengthUnit::Unitless
                                | LengthUnit::Rem
                                | LengthUnit::Em
                                | LengthUnit::Ch
                        )
                })
                .ok_or_else(|| {
                    StyleSyntaxError::new(
                        span,
                        format!("invalid concentric border radius floor `rounded-concentric-[{inner}]`"),
                    )
                })?;
            return Ok(Some(UtilityDecl::CornerRadiusConcentric(Some(len))));
        }
        return Ok(None);
    }
    if let Some((corner, prefix, val_str)) = strip_corner_prefix(rest) {
        return Ok(parse_radius_value(val_str, prefix, span)?
            .map(|value| UtilityDecl::CornerBorderRadius { corner, value }));
    }
    if let Some((target, prefix, val_str)) = strip_rounded_side_prefix(rest) {
        return Ok(parse_radius_value(val_str, prefix, span)?
            .map(|value| UtilityDecl::SideBorderRadius { target, value }));
    }
    Ok(parse_radius_value(rest, "rounded", span)?.map(UtilityDecl::BorderRadius))
}

pub(crate) fn try_parse_corner_shape(rest: &str) -> Option<UtilityDecl> {
    let (corner, _, kind_str) = strip_corner_prefix(rest)?;
    let kind = match kind_str {
        "round" => CornerCurveKind::Round,
        "squircle" => CornerCurveKind::Squircle,
        "bevel" => CornerCurveKind::Bevel,
        "scoop" => CornerCurveKind::Scoop,
        "notch" => CornerCurveKind::Notch,
        "square" => CornerCurveKind::Square,
        _ => return None,
    };
    Some(UtilityDecl::CornerShape { corner, kind })
}

pub(crate) fn try_parse_outline(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(px) = parse_stroke_width_keyword(rest) {
        return Ok(Some(UtilityDecl::OutlineWidth(StrokeWidth::Px(px))));
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = try_parse_arbitrary_non_neg_length(inner, rest, span)?
    {
        return Ok(Some(UtilityDecl::OutlineWidth(StrokeWidth::Length(len))));
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::OutlineColor(spec)));
    }
    Ok(None)
}

pub(crate) fn try_parse_ring(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(px) = parse_stroke_width_keyword(rest) {
        return Ok(Some(UtilityDecl::RingWidth(StrokeWidth::Px(px))));
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = try_parse_arbitrary_non_neg_length(inner, rest, span)?
    {
        return Ok(Some(UtilityDecl::RingWidth(StrokeWidth::Length(len))));
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::RingColor(spec)));
    }
    Ok(None)
}
