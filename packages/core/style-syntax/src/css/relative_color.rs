//! CSS Color 5 Relative Color Syntax (`oklch(from <origin> <l> <c> <h> [/ <alpha>])`) parser
//! and top-level `/` channel splitter.

use crate::css::color_expr::{
    parse_alpha, parse_angle_deg, parse_color_expr_in, parse_oklch_chroma, parse_unit_interval,
};
use crate::css::value::{make_err, strip_call_ci};
use crate::css::{CssColorExpr, OklchChannel, RelativeChannelExpr};
use crate::error::CssParseError;
use crate::eval::relative_color::validate_relative_channel_calc;
use crate::span::ByteSpan;

/// Splits `s` at a single top-level `/` outside parentheses, brackets, and quoted strings.
pub(crate) fn split_top_level_slash<'a>(
    s: &'a str,
    full_src: &str,
    span: ByteSpan,
) -> Result<Option<(&'a str, &'a str)>, CssParseError> {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut slash_pos: Option<usize> = None;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                let next_len = s
                    .get(i + 1..)
                    .and_then(|r| r.chars().next())
                    .map_or(0, char::len_utf8);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b'/' if depth == 0 => {
                    if slash_pos.is_some() {
                        return Err(make_err(
                            full_src,
                            span,
                            format!("malformed alpha separator in `{s}`"),
                        ));
                    }
                    slash_pos = Some(i);
                }
                _ => {}
            }
        }
        i += 1;
    }
    Ok(slash_pos.map(|idx| (&s[..idx], &s[idx + 1..])))
}

/// Parses `oklch(from <origin> <l> <c> <h> [/ <alpha>])` from pre-split top-level tokens.
pub(crate) fn parse_relative_oklch(
    full_src: &str,
    tokens: &[&str],
    alpha_raw: Option<&str>,
    span: ByteSpan,
    depth: usize,
) -> Result<CssColorExpr, CssParseError> {
    if tokens.len() != 5 {
        return Err(make_err(
            full_src,
            span,
            format!(
                "relative `oklch(from <origin> L C H)` expects 5 tokens before optional `/ alpha`, found {}",
                tokens.len()
            ),
        ));
    }
    let origin = parse_color_expr_in(full_src, tokens[1], span, depth + 1)?;
    let l = parse_relative_channel(tokens[2], OklchChannel::L, full_src, span)?;
    let c = parse_relative_channel(tokens[3], OklchChannel::C, full_src, span)?;
    let h = parse_relative_channel(tokens[4], OklchChannel::H, full_src, span)?;
    let alpha = match alpha_raw {
        Some(a) => Some(parse_relative_channel(a, OklchChannel::Alpha, full_src, span)?),
        None => None,
    };
    Ok(CssColorExpr::RelativeOklch {
        origin: Box::new(origin),
        l,
        c,
        h,
        alpha,
    })
}

fn parse_relative_channel(
    tok: &str,
    target: OklchChannel,
    full_src: &str,
    span: ByteSpan,
) -> Result<RelativeChannelExpr, CssParseError> {
    let tok = tok.trim();
    if tok.eq_ignore_ascii_case("l") {
        return Ok(RelativeChannelExpr::Channel(OklchChannel::L));
    }
    if tok.eq_ignore_ascii_case("c") {
        return Ok(RelativeChannelExpr::Channel(OklchChannel::C));
    }
    if tok.eq_ignore_ascii_case("h") {
        return Ok(RelativeChannelExpr::Channel(OklchChannel::H));
    }
    if tok.eq_ignore_ascii_case("alpha") {
        return Ok(RelativeChannelExpr::Channel(OklchChannel::Alpha));
    }
    if tok.eq_ignore_ascii_case("none") {
        return Ok(RelativeChannelExpr::Literal(0.0));
    }
    for math_fn in ["calc", "min", "max", "clamp", "abs", "sqrt"] {
        if strip_call_ci(tok, math_fn).is_some() {
            validate_relative_channel_calc(tok, target)
                .map_err(|msg| make_err(full_src, span, msg))?;
            return Ok(RelativeChannelExpr::Calc(tok.to_owned()));
        }
    }
    let parsed = match target {
        OklchChannel::L => parse_unit_interval(tok),
        OklchChannel::C => parse_oklch_chroma(tok),
        OklchChannel::H => parse_angle_deg(tok),
        OklchChannel::Alpha => parse_alpha(tok),
    };
    parsed.map(RelativeChannelExpr::Literal).ok_or_else(|| {
        make_err(
            full_src,
            span,
            format!("invalid relative oklch {target:?} channel `{tok}`"),
        )
    })
}
