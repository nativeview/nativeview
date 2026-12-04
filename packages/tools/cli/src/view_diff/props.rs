//! Direct-root `view!` element argument diffing: static `Text("...")` strings, `style:` /
//! `nv_style:` `TypedStyle` / `Style` builder chains, and direct named style/layout/typography
//! props, reusing `rsx_diff`'s attribute registry, const evaluator, and chain scanner.

use nativeview_view_syntax::{
    ElementNode, ExprSpan, StringAnalysis, Tok as ViewTok, ViewArg, analyze_string_literal,
};

use crate::rsx_diff::attrs::{
    AttrSpec, is_test_id_attr, lookup_standalone_attr, lookup_typed_style_arg,
};
use crate::rsx_diff::eval::{TypedAttrValue, evaluate, same_shape};
use crate::rsx_diff::lexer::{Lex as RsxLex, tokenize as rsx_tokenize};
use crate::rsx_diff::typed_style_chain::{ChainArgSpan, scan_typed_style_chain_with_aliases};

use super::diff::DiffCtx;
use super::patch::{ViewAnchorTarget, ViewAttrChange, ViewTextChange};

/// Extracts the static interpolation-free `test_id` literal attached to a direct-root element, if
/// present.
pub(super) fn extract_static_test_id(
    ctx: &DiffCtx<'_>,
    args: Option<&[ViewArg]>,
) -> Option<String> {
    let args = args?;
    for arg in args {
        if let ViewArg::Named { name, value, .. } = arg
            && is_test_id_attr(name)
            && let Some(StringAnalysis::Static(s)) =
                ctx.single_old_string_analysis(value.span).ok().flatten()
            && !s.is_empty()
        {
            return Some(s);
        }
    }
    None
}

/// Diffs arguments on a direct-root patchable element (`Node`, `LeafNode`, `Text`, `Pressable`,
/// `ScrollView`, `Column`, `Row`).
pub(super) fn diff_direct_root_args(
    ctx: &mut DiffCtx<'_>,
    call_idx: usize,
    old_el: &ElementNode,
    new_el: &ElementNode,
) -> Result<(), String> {
    let (old_args, new_args) = match (&old_el.args, &new_el.args) {
        (None, None) => return Ok(()),
        (Some(o), Some(n)) => (o.as_slice(), n.as_slice()),
        _ => {
            return Err(format!(
                "argument list presence changed on `{}` (line {})",
                new_el.tag_name(),
                ctx.new_line(new_el.span.start)
            ));
        }
    };
    if old_args.len() != new_args.len() {
        return Err(format!(
            "argument count changed on `{}` (line {})",
            new_el.tag_name(),
            ctx.new_line(new_el.span.start)
        ));
    }

    // Collect bitmasks of direct named style props so we never emit a `style:` chain edit that is
    // shadowed by a standalone prop (or a standalone prop shadowed by a later standalone prop).
    let mut direct_bits_by_arg: Vec<u64> = Vec::with_capacity(old_args.len());
    let mut all_direct_bits = 0u64;
    for arg in old_args {
        let bits = match arg {
            ViewArg::Named { name, .. } => lookup_view_direct_spec(name).map_or(0, |s| s.bits),
            ViewArg::Positional { .. } => 0,
        };
        direct_bits_by_arg.push(bits);
        all_direct_bits |= bits;
    }

    let ordinal = ctx.ordinal(call_idx);
    let test_id = extract_static_test_id(ctx, Some(old_args));
    let make_target = || ViewAnchorTarget {
        anchor: old_el.anchor,
        ordinal,
        static_ast_path: old_el.path.clone(),
        tag: old_el.tag_name().to_owned(),
        test_id: test_id.clone(),
    };

    for (idx, (old_arg, new_arg)) in old_args.iter().zip(new_args.iter()).enumerate() {
        match (old_arg, new_arg) {
            (
                ViewArg::Positional {
                    attrs: old_attrs,
                    value: old_expr,
                },
                ViewArg::Positional {
                    attrs: new_attrs,
                    value: new_expr,
                },
            ) => {
                if old_attrs.len() != new_attrs.len()
                    || !old_attrs
                        .iter()
                        .zip(new_attrs.iter())
                        .all(|(a, b)| ctx.exprs_token_equal(call_idx, *a, *b))
                {
                    return Err(format!(
                        "argument attribute changed on `{}` (line {})",
                        new_el.tag_name(),
                        ctx.new_line(new_expr.span.start)
                    ));
                }
                if ctx.exprs_token_equal(call_idx, old_expr.span, new_expr.span) {
                    continue;
                }
                if idx == 0 && old_el.tag_name() == "Text" {
                    diff_text_arg(ctx, old_expr, new_expr, make_target())?;
                } else {
                    return Err(format!(
                        "positional argument #{idx} changed on `{}` (line {})",
                        new_el.tag_name(),
                        ctx.new_line(new_expr.span.start)
                    ));
                }
            }
            (
                ViewArg::Named {
                    attrs: old_attrs,
                    name: old_name,
                    value: old_expr,
                    ..
                },
                ViewArg::Named {
                    attrs: new_attrs,
                    name: new_name,
                    value: new_expr,
                    ..
                },
            ) => {
                if old_attrs.len() != new_attrs.len()
                    || !old_attrs
                        .iter()
                        .zip(new_attrs.iter())
                        .all(|(a, b)| ctx.exprs_token_equal(call_idx, *a, *b))
                {
                    return Err(format!(
                        "argument attribute changed on `{}` (line {})",
                        new_el.tag_name(),
                        ctx.new_line(new_expr.span.start)
                    ));
                }
                if old_name != new_name {
                    return Err(format!(
                        "argument name changed `{old_name}` -> `{new_name}` on `{}` (line {})",
                        new_el.tag_name(),
                        ctx.new_line(new_expr.span.start)
                    ));
                }
                if ctx.exprs_token_equal(call_idx, old_expr.span, new_expr.span) {
                    continue;
                }
                if old_el.tag_name() == "Text" && matches!(old_name.as_str(), "text" | "content") {
                    diff_text_arg(ctx, old_expr, new_expr, make_target())?;
                } else if matches!(old_name.as_str(), "style" | "nv_style") {
                    diff_style_chain_arg(
                        ctx,
                        old_expr,
                        new_expr,
                        all_direct_bits,
                        make_target(),
                    )?;
                } else if let Some(base_spec) = lookup_view_direct_spec(old_name) {
                    let later_bits = direct_bits_by_arg[idx + 1..]
                        .iter()
                        .fold(0u64, |acc, &b| acc | b);
                    if (base_spec.bits & later_bits) != 0 {
                        return Err(format!(
                            "prop `{old_name}` is shadowed by a later prop on `{}` (line {})",
                            new_el.tag_name(),
                            ctx.new_line(new_expr.span.start)
                        ));
                    }
                    diff_direct_prop_arg(
                        ctx,
                        old_name,
                        base_spec,
                        old_expr,
                        new_expr,
                        make_target(),
                    )?;
                } else {
                    return Err(format!(
                        "non-patchable prop `{old_name}` changed on `{}` (line {})",
                        new_el.tag_name(),
                        ctx.new_line(new_expr.span.start)
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "argument kind changed on `{}` (line {})",
                    new_el.tag_name(),
                    ctx.new_line(new_el.span.start)
                ));
            }
        }
    }
    Ok(())
}

/// Diffs a static string argument on `Text("...")` / `Text(text: "...")`.
fn diff_text_arg(
    ctx: &mut DiffCtx<'_>,
    old_expr: &ExprSpan,
    new_expr: &ExprSpan,
    target: ViewAnchorTarget,
) -> Result<(), String> {
    let line = ctx.new_line(new_expr.span.start);
    let Some((old_raw, old_is_raw)) = ctx.single_old_string_tok(old_expr.span) else {
        return Err(format!(
            "dynamic `Text` baseline argument changed (line {line})"
        ));
    };
    let Some((new_raw, new_is_raw)) = ctx.single_new_string_tok(new_expr.span) else {
        return Err(format!(
            "dynamic `Text` argument requires Tier-2 rebuild (line {line})"
        ));
    };
    let old_analysis = analyze_string_literal(old_raw, old_is_raw)
        .map_err(|e| format!("invalid baseline `Text` string literal: {e} (line {line})"))?;
    let new_analysis = analyze_string_literal(new_raw, new_is_raw)
        .map_err(|e| format!("invalid `Text` string literal: {e} (line {line})"))?;
    match (old_analysis, new_analysis) {
        (StringAnalysis::Static(old_s), StringAnalysis::Static(new_s)) => {
            if old_s == new_s {
                return Ok(());
            }
            if old_s.is_empty() {
                return Err(format!(
                    "empty static text literal cannot be matched uniquely (line {line})"
                ));
            }
            ctx.patch.text_changes.push(ViewTextChange {
                target,
                old: old_s,
                new: new_s,
            });
            Ok(())
        }
        (StringAnalysis::Dynamic(a), StringAnalysis::Dynamic(b)) if a == b => Ok(()),
        _ => Err(format!(
            "interpolated `Text` string changed (line {line})"
        )),
    }
}

/// Diffs a `style: TypedStyle::...` / `style: Style::...` builder chain argument.
fn diff_style_chain_arg(
    ctx: &mut DiffCtx<'_>,
    old_expr: &ExprSpan,
    new_expr: &ExprSpan,
    direct_prop_bits: u64,
    target: ViewAnchorTarget,
) -> Result<(), String> {
    let line = ctx.new_line(new_expr.span.start);
    let old_tokens = rsx_tokenize(&old_expr.raw)
        .map_err(|e| format!("baseline style expression lex error: {} (line {line})", e.as_str()))?;
    let new_tokens = rsx_tokenize(&new_expr.raw)
        .map_err(|e| format!("style expression lex error: {} (line {line})", e.as_str()))?;
    let old_lex = RsxLex::new(&old_expr.raw, &old_tokens);
    let new_lex = RsxLex::new(&new_expr.raw, &new_tokens);

    let mut old_steps: Vec<(Option<ChainArgSpan>, u64)> = Vec::new();
    let mut new_steps: Vec<(Option<ChainArgSpan>, u64)> = Vec::new();
    if !scan_typed_style_chain_with_aliases(old_lex, 0, old_lex.len(), &mut old_steps, true)
        || !scan_typed_style_chain_with_aliases(new_lex, 0, new_lex.len(), &mut new_steps, true)
    {
        return Err(format!(
            "non-literal or unknown `style` expression changed (line {line})"
        ));
    }

    let old_spans: Vec<ChainArgSpan> = old_steps.into_iter().filter_map(|(s, _)| s).collect();
    let new_spans: Vec<ChainArgSpan> = new_steps.into_iter().filter_map(|(s, _)| s).collect();
    if old_spans.len() != new_spans.len() {
        return Err(format!(
            "`style` builder chain structure changed (line {line})"
        ));
    }

    // Verify every token outside the scanned literal argument spans matches 1:1.
    let mut oi = 0usize;
    let mut ni = 0usize;
    for (o_sp, n_sp) in old_spans.iter().zip(new_spans.iter()) {
        let (os, oe) = (o_sp.start as usize, o_sp.end as usize);
        let (ns, ne) = (n_sp.start as usize, n_sp.end as usize);
        if os - oi != ns - ni || !old_lex.same_range(oi, os, new_lex, ni) {
            return Err(format!(
                "`style` builder chain methods or non-patchable args changed (line {line})"
            ));
        }
        if o_sp.spec.name != n_sp.spec.name {
            return Err(format!(
                "`style` builder chain property changed (`{}` -> `{}`) (line {line})",
                o_sp.spec.name, n_sp.spec.name
            ));
        }
        oi = oe;
        ni = ne;
    }
    if old_lex.len() - oi != new_lex.len() - ni
        || !old_lex.same_range(oi, old_lex.len(), new_lex, ni)
    {
        return Err(format!(
            "`style` builder chain suffix changed (line {line})"
        ));
    }

    for (o_sp, n_sp) in old_spans.iter().zip(new_spans.iter()) {
        let (os, oe) = (o_sp.start as usize, o_sp.end as usize);
        let (ns, ne) = (n_sp.start as usize, n_sp.end as usize);
        if oe - os == ne - ns && old_lex.same_range(os, oe, new_lex, ns) {
            continue;
        }
        if (o_sp.spec.bits & direct_prop_bits) != 0 {
            return Err(format!(
                "`style` property `{}` is shadowed by a direct prop on the same element (line {line})",
                o_sp.spec.name
            ));
        }
        record_typed_attr_change(
            ctx,
            o_sp.spec,
            old_lex,
            (os, oe),
            new_lex,
            (ns, ne),
            target.clone(),
            line,
        )?;
    }
    Ok(())
}

/// Diffs one direct named style/layout/typography prop (`padding: 16.0`, `bg: Rgba::rgb(...)`,
/// `color: ...`, `font_size: 18.0`, `align_items: AlignItems::Center`, etc.).
fn diff_direct_prop_arg(
    ctx: &mut DiffCtx<'_>,
    prop_name: &str,
    base_spec: &'static AttrSpec,
    old_expr: &ExprSpan,
    new_expr: &ExprSpan,
    target: ViewAnchorTarget,
) -> Result<(), String> {
    let line = ctx.new_line(new_expr.span.start);
    let old_tokens = rsx_tokenize(&old_expr.raw)
        .map_err(|e| format!("baseline `{prop_name}` lex error: {} (line {line})", e.as_str()))?;
    let new_tokens = rsx_tokenize(&new_expr.raw)
        .map_err(|e| format!("`{prop_name}` lex error: {} (line {line})", e.as_str()))?;
    let old_lex = RsxLex::new(&old_expr.raw, &old_tokens);
    let new_lex = RsxLex::new(&new_expr.raw, &new_tokens);

    // If a dimension prop (`width`, `height`, `top`, etc.) is given bare float literals (e.g.
    // `width: 120.0` -> `width: 240.0`), promote to the float-accepting pixel spec so both
    // `width: 120.0` and `width: Length::points(120.0)` work cleanly.
    let old_val = evaluate(old_lex, 0, old_lex.len()).map_err(|e| {
        format!(
            "`{prop_name}` baseline value is not a Tier-1 constant: {} (line {line})",
            e.as_str()
        )
    })?;
    let spec = if matches!(old_val, TypedAttrValue::Float(_)) {
        lookup_direct_float_spec(prop_name).unwrap_or(base_spec)
    } else {
        base_spec
    };

    record_typed_attr_change(
        ctx,
        spec,
        old_lex,
        (0, old_lex.len()),
        new_lex,
        (0, new_lex.len()),
        target,
        line,
    )
}

#[allow(clippy::too_many_arguments)]
fn record_typed_attr_change(
    ctx: &mut DiffCtx<'_>,
    spec: &'static AttrSpec,
    old_lex: RsxLex<'_>,
    old_range: (usize, usize),
    new_lex: RsxLex<'_>,
    new_range: (usize, usize),
    target: ViewAnchorTarget,
    line: u32,
) -> Result<(), String> {
    let name = spec.name;
    let old = evaluate(old_lex, old_range.0, old_range.1).map_err(|e| {
        format!(
            "`{name}` baseline value is not a Tier-1 constant: {} (line {line})",
            e.as_str()
        )
    })?;
    let new = evaluate(new_lex, new_range.0, new_range.1).map_err(|e| {
        format!(
            "`{name}` value is not a Tier-1 constant: {} (line {line})",
            e.as_str()
        )
    })?;
    if !same_value_shape(old_lex, old_range, new_lex, new_range, &old) {
        return Err(format!(
            "`{name}` value shape changed ({old} -> {new}); Tier-1 only patches literal values \
             (line {line})"
        ));
    }
    if old == new {
        return Ok(());
    }
    if !spec.accepts_value(&new) {
        return Err(format!("`{name}` does not accept {new} (line {line})"));
    }
    ctx.patch.attr_changes.push(ViewAttrChange {
        target,
        attr: spec,
        old,
        new,
    });
    Ok(())
}

/// Checks constructor-shape preservation while also allowing same-type color constant swaps such as
/// `Rgba::WHITE` -> `Rgba::BLACK` (and `ColorRgba::WHITE` -> `ColorRgba::TRANSPARENT`).
fn same_value_shape(
    old_lex: RsxLex<'_>,
    old_range: (usize, usize),
    new_lex: RsxLex<'_>,
    new_range: (usize, usize),
    old_val: &TypedAttrValue,
) -> bool {
    let is_color_const = matches!(old_val, TypedAttrValue::Rgba { .. })
        && !(old_range.0..old_range.1).any(|i| old_lex.is_punct(i, b'('));
    let leaf_ident = matches!(
        old_val,
        TypedAttrValue::Enum { .. } | TypedAttrValue::ThemeToken(_)
    ) || is_color_const;
    same_shape(old_lex, old_range, new_lex, new_range, leaf_ident)
}

/// Resolves a direct named prop on a direct-root `view!` element to its canonical [`AttrSpec`],
/// reusing `rsx_diff::attrs::lookup_typed_style_arg` and adding idiomatic `view!` prop aliases.
fn lookup_view_direct_spec(name: &str) -> Option<&'static AttrSpec> {
    if let Some(spec) = lookup_typed_style_arg(name, 0) {
        // `border` in `TypedStyle` is a 2-arg method `border(width, color)`; as a single named
        // prop it is ambiguous so leave it unmapped (`border_width` / `border_color` are explicit).
        if name != "border" && name != "padding_xy" && name != "margin_xy" {
            return Some(spec);
        }
    }
    match name {
        "spacing" => lookup_typed_style_arg("gap", 0),
        "background_color" => lookup_typed_style_arg("background", 0),
        "padding_horizontal" => lookup_typed_style_arg("padding_x", 0),
        "padding_vertical" => lookup_typed_style_arg("padding_y", 0),
        "margin_horizontal" => lookup_typed_style_arg("margin_x", 0),
        "margin_vertical" => lookup_typed_style_arg("margin_y", 0),
        "top" => lookup_typed_style_arg("inset_top", 0),
        "right" => lookup_typed_style_arg("inset_right", 0),
        "bottom" => lookup_typed_style_arg("inset_bottom", 0),
        "left" => lookup_typed_style_arg("inset_left", 0),
        _ => lookup_standalone_attr(name),
    }
}

/// Float-accepting pixel [`AttrSpec`] for direct dimension/inset props passed bare float literals
/// (`width: 120.0`, `top: 8.0`).
fn lookup_direct_float_spec(name: &str) -> Option<&'static AttrSpec> {
    match name {
        "width" => lookup_typed_style_arg("width_px", 0),
        "height" => lookup_typed_style_arg("height_px", 0),
        "min_width" => lookup_typed_style_arg("min_width_px", 0),
        "min_height" => lookup_typed_style_arg("min_height_px", 0),
        "max_width" => lookup_typed_style_arg("max_width_px", 0),
        "max_height" => lookup_typed_style_arg("max_height_px", 0),
        "flex_basis" => lookup_typed_style_arg("flex_basis_px", 0),
        "top" | "inset_top" => lookup_typed_style_arg("inset_top_px", 0),
        "right" | "inset_right" => lookup_typed_style_arg("inset_right_px", 0),
        "bottom" | "inset_bottom" => lookup_typed_style_arg("inset_bottom_px", 0),
        "left" | "inset_left" => lookup_typed_style_arg("inset_left_px", 0),
        _ => None,
    }
}

pub(super) fn single_string_token<'a>(
    lex: &'a nativeview_view_syntax::Lex<'a>,
    span: nativeview_view_syntax::ByteSpan,
) -> Option<(&'a str, bool)> {
    let start = lex.tokens.partition_point(|t| t.start < span.start);
    let end = lex.tokens.partition_point(|t| t.end <= span.end);
    if end != start + 1 {
        return None;
    }
    match lex.kind(start) {
        ViewTok::Str => Some((lex.text(start), false)),
        ViewTok::RawStr => Some((lex.text(start), true)),
        _ => None,
    }
}
