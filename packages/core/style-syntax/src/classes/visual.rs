//! Colors, borders, radius, outline, ring, and typography utility parsers.

use crate::classes::color::{looks_like_arbitrary_color, try_parse_color_spec};
use crate::classes::utility::{
    CornerCurveKind, FontFamilyKind, FontSizeValue, LineHeightValue, RadiusValue, StrokeWidth,
    TextAlignKind, TextDecorationKind, TrackingValue, UserSelectKind, UtilityDecl, WhiteSpaceKind,
    WordBreakKind,
};
use crate::css::value::parse_css_length;
use crate::css::{CssLength, LengthUnit};
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Attempts to parse `raw` as a color, border, radius, outline, ring, or typography utility.
pub(crate) fn try_parse_visual(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(decl) = match_static_visual_keyword(raw) {
        return Ok(Some(decl));
    }

    // Background color (`bg-*`)
    if let Some(rest) = raw.strip_prefix("bg-") {
        if let Some(spec) = try_parse_color_spec(rest, span)? {
            return Ok(Some(UtilityDecl::BgColor(spec)));
        }
        return Ok(None);
    }

    // Text (`text-*`: alignment, size, or color)
    if let Some(rest) = raw.strip_prefix("text-") {
        return try_parse_text(rest, span);
    }

    // Border (`border-*`: width or color)
    if let Some(rest) = raw.strip_prefix("border-") {
        return try_parse_border(rest, span);
    }

    // Border radius (`rounded-*`)
    if let Some(rest) = raw.strip_prefix("rounded-") {
        return try_parse_rounded(rest, span);
    }

    // Outline (`outline-*`, `outline-offset-*`, `-outline-offset-*`)
    if let Some(rest) = raw.strip_prefix("-outline-offset-") {
        let mut len = parse_offset_length(rest, raw, span)?;
        len.value = -len.value;
        return Ok(Some(UtilityDecl::OutlineOffset(len)));
    }
    if let Some(rest) = raw.strip_prefix("outline-offset-") {
        return Ok(Some(UtilityDecl::OutlineOffset(parse_offset_length(rest, raw, span)?)));
    }
    if let Some(rest) = raw.strip_prefix("outline-") {
        return try_parse_outline(rest, span);
    }

    // Ring (`ring-*`, `ring-offset-*`)
    if let Some(rest) = raw.strip_prefix("ring-offset-") {
        if let Some(len) = try_parse_offset_length(rest) {
            return Ok(Some(UtilityDecl::RingOffsetWidth(len)));
        }
        if let Some(spec) = try_parse_color_spec(rest, span)? {
            return Ok(Some(UtilityDecl::RingOffsetColor(spec)));
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid ring-offset value `{rest}` in `{raw}`"),
        ));
    }
    if let Some(rest) = raw.strip_prefix("ring-") {
        return try_parse_ring(rest, span);
    }

    // Font weight arbitrary (`font-[450]`)
    if let Some(rest) = raw.strip_prefix("font-")
        && let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
    {
        let w: u16 = inner.trim().parse().map_err(|_| {
            StyleSyntaxError::new(
                span,
                format!("invalid font weight `[{inner}]` (expected integer `1..=1000`)"),
            )
        })?;
        if !(1..=1000).contains(&w) {
            return Err(StyleSyntaxError::new(
                span,
                format!("font weight `{w}` out of range `1..=1000`"),
            ));
        }
        return Ok(Some(UtilityDecl::FontWeight(w)));
    }

    // Line height (`leading-*`) & letter spacing (`tracking-*`)
    if let Some(rest) = raw.strip_prefix("leading-") {
        return Ok(Some(UtilityDecl::LineHeight(parse_leading(rest, raw, span)?)));
    }
    if let Some(rest) = raw.strip_prefix("tracking-") {
        return Ok(Some(UtilityDecl::LetterSpacing(parse_tracking(rest, raw, span)?)));
    }

    Ok(None)
}

fn match_static_visual_keyword(raw: &str) -> Option<UtilityDecl> {
    let d = match raw {
        // Border & radius defaults
        "border" => UtilityDecl::BorderWidth(StrokeWidth::Px(1.0)),
        "rounded" => UtilityDecl::BorderRadius(RadiusValue::Md),
        "corner-squircle" => UtilityDecl::CornerCurve(CornerCurveKind::Squircle),
        "corner-round" => UtilityDecl::CornerCurve(CornerCurveKind::Round),
        // Outline & ring defaults
        "outline" => UtilityDecl::OutlineWidth(StrokeWidth::Px(1.0)),
        "outline-none" => UtilityDecl::OutlineWidth(StrokeWidth::None),
        "ring" => UtilityDecl::RingWidth(StrokeWidth::Px(1.0)),
        // Font weights
        "font-thin" => UtilityDecl::FontWeight(100),
        "font-extralight" => UtilityDecl::FontWeight(200),
        "font-light" => UtilityDecl::FontWeight(300),
        "font-normal" => UtilityDecl::FontWeight(400),
        "font-medium" => UtilityDecl::FontWeight(500),
        "font-semibold" => UtilityDecl::FontWeight(600),
        "font-bold" => UtilityDecl::FontWeight(700),
        "font-extrabold" => UtilityDecl::FontWeight(800),
        "font-black" => UtilityDecl::FontWeight(900),
        // Font family
        "font-sans" => UtilityDecl::FontFamily(FontFamilyKind::Sans),
        "font-serif" => UtilityDecl::FontFamily(FontFamilyKind::Serif),
        "font-mono" => UtilityDecl::FontFamily(FontFamilyKind::Mono),
        // Font style
        "italic" => UtilityDecl::Italic(true),
        "not-italic" => UtilityDecl::Italic(false),
        // Text decoration
        "underline" => UtilityDecl::TextDecoration(TextDecorationKind::Underline),
        "line-through" => UtilityDecl::TextDecoration(TextDecorationKind::LineThrough),
        "no-underline" => UtilityDecl::TextDecoration(TextDecorationKind::None),
        "overline" => UtilityDecl::TextDecoration(TextDecorationKind::Overline),
        // Whitespace
        "whitespace-normal" => UtilityDecl::WhiteSpace(WhiteSpaceKind::Normal),
        "whitespace-nowrap" => UtilityDecl::WhiteSpace(WhiteSpaceKind::NoWrap),
        "whitespace-pre" => UtilityDecl::WhiteSpace(WhiteSpaceKind::Pre),
        "whitespace-pre-line" => UtilityDecl::WhiteSpace(WhiteSpaceKind::PreLine),
        "whitespace-pre-wrap" => UtilityDecl::WhiteSpace(WhiteSpaceKind::PreWrap),
        "whitespace-break-spaces" => UtilityDecl::WhiteSpace(WhiteSpaceKind::BreakSpaces),
        // Word break
        "break-normal" => UtilityDecl::WordBreak(WordBreakKind::Normal),
        "break-words" => UtilityDecl::WordBreak(WordBreakKind::Words),
        "break-all" => UtilityDecl::WordBreak(WordBreakKind::All),
        "break-keep" => UtilityDecl::WordBreak(WordBreakKind::Keep),
        // Truncate
        "truncate" => UtilityDecl::Truncate,
        // User select
        "select-none" => UtilityDecl::UserSelect(UserSelectKind::None),
        "select-text" => UtilityDecl::UserSelect(UserSelectKind::Text),
        "select-all" => UtilityDecl::UserSelect(UserSelectKind::All),
        "select-auto" => UtilityDecl::UserSelect(UserSelectKind::Auto),
        _ => return None,
    };
    Some(d)
}

fn try_parse_text(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    let align = match rest {
        "left" => Some(TextAlignKind::Left),
        "center" => Some(TextAlignKind::Center),
        "right" => Some(TextAlignKind::Right),
        "justify" => Some(TextAlignKind::Justify),
        "start" => Some(TextAlignKind::Start),
        "end" => Some(TextAlignKind::End),
        _ => None,
    };
    if let Some(a) = align {
        return Ok(Some(UtilityDecl::TextAlign(a)));
    }

    let size = match rest {
        "xs" => Some(FontSizeValue::Xs),
        "sm" => Some(FontSizeValue::Sm),
        "base" => Some(FontSizeValue::Base),
        "lg" => Some(FontSizeValue::Lg),
        "xl" => Some(FontSizeValue::Xl),
        "2xl" => Some(FontSizeValue::TwoXl),
        "3xl" => Some(FontSizeValue::ThreeXl),
        "4xl" => Some(FontSizeValue::FourXl),
        "5xl" => Some(FontSizeValue::FiveXl),
        "6xl" => Some(FontSizeValue::SixXl),
        "7xl" => Some(FontSizeValue::SevenXl),
        "8xl" => Some(FontSizeValue::EightXl),
        "9xl" => Some(FontSizeValue::NineXl),
        _ => None,
    };
    if let Some(sz) = size {
        return Ok(Some(UtilityDecl::FontSize(sz)));
    }

    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = parse_css_length(inner.strip_prefix("length:").unwrap_or(inner))
    {
        return Ok(Some(UtilityDecl::FontSize(FontSizeValue::Length(len))));
    }

    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::TextColor(spec)));
    }
    Ok(None)
}

fn try_parse_border(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if rest == "hairline" {
        return Ok(Some(UtilityDecl::BorderWidth(StrokeWidth::Hairline)));
    }
    if let Some(px) = parse_stroke_width_keyword(rest) {
        return Ok(Some(UtilityDecl::BorderWidth(StrokeWidth::Px(px))));
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = parse_css_length(inner.strip_prefix("length:").unwrap_or(inner))
    {
        return Ok(Some(UtilityDecl::BorderWidth(StrokeWidth::Length(len))));
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::BorderColor(spec)));
    }
    Ok(None)
}

fn try_parse_rounded(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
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
                let len = parse_css_length(inner).ok_or_else(|| {
                    StyleSyntaxError::new(
                        span,
                        format!("invalid border radius `rounded-[{inner}]`"),
                    )
                })?;
                RadiusValue::Length(len)
            } else {
                return Ok(None);
            }
        }
    };
    Ok(Some(UtilityDecl::BorderRadius(val)))
}

fn try_parse_outline(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(px) = parse_stroke_width_keyword(rest) {
        return Ok(Some(UtilityDecl::OutlineWidth(StrokeWidth::Px(px))));
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = parse_css_length(inner.strip_prefix("length:").unwrap_or(inner))
    {
        return Ok(Some(UtilityDecl::OutlineWidth(StrokeWidth::Length(len))));
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::OutlineColor(spec)));
    }
    Ok(None)
}

fn try_parse_ring(rest: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(px) = parse_stroke_width_keyword(rest) {
        return Ok(Some(UtilityDecl::RingWidth(StrokeWidth::Px(px))));
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = parse_css_length(inner.strip_prefix("length:").unwrap_or(inner))
    {
        return Ok(Some(UtilityDecl::RingWidth(StrokeWidth::Length(len))));
    }
    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::RingColor(spec)));
    }
    Ok(None)
}

fn parse_stroke_width_keyword(s: &str) -> Option<f32> {
    if s.bytes().all(|b| b.is_ascii_digit()) && !s.is_empty() {
        s.parse::<f32>().ok()
    } else {
        None
    }
}

fn try_parse_offset_length(rest: &str) -> Option<CssLength> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return parse_css_length(inner);
    }
    if rest.bytes().all(|b| b.is_ascii_digit()) && !rest.is_empty() {
        let px: f32 = rest.parse().ok()?;
        return Some(CssLength::new(px, LengthUnit::Px));
    }
    None
}

fn parse_offset_length(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<CssLength, StyleSyntaxError> {
    try_parse_offset_length(rest)
        .ok_or_else(|| StyleSyntaxError::new(span, format!("invalid offset `{rest}` in `{full}`")))
}

fn parse_leading(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<LineHeightValue, StyleSyntaxError> {
    match rest {
        "none" => return Ok(LineHeightValue::None),
        "tight" => return Ok(LineHeightValue::Tight),
        "snug" => return Ok(LineHeightValue::Snug),
        "normal" => return Ok(LineHeightValue::Normal),
        "relaxed" => return Ok(LineHeightValue::Relaxed),
        "loose" => return Ok(LineHeightValue::Loose),
        _ => {}
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        if let Some(len) = parse_css_length(t) {
            return Ok(LineHeightValue::Length(len));
        }
        if let Ok(r) = t.parse::<f32>()
            && r.is_finite()
            && r >= 0.0
        {
            return Ok(LineHeightValue::Ratio(r));
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary line height `[{inner}]` in `{full}`"),
        ));
    }
    if let Ok(n) = rest.parse::<f32>()
        && n.is_finite()
        && n >= 0.0
    {
        return Ok(LineHeightValue::Scale(n));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid line height `{rest}` in `{full}`"),
    ))
}

fn parse_tracking(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<TrackingValue, StyleSyntaxError> {
    match rest {
        "tighter" => return Ok(TrackingValue::Tighter),
        "tight" => return Ok(TrackingValue::Tight),
        "normal" => return Ok(TrackingValue::Normal),
        "wide" => return Ok(TrackingValue::Wide),
        "wider" => return Ok(TrackingValue::Wider),
        "widest" => return Ok(TrackingValue::Widest),
        _ => {}
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && let Some(len) = parse_css_length(inner)
    {
        return Ok(TrackingValue::Length(len));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid letter spacing `{rest}` in `{full}`"),
    ))
}
