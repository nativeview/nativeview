//! Structural `ExtractComponent` operation with `syn::visit::Visit` free-variable analysis,
//! deterministic type resolution, strict `syn::Type` extractability validation, non-`Copy` reuse
//! handling, `#[cfg]` attribute preservation, and atomic single-`Patch` emission.

mod types;

use std::collections::{BTreeMap, BTreeSet};

use nativeview_view_syntax::{
    ByteSpan, InterpPart, Lex, LexTables, StringAnalysis, SyntaxError, Tok, analyze_string_literal,
    is_macro_rules_at, is_rust_keyword,
};

use crate::change::Change;
use crate::edit::EditError;
use crate::variant::copy_analysis::is_known_copy_type;
use crate::variant::{declared_type_names, find_all_components};

use super::StructuralEdit;
use super::format::{
    FocusMark, detect_indent_unit, detect_newline, finalize_edit, line_indent,
    multiline_string_spans, reindent_slice, token_from,
};
use super::free_vars::{
    analyze_free_vars, collect_if_cond_bindings, collect_pat_idents_str, expr_str_mentions_ident,
};
use super::imports::{enclosing_inline_mod, plan_missing_prelude_imports, scope_already_imports};
use super::locate::{
    Ancestor, EnclosingFn, ParsedViewDoc, find_enclosing_fn, is_inside_impl_or_trait,
};
use types::{
    ResolvedType, collect_enclosing_bindings, enclosing_generic_params, is_safe_to_clone_type,
    validate_extractable_type,
};

/// Plans extracting the `view!` subtree at `target_offset` into a new `#[component] fn <name>`
/// placed below the enclosing component/function and replacing the original site with
/// `<name>(arg: arg, ...)` in one atomic [`Patch`](crate::Patch).
pub(crate) fn plan_extract_in(
    src: &str,
    target_offset: usize,
    name: &str,
) -> Result<StructuralEdit, EditError> {
    let tables = LexTables::tokenize(src)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let lex = tables.lex(src);

    validate_component_name(&lex, name)?;

    let doc = ParsedViewDoc::parse(&lex);
    let target = doc.locate(&lex, target_offset).ok_or(EditError::NoCode)?;
    let target_span = target.node.span();
    let scope_span = doc.sites[target.site_idx].macro_span;

    let enclosing = find_enclosing_fn(&lex, target_span.start);

    // Collect enclosing `view!` pattern bindings (`for`, `if let`, `match` arm) whose types cannot
    // be proven statically.
    let mut view_scope_bindings: BTreeMap<String, &'static str> = BTreeMap::new();
    for anc in &target.ancestors {
        let mut bound = BTreeSet::new();
        let kind = match anc {
            Ancestor::For(f) => {
                collect_pat_idents_str(&f.pat.raw, &mut bound);
                "`for` loop"
            }
            Ancestor::If {
                node,
                branch_idx: Some(bi),
            } => {
                collect_if_cond_bindings(&node.branches[*bi].cond, &mut bound);
                "`if let` branch"
            }
            Ancestor::Match { node, arm_idx } => {
                collect_pat_idents_str(&node.arms[*arm_idx].pat.raw, &mut bound);
                "`match` arm"
            }
            Ancestor::Element(_)
            | Ancestor::If {
                branch_idx: None, ..
            } => continue,
        };
        for id in bound {
            view_scope_bindings.insert(id, kind);
        }
    }

    let fn_bindings = match &enclosing {
        Some(efn) => collect_enclosing_bindings(&lex, efn, scope_span.start),
        None => BTreeMap::new(),
    };
    let generic_params = match &enclosing {
        Some(efn) => enclosing_generic_params(&lex, efn),
        None => BTreeSet::new(),
    };

    let mut known_locals: BTreeSet<String> = fn_bindings.keys().cloned().collect();
    known_locals.extend(view_scope_bindings.keys().cloned());

    let analysis = analyze_free_vars(target.node, &known_locals);
    if let Some(bad) = analysis.unparseable_expr {
        return Err(EditError::Structure(format!(
            "cannot extract component: failed to parse expression `{bad}`"
        )));
    }
    if analysis.captures_self {
        return Err(EditError::Structure(
            "cannot extract component: subtree references `self`".into(),
        ));
    }
    if let Some(ref efn) = enclosing
        && is_inside_impl_or_trait(&lex, efn.item_start)
    {
        return Err(EditError::Structure(
            "cannot extract component from a method inside an `impl` or `trait` block".into(),
        ));
    }

    let mut captured: Vec<(String, String)> = Vec::new();
    for var in &analysis.free_vars {
        if analysis.mutably_used.contains(var) {
            return Err(EditError::Structure(format!(
                "cannot extract component: `{var}` is mutably borrowed or assigned"
            )));
        }
        if let Some(kind) = view_scope_bindings.get(var) {
            return Err(EditError::Structure(format!(
                "cannot extract component: free variable `{var}` is bound by an enclosing {kind} whose type cannot be proven"
            )));
        }
        match fn_bindings.get(var) {
            Some(ResolvedType::Known(ty)) => {
                if let Err(why) = validate_extractable_type(ty, &generic_params) {
                    return Err(EditError::Structure(format!(
                        "cannot extract component: `{var}` has non-extractable type `{ty}` ({why})"
                    )));
                }
                captured.push((var.clone(), ty.clone()));
            }
            Some(ResolvedType::Unknown(why)) => {
                return Err(EditError::Structure(format!(
                    "cannot extract component: type of `{var}` cannot be proven ({why})"
                )));
            }
            None => {
                if analysis.called_only.contains(var) {
                    continue;
                }
                return Err(EditError::Structure(format!(
                    "cannot extract component: type of free variable `{var}` cannot be proven (not declared in enclosing function)"
                )));
            }
        }
    }

    let inside_for_loop = target
        .ancestors
        .iter()
        .any(|a| matches!(a, Ancestor::For(_)));
    let mut call_args = Vec::with_capacity(captured.len());
    for (var, ty) in &captured {
        let needs_clone = !is_known_copy_type(ty)
            && (inside_for_loop
                || enclosing
                    .as_ref()
                    .is_some_and(|efn| var_reused_outside(&lex, efn, target_span, var)));
        if needs_clone {
            if !is_safe_to_clone_type(ty) {
                return Err(EditError::Structure(format!(
                    "cannot extract component: non-`Copy` variable `{var}` of type `{ty}` is used elsewhere and cannot be safely cloned"
                )));
            }
            call_args.push(format!("{var}: {var}.clone()"));
        } else {
            call_args.push(format!("{var}: {var}"));
        }
    }

    // Keep outer `#[...]` attributes (e.g. `#[cfg(...)]`) on the call site so conditional
    // compilation guards still protect the captured arguments, and extract only the unattributed
    // node body into the new `#[component]`.
    let body_start = target.node.attrs().last().map_or(target_span.start, |a| {
        let t = token_from(&lex, a.end);
        if t < lex.len() && lex.tokens[t].start < target_span.end {
            lex.tokens[t].start
        } else {
            a.end
        }
    });
    let attrs_prefix = &src[target_span.start..body_start];
    let bare_call = if call_args.is_empty() {
        format!("{name}()")
    } else {
        format!("{name}({})", call_args.join(", "))
    };
    let call_site = format!("{attrs_prefix}{bare_call}");

    let nl = detect_newline(src);
    let indent_unit = detect_indent_unit(src, scope_span);
    let insert_after = enclosing
        .as_ref()
        .map_or(scope_span.end, |efn| lex.tokens[efn.body_close].end);
    let fn_indent = enclosing
        .as_ref()
        .map_or("", |efn| line_indent(src, efn.item_start));
    let body_indent = format!("{fn_indent}{indent_unit}");
    let view_indent = format!("{body_indent}{indent_unit}");

    let ml_spans = multiline_string_spans(&lex);
    let orig_indent = line_indent(src, body_start);
    let body_span = ByteSpan::new(body_start, target_span.end);
    let reindented = reindent_slice(src, body_span, orig_indent, &view_indent, &ml_spans);

    let param_list = captured
        .iter()
        .map(|(v, ty)| format!("{v}: {ty}"))
        .collect::<Vec<_>>()
        .join(", ");

    let new_component = format!(
        "{nl}{nl}{fn_indent}#[component]{nl}{fn_indent}fn {name}({param_list}) -> impl View {{{nl}{body_indent}view! {{{nl}{view_indent}{reindented}{nl}{body_indent}}}{nl}{fn_indent}}}"
    );

    let mut changes = vec![
        Change::new(target_span.start..target_span.end, call_site),
        Change::new(insert_after..insert_after, new_component),
    ];

    // Ensure `#[component]` and `View` are in scope if the file does not already use/import them.
    if let Some(import_ch) = plan_component_prelude_if_needed(&lex, target_span.start) {
        changes.push(import_ch);
    }

    finalize_edit(
        src,
        changes,
        Vec::new(),
        Some(FocusMark::InChange {
            change_idx: 0,
            rel_offset: attrs_prefix.len(),
        }),
    )
}

fn plan_component_prelude_if_needed(lex: &Lex<'_>, target_offset: usize) -> Option<Change> {
    let inline_mod = enclosing_inline_mod(lex, target_offset);
    let (scope_start, scope_end) = inline_mod.map_or((0, lex.len()), |(o, c)| (o + 1, c));
    let scope_byte_start = lex.tokens.get(scope_start).map_or(0, |t| t.start);
    let scope_byte_end = lex.tokens.get(scope_end).map_or(lex.src.len(), |t| t.start);

    let has_component_attr = find_all_components(lex).iter().any(|c| {
        c.item_start >= scope_byte_start
            && c.item_start < scope_byte_end
            && enclosing_inline_mod(lex, c.item_start) == inline_mod
    }) || scope_already_imports(lex, scope_start, scope_end, "component");
    let has_view_in_scope = file_uses_impl_view(lex, scope_start, scope_end)
        || scope_already_imports(lex, scope_start, scope_end, "View");

    let mut needed = Vec::new();
    if !has_view_in_scope {
        needed.push("View");
    }
    if !has_component_attr {
        needed.push("component");
    }
    if needed.is_empty() {
        return None;
    }
    plan_missing_prelude_imports(lex, "nativeview::prelude", &needed, target_offset)
}

fn file_uses_impl_view(lex: &Lex<'_>, start: usize, end: usize) -> bool {
    (start..end.saturating_sub(1)).any(|i| lex.is_ident(i, "impl") && lex.is_ident(i + 1, "View"))
}

fn validate_component_name(lex: &Lex<'_>, name: &str) -> Result<(), EditError> {
    if name.is_empty() {
        return Err(EditError::Structure(
            "component name cannot be empty".into(),
        ));
    }
    if is_rust_keyword(name) || matches!(name, "Self" | "self" | "super" | "crate") {
        return Err(EditError::Structure(format!(
            "`{name}` is a Rust keyword and cannot be a component name"
        )));
    }
    if matches!(name, "Node" | "LeafNode" | "Text") {
        return Err(EditError::Structure(format!(
            "`{name}` collides with a built-in `view!` primitive"
        )));
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(EditError::Structure(
            "component name cannot be empty".into(),
        ));
    };
    if !first.is_ascii_uppercase() || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(EditError::Structure(format!(
            "component name must be a PascalCase Rust identifier (e.g. `HeaderCard`), got `{name}`"
        )));
    }
    if syn::parse_str::<syn::Ident>(name).is_err() {
        return Err(EditError::Structure(format!(
            "`{name}` is not a valid Rust identifier"
        )));
    }
    if declared_type_names(lex).contains(name)
        || find_all_components(lex).iter().any(|c| c.name == name)
        || declared_fn_names(lex).contains(name)
    {
        return Err(EditError::Structure(format!(
            "name `{name}` is already declared in this file"
        )));
    }
    Ok(())
}

fn declared_fn_names(lex: &Lex<'_>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut i = 0usize;
    while i + 1 < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, i, lex.len()) {
            i = behind;
            continue;
        }
        if lex.is_ident(i, "fn")
            && let Some(id) = lex.ident(i + 1)
        {
            names.insert(id.to_owned());
            i += 2;
            continue;
        }
        i += 1;
    }
    names
}

fn var_reused_outside(lex: &Lex<'_>, efn: &EnclosingFn, target_span: ByteSpan, var: &str) -> bool {
    let mut i = efn.body_open + 1;
    while i < efn.body_close {
        let sp = lex.span(i);
        if sp.start >= target_span.start && sp.end <= target_span.end {
            i += 1;
            continue;
        }
        if sp.start < target_span.start && i > efn.body_open && lex.is_ident(i - 1, "let") {
            i += 1;
            continue;
        }
        if sp.start < target_span.start
            && i > efn.body_open + 1
            && lex.is_ident(i - 1, "mut")
            && lex.is_ident(i - 2, "let")
        {
            i += 1;
            continue;
        }
        if lex.is_ident(i, var) {
            let is_field_or_method = i > 0 && lex.is_punct(i - 1, b'.');
            let is_named_label =
                i + 1 < efn.body_close && lex.is_punct(i + 1, b':') && !lex.is_punct(i + 2, b':');
            let is_path_tail = i >= 2 && lex.is_punct(i - 1, b':') && lex.is_punct(i - 2, b':');
            if !is_field_or_method
                && !is_named_label
                && !is_path_tail
                && (sp.start >= target_span.end
                    || is_inside_same_view(lex, target_span.start, sp.start))
            {
                return true;
            }
        }
        if lex.is_string_lit(i)
            && (sp.start >= target_span.end
                || is_inside_same_view(lex, target_span.start, sp.start))
            && string_lit_mentions_ident(lex, i, var)
        {
            return true;
        }
        i += 1;
    }
    false
}

fn string_lit_mentions_ident(lex: &Lex<'_>, tok: usize, var: &str) -> bool {
    let raw = lex.text(tok);
    let is_raw = lex.kind(tok) == Tok::RawStr;
    let Ok(StringAnalysis::Dynamic(dyn_str)) = analyze_string_literal(raw, is_raw) else {
        return false;
    };
    dyn_str.parts.iter().any(|part| match part {
        InterpPart::Expr(slot) => expr_str_mentions_ident(&slot.expr, var),
        InterpPart::Literal(_) => false,
    })
}

fn is_inside_same_view(lex: &Lex<'_>, target_start: usize, candidate_start: usize) -> bool {
    let mut sites = Vec::new();
    nativeview_view_syntax::scan_lex_view_sites(lex, &mut sites);
    sites.iter().any(|s| {
        s.body_span.start <= target_start
            && target_start < s.body_span.end
            && s.body_span.start <= candidate_start
            && candidate_start < s.body_span.end
    })
}
