//! Cross-scope capture guards for `Move`: both `view!` control-flow scopes (`for`/`if let`/
//! `match`) and intervening Rust scopes across distinct `view!` invocations in the same function.

use std::collections::BTreeSet;

use nativeview_view_syntax::{ByteSpan, Lex};
use syn::{FnArg, ItemFn, Stmt};

use crate::edit::EditError;

use super::super::Placement;
use super::super::free_vars::{
    analyze_free_vars, collect_if_cond_bindings, collect_let_chain_pat_idents,
    collect_pat_idents_str, collect_syn_pat_idents,
};
use super::super::locate::{Ancestor, EnclosingFn, LocatedNode, ParsedViewDoc};

/// Refuses moving `source` out of any enclosing `for`, `if let`, or `match` arm scope whose bound
/// pattern variable(s) appear free in `source`.
pub(super) fn check_cross_scope_captures(
    source: &LocatedNode<'_>,
    dest: &LocatedNode<'_>,
    placement: Placement,
) -> Result<(), EditError> {
    let mut dest_scope_spans: Vec<(ByteSpan, Option<usize>)> = dest
        .ancestors
        .iter()
        .map(|a| (a.span(), ancestor_branch_tag(*a)))
        .collect();
    if matches!(
        placement,
        Placement::InsideFirst | Placement::InsideLast | Placement::InsideAt(_)
    ) {
        dest_scope_spans.push((dest.node.span(), None));
    }

    let mut leaving_bindings: Vec<(String, &'static str)> = Vec::new();
    for anc in &source.ancestors {
        let key = (anc.span(), ancestor_branch_tag(*anc));
        if dest_scope_spans.contains(&key) {
            continue;
        }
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
        for name in bound {
            leaving_bindings.push((name, kind));
        }
    }

    if leaving_bindings.is_empty() {
        return Ok(());
    }

    let known: BTreeSet<String> = leaving_bindings.iter().map(|(n, _)| n.clone()).collect();
    let analysis = analyze_free_vars(source.node, &known);
    let free_set: BTreeSet<&str> = analysis.free_vars.iter().map(String::as_str).collect();
    for (name, kind) in &leaving_bindings {
        if free_set.contains(name.as_str()) {
            return Err(EditError::Structure(format!(
                "cannot move node out of {kind}: references bound variable `{name}`"
            )));
        }
    }
    Ok(())
}

/// Refuses moving `source` across two distinct `view!` invocations inside the same function when
/// `source` references a local/closure/branch binding not provably in scope at `dest`.
pub(super) fn check_cross_site_rust_scopes(
    lex: &Lex<'_>,
    efn: Option<&EnclosingFn>,
    doc: &ParsedViewDoc,
    source: &LocatedNode<'_>,
    dest: &LocatedNode<'_>,
) -> Result<(), EditError> {
    let Some(efn) = efn else {
        return Ok(());
    };
    let src_site = doc.sites[source.site_idx].macro_span.start;
    let dst_site = doc.sites[dest.site_idx].macro_span.start;

    let src_scope = collect_rust_bindings_at_offset(lex, efn, src_site);
    let dst_scope = collect_rust_bindings_at_offset(lex, efn, dst_site);

    let analysis = analyze_free_vars(source.node, &src_scope);
    if let Some(bad) = analysis.unparseable_expr {
        return Err(EditError::Structure(format!(
            "cannot move across `view!` sites: failed to analyze expression `{bad}`"
        )));
    }
    for var in &analysis.free_vars {
        if analysis.called_only.contains(var) && !src_scope.contains(var) {
            continue;
        }
        if !dst_scope.contains(var) {
            return Err(EditError::Structure(format!(
                "cannot move node across `view!` sites: variable `{var}` is not in scope at destination"
            )));
        }
    }
    Ok(())
}

/// Collects every Rust parameter, `let`, `if let`, `while let`, `for`, `match` arm, and closure
/// binding provably in scope at `target_byte` inside `efn`.
fn collect_rust_bindings_at_offset(
    lex: &Lex<'_>,
    efn: &EnclosingFn,
    target_byte: usize,
) -> BTreeSet<String> {
    let mut bound = BTreeSet::new();
    let fn_end = lex.tokens[efn.body_close].end;
    if let Ok(item_fn) = syn::parse_str::<ItemFn>(&lex.src[efn.item_start..fn_end]) {
        for input in &item_fn.sig.inputs {
            if let FnArg::Typed(pt) = input {
                collect_syn_pat_idents(&pt.pat, &mut bound);
            }
        }
    }

    // Collect nested `{ ... }` blocks enclosing `target_byte` from outermost to innermost.
    let mut blocks: Vec<(usize, usize)> = vec![(efn.body_open, efn.body_close)];
    let mut i = efn.body_open + 1;
    while i < efn.body_close {
        if lex.is_punct(i, b'{') {
            let close = lex.close(i);
            if lex.tokens[i].start < target_byte && target_byte < lex.tokens[close].end {
                blocks.push((i, close));
                i += 1;
                continue;
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }

    for (bi, &(b_open, b_close)) in blocks.iter().enumerate() {
        if bi > 0 {
            let parent_start = blocks[bi - 1].0 + 1;
            collect_block_header_bindings(lex, parent_start, b_open, &mut bound);
        }
        let mut k = b_open + 1;
        while k < b_close && lex.tokens[k].start < target_byte {
            if lex.is_punct(k, b'{') {
                k = lex.close(k) + 1;
                continue;
            }
            if lex.is_ident(k, "if") || lex.is_ident(k, "while") {
                k += 1;
                while k < b_close && !lex.is_punct(k, b'{') {
                    k = lex.step_over(k);
                }
                continue;
            }
            if lex.is_ident(k, "let") {
                let mut semi = k + 1;
                while semi < b_close && !lex.is_punct(semi, b';') {
                    semi = lex.step_over(semi);
                }
                if semi < b_close && lex.tokens[semi].end <= target_byte {
                    let stmt_src = &lex.src[lex.tokens[k].start..lex.tokens[semi].end];
                    if let Ok(Stmt::Local(local)) = syn::parse_str::<Stmt>(stmt_src) {
                        collect_syn_pat_idents(&local.pat, &mut bound);
                    }
                    k = semi + 1;
                    continue;
                }
            }
            k += 1;
        }
    }

    let innermost_open = blocks.last().map_or(efn.body_open, |b| b.0);
    let target_tok = lex.tokens.partition_point(|t| t.start < target_byte);
    collect_trailing_closure_bindings(lex, innermost_open + 1, target_tok, &mut bound);

    bound
}

fn collect_block_header_bindings(
    lex: &Lex<'_>,
    parent_start: usize,
    b_open: usize,
    out: &mut BTreeSet<String>,
) {
    let mut hdr = b_open;
    while hdr > parent_start {
        let prev = hdr - 1;
        if lex.is_punct(prev, b';') || lex.is_punct(prev, b'{') || lex.is_punct(prev, b'}') {
            break;
        }
        if matches!(lex.punct_byte(prev), Some(b')' | b']')) {
            let mut d = 1usize;
            let mut c = prev;
            while c > parent_start && d > 0 {
                c -= 1;
                match lex.punct_byte(c) {
                    Some(b')' | b']') => d += 1,
                    Some(b'(' | b'[') => d -= 1,
                    _ => {}
                }
            }
            hdr = c;
            continue;
        }
        hdr = prev;
    }

    if hdr < b_open && (lex.is_ident(hdr, "if") || lex.is_ident(hdr, "while")) {
        let cond_src = &lex.src[lex.tokens[hdr + 1].start..lex.tokens[b_open].start];
        if let Ok(expr) = syn::parse_str::<syn::Expr>(cond_src) {
            collect_let_chain_pat_idents(&expr, out);
        }
    } else if hdr < b_open && lex.is_ident(hdr, "for") {
        let mut in_tok = hdr + 1;
        while in_tok < b_open && !lex.is_ident(in_tok, "in") {
            in_tok = lex.step_over(in_tok);
        }
        if in_tok < b_open && hdr + 1 < in_tok {
            let pat_src = &lex.src[lex.tokens[hdr + 1].start..lex.tokens[in_tok].start];
            collect_pat_idents_str(pat_src, out);
        }
    } else if b_open >= hdr + 2 && lex.is_punct(b_open - 2, b'=') && lex.is_punct(b_open - 1, b'>')
    {
        let mut pat_end = b_open - 2;
        let mut scan = hdr;
        while scan < pat_end {
            if lex.is_ident(scan, "if") {
                pat_end = scan;
                break;
            }
            scan = lex.step_over(scan);
        }
        if hdr < pat_end {
            let pat_src = &lex.src[lex.tokens[hdr].start..lex.tokens[pat_end].start];
            collect_pat_idents_str(pat_src, out);
        }
    }

    collect_trailing_closure_bindings(lex, hdr, b_open, out);
}

fn collect_trailing_closure_bindings(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    out: &mut BTreeSet<String>,
) {
    let mut k = end;
    while k > start {
        k -= 1;
        if lex.is_punct(k, b';') || lex.is_punct(k, b'{') || lex.is_punct(k, b'}') {
            break;
        }
        if lex.is_punct(k, b'|') && !(k > start && lex.is_punct(k - 1, b'|')) {
            let close_bar = k;
            let mut open_bar = close_bar;
            while open_bar > start {
                open_bar -= 1;
                if lex.is_punct(open_bar, b'|') {
                    if open_bar + 1 < close_bar {
                        let params_src =
                            &lex.src[lex.tokens[open_bar + 1].start..lex.tokens[close_bar].start];
                        let closure_stub = format!("|{params_src}| ()");
                        if let Ok(syn::Expr::Closure(cl)) =
                            syn::parse_str::<syn::Expr>(&closure_stub)
                        {
                            for input in &cl.inputs {
                                collect_syn_pat_idents(input, out);
                            }
                        }
                    }
                    return;
                }
            }
            break;
        }
    }
}

fn ancestor_branch_tag(anc: Ancestor<'_>) -> Option<usize> {
    match anc {
        Ancestor::If { branch_idx, .. } => branch_idx,
        Ancestor::Match { arm_idx, .. } => Some(arm_idx),
        Ancestor::Element(_) | Ancestor::For(_) => None,
    }
}
