//! Color, thickness and offset of text decoration lines (`decoration-*`, `underline-offset-*`).

use crate::classes::color::{ColorSpec, ColorValue, looks_like_arbitrary_color, try_parse_color_spec};
use crate::classes::utility::UtilityDecl;
use crate::css::value::parse_css_length;
use crate::css::{CssLength, LengthUnit};
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Parses `decoration-<color | thickness>` and `[-]underline-offset-<length>`. The stroke styles
/// (`decoration-wavy`) are keywords and never get here.
pub(super) fn try_parse(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(rest) = raw.strip_prefix("underline-offset-") {
        return offset(rest, 1.0, raw, span).map(Some);
    }
    if let Some(rest) = raw.strip_prefix("-underline-offset-") {
        return offset(rest, -1.0, raw, span).map(Some);
    }
    let Some(rest) = raw.strip_prefix("decoration-") else {
        return Ok(None);
    };
    if rest == "auto" {
        return Ok(Some(UtilityDecl::TextDecorationThickness(None)));
    }
    let arbitrary = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
    let is_length = arbitrary.is_some_and(|inner| !looks_like_arbitrary_color(inner));
    if is_length || rest.starts_with(|c: char| c.is_ascii_digit()) {
        let len = length(rest).filter(|len| len.value >= 0.0).ok_or_else(|| {
            StyleSyntaxError::new(
                span,
                format!("invalid thickness `{rest}` in `{raw}` (expected pixels such as `decoration-2`, or a length in `px`, `rem`, `em` or `%` in brackets)"),
            )
        })?;
        return Ok(Some(UtilityDecl::TextDecorationThickness(Some(len))));
    }
    match try_parse_color_spec(rest, span)? {
        Some(ColorSpec { color: ColorValue::Inherit, .. }) => Err(StyleSyntaxError::new(
            span,
            "`decoration-inherit` is what a text does without a class; `decoration-current` is the color of the text".to_owned(),
        )),
        Some(ColorSpec { color: ColorValue::Current, alpha: Some(_) }) => Err(StyleSyntaxError::new(
            span,
            format!("`{raw}`: the color of the text has no opacity of its own here"),
        )),
        spec => Ok(spec.map(UtilityDecl::TextDecorationColor)),
    }
}

fn offset(rest: &str, sign: f32, raw: &str, span: ByteSpan) -> Result<UtilityDecl, StyleSyntaxError> {
    if rest == "auto" && sign > 0.0 {
        return Ok(UtilityDecl::TextUnderlineOffset(None));
    }
    let mut len = length(rest).ok_or_else(|| {
        StyleSyntaxError::new(
            span,
            format!("invalid underline offset `{rest}` in `{raw}` (expected `auto`, pixels such as `underline-offset-4`, or a length in `px`, `rem`, `em` or `%` in brackets)"),
        )
    })?;
    len.value *= sign;
    Ok(UtilityDecl::TextUnderlineOffset(Some(len)))
}

/// Pixels (`2`), or a length in brackets in a unit that text has a size for.
fn length(rest: &str) -> Option<CssLength> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return parse_css_length(inner).filter(|len| {
            matches!(
                len.unit,
                LengthUnit::Px | LengthUnit::Unitless | LengthUnit::Rem | LengthUnit::Em | LengthUnit::Percent
            )
        });
    }
    let digits = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| rest.parse().ok()).flatten().map(|px| CssLength::new(px, LengthUnit::Px))
}
