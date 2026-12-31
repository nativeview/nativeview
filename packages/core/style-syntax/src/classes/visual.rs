//! Colors, borders, radius, outline, ring, and typography utility parsers.

use crate::classes::borders::{
    try_parse_border, try_parse_corner_shape, try_parse_divide, try_parse_outline, try_parse_ring,
    try_parse_rounded, try_parse_stripe,
};
use crate::classes::color::{looks_like_arbitrary_color, split_color_alpha, try_parse_color_spec};
use crate::classes::parse_util::parse_strict_non_neg_f32;
use crate::classes::utility::{
    Axis2D, BorderCornerJoinKind, BorderSide, BorderStyleKind, Corner, CornerCurveKind,
    FontFamilyKind, FontSizeValue, LineHeightValue, RadiusValue, RoundedSideTarget, StripeSide,
    StrokeWidth, TextAlignKind, TextDecorationKind, TextDecorationStyleKind, TextOverflowValue,
    TextTransformKind, TextWrapKind, TrackingValue, UserSelectKind, UtilityDecl, WhiteSpaceKind,
    WordBreakKind,
};
use nativeview_tables::font_settings::{FontFeature, FontNumeric, FontTag};
use nativeview_tables::tables::{ListStylePosition, ListStyleType, VerticalAlign};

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

    // Arbitrary list marker style (`list-[upper-roman]`).
    if let Some(inner) = raw.strip_prefix("list-[").and_then(|r| r.strip_suffix(']')) {
        return match ListStyleType::parse(inner) {
            Some(kind) => Ok(Some(UtilityDecl::ListStyleType(kind))),
            None => Err(StyleSyntaxError::new(span, format!("unknown list style `{inner}` in `{raw}` (expected a list-style-type keyword such as `upper-roman`)"))),
        };
    }

    if let Some(numeric) = FontNumeric::parse(raw) {
        return Ok(Some(UtilityDecl::FontNumeric(numeric)));
    }

    // Arbitrary OpenType features (`font-features-['ss01','cv02'_3]`).
    if let Some(inner) = raw.strip_prefix("font-features-[").and_then(|r| r.strip_suffix(']')) {
        return parse_font_features(inner)
            .map(|f| Some(UtilityDecl::FontFeatures(f)))
            .map_err(|why| StyleSyntaxError::new(span, format!("invalid font features `{inner}` in `{raw}`: {why} (expected quoted 4-letter tags such as `'ss01'` or `'cv02'_3`, comma separated)")));
    }

    // Arbitrary SVG clip-path (`clip-[path('M0_0_L80_0_L40_60_Z')]`, `clip-[path(evenodd,_'...')]`,
    // `clip-[none]`, or `[clip-path:path('...')]` / `[clip-path:none]`).
    if let Some(inner) = raw
        .strip_prefix("clip-[")
        .or_else(|| raw.strip_prefix("[clip-path:"))
        .and_then(|r| r.strip_suffix(']'))
    {
        return parse_clip_path_value(inner, raw, span).map(Some);
    }

    // Custom overflow token (`text-overflow-[…_more]`).
    if let Some(inner) = raw.strip_prefix("text-overflow-[").and_then(|r| r.strip_suffix(']')) {
        return Ok(Some(UtilityDecl::TextOverflow(TextOverflowValue::Token(parse_token(inner)))));
    }

    // Line clamp (`line-clamp-3`, `line-clamp-[12]`).
    if let Some(rest) = raw.strip_prefix("line-clamp-") {
        let digits = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')).unwrap_or(rest);
        return match digits.parse::<u16>() {
            Ok(n) if n > 0 => Ok(Some(UtilityDecl::LineClamp(n))),
            _ => Err(StyleSyntaxError::new(span, format!("invalid line clamp `{rest}` in `{raw}` (expected a line count from 1 to 65535, or `none`)"))),
        };
    }

    // Background color (`bg-*`)
    if let Some(rest) = raw.strip_prefix("bg-") {
        if let Some(spec) = try_parse_color_spec(rest, span)? {
            return Ok(Some(UtilityDecl::BgColor(spec)));
        }
        return Ok(None);
    }

    // Text (`text-*`: alignment, size[/line-height], or color[/alpha])
    if let Some(rest) = raw.strip_prefix("text-") {
        return try_parse_text(rest, raw, span);
    }

    // Border (`border-*`: style, per-side width/color/style, uniform width, or color)
    if let Some(rest) = raw.strip_prefix("border-") {
        return try_parse_border(rest, span);
    }

    // Accent edge stripe (`stripe-{t,r,b,l,s,e}-*`, `stripe-<color>`)
    if let Some(rest) = raw.strip_prefix("stripe-") {
        return try_parse_stripe(rest, span);
    }

    // Child divider (`divide-{x,y}[-*|-reverse]`, `divide-{solid,dashed,dotted,double,none}`, `divide-<color>`)
    if let Some(rest) = raw.strip_prefix("divide-") {
        return try_parse_divide(rest, span);
    }

    // Border radius (`rounded-*`, `rounded-{tl,tr,br,bl}-*`)
    if let Some(rest) = raw.strip_prefix("rounded-") {
        return try_parse_rounded(rest, span);
    }

    // Per-corner shape (`corner-{tl,tr,br,bl}-{round,squircle,bevel,scoop,notch}`)
    if let Some(rest) = raw.strip_prefix("corner-") {
        return Ok(try_parse_corner_shape(rest));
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
        if let Some(len) = try_parse_offset_length(rest, false) {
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
        // Clip path
        "clip-none" => UtilityDecl::ClipPathNone,
        // Border & radius defaults
        "border" => UtilityDecl::BorderWidth(StrokeWidth::Px(1.0)),
        "border-solid" => UtilityDecl::BorderStyle(BorderStyleKind::Solid),
        "border-dashed" => UtilityDecl::BorderStyle(BorderStyleKind::Dashed),
        "border-dotted" => UtilityDecl::BorderStyle(BorderStyleKind::Dotted),
        "border-double" => UtilityDecl::BorderStyle(BorderStyleKind::Double),
        "border-none" => UtilityDecl::BorderStyle(BorderStyleKind::None),
        "border-follow-curve" => UtilityDecl::BorderCornerJoin(BorderCornerJoinKind::FollowCurve),
        "border-flat-clip" => UtilityDecl::BorderCornerJoin(BorderCornerJoinKind::FlatClip),
        "stripe-t" => UtilityDecl::StripeWidth { side: StripeSide::Top, width: StrokeWidth::Px(4.0) },
        "stripe-r" => UtilityDecl::StripeWidth { side: StripeSide::Right, width: StrokeWidth::Px(4.0) },
        "stripe-b" => UtilityDecl::StripeWidth { side: StripeSide::Bottom, width: StrokeWidth::Px(4.0) },
        "stripe-l" => UtilityDecl::StripeWidth { side: StripeSide::Left, width: StrokeWidth::Px(4.0) },
        "stripe-s" => UtilityDecl::StripeWidth { side: StripeSide::Start, width: StrokeWidth::Px(4.0) },
        "stripe-e" => UtilityDecl::StripeWidth { side: StripeSide::End, width: StrokeWidth::Px(4.0) },
        "stripe-none" => UtilityDecl::StripeNone,
        "border-t" => UtilityDecl::SideBorderWidth { side: BorderSide::Top, width: StrokeWidth::Px(1.0) },
        "border-r" => UtilityDecl::SideBorderWidth { side: BorderSide::Right, width: StrokeWidth::Px(1.0) },
        "border-b" => UtilityDecl::SideBorderWidth { side: BorderSide::Bottom, width: StrokeWidth::Px(1.0) },
        "border-l" => UtilityDecl::SideBorderWidth { side: BorderSide::Left, width: StrokeWidth::Px(1.0) },
        "border-x" => UtilityDecl::SideBorderWidth { side: BorderSide::X, width: StrokeWidth::Px(1.0) },
        "border-y" => UtilityDecl::SideBorderWidth { side: BorderSide::Y, width: StrokeWidth::Px(1.0) },
        "border-s" => UtilityDecl::SideBorderWidth { side: BorderSide::Start, width: StrokeWidth::Px(1.0) },
        "border-e" => UtilityDecl::SideBorderWidth { side: BorderSide::End, width: StrokeWidth::Px(1.0) },
        "divide-x" => UtilityDecl::DivideWidth { axis: Axis2D::X, width: StrokeWidth::Px(1.0) },
        "divide-y" => UtilityDecl::DivideWidth { axis: Axis2D::Y, width: StrokeWidth::Px(1.0) },
        "divide-x-reverse" => UtilityDecl::DivideReverse(Axis2D::X),
        "divide-y-reverse" => UtilityDecl::DivideReverse(Axis2D::Y),
        "divide-solid" => UtilityDecl::DivideStyle(BorderStyleKind::Solid),
        "divide-dashed" => UtilityDecl::DivideStyle(BorderStyleKind::Dashed),
        "divide-dotted" => UtilityDecl::DivideStyle(BorderStyleKind::Dotted),
        "divide-double" => UtilityDecl::DivideStyle(BorderStyleKind::Double),
        "divide-none" => UtilityDecl::DivideStyle(BorderStyleKind::None),
        "rounded" => UtilityDecl::BorderRadius(RadiusValue::Md),
        "rounded-t" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::Top, value: RadiusValue::Md },
        "rounded-r" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::Right, value: RadiusValue::Md },
        "rounded-b" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::Bottom, value: RadiusValue::Md },
        "rounded-l" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::Left, value: RadiusValue::Md },
        "rounded-s" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::Start, value: RadiusValue::Md },
        "rounded-e" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::End, value: RadiusValue::Md },
        "rounded-ss" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::StartStart, value: RadiusValue::Md },
        "rounded-se" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::StartEnd, value: RadiusValue::Md },
        "rounded-ee" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::EndEnd, value: RadiusValue::Md },
        "rounded-es" => UtilityDecl::SideBorderRadius { target: RoundedSideTarget::EndStart, value: RadiusValue::Md },
        "rounded-tl" => UtilityDecl::CornerBorderRadius { corner: Corner::TopLeft, value: RadiusValue::Md },
        "rounded-tr" => UtilityDecl::CornerBorderRadius { corner: Corner::TopRight, value: RadiusValue::Md },
        "rounded-br" => UtilityDecl::CornerBorderRadius { corner: Corner::BottomRight, value: RadiusValue::Md },
        "rounded-bl" => UtilityDecl::CornerBorderRadius { corner: Corner::BottomLeft, value: RadiusValue::Md },
        "corner-squircle" => UtilityDecl::CornerCurve(CornerCurveKind::Squircle),
        "corner-round" => UtilityDecl::CornerCurve(CornerCurveKind::Round),
        "corner-bevel" => UtilityDecl::CornerCurve(CornerCurveKind::Bevel),
        "corner-scoop" => UtilityDecl::CornerCurve(CornerCurveKind::Scoop),
        "corner-notch" => UtilityDecl::CornerCurve(CornerCurveKind::Notch),
        "corner-square" => UtilityDecl::CornerCurve(CornerCurveKind::Square),
        // Outline & ring defaults
        "outline" => UtilityDecl::OutlineWidth(StrokeWidth::Px(1.0)),
        "outline-none" => UtilityDecl::OutlineWidth(StrokeWidth::None),
        "outline-solid" => UtilityDecl::OutlineStyle(BorderStyleKind::Solid),
        "outline-dashed" => UtilityDecl::OutlineStyle(BorderStyleKind::Dashed),
        "outline-dotted" => UtilityDecl::OutlineStyle(BorderStyleKind::Dotted),
        "outline-double" => UtilityDecl::OutlineStyle(BorderStyleKind::Double),
        "ring" => UtilityDecl::RingWidth(StrokeWidth::Px(1.0)),
        "ring-inset" => UtilityDecl::RingInset,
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
        // Text decoration style
        "decoration-solid" => UtilityDecl::TextDecorationStyle(TextDecorationStyleKind::Solid),
        "decoration-double" => UtilityDecl::TextDecorationStyle(TextDecorationStyleKind::Double),
        "decoration-dotted" => UtilityDecl::TextDecorationStyle(TextDecorationStyleKind::Dotted),
        "decoration-dashed" => UtilityDecl::TextDecorationStyle(TextDecorationStyleKind::Dashed),
        "decoration-wavy" => UtilityDecl::TextDecorationStyle(TextDecorationStyleKind::Wavy),
        // Text transform
        "uppercase" => UtilityDecl::TextTransform(TextTransformKind::Uppercase),
        "lowercase" => UtilityDecl::TextTransform(TextTransformKind::Lowercase),
        "capitalize" => UtilityDecl::TextTransform(TextTransformKind::Capitalize),
        "normal-case" => UtilityDecl::TextTransform(TextTransformKind::None),
        // List markers
        "list-none" => UtilityDecl::ListStyleType(ListStyleType::None),
        "list-disc" => UtilityDecl::ListStyleType(ListStyleType::Disc),
        "list-decimal" => UtilityDecl::ListStyleType(ListStyleType::Decimal),
        "list-inside" => UtilityDecl::ListStylePosition(ListStylePosition::Inside),
        "list-outside" => UtilityDecl::ListStylePosition(ListStylePosition::Outside),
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
        // Truncation & text-wrap
        "truncate" => UtilityDecl::Truncate,
        "line-clamp-none" => UtilityDecl::LineClamp(0),
        "text-ellipsis" => UtilityDecl::TextOverflow(TextOverflowValue::Ellipsis),
        "text-clip" => UtilityDecl::TextOverflow(TextOverflowValue::Clip),
        "text-wrap" => UtilityDecl::TextWrap(TextWrapKind::Wrap),
        "text-nowrap" => UtilityDecl::TextWrap(TextWrapKind::NoWrap),
        "text-balance" => UtilityDecl::TextWrap(TextWrapKind::Balance),
        "text-pretty" => UtilityDecl::TextWrap(TextWrapKind::Pretty),
        // User select
        "select-none" => UtilityDecl::UserSelect(UserSelectKind::None),
        "select-text" => UtilityDecl::UserSelect(UserSelectKind::Text),
        "select-all" => UtilityDecl::UserSelect(UserSelectKind::All),
        "select-auto" => UtilityDecl::UserSelect(UserSelectKind::Auto),
        // Vertical alignment
        "align-baseline" => UtilityDecl::VerticalAlign(VerticalAlign::Baseline),
        "align-top" => UtilityDecl::VerticalAlign(VerticalAlign::Top),
        "align-middle" => UtilityDecl::VerticalAlign(VerticalAlign::Middle),
        "align-bottom" => UtilityDecl::VerticalAlign(VerticalAlign::Bottom),
        "align-text-top" => UtilityDecl::VerticalAlign(VerticalAlign::TextTop),
        "align-text-bottom" => UtilityDecl::VerticalAlign(VerticalAlign::TextBottom),
        "align-sub" => UtilityDecl::VerticalAlign(VerticalAlign::Sub),
        "align-super" => UtilityDecl::VerticalAlign(VerticalAlign::Super),
        _ => return None,
    };
    Some(d)
}

fn try_parse_text(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    let (base, modifier) = split_color_alpha(rest);

    if modifier.is_none() {
        let align = match base {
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
    }

    let named_size = match base {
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
    if let Some(size) = named_size {
        let line_height = match modifier {
            Some(lh) => Some(parse_leading(lh, full, span)?),
            None => None,
        };
        return Ok(Some(UtilityDecl::FontSize { size, line_height }));
    }

    if let Some(inner) = base.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !looks_like_arbitrary_color(inner)
        && let Some(len) = try_parse_arbitrary_non_neg_length(inner, full, span)?
    {
        let line_height = match modifier {
            Some(lh) => Some(parse_leading(lh, full, span)?),
            None => None,
        };
        return Ok(Some(UtilityDecl::FontSize {
            size: FontSizeValue::Length(len),
            line_height,
        }));
    }

    if let Some(spec) = try_parse_color_spec(rest, span)? {
        return Ok(Some(UtilityDecl::TextColor(spec)));
    }
    Ok(None)
}

pub(crate) fn try_parse_arbitrary_non_neg_length(
    inner: &str,
    context: &str,
    span: ByteSpan,
) -> Result<Option<CssLength>, StyleSyntaxError> {
    let t = inner.trim();
    if let Some(raw_len) = t.strip_prefix("length:") {
        let len = parse_css_length(raw_len).ok_or_else(|| {
            StyleSyntaxError::new(
                span,
                format!("invalid arbitrary length `[{inner}]` in `{context}`"),
            )
        })?;
        if len.value < 0.0 {
            return Err(StyleSyntaxError::new(
                span,
                format!("length `[{inner}]` cannot be negative in `{context}`"),
            ));
        }
        return Ok(Some(len));
    }
    if let Some(len) = parse_css_length(t) {
        if len.value < 0.0 {
            return Err(StyleSyntaxError::new(
                span,
                format!("length `[{inner}]` cannot be negative in `{context}`"),
            ));
        }
        return Ok(Some(len));
    }
    Ok(None)
}

pub(crate) fn parse_stroke_width_keyword(s: &str) -> Option<f32> {
    if s.bytes().all(|b| b.is_ascii_digit()) && !s.is_empty() {
        s.parse::<f32>().ok()
    } else {
        None
    }
}

fn try_parse_offset_length(rest: &str, allow_negative: bool) -> Option<CssLength> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let len = parse_css_length(inner)?;
        return (allow_negative || len.value >= 0.0).then_some(len);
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
    try_parse_offset_length(rest, true)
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
            if len.value < 0.0 {
                return Err(StyleSyntaxError::new(
                    span,
                    format!("line height `[{inner}]` cannot be negative in `{full}`"),
                ));
            }
            return Ok(LineHeightValue::Length(len));
        }
        if let Some(r) = parse_strict_non_neg_f32(t) {
            return Ok(LineHeightValue::Ratio(r));
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary line height `[{inner}]` in `{full}`"),
        ));
    }
    if let Some(n) = parse_strict_non_neg_f32(rest) {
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

/// The string of `text-overflow-[<token>]`: one pair of surrounding quotes is dropped, `_` is a
/// space and `\_` an underscore (class names cannot hold spaces).
fn parse_token(inner: &str) -> String {
    let unquoted = ['"', '\'']
        .iter()
        .find_map(|&q| inner.strip_prefix(q).and_then(|r| r.strip_suffix(q)))
        .unwrap_or(inner);
    let mut out = String::with_capacity(unquoted.len());
    let mut chars = unquoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.clone().next() == Some('_') => {
                out.push('_');
                chars.next();
            }
            '_' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Parses the inside of `font-features-[…]`: comma separated quoted tags (`'ss01'` / `"ss01"`),
/// each optionally followed by `_<value>` (`_on`, `_off`, or an integer).
fn parse_font_features(inner: &str) -> Result<Vec<FontFeature>, String> {
    let mut out = Vec::new();
    for item in inner.split(',') {
        let item = item.trim_matches('_');
        let (quoted, value) = item.split_once('_').unwrap_or((item, "on"));
        let tag = quoted
            .strip_prefix('\'')
            .and_then(|t| t.strip_suffix('\''))
            .or_else(|| quoted.strip_prefix('"').and_then(|t| t.strip_suffix('"')))
            .ok_or_else(|| format!("`{quoted}` is not a quoted tag"))?;
        let tag = FontTag::from_str_ascii(tag).ok_or_else(|| format!("`{tag}` is not a 4-letter tag"))?;
        let value = match value {
            "on" => 1,
            "off" => 0,
            n => n.parse::<u32>().map_err(|_| format!("`{n}` is not a feature value"))?,
        };
        out.push(FontFeature::new(tag, value).ok_or_else(|| format!("`{value}` is out of range"))?);
    }
    Ok(out)
}

/// Parses the value inside `clip-[...]` or `[clip-path:...]`, handling Tailwind `_` spaces,
/// optional `evenodd`/`nonzero` fill-rule prefix, quoted or unquoted SVG path data, and strict
/// compile-time SVG path validation via `nativeview_tables::BoxShape::from_svg_path`.
fn parse_clip_path_value(
    inner: &str,
    raw: &str,
    span: ByteSpan,
) -> Result<UtilityDecl, StyleSyntaxError> {
    fn trim_tw(s: &str) -> &str { s.trim_matches(|c: char| c.is_ascii_whitespace() || c == '_') }
    let trimmed = trim_tw(inner);
    if trimmed.eq_ignore_ascii_case("none") {
        return Ok(UtilityDecl::ClipPathNone);
    }
    let Some(arg) = trimmed
        .as_bytes()
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case(b"path("))
        .and_then(|_| trimmed[5..].strip_suffix(')'))
    else {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid clip-path utility `{raw}` (expected `clip-[path('M...')]` or `clip-none`)"),
        ));
    };
    let mut body = trim_tw(arg);
    let mut rule_prefix: Option<&str> = None;
    if let Some((prefix_raw, rest)) = body.split_once(',') {
        let prefix = trim_tw(prefix_raw);
        if prefix.eq_ignore_ascii_case("evenodd") {
            rule_prefix = Some("evenodd,");
            body = trim_tw(rest);
        } else if prefix.eq_ignore_ascii_case("nonzero") {
            rule_prefix = Some("nonzero,");
            body = trim_tw(rest);
        } else if !prefix.starts_with(['\'', '"', 'M', 'm']) {
            return Err(StyleSyntaxError::new(
                span,
                format!("invalid clip-path fill rule `{prefix}` in `{raw}` (expected `nonzero` or `evenodd`)"),
            ));
        }
    }
    let unquoted = if let Some(rest) = body.strip_prefix('\'') {
        rest.strip_suffix('\'').ok_or_else(|| {
            StyleSyntaxError::new(span, format!("unterminated single quote in `{raw}`"))
        })?
    } else if let Some(rest) = body.strip_prefix('"') {
        rest.strip_suffix('"').ok_or_else(|| {
            StyleSyntaxError::new(span, format!("unterminated double quote in `{raw}`"))
        })?
    } else {
        body
    };
    let mut d = String::with_capacity(unquoted.len() + 9);
    if let Some(rp) = rule_prefix {
        d.push_str(rp);
    }
    d.push_str(&unquoted.replace('_', " "));
    if nativeview_tables::BoxShape::from_svg_path(&d).is_none() {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid SVG path data `{d}` in `{raw}` (expected a valid SVG path starting with `M`/`m`)"),
        ));
    }
    Ok(UtilityDecl::ClipPathSvg(d))
}
