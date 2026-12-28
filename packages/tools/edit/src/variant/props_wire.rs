//! Wiring `<Recipe>Props` struct literals and builder chains (`::default()...`) across tracked
//! files, and resolving which `#[component]` parameter maps to a recipe's variant axis.

use std::collections::BTreeSet;
use std::ops::Range;

use nativeview_view_syntax::Lex;

use super::component::ComponentFn;
use super::recipe_parse::{ParsedAxis, ParsedRecipe};
use crate::change::Change;

/// Resolves which parameter of `comp` is wired to `axis` on `recipe` (e.g. `fn Btn(kind: BtnVariant)`
/// passing `BtnRecipeProps { variant: kind }` or `BtnRecipeProps::default().variant(kind)` returns
/// `Some("kind")`).
pub(crate) fn resolve_component_axis_prop(
    def_lex: &Lex<'_>,
    comp: &ComponentFn,
    recipe: &ParsedRecipe,
    axis: &ParsedAxis,
    enum_name: &str,
) -> Option<String> {
    let comp_params =
        crate::signature::params(def_lex.src, comp.name_span.start).unwrap_or_default();
    let param_names: BTreeSet<&str> = comp_params.iter().map(|p| p.name.as_str()).collect();
    let props_struct_name = format!("{}Props", recipe.name);

    let mut i = comp.body_open + 1;
    while i + 1 < comp.body_close {
        if def_lex.is_ident(i, &props_struct_name) && def_lex.is_punct(i + 1, b'{') {
            let open = i + 1;
            let close = def_lex.close(open);
            if let Some(expr_ident) = struct_literal_field_ident(def_lex, open, close, &axis.name)
                && param_names.contains(expr_ident.as_str())
            {
                return Some(expr_ident);
            }
            i = close + 1;
            continue;
        }
        if def_lex.is_punct(i, b'.')
            && i + 3 < comp.body_close
            && def_lex.is_ident(i + 1, &axis.name)
            && def_lex.is_punct(i + 2, b'(')
        {
            let open = i + 2;
            let close = def_lex.close(open);
            if close == open + 2
                && let Some(arg_id) = def_lex.ident(open + 1)
                && param_names.contains(arg_id)
            {
                return Some(arg_id.to_owned());
            }
        }
        i += 1;
    }

    let matching_type = find_params_with_type(def_lex, comp, enum_name);
    if matching_type.len() == 1 {
        return matching_type.into_iter().next();
    }

    if param_names.contains(axis.name.as_str()) {
        return Some(axis.name.clone());
    }
    None
}

/// Updates `<Props> { ... }` struct literals (inside `comp_body_range` adding `<axis>`, outside
/// adding `..Default::default()`) AND `<Props>::default()...` builder chains inside
/// `comp_body_range` (adding `.<axis>(<axis>)`). Returns `true` if at least one construction
/// inside `comp_body_range` was wired (or already wired) to `<axis>`.
pub(crate) fn update_props_usages_in_lex(
    lex: &Lex<'_>,
    props_struct_name: &str,
    axis: &str,
    comp_body_range: Option<Range<usize>>,
    out: &mut Vec<Change>,
) -> bool {
    let mut wired_in_comp = false;
    let mut i = 0usize;
    while i + 1 < lex.len() {
        if !lex.is_ident(i, props_struct_name) {
            i += 1;
            continue;
        }
        let in_comp = comp_body_range
            .as_ref()
            .is_some_and(|r| r.contains(&lex.tokens[i].start));

        if in_comp
            && i + 5 < lex.len()
            && lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b':')
            && lex.is_ident(i + 3, "default")
            && lex.is_punct(i + 4, b'(')
            && lex.close(i + 4) == i + 5
        {
            let default_close = i + 5;
            if !method_chain_has_call(lex, default_close + 1, axis) {
                let pos = lex.tokens[default_close].end;
                out.push(Change::new(pos..pos, format!(".{axis}({axis})")));
            }
            wired_in_comp = true;
            i = default_close + 1;
            continue;
        }

        if lex.is_punct(i + 1, b'{') {
            let pstart = path_start_tok(lex, i);
            let tstart = skip_leading_type_modifiers(lex, pstart);
            let preceded_by_arrow =
                tstart >= 2 && lex.is_punct(tstart - 2, b'-') && lex.is_punct(tstart - 1, b'>');
            let open = i + 1;
            let close = lex.close(open);
            let is_for_loop_pat = tstart > 0
                && lex.is_ident(tstart - 1, "for")
                && close + 1 < lex.len()
                && lex.is_ident(close + 1, "in");
            let preceded_by_type_kw = !is_for_loop_pat
                && tstart > 0
                && matches!(
                    lex.ident(tstart - 1),
                    Some(
                        "struct"
                            | "impl"
                            | "trait"
                            | "for"
                            | "where"
                            | "type"
                            | "enum"
                            | "union"
                            | "as"
                    )
                );
            if preceded_by_arrow || preceded_by_type_kw {
                i += 1;
                continue;
            }
            let inside_text = &lex.src[lex.tokens[open].end..lex.tokens[close].start];
            let (has_field, has_rest) = struct_literal_has_field_or_rest(lex, open, close, axis);
            if is_struct_pattern(lex, pstart, close) {
                if !has_rest && !has_field {
                    let close_start = lex.tokens[close].start;
                    if inside_text.trim().is_empty() {
                        out.push(Change::new(close_start..close_start, " .. "));
                    } else {
                        let prev_tok = close - 1;
                        let insert = if lex.is_punct(prev_tok, b',') {
                            " .."
                        } else {
                            ", .."
                        };
                        out.push(Change::new(
                            lex.tokens[prev_tok].end..lex.tokens[prev_tok].end,
                            insert,
                        ));
                    }
                }
                i = close + 1;
                continue;
            }
            if in_comp {
                if !has_field {
                    let pos = lex.tokens[open].end;
                    if inside_text.trim().is_empty() {
                        out.push(Change::new(pos..pos, format!(" {axis} ")));
                    } else {
                        out.push(Change::new(pos..pos, format!(" {axis},")));
                    }
                }
                wired_in_comp = true;
            } else if !has_rest && !has_field {
                let close_start = lex.tokens[close].start;
                if inside_text.trim().is_empty() {
                    out.push(Change::new(
                        close_start..close_start,
                        " ..Default::default() ",
                    ));
                } else {
                    let prev_tok = close - 1;
                    let has_comma = lex.is_punct(prev_tok, b',');
                    let insert = if has_comma {
                        " ..Default::default()"
                    } else {
                        ", ..Default::default()"
                    };
                    out.push(Change::new(
                        lex.tokens[prev_tok].end..lex.tokens[prev_tok].end,
                        insert,
                    ));
                }
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }
    wired_in_comp
}

/// Walks backwards from `ident_tok` over any `seg::` path prefix (including leading `::`) to find
/// the first token of the path expression/type (e.g. `crate::ui::ChipRecipeProps` -> `crate`).
fn path_start_tok(lex: &Lex<'_>, ident_tok: usize) -> usize {
    let mut cur = ident_tok;
    while cur >= 2 && lex.is_punct(cur - 1, b':') && lex.is_punct(cur - 2, b':') {
        if cur >= 3 && lex.ident(cur - 3).is_some() {
            cur -= 3;
        } else {
            cur -= 2;
            break;
        }
    }
    cur
}

/// Walks backwards from `pstart` past leading type modifiers (`&`, `*`, `mut`, `const`, `dyn`,
/// `'lifetime`) so return types such as `-> &'static ChipRecipeProps {` are recognized as types,
/// not struct literals.
fn skip_leading_type_modifiers(lex: &Lex<'_>, pstart: usize) -> usize {
    let mut cur = pstart;
    while cur > 0 {
        let prev = cur - 1;
        if lex.is_punct(prev, b'&')
            || lex.is_punct(prev, b'*')
            || matches!(lex.ident(prev), Some("mut" | "const" | "dyn"))
            || lex.text(prev).starts_with('\'')
        {
            cur = prev;
        } else if prev >= 1 && lex.ident(prev).is_some() && lex.is_punct(prev - 1, b'\'') {
            cur = prev - 1;
        } else {
            break;
        }
    }
    cur
}

/// Returns `true` when `Path { ... }` (spanning `pstart..=close`) sits in a Rust pattern position
/// (`let`, `if let`, `while let`, `match` arm, `for`, function/closure parameter) where rest syntax
/// is `..` rather than struct-update `..Default::default()`.
fn is_struct_pattern(lex: &Lex<'_>, pstart: usize, close: usize) -> bool {
    if is_pattern_context_at(lex, pstart, close) {
        return true;
    }
    // Check if wrapped inside an outer pattern tuple/enum/slice such as `Some(Props { a }) = x`.
    let mut depth = 0usize;
    let mut scan = pstart;
    while scan > 0 {
        scan -= 1;
        match lex.punct_byte(scan) {
            Some(b')' | b']' | b'}') => depth += 1,
            Some(b'(' | b'[') => {
                if depth == 0 {
                    let outer_close = lex.close(scan);
                    let outer_start = if scan > 0 && lex.ident(scan - 1).is_some() {
                        path_start_tok(lex, scan - 1)
                    } else {
                        scan
                    };
                    if is_pattern_context_at(lex, outer_start, outer_close) {
                        return true;
                    }
                } else {
                    depth -= 1;
                }
            }
            Some(b'{') => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            Some(b';') if depth == 0 => break,
            _ => {}
        }
    }
    false
}

fn is_pattern_context_at(lex: &Lex<'_>, start: usize, close: usize) -> bool {
    // Check leading pattern introducers (`let`, `let mut`, `let ref`, `for`, `|` arm/closure).
    let mut back = start;
    while back > 0 {
        if lex.is_punct(back - 1, b'&') {
            back -= 1;
            continue;
        }
        if matches!(lex.ident(back - 1), Some("mut" | "ref")) {
            back -= 1;
            continue;
        }
        if back >= 2 && lex.is_punct(back - 1, b'@') && lex.ident(back - 2).is_some() {
            back -= 2;
            continue;
        }
        break;
    }
    if back > 0 && matches!(lex.ident(back - 1), Some("let" | "for")) {
        return true;
    }

    // Check tokens immediately following `close`.
    let next = close + 1;
    if next >= lex.len() {
        return false;
    }
    if lex.is_punct(next, b'=') {
        // `=` (let binding) or `=>` (match arm), but NOT `==`.
        return !(next + 1 < lex.len() && lex.is_punct(next + 1, b'='));
    }
    if lex.is_punct(next, b':') && !(next + 1 < lex.len() && lex.is_punct(next + 1, b':')) {
        return true;
    }
    if lex.is_punct(next, b'|') && !(next + 1 < lex.len() && lex.is_punct(next + 1, b'|')) {
        return true;
    }
    if matches!(lex.ident(next), Some("in" | "if")) {
        return true;
    }
    false
}

fn find_params_with_type(lex: &Lex<'_>, comp: &ComponentFn, enum_name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = comp.params_open + 1;
    let end = comp.params_close;
    while cur < end {
        while cur + 1 < end && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
            cur = lex.close(cur + 1) + 1;
        }
        if cur < end && lex.is_ident(cur, "mut") {
            cur += 1;
        }
        let Some(pname) = lex.ident(cur) else {
            cur += 1;
            continue;
        };
        cur += 1;
        if cur < end && lex.is_punct(cur, b':') {
            cur += 1;
            let ty_start = cur;
            while cur < end && !lex.is_punct(cur, b',') {
                cur = lex.step_over(cur);
            }
            if ty_start < cur {
                let ty_text = lex.src[lex.tokens[ty_start].start..lex.tokens[cur - 1].end].trim();
                let tail = ty_text.rsplit("::").next().unwrap_or(ty_text).trim();
                if tail == enum_name {
                    out.push(pname.to_owned());
                }
            }
        }
        while cur < end && !lex.is_punct(cur, b',') {
            cur = lex.step_over(cur);
        }
        if cur < end && lex.is_punct(cur, b',') {
            cur += 1;
        }
    }
    out
}

fn method_chain_has_call(lex: &Lex<'_>, start: usize, method: &str) -> bool {
    let mut cur = start;
    while cur + 2 < lex.len() && lex.is_punct(cur, b'.') {
        let Some(name) = lex.ident(cur + 1) else {
            break;
        };
        let mut after_name = cur + 2;
        if after_name + 2 < lex.len()
            && lex.is_punct(after_name, b':')
            && lex.is_punct(after_name + 1, b':')
            && lex.is_punct(after_name + 2, b'<')
        {
            after_name += 3;
            let mut depth = 1usize;
            while after_name < lex.len() && depth > 0 {
                match lex.punct_byte(after_name) {
                    Some(b'<') => depth += 1,
                    Some(b'>') => depth -= 1,
                    _ => {}
                }
                after_name += 1;
            }
        }
        if after_name < lex.len() && lex.is_punct(after_name, b'(') {
            if name == method {
                return true;
            }
            cur = lex.close(after_name) + 1;
        } else {
            break;
        }
    }
    false
}

fn struct_literal_has_field_or_rest(
    lex: &Lex<'_>,
    open: usize,
    close: usize,
    field: &str,
) -> (bool, bool) {
    let mut has_field = false;
    let mut has_rest = false;
    let mut cur = open + 1;
    while cur < close {
        while cur + 1 < close && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
            cur = lex.close(cur + 1) + 1;
        }
        if cur >= close {
            break;
        }
        if cur + 1 < close && lex.is_punct(cur, b'.') && lex.is_punct(cur + 1, b'.') {
            has_rest = true;
            break;
        }
        if let Some(name) = lex.ident(cur) {
            let next = cur + 1;
            let is_named_or_shorthand = next == close
                || lex.is_punct(next, b',')
                || (lex.is_punct(next, b':')
                    && !(next + 1 < close && lex.is_punct(next + 1, b':')));
            if is_named_or_shorthand && name == field {
                has_field = true;
            }
        }
        while cur < close && !lex.is_punct(cur, b',') {
            cur = lex.step_over(cur);
        }
        if cur < close && lex.is_punct(cur, b',') {
            cur += 1;
        }
    }
    (has_field, has_rest)
}

fn struct_literal_field_ident(
    lex: &Lex<'_>,
    open: usize,
    close: usize,
    field: &str,
) -> Option<String> {
    let mut cur = open + 1;
    while cur < close {
        while cur + 1 < close && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
            cur = lex.close(cur + 1) + 1;
        }
        if cur >= close
            || (cur + 1 < close && lex.is_punct(cur, b'.') && lex.is_punct(cur + 1, b'.'))
        {
            break;
        }
        if let Some(name) = lex.ident(cur) {
            let field_start = cur;
            let mut field_end = cur;
            while field_end < close && !lex.is_punct(field_end, b',') {
                field_end = lex.step_over(field_end);
            }
            if name == field {
                if field_start + 1 == field_end {
                    return Some(name.to_owned());
                }
                if field_start + 2 < field_end
                    && lex.is_punct(field_start + 1, b':')
                    && field_start + 3 == field_end
                    && let Some(val_id) = lex.ident(field_start + 2)
                {
                    return Some(val_id.to_owned());
                }
            }
            cur = field_end + usize::from(field_end < close && lex.is_punct(field_end, b','));
            continue;
        }
        cur = lex.step_over(cur);
    }
    None
}
