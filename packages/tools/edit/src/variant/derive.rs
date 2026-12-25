//! First-variant derivation: converts a component's class literals into a new `recipe!`.

use std::collections::BTreeSet;
use std::path::Path;

use nativeview_view_syntax::{is_macro_rules_at, is_rust_keyword, ByteSpan, Lex, ViewArg};

use super::closures::{closure_borrows_shared_outer, find_closures_in_body};
use super::tw_import::{file_has_remaining_tw_macro, plan_recipe_and_tw_imports};
use super::{
    component_bound_names, declared_type_names, detect_newline, generated_enum_name,
    insert_variant_prop_change, line_indent, ComponentFn, SharedStyle,
};
use crate::change::{display_position, Change};
use crate::edit::EditError;
use crate::project::Project;
use crate::source::{first_line, Source};

pub(crate) struct FirstVariantPlan {
    pub(crate) recipe: String,
    pub(crate) axis: String,
    pub(crate) enum_name: String,
    pub(crate) changes: Vec<Change>,
    pub(crate) shared: Vec<SharedStyle>,
}

struct CollectedLiteral {
    /// Byte span replaced in source (`"..."` for `class: "..."`, or `tw!("...")` for `tw!`).
    replace_span: ByteSpan,
    /// Exact raw Rust string literal (`"p-4 gap-2"` or `r#"..."#`).
    raw_lit: String,
    /// Preferred human-readable slot name hint.
    hint: String,
}

/// Plans all byte-exact changes to derive the first variant (`Default` + `variant_name`) for
/// `comp` when `comp` does not yet use a `recipe!`.
pub(crate) fn plan_first_variant(
    project: &Project,
    def_path: &Path,
    lex: &Lex<'_>,
    comp: &ComponentFn,
    variant_name: &str,
) -> Result<FirstVariantPlan, EditError> {
    if variant_name == "Default" {
        return Err(EditError::Variant(
            "`Default` is already used as the baseline variant; choose another name".into(),
        ));
    }
    let source = Source::new(*lex);
    let literals = collect_class_literals(&source, comp);
    if literals.is_empty() {
        return Err(EditError::Variant(format!(
            "component `{}` has no class literals to move into a variant recipe",
            comp.name
        )));
    }
    let shared = collect_shared_styles(lex, comp);

    let recipe_name = format!("{}Recipe", comp.name);
    let existing_types = declared_type_names(lex);
    for generated in [
        recipe_name.clone(),
        format!("{recipe_name}Props"),
        format!("{recipe_name}Slots"),
        format!("{recipe_name}Resolved"),
    ] {
        if existing_types.contains(&generated) {
            return Err(EditError::Variant(format!(
                "type `{generated}` already exists in this file; rename it before deriving a variant"
            )));
        }
    }

    let bound = component_bound_names(lex, comp);
    let is_axis_available = |cand: &str| {
        !bound.contains(cand) && !existing_types.contains(&generated_enum_name(&recipe_name, cand))
    };
    let axis = if is_axis_available("variant") {
        "variant".to_owned()
    } else if is_axis_available("look") {
        "look".to_owned()
    } else {
        let mut idx = 2usize;
        loop {
            let cand = format!("style_variant_{idx}");
            if is_axis_available(&cand) {
                break cand;
            }
            idx += 1;
        }
    };
    let binding = if !bound.contains("look") && axis != "look" {
        "look".to_owned()
    } else if !bound.contains("recipe_look") && axis != "recipe_look" {
        "recipe_look".to_owned()
    } else {
        let mut idx = 2usize;
        loop {
            let cand = format!("recipe_look_{idx}");
            if !bound.contains(&cand) && axis != cand {
                break cand;
            }
            idx += 1;
        }
    };

    let enum_name = generated_enum_name(&recipe_name, &axis);
    let slot_names = assign_slot_names(&literals);

    let mut changes: Vec<Change> = Vec::new();
    let replaced_spans: Vec<ByteSpan> = literals.iter().map(|l| l.replace_span).collect();
    let remove_tw = !file_has_remaining_tw_macro(lex, &replaced_spans);
    changes.extend(plan_recipe_and_tw_imports(project, def_path, lex, comp.item_start, remove_tw));

    let nl = detect_newline(lex.src);
    let indent = line_indent(lex.src, comp.item_start);
    let recipe_text = format_new_recipe(
        &comp.vis_prefix,
        &recipe_name,
        &axis,
        variant_name,
        &slot_names,
        &literals,
        indent,
        nl,
    );
    changes.push(Change::new(comp.item_start..comp.item_start, recipe_text));
    changes.push(insert_variant_prop_change(lex, comp, &axis, &enum_name));

    let body_open_end = lex.tokens[comp.body_open].end;
    let body_close_start = lex.tokens[comp.body_close].start;
    let is_single_line_body = !lex.src[body_open_end..body_close_start].contains('\n');
    let props_init = if is_single_line_body {
        format!(" let {binding} = {recipe_name}Props {{ {axis} }};")
    } else {
        let body_indent = if comp.body_open + 1 < comp.body_close
            && lex.src[body_open_end..lex.tokens[comp.body_open + 1].start].contains('\n')
        {
            line_indent(lex.src, lex.tokens[comp.body_open + 1].start).to_owned()
        } else {
            format!("{indent}    ")
        };
        format!("{nl}{body_indent}let {binding} = {recipe_name}Props {{ {axis} }};")
    };
    changes.push(Change::new(body_open_end..body_open_end, props_init));

    let mut replaced_offsets = Vec::with_capacity(literals.len());
    for (lit, slot) in literals.iter().zip(&slot_names) {
        replaced_offsets.push(lit.replace_span.start);
        changes.push(Change::new(
            lit.replace_span.start..lit.replace_span.end,
            format!("{recipe_name}.{slot}({binding})"),
        ));
    }

    let closures = find_closures_in_body(lex, comp.body_open + 1, comp.body_close);
    let mut added_moves: BTreeSet<usize> = BTreeSet::new();
    for closure in &closures {
        if closure.is_move || closure.is_iterator_adaptor {
            continue;
        }
        let encloses_replacement = replaced_offsets
            .iter()
            .any(|&off| off >= closure.body_start && off < closure.body_end);
        if encloses_replacement
            && !closure_borrows_shared_outer(lex, comp, closure, &closures)
            && added_moves.insert(closure.pipe_start)
        {
            changes.push(Change::new(closure.pipe_start..closure.pipe_start, "move "));
        }
    }

    Ok(FirstVariantPlan { recipe: recipe_name, axis, enum_name, changes, shared })
}

fn collect_class_literals(source: &Source<'_>, comp: &ComponentFn) -> Vec<CollectedLiteral> {
    let lex = &source.lex;
    let body_start = lex.tokens[comp.body_open].end;
    let body_end = lex.tokens[comp.body_close].start;
    let excluded = nested_item_spans(lex, comp.body_open + 1, comp.body_close);
    let is_excluded = |off: usize| excluded.iter().any(|s| off >= s.start && off < s.end);

    let mut collected: Vec<CollectedLiteral> = Vec::new();
    let mut body_elements: Vec<_> = source
        .elements
        .iter()
        .filter(|e| {
            e.tag_span.start >= body_start
                && e.tag_span.end <= body_end
                && !is_excluded(e.tag_span.start)
        })
        .collect();
    body_elements.sort_by_key(|e| e.tag_span.start);
    let first_elem_start = body_elements.first().map(|e| e.tag_span.start);

    let mut class_arg_hints: Vec<(ByteSpan, &nativeview_view_syntax::ElementNode, bool)> = Vec::new();
    for elem in body_elements {
        let is_outermost = first_elem_start == Some(elem.tag_span.start);
        for arg in elem.args.iter().flatten() {
            if let ViewArg::Named { name, value, .. } = arg
                && name == "class"
            {
                if source.string_in(value.span).is_ok() {
                    let raw_lit = value.span.slice(lex.src).to_owned();
                    let hint = element_slot_hint(source, elem, is_outermost, &raw_lit);
                    collected.push(CollectedLiteral { replace_span: value.span, raw_lit, hint });
                } else {
                    class_arg_hints.push((value.span, elem, is_outermost));
                }
            }
        }
    }

    let mut i = comp.body_open + 1;
    while i < comp.body_close {
        if let Some(behind) = is_macro_rules_at(lex, i, comp.body_close) {
            i = behind;
            continue;
        }
        if is_excluded(lex.tokens[i].start) {
            i += 1;
            continue;
        }
        if let Some((call_span, lit_span, next_i)) = match_tw_macro(lex, i, comp.body_close) {
            let raw_lit = lit_span.slice(lex.src).to_owned();
            let hint = class_arg_hints
                .iter()
                .find(|(span, _, _)| call_span.start >= span.start && call_span.end <= span.end)
                .map(|(_, elem, is_outermost)| {
                    element_slot_hint(source, elem, *is_outermost, &raw_lit)
                })
                .unwrap_or_else(|| tw_context_hint(lex, comp.body_open + 1, i));
            collected.push(CollectedLiteral { replace_span: call_span, raw_lit, hint });
            i = next_i;
            continue;
        }
        i += 1;
    }

    collected.sort_by_key(|c| c.replace_span.start);
    let mut last_end = 0usize;
    collected.retain(|c| {
        let keep = c.replace_span.start >= last_end;
        if keep {
            last_end = c.replace_span.end;
        }
        keep
    });
    collected
}

fn match_tw_macro(lex: &Lex<'_>, start: usize, end: usize) -> Option<(ByteSpan, ByteSpan, usize)> {
    let mut cur = start;
    if cur + 1 < end && lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
        cur += 2;
    }
    let mut last_ident;
    loop {
        let id = lex.ident(cur)?;
        last_ident = id;
        cur += 1;
        if cur + 1 < end && lex.is_punct(cur, b':') && lex.is_punct(cur + 1, b':') {
            cur += 2;
        } else {
            break;
        }
    }
    if last_ident != "tw" {
        return None;
    }
    if cur + 2 >= end || !lex.is_punct(cur, b'!') {
        return None;
    }
    if !matches!(lex.punct_byte(cur + 1), Some(b'(' | b'[' | b'{')) {
        return None;
    }
    let open = cur + 1;
    let close = lex.close(open);
    if close == open + 2 && lex.is_string_lit(open + 1) {
        let call_span = ByteSpan::new(lex.tokens[start].start, lex.tokens[close].end);
        let lit_span = lex.span(open + 1);
        return Some((call_span, lit_span, close + 1));
    }
    None
}

/// Collects style expressions inside `comp` that stay shared across variants:
/// `TypedStyle` builder chains, `style:`/`nv_style:` args, non-literal/non-`tw!` `class:` args,
/// and `const` `StyleSpec`/`TypedStyle` items.
pub(crate) fn collect_shared_styles(lex: &Lex<'_>, comp: &ComponentFn) -> Vec<SharedStyle> {
    let source = Source::new(*lex);
    let body_start = lex.tokens[comp.body_open].end;
    let body_end = lex.tokens[comp.body_close].start;
    let mut out: Vec<(usize, String)> = Vec::new();

    for elem in &source.elements {
        if elem.tag_span.start < body_start || elem.tag_span.end > body_end {
            continue;
        }
        for arg in elem.args.iter().flatten() {
            let ViewArg::Named { name, value, .. } = arg else { continue };
            match name.as_str() {
                "style" | "nv_style" => {
                    out.push((value.span.start, first_line(value.span.slice(lex.src))));
                }
                "class" => {
                    if source.string_in(value.span).is_ok() {
                        continue;
                    }
                    let expr_text = value.span.slice(lex.src);
                    if !is_pure_tw_or_recipe_expr(lex, value.span) {
                        out.push((value.span.start, first_line(expr_text)));
                    }
                }
                _ => {}
            }
        }
    }

    let mut i = comp.body_open + 1;
    while i < comp.body_close {
        if lex.is_ident(i, "TypedStyle")
            && i + 5 < comp.body_close
            && lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b':')
            && lex.ident(i + 3).is_some()
            && lex.is_punct(i + 4, b'(')
            && lex.close(i + 4) == i + 5
        {
            let start_off = lex.tokens[i].start;
            let chain_end = source
                .chain(lex.tokens[i + 5].end)
                .last()
                .map_or(lex.tokens[i + 5].end, |m| m.call.args_span.unwrap_or(m.call.path_span).end);
            out.push((start_off, first_line(&lex.src[start_off..chain_end])));
        } else if lex.is_ident(i, "const") && i + 2 < comp.body_close && lex.ident(i + 1).is_some() {
            let start_off = lex.tokens[i].start;
            let mut j = i + 2;
            while j < comp.body_close && !lex.is_punct(j, b';') {
                j = lex.step_over(j);
            }
            let end_off = lex.tokens.get(j).map_or(body_end, |t| t.end);
            let slice = &lex.src[start_off..end_off];
            if slice.contains("StyleSpec") || slice.contains("TypedStyle") || slice.contains("tw!") {
                out.push((start_off, first_line(slice)));
            }
        }
        i += 1;
    }

    out.sort_by_key(|(off, _)| *off);
    let mut deduped: Vec<SharedStyle> = Vec::new();
    let mut seen_offsets: BTreeSet<usize> = BTreeSet::new();
    for (offset, code) in out {
        if !seen_offsets.insert(offset) {
            continue;
        }
        let (line, col) = display_position(lex.src, offset);
        deduped.push(SharedStyle { offset, line, col, code });
    }
    deduped
}

fn is_pure_tw_or_recipe_expr(lex: &Lex<'_>, span: ByteSpan) -> bool {
    let text = span.slice(lex.src).trim();
    if text.contains("Recipe.") || text.contains("slots.") || text.contains("resolved.") {
        return true;
    }
    let start_tok = lex.tokens.partition_point(|t| t.start < span.start);
    let end_tok = lex.tokens.partition_point(|t| t.start < span.end);
    let mut saw_tw = false;
    let mut i = start_tok;
    while i < end_tok {
        if let Some((_, _, next_i)) = match_tw_macro(lex, i, end_tok) {
            saw_tw = true;
            i = next_i;
            continue;
        }
        if let Some(id) = lex.ident(i)
            && i + 1 < end_tok
            && lex.is_punct(i + 1, b'(')
            && id != "cn"
        {
            return false;
        }
        i += 1;
    }
    saw_tw
}

fn nested_item_spans(lex: &Lex<'_>, start: usize, end: usize) -> Vec<ByteSpan> {
    let mut spans = Vec::new();
    let mut i = start;
    while i < end {
        if let Some(behind) = is_macro_rules_at(lex, i, end) {
            spans.push(ByteSpan::new(lex.tokens[i].start, lex.tokens[behind - 1].end));
            i = behind;
            continue;
        }
        if matches!(lex.ident(i), Some("fn" | "struct" | "enum" | "impl" | "mod" | "trait")) {
            let item_start = lex.tokens[i].start;
            let mut j = i + 1;
            while j < end && !lex.is_punct(j, b'{') && !lex.is_punct(j, b';') {
                j = lex.step_over(j);
            }
            if j < end {
                let end_tok = if lex.is_punct(j, b'{') { lex.close(j) } else { j };
                spans.push(ByteSpan::new(item_start, lex.tokens[end_tok].end));
                i = end_tok + 1;
                continue;
            }
        }
        if matches!(lex.ident(i), Some("const" | "static")) && i + 1 < end && lex.ident(i + 1).is_some() {
            let item_start = lex.tokens[i].start;
            let mut j = i + 2;
            while j < end && !lex.is_punct(j, b';') {
                j = lex.step_over(j);
            }
            if j < end {
                spans.push(ByteSpan::new(item_start, lex.tokens[j].end));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    spans
}

fn element_slot_hint(
    source: &Source<'_>,
    elem: &nativeview_view_syntax::ElementNode,
    is_outermost: bool,
    raw_class_lit: &str,
) -> String {
    if is_outermost {
        return "root".to_owned();
    }
    for attr in ["slot", "test_id", "role"] {
        for arg in elem.args.iter().flatten() {
            if let ViewArg::Named { name, value, .. } = arg
                && name == attr
                && let Some(shown) = source.shown(value.span)
                && let Some(clean) = sanitize_slot_ident(&shown)
            {
                return clean;
            }
        }
    }
    let tag = elem.tag_name();
    if tag == "Text" {
        if let Some(ViewArg::Positional { value, .. }) = elem.args.iter().flatten().next() {
            if let Some(shown) = source.shown(value.span)
                && let Some(clean) = sanitize_slot_ident(&shown)
                && clean.len() <= 18
                && !clean.contains('_')
            {
                return clean;
            }
            let raw = value.span.slice(source.src()).trim();
            if let Some(clean) = sanitize_slot_ident(raw)
                && matches!(
                    clean.as_str(),
                    "label"
                        | "title"
                        | "subtitle"
                        | "heading"
                        | "caption"
                        | "value"
                        | "description"
                        | "badge"
                        | "name"
                        | "status"
                        | "meta"
                        | "count"
                        | "delta"
                )
            {
                return clean;
            }
        }
        return "label".to_owned();
    }
    match tag {
        "Icon" | "Svg" | "SvgIcon" | "Graphic" => "icon".to_owned(),
        "Button" | "IconButton" => "button".to_owned(),
        "Input" | "TextArea" => "input".to_owned(),
        "Badge" => "badge".to_owned(),
        "Card" => "card".to_owned(),
        "Avatar" => "avatar".to_owned(),
        "Separator" | "Divider" => "divider".to_owned(),
        "ScrollView" => "scroll".to_owned(),
        "Image" => "image".to_owned(),
        "LeafNode" => "leaf".to_owned(),
        "Node" => node_class_hint(raw_class_lit).to_owned(),
        other => sanitize_slot_ident(&to_snake_case(other)).unwrap_or_else(|| "slot".to_owned()),
    }
}

fn node_class_hint(raw_class_lit: &str) -> &'static str {
    let tokens: Vec<&str> = raw_class_lit.trim_matches('"').split_whitespace().collect();
    if tokens.iter().any(|t| *t == "bg-card" || *t == "bg-popover") {
        "card"
    } else if tokens.iter().any(|t| *t == "rounded-full") {
        "pill"
    } else if tokens.iter().any(|t| *t == "border-b" || *t == "border-t") {
        "bar"
    } else if tokens.iter().any(|t| *t == "grid" || t.starts_with("grid-cols-")) {
        "grid"
    } else if tokens.iter().any(|t| *t == "flex-row") {
        "row"
    } else if tokens.iter().any(|t| *t == "flex-col") {
        "stack"
    } else {
        "panel"
    }
}

fn tw_context_hint(lex: &Lex<'_>, body_start: usize, tw_tok: usize) -> String {
    let mut i = tw_tok;
    let mut depth = 0usize;
    while i > body_start {
        i -= 1;
        match lex.punct_byte(i) {
            Some(b')' | b']' | b'}') => depth += 1,
            Some(b'(' | b'[' | b'{') => depth = depth.saturating_sub(1),
            Some(b';') if depth == 0 => break,
            _ => {}
        }
        if depth == 0 && lex.is_ident(i, "let") {
            let mut j = i + 1;
            if lex.is_ident(j, "mut") {
                j += 1;
            }
            if let Some(id) = lex.ident(j) {
                let stripped = id
                    .strip_suffix("_class")
                    .or_else(|| id.strip_suffix("_classes"))
                    .or_else(|| id.strip_suffix("_style"))
                    .unwrap_or(id);
                if let Some(clean) = sanitize_slot_ident(stripped) {
                    return clean;
                }
            }
            break;
        }
    }
    "slot".to_owned()
}

fn sanitize_slot_ident(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if matches!(ch, '_' | '-' | ' ') && !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_owned();
    if out.is_empty() || !out.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    if is_rust_keyword(&out) || matches!(out.as_str(), "resolve" | "resolve_specs" | "self" | "super" | "crate") {
        return None;
    }
    Some(out)
}

fn to_snake_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for (idx, ch) in s.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if idx > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn assign_slot_names(literals: &[CollectedLiteral]) -> Vec<String> {
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::with_capacity(literals.len());
    for lit in literals {
        let base = if lit.hint.is_empty() { "slot" } else { lit.hint.as_str() };
        let name = if used.insert(base.to_owned()) {
            base.to_owned()
        } else {
            let mut n = 2usize;
            loop {
                let cand = format!("{base}_{n}");
                if used.insert(cand.clone()) {
                    break cand;
                }
                n += 1;
            }
        };
        out.push(name);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn format_new_recipe(
    vis_prefix: &str,
    recipe_name: &str,
    axis: &str,
    variant_name: &str,
    slot_names: &[String],
    literals: &[CollectedLiteral],
    indent: &str,
    nl: &str,
) -> String {
    let mut s = String::new();
    s.push_str(&format!("{indent}recipe! {{{nl}"));
    s.push_str(&format!("{indent}    {vis_prefix}struct {recipe_name} {{{nl}"));
    s.push_str(&format!("{indent}        slots: {{ {} }},{nl}", slot_names.join(", ")));
    s.push_str(&format!("{indent}        variants: {{{nl}"));
    s.push_str(&format!("{indent}            {axis}: {{{nl}"));
    for arm_name in ["Default", variant_name] {
        s.push_str(&format!("{indent}                {arm_name} => {{{nl}"));
        for (slot, lit) in slot_names.iter().zip(literals) {
            s.push_str(&format!("{indent}                    {slot}: {},{nl}", lit.raw_lit));
        }
        s.push_str(&format!("{indent}                }},{nl}"));
    }
    s.push_str(&format!("{indent}            }},{nl}"));
    s.push_str(&format!("{indent}        }},{nl}"));
    s.push_str(&format!("{indent}        default_variants: {{ {axis}: Default }},{nl}"));
    s.push_str(&format!("{indent}    }}{nl}"));
    s.push_str(&format!("{indent}}}{nl}{nl}"));
    s
}
