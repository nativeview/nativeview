//! Canonical token normalization, value-erased signatures, and built-slot inspection helpers
//! for [`super::matching`] and [`super::emit`].

use nativeview_view_syntax::{
    ByteSpan, ElementNode, Lex, NodeClass, ViewBlock, ViewNode, classify_node,
};

use crate::live::Slot;
use crate::source::Source;

use super::super::identity::{ElementId, ElementMap};
use super::super::tree::ViewNodeKind;

pub(super) fn span_was_compiled_slot(
    built_lex: &Lex<'_>,
    built_map: &ElementMap,
    eid: ElementId,
) -> bool {
    let Some(tid) = built_map.node_of(eid) else {
        return false;
    };
    let Some(tn) = built_map.forest().get(tid) else {
        return false;
    };
    match tn.kind {
        ViewNodeKind::Expr | ViewNodeKind::If | ViewNodeKind::Match | ViewNodeKind::For => true,
        ViewNodeKind::Element | ViewNodeKind::TextLit => {
            let Some(site) = built_map.forest().sites().get(tn.site_index) else {
                return true;
            };
            find_view_node_by_span(&site.block, tn.span).is_none_or(|vn| {
                matches!(
                    classify_node(vn, built_lex),
                    NodeClass::DynamicSlot | NodeClass::OpenSlotNode { .. }
                )
            })
        }
    }
}

fn find_view_node_by_span(block: &ViewBlock, target: ByteSpan) -> Option<&ViewNode> {
    for child in &block.children {
        if child.span() == target {
            return Some(child);
        }
        match child {
            ViewNode::Element(el) => {
                if let Some(ref cb) = el.children
                    && let Some(found) = find_view_node_by_span(cb, target)
                {
                    return Some(found);
                }
            }
            ViewNode::If(i) => {
                for b in &i.branches {
                    if let Some(found) = find_view_node_by_span(&b.body, target) {
                        return Some(found);
                    }
                }
                if let Some(ref eb) = i.else_branch
                    && let Some(found) = find_view_node_by_span(eb, target)
                {
                    return Some(found);
                }
            }
            ViewNode::Match(m) => {
                for arm in &m.arms {
                    if let Some(found) = find_view_node_by_span(&arm.body, target) {
                        return Some(found);
                    }
                }
            }
            ViewNode::For(f) => {
                if let Some(found) = find_view_node_by_span(&f.body, target) {
                    return Some(found);
                }
            }
            ViewNode::TextLit(_) | ViewNode::Expr(_) => {}
        }
    }
    None
}

pub(super) fn node_meta(
    map: &ElementMap,
    span: ByteSpan,
    node: &ViewNode,
) -> (ViewNodeKind, Option<String>, Option<String>, Option<String>) {
    if let Some(tid) = map.forest().node_by_span(span)
        && let Some(tn) = map.forest().get(tid)
    {
        return (
            tn.kind,
            tn.tag.clone(),
            tn.test_id.clone(),
            tn.static_text.clone(),
        );
    }
    match node {
        ViewNode::Element(el) => (
            ViewNodeKind::Element,
            Some(el.path_segments.join("::")),
            None,
            None,
        ),
        ViewNode::TextLit(l) => (
            ViewNodeKind::TextLit,
            None,
            None,
            l.analysis.as_static().map(str::to_owned),
        ),
        ViewNode::Expr(_) => (ViewNodeKind::Expr, None, None, None),
        ViewNode::If(_) => (ViewNodeKind::If, None, None, None),
        ViewNode::Match(_) => (ViewNodeKind::Match, None, None, None),
        ViewNode::For(_) => (ViewNodeKind::For, None, None, None),
    }
}

pub(super) fn normalized_node_tokens(lex: &Lex<'_>, node: &ViewNode) -> String {
    match node {
        ViewNode::Element(el) => {
            normalize_range(lex, ByteSpan::new(el.span.start, element_header_end(el)))
        }
        ViewNode::If(i) => {
            let mut s = String::from("if ");
            for (idx, b) in i.branches.iter().enumerate() {
                if idx > 0 {
                    s.push_str(" | ");
                }
                match &b.cond {
                    nativeview_view_syntax::IfCond::Expr(e) => {
                        s.push_str(&normalize_range(lex, e.span));
                    }
                    nativeview_view_syntax::IfCond::Let { pat, expr } => {
                        s.push_str("let ");
                        s.push_str(&normalize_range(lex, pat.span));
                        s.push('=');
                        s.push_str(&normalize_range(lex, expr.span));
                    }
                    nativeview_view_syntax::IfCond::LetChain(e) => {
                        s.push_str(&normalize_range(lex, e.span));
                    }
                }
            }
            if i.else_branch.is_some() {
                s.push_str(" else");
            }
            s
        }
        ViewNode::Match(m) => {
            let mut s = format!("match {}", normalize_range(lex, m.scrutinee.span));
            for arm in &m.arms {
                s.push_str(" | ");
                s.push_str(&normalize_range(lex, arm.pat.span));
                if let Some(ref g) = arm.guard {
                    s.push_str(" if ");
                    s.push_str(&normalize_range(lex, g.span));
                }
            }
            s
        }
        ViewNode::For(f) => {
            let mut s = format!(
                "for {} in {}",
                normalize_range(lex, f.pat.span),
                normalize_range(lex, f.iter.span)
            );
            if let Some(ref k) = f.key {
                s.push_str(" key ");
                s.push_str(&normalize_range(lex, k.span));
            }
            s
        }
        ViewNode::TextLit(l) => normalize_range(lex, l.span),
        ViewNode::Expr(e) => normalize_range(lex, e.span),
    }
}

pub(super) fn value_erased_signature(
    source: &Source<'_>,
    slots: &[Slot],
    node: &ViewNode,
) -> String {
    let header_span = match node {
        ViewNode::Element(el) => ByteSpan::new(el.span.start, element_header_end(el)),
        ViewNode::If(_) | ViewNode::Match(_) | ViewNode::For(_) => {
            return normalized_node_tokens(&source.lex, node);
        }
        ViewNode::TextLit(_) => return "<TEXT>".to_owned(),
        ViewNode::Expr(e) => e.span,
    };
    let lex = &source.lex;
    let start_tok = source.token_from(header_span.start);
    let end_tok = source.token_from(header_span.end);
    let mut slot_idx = slots.partition_point(|s| s.span().start < header_span.start);
    let mut tok = start_tok;
    let mut out = String::new();
    while tok < end_tok {
        let t_start = lex.tokens[tok].start;
        if slot_idx < slots.len()
            && slots[slot_idx].span().start <= t_start
            && slots[slot_idx].span().end <= header_span.end
        {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(match slots[slot_idx] {
                Slot::Class(_) => "<CLASS>",
                Slot::Calls { .. } => "<CALLS>",
                Slot::Text { .. } => "<TEXT>",
                Slot::Value { .. } => "<VALUE>",
            });
            tok = source.token_from(slots[slot_idx].span().end);
            slot_idx += 1;
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(lex.text(tok));
        tok += 1;
    }
    out
}

#[inline]
pub(super) fn element_header_end(el: &ElementNode) -> usize {
    el.args_span.unwrap_or(el.tag_span).end
}

pub(super) fn normalize_range(lex: &Lex<'_>, span: ByteSpan) -> String {
    let start_tok = lex.tokens.partition_point(|t| t.start < span.start);
    let end_tok = lex.tokens.partition_point(|t| t.start < span.end);
    let mut out = String::new();
    for idx in start_tok..end_tok {
        if lex.tokens[idx].end > span.end {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(lex.text(idx));
    }
    out
}
