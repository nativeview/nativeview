//! `view!` AST location (parent block, unbraced `match` arm detection, enclosing scopes, and
//! enclosing Rust functions).

use std::collections::BTreeSet;

use nativeview_view_syntax::{
    ByteSpan, ElementNode, ForNode, IfNode, Lex, MatchNode, ViewBlock, ViewNode, is_macro_rules_at,
    scan_lex_view_sites,
};

use crate::variant::find_all_components;

use super::format::token_from;
use super::free_vars::{collect_if_cond_bindings, collect_pat_idents_str};

/// Enclosing Rust function (either `#[component]` or plain `fn`) around a byte offset.
#[derive(Debug, Clone)]
pub(crate) struct EnclosingFn {
    /// Function identifier name.
    #[allow(dead_code)]
    pub(crate) name: String,
    /// Byte offset of the function identifier (usable with [`crate::params`]).
    pub(crate) name_offset: usize,
    /// Byte offset where the item (including outer attributes / doc comments) starts.
    pub(crate) item_start: usize,
    /// Token index of `{` opening the function body.
    pub(crate) body_open: usize,
    /// Token index of `}` closing the function body.
    pub(crate) body_close: usize,
}

/// One parsed `view!` invocation with its delimiter tokens and retained AST.
#[derive(Debug)]
pub(crate) struct ParsedViewSite {
    pub(crate) macro_span: ByteSpan,
    pub(crate) body_span: ByteSpan,
    pub(crate) open_tok: usize,
    pub(crate) close_tok: usize,
    pub(crate) block: ViewBlock,
}

/// Every valid `view!` invocation parsed from a source file.
#[derive(Debug)]
pub(crate) struct ParsedViewDoc {
    pub(crate) sites: Vec<ParsedViewSite>,
}

impl ParsedViewDoc {
    /// Scans and parses every valid `view!` invocation in `lex`.
    pub(crate) fn parse(lex: &Lex<'_>) -> Self {
        let mut raw = Vec::new();
        scan_lex_view_sites(lex, &mut raw);
        let mut sites = Vec::with_capacity(raw.len());
        for site in raw {
            let Ok(block) = site.parse(lex) else {
                continue;
            };
            let close_tok = lex.close(site.open);
            sites.push(ParsedViewSite {
                macro_span: site.macro_span,
                body_span: site.body_span,
                open_tok: site.open,
                close_tok,
                block,
            });
        }
        Self { sites }
    }

    /// Locates the innermost [`ViewNode`] covering `offset` across all `view!` sites.
    pub(crate) fn locate<'a>(&'a self, lex: &Lex<'_>, offset: usize) -> Option<LocatedNode<'a>> {
        let mut best: Option<LocatedNode<'a>> = None;
        for (site_idx, site) in self.sites.iter().enumerate() {
            if offset < site.body_span.start || offset >= site.body_span.end {
                continue;
            }
            let mut ancestors = Vec::new();
            let parent_kind = ParentBlockKind::ViewMacro {
                open_tok: site.open_tok,
                close_tok: site.close_tok,
            };
            if let Some(found) = find_in_block(
                lex,
                site_idx,
                &site.block,
                parent_kind,
                offset,
                &mut ancestors,
            ) {
                let replace = best
                    .as_ref()
                    .is_none_or(|b| found.node.span().len() <= b.node.span().len());
                if replace {
                    best = Some(found);
                }
            }
        }
        best
    }
}

/// Context of the `ViewBlock` immediately containing a located [`ViewNode`].
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) enum ParentBlockKind<'a> {
    /// Top-level `view! { ... }` body.
    ViewMacro { open_tok: usize, close_tok: usize },
    /// `{ ... }` children block of an [`ElementNode`].
    ElementChildren {
        element: &'a ElementNode,
        open_tok: usize,
        close_tok: usize,
    },
    /// `if` or `else if` branch body.
    IfBranch {
        if_node: &'a IfNode,
        branch_idx: usize,
        open_tok: usize,
        close_tok: usize,
    },
    /// `else { ... }` body.
    ElseBranch {
        if_node: &'a IfNode,
        open_tok: usize,
        close_tok: usize,
    },
    /// `match` arm body; `braced` is `None` for bare `Pat => Node(...)` arms.
    MatchArm {
        match_node: &'a MatchNode,
        arm_idx: usize,
        braced: Option<(usize, usize)>,
    },
    /// `for ... { ... }` loop body.
    ForBody {
        for_node: &'a ForNode,
        open_tok: usize,
        close_tok: usize,
    },
}

impl ParentBlockKind<'_> {
    /// Returns `(open_tok, close_tok)` if the parent block has explicit `{ ... }` braces.
    pub(crate) fn braces(self) -> Option<(usize, usize)> {
        match self {
            Self::ViewMacro {
                open_tok,
                close_tok,
            }
            | Self::ElementChildren {
                open_tok,
                close_tok,
                ..
            }
            | Self::IfBranch {
                open_tok,
                close_tok,
                ..
            }
            | Self::ElseBranch {
                open_tok,
                close_tok,
                ..
            }
            | Self::ForBody {
                open_tok,
                close_tok,
                ..
            } => Some((open_tok, close_tok)),
            Self::MatchArm { braced, .. } => braced,
        }
    }
}

/// One enclosing `ViewNode` ancestor on the path from a `view!` root to a located node.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Ancestor<'a> {
    Element(&'a ElementNode),
    If {
        node: &'a IfNode,
        branch_idx: Option<usize>,
    },
    Match {
        node: &'a MatchNode,
        arm_idx: usize,
    },
    For(&'a ForNode),
}

impl Ancestor<'_> {
    #[inline]
    pub(crate) fn span(self) -> ByteSpan {
        match self {
            Self::Element(e) => e.span,
            Self::If { node, .. } => node.span,
            Self::Match { node, .. } => node.span,
            Self::For(f) => f.span,
        }
    }

    /// Collects pattern-bound identifiers introduced by this ancestor scope into `out`, returning
    /// a human-readable scope kind if this ancestor introduces bindings (`for`, `if let`, `match`
    /// arm).
    pub(crate) fn collect_bound_idents(self, out: &mut BTreeSet<String>) -> Option<&'static str> {
        match self {
            Self::For(f) => {
                collect_pat_idents_str(&f.pat.raw, out);
                Some("`for` loop")
            }
            Self::If {
                node,
                branch_idx: Some(bi),
            } => {
                collect_if_cond_bindings(&node.branches[bi].cond, out);
                Some("`if let` branch")
            }
            Self::Match { node, arm_idx } => {
                collect_pat_idents_str(&node.arms[arm_idx].pat.raw, out);
                Some("`match` arm")
            }
            Self::Element(_)
            | Self::If {
                branch_idx: None, ..
            } => None,
        }
    }
}

/// Resolved [`ViewNode`] with its owning `ViewBlock`, sibling index, parent context, and ancestors.
#[derive(Debug, Clone)]
pub(crate) struct LocatedNode<'a> {
    pub(crate) site_idx: usize,
    pub(crate) node: &'a ViewNode,
    pub(crate) parent_block: &'a ViewBlock,
    pub(crate) index_in_block: usize,
    pub(crate) parent_kind: ParentBlockKind<'a>,
    pub(crate) ancestors: Vec<Ancestor<'a>>,
}

/// Finds the `{` and `}` token indices directly bracketing `block.span`, if braced.
pub(crate) fn braces_of_block(lex: &Lex<'_>, block: &ViewBlock) -> Option<(usize, usize)> {
    let before = token_from(lex, block.span.start).checked_sub(1)?;
    if !lex.is_punct(before, b'{') || lex.tokens[before].end != block.span.start {
        return None;
    }
    let close = lex.close(before);
    (close < lex.len() && lex.tokens[close].start == block.span.end).then_some((before, close))
}

fn find_in_block<'a>(
    lex: &Lex<'_>,
    site_idx: usize,
    block: &'a ViewBlock,
    parent_kind: ParentBlockKind<'a>,
    offset: usize,
    ancestors: &mut Vec<Ancestor<'a>>,
) -> Option<LocatedNode<'a>> {
    for (idx, child) in block.children.iter().enumerate() {
        let sp = child.span();
        if offset < sp.start || offset >= sp.end {
            continue;
        }
        let nested = match child {
            ViewNode::Element(el) => el.children.as_ref().and_then(|cb| {
                let (open_tok, close_tok) = braces_of_block(lex, cb)?;
                ancestors.push(Ancestor::Element(el));
                let res = find_in_block(
                    lex,
                    site_idx,
                    cb,
                    ParentBlockKind::ElementChildren {
                        element: el,
                        open_tok,
                        close_tok,
                    },
                    offset,
                    ancestors,
                );
                ancestors.pop();
                res
            }),
            ViewNode::If(if_node) => {
                let mut found = None;
                for (bi, br) in if_node.branches.iter().enumerate() {
                    if let Some((open_tok, close_tok)) = braces_of_block(lex, &br.body) {
                        ancestors.push(Ancestor::If {
                            node: if_node,
                            branch_idx: Some(bi),
                        });
                        found = find_in_block(
                            lex,
                            site_idx,
                            &br.body,
                            ParentBlockKind::IfBranch {
                                if_node,
                                branch_idx: bi,
                                open_tok,
                                close_tok,
                            },
                            offset,
                            ancestors,
                        );
                        ancestors.pop();
                        if found.is_some() {
                            break;
                        }
                    }
                }
                if found.is_none()
                    && let Some(ref eb) = if_node.else_branch
                    && let Some((open_tok, close_tok)) = braces_of_block(lex, eb)
                {
                    ancestors.push(Ancestor::If {
                        node: if_node,
                        branch_idx: None,
                    });
                    found = find_in_block(
                        lex,
                        site_idx,
                        eb,
                        ParentBlockKind::ElseBranch {
                            if_node,
                            open_tok,
                            close_tok,
                        },
                        offset,
                        ancestors,
                    );
                    ancestors.pop();
                }
                found
            }
            ViewNode::Match(m_node) => {
                let mut found = None;
                for (ai, arm) in m_node.arms.iter().enumerate() {
                    let braced = braces_of_block(lex, &arm.body);
                    ancestors.push(Ancestor::Match {
                        node: m_node,
                        arm_idx: ai,
                    });
                    found = find_in_block(
                        lex,
                        site_idx,
                        &arm.body,
                        ParentBlockKind::MatchArm {
                            match_node: m_node,
                            arm_idx: ai,
                            braced,
                        },
                        offset,
                        ancestors,
                    );
                    ancestors.pop();
                    if found.is_some() {
                        break;
                    }
                }
                found
            }
            ViewNode::For(f_node) => braces_of_block(lex, &f_node.body).and_then(|(o, c)| {
                ancestors.push(Ancestor::For(f_node));
                let res = find_in_block(
                    lex,
                    site_idx,
                    &f_node.body,
                    ParentBlockKind::ForBody {
                        for_node: f_node,
                        open_tok: o,
                        close_tok: c,
                    },
                    offset,
                    ancestors,
                );
                ancestors.pop();
                res
            }),
            ViewNode::TextLit(_) | ViewNode::Expr(_) => None,
        };
        if let Some(inner) = nested {
            return Some(inner);
        }
        return Some(LocatedNode {
            site_idx,
            node: child,
            parent_block: block,
            index_in_block: idx,
            parent_kind,
            ancestors: ancestors.clone(),
        });
    }
    None
}

/// Finds the innermost enclosing Rust `fn` (preferring `#[component]` metadata when present)
/// whose `{ ... }` body contains `byte_offset`.
pub(crate) fn find_enclosing_fn(lex: &Lex<'_>, byte_offset: usize) -> Option<EnclosingFn> {
    let comps = find_all_components(lex);
    let mut best: Option<EnclosingFn> = None;
    let mut pos = 0usize;
    while pos + 1 < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, pos, lex.len()) {
            pos = behind;
            continue;
        }
        if lex.is_ident(pos, "fn")
            && let Some(name) = lex.ident(pos + 1)
        {
            let mut cur = pos + 2;
            while cur < lex.len() {
                if lex.is_punct(cur, b';') {
                    break;
                }
                if lex.is_punct(cur, b'{') {
                    let close = lex.close(cur);
                    let open_byte = lex.tokens[cur].start;
                    let close_byte = lex.tokens[close].end;
                    if byte_offset > open_byte && byte_offset < close_byte {
                        let name_off = lex.tokens[pos + 1].start;
                        let item_start = comps
                            .iter()
                            .find(|c| c.name_span.start == name_off)
                            .map(|c| c.item_start)
                            .unwrap_or_else(|| fn_item_start(lex, pos));
                        let cand = EnclosingFn {
                            name: name.to_owned(),
                            name_offset: name_off,
                            item_start,
                            body_open: cur,
                            body_close: close,
                        };
                        let narrower = best.as_ref().is_none_or(|b| {
                            cand.body_close - cand.body_open <= b.body_close - b.body_open
                        });
                        if narrower {
                            best = Some(cand);
                        }
                    }
                    break;
                }
                cur = lex.step_over(cur);
            }
        }
        pos += 1;
    }
    best
}

fn fn_item_start(lex: &Lex<'_>, fn_tok: usize) -> usize {
    let mut start = fn_tok;
    while start > 0 {
        let prev = start - 1;
        if matches!(lex.ident(prev), Some("pub" | "async" | "unsafe" | "const")) {
            start = prev;
            continue;
        }
        if lex.is_punct(prev, b')')
            && let Some(open) = find_matching_open(lex, prev, b'(', b')')
            && open > 0
            && lex.is_ident(open - 1, "pub")
        {
            start = open - 1;
            continue;
        }
        if lex.is_punct(prev, b']')
            && let Some(open) = find_matching_open(lex, prev, b'[', b']')
            && open > 0
            && lex.is_punct(open - 1, b'#')
        {
            start = open - 1;
            continue;
        }
        break;
    }
    lex.tokens[start].start
}

fn find_matching_open(lex: &Lex<'_>, close_tok: usize, open_b: u8, close_b: u8) -> Option<usize> {
    let mut depth = 1usize;
    let mut cur = close_tok;
    while cur > 0 {
        cur -= 1;
        match lex.punct_byte(cur) {
            Some(b) if b == close_b => depth += 1,
            Some(b) if b == open_b => {
                depth -= 1;
                if depth == 0 {
                    return Some(cur);
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns `true` if `byte_offset` sits directly or transitively inside an `impl ... { ... }` or
/// `trait ... { ... }` item body (excluding `-> impl Trait` return types and `x: impl Trait`
/// parameter types).
pub(crate) fn is_inside_impl_or_trait(lex: &Lex<'_>, byte_offset: usize) -> bool {
    let mut pos = 0usize;
    while pos < lex.len() {
        if let Some(behind) = is_macro_rules_at(lex, pos, lex.len()) {
            pos = behind;
            continue;
        }
        let is_kw =
            (lex.is_ident(pos, "impl") && is_item_impl_kw(lex, pos)) || lex.is_ident(pos, "trait");
        if is_kw {
            let mut cur = pos + 1;
            while cur < lex.len() {
                if lex.is_punct(cur, b';') {
                    break;
                }
                if lex.is_punct(cur, b'{') {
                    let close = lex.close(cur);
                    if byte_offset > lex.tokens[cur].start && byte_offset < lex.tokens[close].end {
                        return true;
                    }
                    break;
                }
                cur = lex.step_over(cur);
            }
        }
        pos += 1;
    }
    false
}

fn is_item_impl_kw(lex: &Lex<'_>, pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let prev = pos - 1;
    if lex.is_ident(prev, "unsafe") || lex.is_ident(prev, "default") {
        return is_item_impl_kw(lex, prev);
    }
    if lex.is_punct(prev, b';') || lex.is_punct(prev, b'{') || lex.is_punct(prev, b'}') {
        return true;
    }
    if lex.is_punct(prev, b']')
        && let Some(open) = find_matching_open(lex, prev, b'[', b']')
        && open > 0
        && lex.is_punct(open - 1, b'#')
    {
        return true;
    }
    false
}
