//! Grid template / auto-track / auto-flow and `CalcExpr` token lowering helpers for `tw!`.

use nativeview_style_syntax::{CalcOp, GridAutoFlowKind, GridAutoTrack, GridTemplate};
use proc_macro2::TokenStream;
use quote::quote;

/// Emits a `::nativeview_style::__macro_support::CalcExpr::new([...])` expression from validated
/// compile-time RPN ops.
pub(crate) fn lower_calc_expr(ops: &[CalcOp]) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    let toks: Vec<TokenStream> = ops
        .iter()
        .map(|&op| match op {
            CalcOp::Px(v) => quote! { #ms::CalcOp::Px(#v) },
            CalcOp::Pct(v) => quote! { #ms::CalcOp::Pct(#v) },
            CalcOp::Vw(v) => quote! { #ms::CalcOp::Vw(#v) },
            CalcOp::Vh(v) => quote! { #ms::CalcOp::Vh(#v) },
            CalcOp::Dvh(v) => quote! { #ms::CalcOp::Dvh(#v) },
            CalcOp::Svh(v) => quote! { #ms::CalcOp::Svh(#v) },
            CalcOp::Lvh(v) => quote! { #ms::CalcOp::Lvh(#v) },
            CalcOp::Vmin(v) => quote! { #ms::CalcOp::Vmin(#v) },
            CalcOp::Vmax(v) => quote! { #ms::CalcOp::Vmax(#v) },
            CalcOp::Cqw(v) => quote! { #ms::CalcOp::Cqw(#v) },
            CalcOp::Cqh(v) => quote! { #ms::CalcOp::Cqh(#v) },
            CalcOp::Cqi(v) => quote! { #ms::CalcOp::Cqi(#v) },
            CalcOp::Cqb(v) => quote! { #ms::CalcOp::Cqb(#v) },
            CalcOp::SafeTop => quote! { #ms::CalcOp::SafeTop },
            CalcOp::SafeRight => quote! { #ms::CalcOp::SafeRight },
            CalcOp::SafeBottom => quote! { #ms::CalcOp::SafeBottom },
            CalcOp::SafeLeft => quote! { #ms::CalcOp::SafeLeft },
            CalcOp::KbBottom => quote! { #ms::CalcOp::KbBottom },
            CalcOp::Number(v) => quote! { #ms::CalcOp::Number(#v) },
            CalcOp::Add => quote! { #ms::CalcOp::Add },
            CalcOp::Sub => quote! { #ms::CalcOp::Sub },
            CalcOp::Mul => quote! { #ms::CalcOp::Mul },
            CalcOp::Div => quote! { #ms::CalcOp::Div },
            CalcOp::Min => quote! { #ms::CalcOp::Min },
            CalcOp::Max => quote! { #ms::CalcOp::Max },
            CalcOp::Clamp => quote! { #ms::CalcOp::Clamp },
        })
        .collect();
    quote! { #ms::CalcExpr::new([#(#toks),*]) }
}

pub(crate) fn lower_grid_template_call(
    target: TokenStream,
    t: &GridTemplate,
    is_cols: bool,
) -> TokenStream {
    let gt = quote! { ::nativeview_style::__macro_support::GridTrack };
    match t {
        GridTemplate::Subgrid => {
            if is_cols {
                quote! { #target.grid_cols_subgrid() }
            } else {
                quote! { #target.grid_rows_subgrid() }
            }
        }
        GridTemplate::None => {
            let empty = quote! { ::std::vec::Vec::<#gt>::new() };
            if is_cols {
                quote! { #target.grid_cols(#empty) }
            } else {
                quote! { #target.grid_rows(#empty) }
            }
        }
        GridTemplate::Count(n) => {
            let tracks = quote! { [#gt::repeat_minmax_zero_fr(#n)] };
            if is_cols {
                quote! { #target.grid_cols(#tracks) }
            } else {
                quote! { #target.grid_rows(#tracks) }
            }
        }
        GridTemplate::Arbitrary(raw) => {
            let tracks = parse_arbitrary_grid_tracks(raw);
            if is_cols {
                quote! { #target.grid_cols([#(#tracks),*]) }
            } else {
                quote! { #target.grid_rows([#(#tracks),*]) }
            }
        }
    }
}

pub(crate) fn lower_grid_auto_track(t: &GridAutoTrack) -> TokenStream {
    let gs = quote! { ::nativeview_style::__macro_support::GridSingleTrack };
    match t {
        GridAutoTrack::Auto => quote! { [#gs::auto()] },
        GridAutoTrack::Min => quote! { [#gs::min_content()] },
        GridAutoTrack::Max => quote! { [#gs::max_content()] },
        GridAutoTrack::Fr => quote! { [#gs::minmax_zero_fr(1.0)] },
        GridAutoTrack::Arbitrary(raw) => {
            let parts = split_top_level_tracks(raw);
            let tracks: Vec<TokenStream> = parts.into_iter().map(parse_single_track_tokens).collect();
            quote! { [#(#tracks),*] }
        }
    }
}

pub(crate) fn lower_grid_auto_flow(f: GridAutoFlowKind) -> TokenStream {
    let gf = quote! { ::nativeview_style::__macro_support::GridAutoFlow };
    match f {
        GridAutoFlowKind::Row => quote! { #gf::Row },
        GridAutoFlowKind::Column => quote! { #gf::Column },
        GridAutoFlowKind::RowDense => quote! { #gf::RowDense },
        GridAutoFlowKind::ColumnDense => quote! { #gf::ColumnDense },
    }
}

fn parse_arbitrary_grid_tracks(raw: &str) -> Vec<TokenStream> {
    let gt = quote! { ::nativeview_style::__macro_support::GridTrack };
    let rc = quote! { ::nativeview_style::__macro_support::RepeatCount };
    split_top_level_tracks(raw)
        .into_iter()
        .map(|part| {
            if let Some(inner) = strip_fn_ci(part, "repeat")
                && let Some((cnt_s, body_s)) = split_top_level_comma(inner)
            {
                let cnt = cnt_s.trim();
                let count_tok = if cnt.eq_ignore_ascii_case("auto-fill") {
                    quote! { #rc::AutoFill }
                } else if cnt.eq_ignore_ascii_case("auto-fit") {
                    quote! { #rc::AutoFit }
                } else if let Ok(n) = cnt.parse::<u16>() {
                    let n = n.max(1);
                    quote! { #rc::Fixed(#n) }
                } else {
                    quote! { #rc::Fixed(1) }
                };
                let singles: Vec<TokenStream> = split_top_level_tracks(body_s)
                    .into_iter()
                    .map(parse_single_track_tokens)
                    .collect();
                if singles.is_empty() {
                    quote! { #gt::auto() }
                } else {
                    quote! { #gt::repeat_many(#count_tok, [#(#singles),*]) }
                }
            } else {
                let single = parse_single_track_tokens(part);
                quote! { #gt::from(#single) }
            }
        })
        .collect()
}

fn parse_single_track_tokens(raw: &str) -> TokenStream {
    let gs = quote! { ::nativeview_style::__macro_support::GridSingleTrack };
    let gu = quote! { ::nativeview_style::__macro_support::GridTrackUnit };
    let p = raw.trim();
    if p.eq_ignore_ascii_case("auto") {
        quote! { #gs::auto() }
    } else if p.eq_ignore_ascii_case("min-content") {
        quote! { #gs::min_content() }
    } else if p.eq_ignore_ascii_case("max-content") {
        quote! { #gs::max_content() }
    } else if let Some(inner) = strip_fn_ci(p, "fit-content") {
        let arg = inner.trim();
        if let Some(n) = parse_non_neg_suffix(arg, "%") {
            quote! { #gs::fit_content_percent(#n) }
        } else if let Some(px) = parse_px_like(arg) {
            quote! { #gs::fit_content_px(#px) }
        } else {
            quote! { #gs::auto() }
        }
    } else if let Some(inner) = strip_fn_ci(p, "minmax")
        && let Some((a, b)) = split_top_level_comma(inner)
    {
        let ua = parse_grid_unit(a.trim(), &gu);
        let ub = parse_grid_unit(b.trim(), &gu);
        quote! { #gs::minmax(#ua, #ub) }
    } else if let Some(inner) = strip_fn_ci(p, "min")
        && let Some((a, b)) = split_top_level_comma(inner)
        && let (Some(la), Some(lb)) = (parse_track_length(a.trim()), parse_track_length(b.trim()))
    {
        quote! { #gs::min(#la, #lb) }
    } else if let Some(inner) = strip_fn_ci(p, "max")
        && let Some((a, b)) = split_top_level_comma(inner)
        && let (Some(la), Some(lb)) = (parse_track_length(a.trim()), parse_track_length(b.trim()))
    {
        quote! { #gs::max(#la, #lb) }
    } else if let Some(n) = parse_non_neg_suffix(p, "fr") {
        quote! { #gs::fr(#n) }
    } else if let Some(n) = parse_non_neg_suffix(p, "%") {
        quote! { #gs::percent(#n) }
    } else if let Some(px) = parse_px_like(p) {
        quote! { #gs::px(#px) }
    } else {
        quote! { #gs::auto() }
    }
}

fn parse_grid_unit(raw: &str, gu: &TokenStream) -> TokenStream {
    if raw.eq_ignore_ascii_case("auto") {
        quote! { #gu::Auto }
    } else if raw.eq_ignore_ascii_case("min-content") {
        quote! { #gu::MinContent }
    } else if raw.eq_ignore_ascii_case("max-content") {
        quote! { #gu::MaxContent }
    } else if let Some(inner) = strip_fn_ci(raw, "min")
        && let Some((a, b)) = split_top_level_comma(inner)
        && let (Some(la), Some(lb)) = (parse_track_length(a.trim()), parse_track_length(b.trim()))
    {
        quote! { #gu::Min(#la, #lb) }
    } else if let Some(inner) = strip_fn_ci(raw, "max")
        && let Some((a, b)) = split_top_level_comma(inner)
        && let (Some(la), Some(lb)) = (parse_track_length(a.trim()), parse_track_length(b.trim()))
    {
        quote! { #gu::Max(#la, #lb) }
    } else if let Some(n) = parse_non_neg_suffix(raw, "fr") {
        quote! { #gu::Fr(#n) }
    } else if let Some(n) = parse_non_neg_suffix(raw, "%") {
        quote! { #gu::Percent(#n) }
    } else if let Some(px) = parse_px_like(raw) {
        quote! { #gu::Px(#px) }
    } else {
        quote! { #gu::Auto }
    }
}

fn parse_track_length(raw: &str) -> Option<TokenStream> {
    let l = quote! { ::nativeview_style::__macro_support::Length };
    if let Some(n) = parse_non_neg_suffix(raw, "%") {
        return Some(quote! { #l::percent(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "vw")
        .or_else(|| parse_non_neg_suffix(raw, "dvw"))
        .or_else(|| parse_non_neg_suffix(raw, "svw"))
        .or_else(|| parse_non_neg_suffix(raw, "lvw"))
    {
        return Some(quote! { #l::vw(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "vh") {
        return Some(quote! { #l::vh(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "dvh") {
        return Some(quote! { #l::dvh(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "svh") {
        return Some(quote! { #l::svh(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "lvh") {
        return Some(quote! { #l::lvh(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "vmin") {
        return Some(quote! { #l::vmin(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "vmax") {
        return Some(quote! { #l::vmax(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "cqw") {
        return Some(quote! { #l::cqw(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "cqh") {
        return Some(quote! { #l::cqh(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "cqi") {
        return Some(quote! { #l::cqi(#n) });
    }
    if let Some(n) = parse_non_neg_suffix(raw, "cqb") {
        return Some(quote! { #l::cqb(#n) });
    }
    parse_px_like(raw).map(|px| quote! { #l::points(#px) })
}

fn parse_non_neg_suffix(raw: &str, suffix: &str) -> Option<f32> {
    let v = raw.strip_suffix(suffix)?.trim().parse::<f32>().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}

fn parse_px_like(raw: &str) -> Option<f32> {
    if raw == "0" {
        return Some(0.0);
    }
    if let Some(v) = parse_non_neg_suffix(raw, "px") {
        return Some(v);
    }
    if let Some(v) = parse_non_neg_suffix(raw, "rem").or_else(|| parse_non_neg_suffix(raw, "em")) {
        return Some(v * 16.0);
    }
    parse_non_neg_suffix(raw, "ch").map(|v| v * 8.0)
}

fn strip_fn_ci<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    if s.len() < name.len() + 2 || !s.get(..name.len())?.eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = s.get(name.len()..)?.strip_prefix('(')?;
    rest.strip_suffix(')')
}

fn split_top_level_comma(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => return Some((&s[..i], &s[i + 1..])),
            _ => {}
        }
    }
    None
}

fn split_top_level_tracks(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b' ' | b'\t' | b'_' if depth == 0 => {
                let seg = s[start..i].trim();
                if !seg.is_empty() {
                    out.push(seg);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}
