//! Outer-file tokenization around `view!` macros and benign `use`-import diff verification.

use std::collections::BTreeSet;

use nativeview_view_syntax::{ByteSpan, Lex, ViewBlock, is_macro_rules_at, scan_lex_view_sites};

use crate::source::{Source, first_line};

use super::NeedsBuild;
use super::slots::Slot;

pub(crate) enum OuterItem<'a> {
    Token(&'a str),
    Slot(usize),
    ViewBody(usize),
    UseStmt {
        start_tok: usize,
        semi_tok: usize,
        span: ByteSpan,
    },
}

impl OuterItem<'_> {
    pub(crate) fn code(
        &self,
        source: &Source<'_>,
        all_slots: &[Slot],
        views: &[(ByteSpan, ViewBlock)],
    ) -> String {
        match self {
            Self::Token(t) => (*t).to_owned(),
            Self::Slot(i) => first_line(all_slots[*i].span().slice(source.src())),
            Self::ViewBody(i) => first_line(views[*i].0.slice(source.src())),
            Self::UseStmt { span, .. } => first_line(span.slice(source.src())),
        }
    }
}

pub(crate) fn collect_parsed_views(lex: &Lex<'_>) -> Vec<(ByteSpan, ViewBlock)> {
    let mut sites = Vec::new();
    scan_lex_view_sites(lex, &mut sites);
    sites
        .into_iter()
        .filter_map(|s| s.parse(lex).ok().map(|b| (s.body_span, b)))
        .collect()
}

pub(crate) fn outermost_view_indices(views: &[(ByteSpan, ViewBlock)]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut last_end = 0usize;
    for (idx, (sp, _)) in views.iter().enumerate() {
        if sp.start >= last_end {
            out.push(idx);
            last_end = sp.end;
        }
    }
    out
}

pub(crate) fn outer_items<'a>(
    source: &'a Source<'a>,
    all_slots: &[Slot],
    views: &[(ByteSpan, ViewBlock)],
    outer_views: &[usize],
) -> Vec<OuterItem<'a>> {
    let lex = &source.lex;
    let mut items = Vec::new();
    let mut tok = 0usize;
    let mut slot_i = 0usize;
    let mut view_i = 0usize;
    let mut in_macro_rules_end = 0usize;
    let mut brace_stack: Vec<bool> = Vec::new();

    while tok < lex.len() {
        if tok >= in_macro_rules_end
            && let Some(behind) = is_macro_rules_at(lex, tok, lex.len())
        {
            in_macro_rules_end = behind;
        }
        let start = lex.tokens[tok].start;

        while view_i < outer_views.len() && views[outer_views[view_i]].0.end <= start {
            items.push(OuterItem::ViewBody(outer_views[view_i]));
            view_i += 1;
        }
        if view_i < outer_views.len() {
            let vi = outer_views[view_i];
            let vspan = views[vi].0;
            if vspan.start <= start && start < vspan.end {
                items.push(OuterItem::ViewBody(vi));
                tok = source.token_from(vspan.end);
                while slot_i < all_slots.len() && all_slots[slot_i].span().start < vspan.end {
                    slot_i += 1;
                }
                view_i += 1;
                continue;
            }
            if vspan.start == vspan.end && vspan.start == start {
                items.push(OuterItem::ViewBody(vi));
                view_i += 1;
                continue;
            }
        }

        let in_mod_scope = brace_stack.iter().all(|&is_mod| is_mod);
        if tok >= in_macro_rules_end
            && in_mod_scope
            && lex.is_ident(tok, "use")
            && !(tok + 1 < lex.len() && lex.is_punct(tok + 1, b'<'))
            && !is_pub_preceding(lex, tok)
            && let Some(semi) = find_use_semi(lex, tok + 1)
        {
            let span = ByteSpan::new(lex.tokens[tok].start, lex.tokens[semi].end);
            items.push(OuterItem::UseStmt {
                start_tok: tok,
                semi_tok: semi,
                span,
            });
            while slot_i < all_slots.len() && all_slots[slot_i].span().start < span.end {
                slot_i += 1;
            }
            tok = semi + 1;
            continue;
        }

        if slot_i < all_slots.len() && all_slots[slot_i].span().start <= start {
            let sspan = all_slots[slot_i].span();
            let inside_view = view_i < outer_views.len()
                && sspan.start >= views[outer_views[view_i]].0.start
                && sspan.end <= views[outer_views[view_i]].0.end;
            if !inside_view {
                items.push(OuterItem::Slot(slot_i));
                tok = source.token_from(sspan.end);
                slot_i += 1;
                continue;
            }
            slot_i += 1;
        }

        if lex.is_punct(tok, b'{') {
            let is_mod_brace =
                tok >= 2 && lex.is_ident(tok - 2, "mod") && lex.ident(tok - 1).is_some();
            brace_stack.push(is_mod_brace);
        } else if lex.is_punct(tok, b'}') {
            brace_stack.pop();
        }

        items.push(OuterItem::Token(lex.text(tok)));
        tok += 1;
    }
    while view_i < outer_views.len() {
        items.push(OuterItem::ViewBody(outer_views[view_i]));
        view_i += 1;
    }
    items
}

fn is_pub_preceding(lex: &Lex<'_>, use_tok: usize) -> bool {
    if use_tok == 0 {
        return false;
    }
    if lex.is_ident(use_tok - 1, "pub") {
        return true;
    }
    if lex.is_punct(use_tok - 1, b')') {
        let mut depth = 1usize;
        let mut cur = use_tok - 1;
        while cur > 0 {
            cur -= 1;
            match lex.punct_byte(cur) {
                Some(b')') => depth += 1,
                Some(b'(') => {
                    depth -= 1;
                    if depth == 0 {
                        return cur > 0 && lex.is_ident(cur - 1, "pub");
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn find_use_semi(lex: &Lex<'_>, mut cur: usize) -> Option<usize> {
    while cur < lex.len() {
        if lex.is_punct(cur, b';') {
            return Some(cur);
        }
        if matches!(lex.punct_byte(cur), Some(b'(' | b'[' | b'{')) {
            cur = lex.close(cur) + 1;
        } else {
            cur += 1;
        }
    }
    None
}

pub(crate) fn same_lex_slice(
    a: &Lex<'_>,
    a0: usize,
    a1: usize,
    b: &Lex<'_>,
    b0: usize,
    b1: usize,
) -> bool {
    (a1 - a0) == (b1 - b0) && (a0..a1).zip(b0..b1).all(|(i, j)| a.text(i) == b.text(j))
}

pub(crate) fn diff_use_stmt(
    b_lex: &Lex<'_>,
    bs: usize,
    be: usize,
    n_lex: &Lex<'_>,
    ns: usize,
    ne: usize,
) -> Option<Vec<(String, ByteSpan)>> {
    let b_items = parse_simple_use_items(b_lex, bs + 1, be)?;
    let n_items = parse_simple_use_items(n_lex, ns + 1, ne)?;
    for bi in &b_items {
        if !n_items
            .iter()
            .any(|ni| ni.0 == bi.0 && ni.1 == bi.1 && ni.2 == bi.2)
        {
            return None;
        }
    }
    let mut added = Vec::new();
    for ni in &n_items {
        if !b_items
            .iter()
            .any(|bi| bi.0 == ni.0 && bi.1 == ni.1 && bi.2 == ni.2)
        {
            if ni.1 != ni.2 {
                return None;
            }
            added.push((ni.2.clone(), ni.3));
        }
    }
    Some(added)
}

pub(crate) fn added_only_use_stmt(
    n_lex: &Lex<'_>,
    ns: usize,
    ne: usize,
) -> Option<Vec<(String, ByteSpan)>> {
    let n_items = parse_simple_use_items(n_lex, ns + 1, ne)?;
    if n_items.is_empty() {
        return None;
    }
    let mut added = Vec::with_capacity(n_items.len());
    for (_, orig, local, span) in n_items {
        if orig != local {
            return None;
        }
        added.push((local, span));
    }
    Some(added)
}

type UseLeaf = (Vec<String>, String, String, ByteSpan);

fn parse_simple_use_items(lex: &Lex<'_>, start: usize, semi: usize) -> Option<Vec<UseLeaf>> {
    let mut out = Vec::new();
    let mut prefix = Vec::new();
    collect_simple_use_tree(lex, start, semi, false, &mut prefix, &mut out).then_some(out)
}

fn collect_simple_use_tree(
    lex: &Lex<'_>,
    start: usize,
    end: usize,
    allow_commas: bool,
    prefix: &mut Vec<String>,
    out: &mut Vec<UseLeaf>,
) -> bool {
    let mut cur = start;
    let mut saw_any = false;
    while cur < end {
        let mut item_end = cur;
        while item_end < end && !lex.is_punct(item_end, b',') {
            item_end = lex.step_over(item_end);
        }
        if item_end < end && !allow_commas {
            return false;
        }
        if item_end == cur {
            return false;
        }
        let saved = prefix.len();
        let mut k = cur;
        if k + 1 < item_end && lex.is_punct(k, b':') && lex.is_punct(k + 1, b':') {
            k += 2;
        }
        let mut emitted = false;
        while k < item_end {
            if lex.is_punct(k, b'*') {
                return false;
            }
            if lex.is_punct(k, b'{') {
                let close = lex.close(k);
                if close + 1 != item_end {
                    return false;
                }
                if !collect_simple_use_tree(lex, k + 1, close, true, prefix, out) {
                    return false;
                }
                emitted = true;
                break;
            }
            if let Some(id) = lex.ident(k) {
                if k + 2 < item_end && lex.is_punct(k + 1, b':') && lex.is_punct(k + 2, b':') {
                    prefix.push(id.to_owned());
                    k += 3;
                    continue;
                }
                let (local, leaf_span) = if k + 1 == item_end {
                    (id, lex.span(k))
                } else if k + 3 == item_end
                    && lex.is_ident(k + 1, "as")
                    && let Some(alias) = lex.ident(k + 2)
                {
                    (alias, lex.span(k + 2))
                } else {
                    return false;
                };
                out.push((prefix.clone(), id.to_owned(), local.to_owned(), leaf_span));
                emitted = true;
                break;
            }
            return false;
        }
        prefix.truncate(saved);
        if !emitted {
            return false;
        }
        saw_any = true;
        cur = if item_end < end { item_end + 1 } else { end };
    }
    saw_any
}

/// Verifies every identifier added in `use` statements is referenced EXCLUSIVELY as a
/// `TemplateOp::NewComponent` inside an emitted `Code::Template`.
pub(crate) fn verify_added_use_idents(
    now_lex: &Lex<'_>,
    added_use_idents: &BTreeSet<String>,
    use_spans: &[ByteSpan],
    new_component_names: &BTreeSet<String>,
    new_component_tag_spans: &[ByteSpan],
) -> Result<(), NeedsBuild> {
    for ident in added_use_idents {
        if !new_component_names.contains(ident) {
            return Err(NeedsBuild::new(format!("`{ident}` is new here")));
        }
    }
    if added_use_idents.is_empty() {
        return Ok(());
    }
    for i in 0..now_lex.len() {
        let Some(id) = now_lex.ident(i) else {
            continue;
        };
        if !added_use_idents.contains(id) {
            continue;
        }
        let sp = now_lex.span(i);
        let in_use = use_spans
            .iter()
            .any(|u| sp.start >= u.start && sp.end <= u.end);
        let in_new_comp = new_component_tag_spans
            .iter()
            .any(|t| sp.start >= t.start && sp.end <= t.end);
        if !in_use && !in_new_comp {
            return Err(NeedsBuild::new(format!(
                "`{id}` is referenced outside a live template"
            )));
        }
    }
    Ok(())
}
