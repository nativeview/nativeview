//! Tailwind v4 filter utilities: `blur-*`, `brightness-*`, `contrast-*`, `grayscale`,
//! `hue-rotate-*`, `invert`, `saturate-*`, `sepia`, `drop-shadow-*`, `filter-none`, and their
//! `backdrop-` versions (+ `backdrop-opacity-*`).

use nativeview_abi::ColorRgba;
use nativeview_tables::filter::Filter;

use crate::classes::parse_util::parse_strict_non_neg_f32;
use crate::classes::utility::UtilityDecl;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Tailwind v4 `--blur-*` scale in pixels.
const BLUR_SCALE: [(&str, f32); 7] =
    [("xs", 4.0), ("sm", 8.0), ("md", 12.0), ("lg", 16.0), ("xl", 24.0), ("2xl", 40.0), ("3xl", 64.0)];

/// Tailwind v4 `--drop-shadow-*` scale: `(offset y, blur, black alpha)`.
const DROP_SHADOW_SCALE: [(&str, f32, f32, f32); 6] = [
    ("xs", 1.0, 1.0, 0.05),
    ("sm", 1.0, 2.0, 0.15),
    ("md", 3.0, 3.0, 0.12),
    ("lg", 4.0, 4.0, 0.15),
    ("xl", 9.0, 7.0, 0.1),
    ("2xl", 25.0, 25.0, 0.15),
];

/// Attempts to parse `raw` as a filter or backdrop-filter utility.
pub(crate) fn try_parse_filter(raw: &str, span: ByteSpan) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    let (backdrop, body) = match raw.strip_prefix("backdrop-") {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    if body == "filter-none" {
        return Ok(Some(UtilityDecl::Filter { backdrop, func: None }));
    }
    let err = |msg: &str| StyleSyntaxError::new(span, format!("invalid filter utility `{raw}`: {msg}"));
    let func = match body {
        "grayscale" => Filter::Grayscale(1.0),
        "invert" => Filter::Invert(1.0),
        "sepia" => Filter::Sepia(1.0),
        "blur-none" => Filter::Blur(0.0),
        _ => {
            if let Some(rest) = body.strip_prefix("blur-") {
                Filter::Blur(parse_blur(rest).ok_or_else(|| err("expected xs..3xl, none or `[<px>]`"))?)
            } else if let Some(rest) = body.strip_prefix("brightness-") {
                Filter::Brightness(parse_amount(rest).ok_or_else(|| err("expected a percentage step or `[<number>]`"))?)
            } else if let Some(rest) = body.strip_prefix("contrast-") {
                Filter::Contrast(parse_amount(rest).ok_or_else(|| err("expected a percentage step or `[<number>]`"))?)
            } else if let Some(rest) = body.strip_prefix("saturate-") {
                Filter::Saturate(parse_amount(rest).ok_or_else(|| err("expected a percentage step or `[<number>]`"))?)
            } else if let Some(rest) = body.strip_prefix("grayscale-") {
                Filter::Grayscale(parse_unit(rest).ok_or_else(|| err("expected 0..=100 or `[0..=1]`"))?)
            } else if let Some(rest) = body.strip_prefix("invert-") {
                Filter::Invert(parse_unit(rest).ok_or_else(|| err("expected 0..=100 or `[0..=1]`"))?)
            } else if let Some(rest) = body.strip_prefix("sepia-") {
                Filter::Sepia(parse_unit(rest).ok_or_else(|| err("expected 0..=100 or `[0..=1]`"))?)
            } else if let Some(rest) = body.strip_prefix("opacity-").filter(|_| backdrop) {
                Filter::Opacity(parse_unit(rest).ok_or_else(|| err("expected 0..=100 or `[0..=1]`"))?)
            } else if let Some(rest) = body.strip_prefix("hue-rotate-") {
                Filter::HueRotate(parse_degrees(rest).ok_or_else(|| err("expected degrees or `[<n>deg]`"))?)
            } else if let Some(rest) = body.strip_prefix("-hue-rotate-") {
                Filter::HueRotate(-parse_degrees(rest).ok_or_else(|| err("expected degrees or `[<n>deg]`"))?)
            } else if let Some(rest) = body.strip_prefix("drop-shadow-").filter(|_| !backdrop) {
                parse_drop_shadow(rest).ok_or_else(|| err("expected xs..2xl or none"))?
            } else {
                return Ok(None);
            }
        }
    };
    Ok(Some(UtilityDecl::Filter { backdrop, func: Some(func) }))
}

fn arbitrary(rest: &str) -> Option<&str> {
    rest.strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

fn parse_blur(rest: &str) -> Option<f32> {
    if let Some(inner) = arbitrary(rest) {
        return parse_strict_non_neg_f32(inner.strip_suffix("px").unwrap_or(inner));
    }
    BLUR_SCALE.iter().find(|(k, _)| *k == rest).map(|(_, v)| *v)
}

/// `50` -> `0.5`; `[1.75]` -> `1.75`; `[175%]` -> `1.75`.
fn parse_amount(rest: &str) -> Option<f32> {
    if let Some(inner) = arbitrary(rest) {
        return match inner.strip_suffix('%') {
            Some(pct) => parse_strict_non_neg_f32(pct).map(|v| v / 100.0),
            None => parse_strict_non_neg_f32(inner),
        };
    }
    parse_strict_non_neg_f32(rest).map(|v| v / 100.0)
}

/// Like [`parse_amount`], limited to `0..=1`.
fn parse_unit(rest: &str) -> Option<f32> {
    parse_amount(rest).filter(|v| *v <= 1.0)
}

/// `90` -> `90`; `[45deg]`, `[0.5turn]`, `[1.5rad]`.
fn parse_degrees(rest: &str) -> Option<f32> {
    let Some(inner) = arbitrary(rest) else {
        return parse_strict_non_neg_f32(rest);
    };
    if let Some(v) = inner.strip_suffix("deg") {
        parse_strict_non_neg_f32(v)
    } else if let Some(v) = inner.strip_suffix("turn") {
        parse_strict_non_neg_f32(v).map(|t| t * 360.0)
    } else if let Some(v) = inner.strip_suffix("rad") {
        parse_strict_non_neg_f32(v).map(f32::to_degrees)
    } else {
        parse_strict_non_neg_f32(inner)
    }
}

fn parse_drop_shadow(rest: &str) -> Option<Filter> {
    if rest == "none" {
        return Some(Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: ColorRgba::TRANSPARENT.into() });
    }
    let &(_, y, blur, alpha) = DROP_SHADOW_SCALE.iter().find(|(k, ..)| *k == rest)?;
    Some(Filter::DropShadow { x: 0.0, y, blur, spread: 0.0, color: ColorRgba::rgba(0, 0, 0, (alpha * 255.0).round() as u8).into() })
}
