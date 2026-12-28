//! `#[component]` function discovery, bound-name / type-name collection, and prop insertion.

use std::collections::BTreeSet;

use nativeview_view_syntax::{ByteSpan, Lex, is_macro_rules_at, is_rust_keyword};
use syn::Pat;

use super::closures::{collect_closure_param_names, find_closures_in_body};
use super::{detect_newline, generated_enum_name, line_indent, recipe_parse};
use crate::change::Change;
use crate::edit::EditError;

/// Parsed boundaries of one `#[component] fn ... { ... }` item in source text.
#[derive(Debug, Clone)]
pub(crate) struct ComponentFn {
    /// Byte offset where the outer attributes (including `///` doc comments) begin.
    pub(crate) item_start: usize,
    /// Raw visibility text (`""`, `"pub "`, `"pub(crate) "`, etc.).
    pub(crate) vis_prefix: String,
    /// Function name identifier.
    pub(crate) name: String,
    /// Byte span of the function name identifier.
    pub(crate) name_span: ByteSpan,
    /// Token index of `(` opening the parameter list.
    pub(crate) params_open: usize,
    /// Token index of `)` closing the parameter list.
    pub(crate) params_close: usize,
    /// Token index of `{` opening the function body.
    pub(crate) body_open: usize,
    /// Token index of `}` closing the function body.
    pub(crate) body_close: usize,
}

/// Locates the `#[component]` function at `offset`, refusing macro-generated components clearly.
pub(crate) fn locate_component(lex: &Lex<'_>, offset: usize) -> Result<ComponentFn, EditError> {
    let comps = find_all_components(lex);
    if let Some(comp) = comps.into_iter().find(|c| {
        let header_end = lex.tokens[c.params_open].start;
        offset >= c.item_start && offset <= header_end
    }) {
        return Ok(comp);
    }
    if is_inside_or_at_macro(lex, offset) {
        return Err(EditError::Variant(
            "cannot derive a variant for a macro-generated component".into(),
        ));
    }
    Err(EditError::Variant(
        "no `#[component]` function found at this place".into(),
    ))
}

/// Whether `offset` starts at or sits inside a macro invocation (`foo!(...)`) or `macro_rules!`.
fn is_inside_or_at_macro(lex: &Lex<'_>, offset: usize) -> bool {
    let mut i = 0usize;
    while i < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            let start = lex.tokens[i].start;
            let end = lex.tokens[behind.saturating_sub(1)].end;
            if offset >= start && offset < end {
                return true;
            }
            i = behind;
            continue;
        }
        if lex.ident(i).is_some() {
            let mut end_path = i + 1;
            while end_path + 2 < lex.len()
                && lex.is_punct(end_path, b':')
                && lex.is_punct(end_path + 1, b':')
                && lex.ident(end_path + 2).is_some()
            {
                end_path += 3;
            }
            if end_path + 1 < lex.len()
                && lex.is_punct(end_path, b'!')
                && matches!(lex.punct_byte(end_path + 1), Some(b'(' | b'[' | b'{'))
            {
                let close = lex.close(end_path + 1);
                let start = lex.tokens[i].start;
                let end = lex.tokens[close].end;
                if offset >= start && offset < end {
                    return true;
                }
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    false
}

/// Finds all real (non-macro-generated) `#[component]` functions in `lex` (including inside `mod`).
pub(crate) fn find_all_components(lex: &Lex<'_>) -> Vec<ComponentFn> {
    let mut out = Vec::new();
    scan_items_for_components(lex, 0, lex.len(), &mut out);
    out
}

fn scan_items_for_components(lex: &Lex<'_>, start: usize, end: usize, out: &mut Vec<ComponentFn>) {
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            i = behind;
            continue;
        }
        if lex.ident(i).is_some() {
            let mut p = i + 1;
            while p + 2 < end
                && lex.is_punct(p, b':')
                && lex.is_punct(p + 1, b':')
                && lex.ident(p + 2).is_some()
            {
                p += 3;
            }
            if p + 1 < end
                && lex.is_punct(p, b'!')
                && matches!(lex.punct_byte(p + 1), Some(b'(' | b'[' | b'{'))
            {
                i = lex.close(p + 1) + 1;
                continue;
            }
        }
        if lex.is_ident(i, "mod")
            && i + 2 < end
            && lex.ident(i + 1).is_some()
            && lex.is_punct(i + 2, b'{')
        {
            let close = lex.close(i + 2);
            scan_items_for_components(lex, i + 3, close, out);
            i = close + 1;
            continue;
        }
        if lex.is_punct(i, b'#') && lex.is_punct(i + 1, b'[') {
            let attrs_token = i;
            let mut has_component = false;
            let mut cur = i;
            while cur + 1 < end && lex.is_punct(cur, b'#') && lex.is_punct(cur + 1, b'[') {
                let close = lex.close(cur + 1);
                if is_component_attr(lex, cur + 2, close) {
                    has_component = true;
                }
                cur = close + 1;
            }
            if has_component
                && let Some(comp) = parse_component_after_attrs(lex, attrs_token, cur, end)
            {
                let next_i = comp.body_close + 1;
                out.push(comp);
                i = next_i;
                continue;
            }
            i = cur;
            continue;
        }
        if matches!(lex.punct_byte(i), Some(b'(' | b'[' | b'{')) {
            i = lex.close(i) + 1;
        } else {
            i += 1;
        }
    }
}

/// Returns `true` when the token range `start..end` inside `#[...]` names a `component`
/// attribute (e.g. `#[component]` or `#[nativeview::component(...)]`).
pub fn is_component_attr(lex: &Lex<'_>, start: usize, end: usize) -> bool {
    if start >= end {
        return false;
    }
    let mut cur = start;
    let mut last_ident = None;
    while cur < end {
        if let Some(id) = lex.ident(cur) {
            last_ident = Some(id);
            cur += 1;
            if cur + 1 < end && lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
                cur += 2;
                continue;
            }
        }
        break;
    }
    last_ident == Some("component") && (cur == end || lex.is_punct(cur, b'('))
}

fn parse_component_after_attrs(
    lex: &Lex<'_>,
    attrs_token: usize,
    mut cur: usize,
    end: usize,
) -> Option<ComponentFn> {
    let vis_start = lex.tokens.get(cur)?.start;
    let mut vis_end = vis_start;
    if cur < end && lex.is_ident(cur, "pub") {
        cur += 1;
        if cur < end && lex.is_punct(cur, b'(') {
            cur = lex.close(cur) + 1;
        }
        vis_end = lex.tokens[cur - 1].end;
    }
    let vis_prefix = if vis_end > vis_start {
        format!("{} ", &lex.src[vis_start..vis_end])
    } else {
        String::new()
    };
    while cur < end && matches!(lex.ident(cur), Some("async" | "unsafe" | "const")) {
        cur += 1;
    }
    if cur + 1 >= end || !lex.is_ident(cur, "fn") {
        return None;
    }
    let name_tok = cur + 1;
    let name = lex.ident(name_tok)?.to_owned();
    let name_span = lex.span(name_tok);
    let mut p = name_tok + 1;
    let mut angles = 0usize;
    while p < end {
        match lex.punct_byte(p) {
            Some(b'<') => angles += 1,
            Some(b'>') if p > 0 && !lex.is_punct(p - 1, b'-') => angles = angles.saturating_sub(1),
            Some(b'(') if angles == 0 => break,
            _ => {}
        }
        p = lex.step_over(p);
    }
    if p >= end || !lex.is_punct(p, b'(') {
        return None;
    }
    let params_open = p;
    let params_close = lex.close(params_open);
    let mut b = params_close + 1;
    while b < end && !lex.is_punct(b, b'{') {
        if lex.is_punct(b, b';') {
            return None;
        }
        b = lex.step_over(b);
    }
    if b >= end || !lex.is_punct(b, b'{') {
        return None;
    }
    let body_open = b;
    let body_close = lex.close(body_open);
    let item_start = doc_block_start(lex, attrs_token);
    Some(ComponentFn {
        item_start,
        vis_prefix,
        name,
        name_span,
        params_open,
        params_close,
        body_open,
        body_close,
    })
}

/// Byte offset of the start of any contiguous `///` doc comments directly above `token`, or the
/// start of `token`'s line if none.
pub(crate) fn doc_block_start(lex: &Lex<'_>, token: usize) -> usize {
    let tok_start = lex.tokens[token].start;
    let prev_end = token.checked_sub(1).map_or(0, |i| lex.tokens[i].end);
    let line_start = lex.src[..tok_start].rfind('\n').map_or(0, |i| i + 1);
    if line_start <= prev_end {
        return tok_start;
    }
    let mut start = line_start;
    let mut cursor = line_start;
    while cursor > prev_end {
        let prev_nl = lex.src[..cursor - 1].rfind('\n').map_or(0, |i| i + 1);
        let line = &lex.src[prev_nl..cursor];
        if line.trim_start().starts_with("///") {
            start = prev_nl;
            cursor = prev_nl;
        } else {
            break;
        }
    }
    start
}

/// Collects all parameter names, destructured `let`/`for` bindings, and closure parameter bindings
/// inside `comp` to detect name collisions.
pub(crate) fn component_bound_names(lex: &Lex<'_>, comp: &ComponentFn) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Some(ps) = crate::signature::params(lex.src, comp.name_span.start) {
        names.extend(ps.into_iter().map(|p| p.name));
    }
    let mut i = comp.body_open + 1;
    while i < comp.body_close {
        if lex.is_ident(i, "let") {
            let mut pat_end = i + 1;
            while pat_end < comp.body_close
                && !lex.is_punct(pat_end, b'=')
                && !lex.is_punct(pat_end, b';')
                && !(lex.is_punct(pat_end, b':') && !lex.is_punct(pat_end + 1, b':'))
            {
                pat_end = lex.step_over(pat_end);
            }
            collect_pat_ident_names(lex, i + 1, pat_end, &mut names);
            i = pat_end;
            continue;
        }
        if lex.is_ident(i, "for") {
            let mut pat_end = i + 1;
            while pat_end < comp.body_close && !lex.is_ident(pat_end, "in") {
                pat_end = lex.step_over(pat_end);
            }
            collect_pat_ident_names(lex, i + 1, pat_end, &mut names);
            i = pat_end;
            continue;
        }
        i += 1;
    }
    for closure in find_closures_in_body(lex, comp.body_open + 1, comp.body_close) {
        collect_closure_param_names(
            lex,
            closure.params_toks.0,
            closure.params_toks.1,
            &mut names,
        );
    }
    names
}

/// Extracts all bound variable names from a Rust pattern token range `start..end`.
pub(crate) fn collect_pat_ident_names(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    out: &mut BTreeSet<String>,
) {
    if start >= end {
        return;
    }
    let slice = &lex.src[lex.tokens[start].start..lex.tokens[end - 1].end];
    if let Ok(pat) = syn::parse::Parser::parse_str(Pat::parse_multi_with_leading_vert, slice) {
        collect_syn_pat_idents(&pat, out);
        return;
    }
    for t in start..end {
        if let Some(id) = lex.ident(t)
            && !matches!(id, "mut" | "ref" | "_")
            && !is_rust_keyword(id)
            && !(t + 1 < end && lex.is_punct(t + 1, b':'))
            && !(t >= 2 && lex.is_punct(t - 1, b':') && lex.is_punct(t - 2, b':'))
        {
            out.insert(id.to_owned());
        }
    }
}

fn collect_syn_pat_idents(pat: &Pat, out: &mut BTreeSet<String>) {
    match pat {
        Pat::Ident(pi) => {
            out.insert(pi.ident.to_string());
            if let Some((_, sub)) = &pi.subpat {
                collect_syn_pat_idents(sub, out);
            }
        }
        Pat::Tuple(t) => {
            for e in &t.elems {
                collect_syn_pat_idents(e, out);
            }
        }
        Pat::TupleStruct(ts) => {
            for e in &ts.elems {
                collect_syn_pat_idents(e, out);
            }
        }
        Pat::Struct(st) => {
            for f in &st.fields {
                collect_syn_pat_idents(&f.pat, out);
            }
        }
        Pat::Slice(sl) => {
            for e in &sl.elems {
                collect_syn_pat_idents(e, out);
            }
        }
        Pat::Reference(r) => collect_syn_pat_idents(&r.pat, out),
        Pat::Paren(p) => collect_syn_pat_idents(&p.pat, out),
        Pat::Type(pt) => collect_syn_pat_idents(&pt.pat, out),
        Pat::Or(or) => {
            for c in &or.cases {
                collect_syn_pat_idents(c, out);
            }
        }
        _ => {}
    }
}

/// Collects type names already declared in `lex` (`struct`, `enum`, `type`, `trait`, and
/// `recipe!`-generated structs/enums) so new recipes and generated enums never cause E0428.
pub(crate) fn declared_type_names(lex: &Lex<'_>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut i = 0usize;
    while i + 1 < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if matches!(lex.ident(i), Some("struct" | "enum" | "type" | "trait"))
            && let Some(id) = lex.ident(i + 1)
        {
            names.insert(id.to_owned());
            i += 2;
            continue;
        }
        i += 1;
    }
    for recipe in recipe_parse::parse_recipes(lex) {
        names.insert(recipe.name.clone());
        names.insert(format!("{}Props", recipe.name));
        names.insert(format!("{}Slots", recipe.name));
        names.insert(format!("{}Resolved", recipe.name));
        if let Some(ref vs) = recipe.variants_section {
            for ax in &vs.axes {
                if !ax.is_bool && ax.explicit_ty.is_none() {
                    names.insert(generated_enum_name(&recipe.name, &ax.name));
                }
            }
        }
    }
    names
}

/// Builds a [`Change`] inserting `#[prop(default)] <axis>: <enum_name>` into `comp`'s parameter list.
pub(crate) fn insert_variant_prop_change(
    lex: &Lex<'_>,
    comp: &ComponentFn,
    axis: &str,
    enum_name: &str,
) -> Change {
    let src = lex.src;
    let open = lex.tokens[comp.params_open].end;
    let close = lex.tokens[comp.params_close].start;
    let prop_text = format!("#[prop(default)] {axis}: {enum_name}");
    if comp.params_open + 1 == comp.params_close {
        return Change::new(open..open, prop_text);
    }
    let last_tok = comp.params_close - 1;
    let has_trailing_comma = lex.is_punct(last_tok, b',');
    let last_content_tok = if has_trailing_comma {
        last_tok - 1
    } else {
        last_tok
    };
    let last_end = lex.tokens[last_content_tok].end;
    let between = &src[open..close];
    let is_multiline = between.contains('\n');
    if !is_multiline {
        return if has_trailing_comma {
            Change::new(
                lex.tokens[last_tok].end..lex.tokens[last_tok].end,
                format!(" {prop_text}"),
            )
        } else {
            Change::new(last_end..last_end, format!(", {prop_text}"))
        };
    }
    let nl = detect_newline(src);
    let first_param_start = lex.tokens[comp.params_open + 1].start;
    let indent = line_indent(src, first_param_start);
    if has_trailing_comma {
        let comma_end = lex.tokens[last_tok].end;
        Change::new(comma_end..comma_end, format!("{nl}{indent}{prop_text},"))
    } else {
        Change::new(last_end..last_end, format!(",{nl}{indent}{prop_text}"))
    }
}
