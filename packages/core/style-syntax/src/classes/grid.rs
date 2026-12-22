//! CSS Grid template, auto-track, auto-flow, span, and line utility parsers.

use crate::classes::parse_util::{
    decode_tailwind_underscores, parse_strict_pos_i16, parse_strict_u16,
};
use crate::classes::utility::{
    GridAutoFlowKind, GridAutoTrack, GridLineValue, GridSpan, GridTemplate, UtilityDecl,
};
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

pub(crate) fn try_parse_grid(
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
    if !negative && let Some(rest) = unsigned.strip_prefix("auto-cols-") {
        return Ok(Some(UtilityDecl::GridAutoCols(parse_grid_auto_track(rest, full, span)?)));
    }
    if !negative && let Some(rest) = unsigned.strip_prefix("auto-rows-") {
        return Ok(Some(UtilityDecl::GridAutoRows(parse_grid_auto_track(rest, full, span)?)));
    }
    if !negative && let Some(rest) = unsigned.strip_prefix("grid-flow-") {
        return Ok(Some(UtilityDecl::GridAutoFlow(parse_grid_auto_flow(rest, full, span)?)));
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

fn parse_grid_auto_track(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<GridAutoTrack, StyleSyntaxError> {
    match rest {
        "auto" => return Ok(GridAutoTrack::Auto),
        "min" => return Ok(GridAutoTrack::Min),
        "max" => return Ok(GridAutoTrack::Max),
        "fr" => return Ok(GridAutoTrack::Fr),
        _ => {}
    }
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let trimmed = inner.trim();
        if trimmed.is_empty() {
            return Err(StyleSyntaxError::new(
                span,
                format!("empty grid auto-track value in `{full}`"),
            ));
        }
        return Ok(GridAutoTrack::Arbitrary(decode_tailwind_underscores(trimmed)));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid grid auto-track `{rest}` in `{full}` (expected `auto`, `min`, `max`, `fr`, or `[...]`)"),
    ))
}

fn parse_grid_auto_flow(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<GridAutoFlowKind, StyleSyntaxError> {
    match rest {
        "row" => Ok(GridAutoFlowKind::Row),
        "col" => Ok(GridAutoFlowKind::Column),
        "dense" | "row-dense" => Ok(GridAutoFlowKind::RowDense),
        "col-dense" => Ok(GridAutoFlowKind::ColumnDense),
        _ => Err(StyleSyntaxError::new(
            span,
            format!("invalid grid auto-flow `{rest}` in `{full}` (expected `row`, `col`, `dense`, `row-dense`, or `col-dense`)"),
        )),
    }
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
