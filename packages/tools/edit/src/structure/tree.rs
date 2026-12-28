//! Full parsed `ViewBlock` forest with parent/child/sibling navigation, enclosing component
//! attribution, and nested `view!` span lookup.

use nativeview_view_syntax::{
    ByteSpan, ElementNode, Lex, LexTables, StringAnalysis, Tok, ViewArg, ViewBlock, ViewNode,
    analyze_string_literal, scan_lex_view_sites,
};

/// Typed index of one node in a [`ViewForest`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TreeNodeId(pub usize);

/// Structural kind of one parsed `view!` node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewNodeKind {
    /// Element or component invocation (`Node`, `Text`, `Button`, …).
    Element,
    /// Bare string literal child (`"Hello"`).
    TextLit,
    /// Braced Rust expression child (`{ expr }`).
    Expr,
    /// Conditional `if` / `else if` / `else` node.
    If,
    /// Pattern-matching `match` node.
    Match,
    /// Loop `for` node.
    For,
}

/// One parsed `view!` invocation site inside a Rust source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSite {
    /// 0-based pre-order ordinal matching `scan_lex_view_sites`.
    pub ordinal: u32,
    /// Byte span covering `view!` through its closing delimiter.
    pub macro_span: ByteSpan,
    /// Byte span of the inner body tokens.
    pub body_span: ByteSpan,
    /// Enclosing `view!` site index if this `view!` is nested inside another `view!`.
    pub parent_site: Option<usize>,
    /// Enclosing Rust `fn <name>` identifier, if any.
    pub enclosing_fn: Option<String>,
    /// Retained parsed [`ViewBlock`] AST.
    pub block: ViewBlock,
    /// Direct root-level [`TreeNodeId`]s inside this `view!` block.
    pub root_children: Vec<TreeNodeId>,
}

/// Indexed view-tree node carrying structural metadata for navigation and identity matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    /// Index of this node in [`ViewForest::nodes`].
    pub id: TreeNodeId,
    /// Index of the owning [`ParsedSite`] in [`ViewForest::sites`].
    pub site_index: usize,
    /// Direct parent node inside the same `view!` block (`None` for block roots).
    pub parent: Option<TreeNodeId>,
    /// Direct child nodes in source order.
    pub children: Vec<TreeNodeId>,
    /// Structural kind of this `ViewNode`.
    pub kind: ViewNodeKind,
    /// Full byte span covering this node (including leading attributes).
    pub span: ByteSpan,
    /// Byte span of the element path/tag (`span` for non-elements).
    pub tag_span: ByteSpan,
    /// Canonical element/component tag path (e.g. `"Node"`, `"ui::Card"`), if [`ViewNodeKind::Element`].
    pub tag: Option<String>,
    /// Decoded static `test_id: "..."` string, if present on an element.
    pub test_id: Option<String>,
    /// Decoded static text content for `TextLit` or `Text("...")`, if static.
    pub static_text: Option<String>,
    /// Whitespace- and comment-stripped canonical tokens of args / head expression.
    pub normalized_args: String,
    /// Enclosing Rust `fn <name>` identifier, if any.
    pub enclosing_fn: Option<String>,
}

/// Full parsed forest of every valid `view!` invocation in a Rust source file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewForest {
    sites: Vec<ParsedSite>,
    nodes: Vec<TreeNode>,
}

impl ViewForest {
    /// Lexes and parses every `view!` invocation in `src` (tolerating lex or isolated site parse
    /// errors so partial edits never panic).
    pub fn parse(src: &str) -> Self {
        let Ok(tables) = LexTables::tokenize(src) else {
            return Self::default();
        };
        Self::from_lex(&tables.lex(src))
    }

    /// Builds a [`ViewForest`] from an already-tokenized [`Lex`].
    pub fn from_lex(lex: &Lex<'_>) -> Self {
        let mut raw_sites = Vec::new();
        scan_lex_view_sites(lex, &mut raw_sites);
        let mut forest = Self::default();
        for site in raw_sites {
            let Ok(block) = site.parse(lex) else {
                continue;
            };
            let parent_site = forest
                .sites
                .iter()
                .enumerate()
                .rev()
                .find(|(_, outer)| {
                    outer.body_span.start <= site.macro_span.start
                        && site.macro_span.end <= outer.body_span.end
                })
                .map(|(i, _)| i);
            let enclosing_fn = find_enclosing_fn(lex, site.open);
            let site_index = forest.sites.len();
            let mut root_children = Vec::with_capacity(block.children.len());
            for child in &block.children {
                let id = forest.intern_node(lex, site_index, None, enclosing_fn.as_deref(), child);
                root_children.push(id);
            }
            forest.sites.push(ParsedSite {
                ordinal: site.ordinal,
                macro_span: site.macro_span,
                body_span: site.body_span,
                parent_site,
                enclosing_fn,
                block,
                root_children,
            });
        }
        forest
    }

    /// All parsed `view!` sites in pre-order (outer before nested).
    #[inline]
    pub fn sites(&self) -> &[ParsedSite] {
        &self.sites
    }

    /// Flat arena of all parsed nodes across every `view!` site.
    #[inline]
    pub fn nodes(&self) -> &[TreeNode] {
        &self.nodes
    }

    /// Borrows the [`TreeNode`] at `id`.
    #[inline]
    pub fn get(&self, id: TreeNodeId) -> Option<&TreeNode> {
        self.nodes.get(id.0)
    }

    /// Direct parent of `id` inside its `view!` block, if any.
    #[inline]
    pub fn parent(&self, id: TreeNodeId) -> Option<TreeNodeId> {
        self.nodes.get(id.0)?.parent
    }

    /// Direct children of `id` in source order.
    #[inline]
    pub fn children(&self, id: TreeNodeId) -> &[TreeNodeId] {
        self.nodes.get(id.0).map_or(&[], |n| n.children.as_slice())
    }

    /// Ordered sibling list containing `id` (either its parent's children or its `view!` site roots).
    pub fn siblings(&self, id: TreeNodeId) -> &[TreeNodeId] {
        let Some(node) = self.nodes.get(id.0) else {
            return &[];
        };
        match node.parent {
            Some(p) => self.children(p),
            None => self
                .sites
                .get(node.site_index)
                .map_or(&[], |s| s.root_children.as_slice()),
        }
    }

    /// Previous sibling of `id` in source order, if any.
    pub fn prev_sibling(&self, id: TreeNodeId) -> Option<TreeNodeId> {
        let sibs = self.siblings(id);
        let pos = sibs.iter().position(|&s| s == id)?;
        pos.checked_sub(1).map(|i| sibs[i])
    }

    /// Next sibling of `id` in source order, if any.
    pub fn next_sibling(&self, id: TreeNodeId) -> Option<TreeNodeId> {
        let sibs = self.siblings(id);
        let pos = sibs.iter().position(|&s| s == id)?;
        sibs.get(pos + 1).copied()
    }

    /// Finds the node whose exact byte span equals `span`.
    pub fn node_by_span(&self, span: ByteSpan) -> Option<TreeNodeId> {
        self.nodes.iter().find(|n| n.span == span).map(|n| n.id)
    }

    /// Finds the innermost node (smallest containing byte span) covering `offset`, descending into
    /// nested `view!` invocations cleanly.
    pub fn innermost_at_offset(&self, offset: usize) -> Option<TreeNodeId> {
        self.nodes
            .iter()
            .filter(|n| n.span.start <= offset && offset < n.span.end)
            .min_by_key(|n| (n.span.len(), usize::MAX - n.id.0))
            .map(|n| n.id)
    }

    fn intern_node(
        &mut self,
        lex: &Lex<'_>,
        site_index: usize,
        parent: Option<TreeNodeId>,
        enclosing_fn: Option<&str>,
        node: &ViewNode,
    ) -> TreeNodeId {
        let id = TreeNodeId(self.nodes.len());
        let (kind, span, tag_span, tag, test_id, static_text, normalized_args) =
            describe_node(lex, node);
        self.nodes.push(TreeNode {
            id,
            site_index,
            parent,
            children: Vec::new(),
            kind,
            span,
            tag_span,
            tag,
            test_id,
            static_text,
            normalized_args,
            enclosing_fn: enclosing_fn.map(str::to_owned),
        });

        let mut children = Vec::new();
        match node {
            ViewNode::Element(el) => {
                if let Some(ref block) = el.children {
                    for child in &block.children {
                        children.push(self.intern_node(
                            lex,
                            site_index,
                            Some(id),
                            enclosing_fn,
                            child,
                        ));
                    }
                }
            }
            ViewNode::If(if_node) => {
                for branch in &if_node.branches {
                    for child in &branch.body.children {
                        children.push(self.intern_node(
                            lex,
                            site_index,
                            Some(id),
                            enclosing_fn,
                            child,
                        ));
                    }
                }
                if let Some(ref else_block) = if_node.else_branch {
                    for child in &else_block.children {
                        children.push(self.intern_node(
                            lex,
                            site_index,
                            Some(id),
                            enclosing_fn,
                            child,
                        ));
                    }
                }
            }
            ViewNode::Match(m_node) => {
                for arm in &m_node.arms {
                    for child in &arm.body.children {
                        children.push(self.intern_node(
                            lex,
                            site_index,
                            Some(id),
                            enclosing_fn,
                            child,
                        ));
                    }
                }
            }
            ViewNode::For(f_node) => {
                for child in &f_node.body.children {
                    children.push(self.intern_node(lex, site_index, Some(id), enclosing_fn, child));
                }
            }
            ViewNode::TextLit(_) | ViewNode::Expr(_) => {}
        }
        self.nodes[id.0].children = children;
        id
    }
}

fn describe_node(
    lex: &Lex<'_>,
    node: &ViewNode,
) -> (
    ViewNodeKind,
    ByteSpan,
    ByteSpan,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
) {
    match node {
        ViewNode::Element(el) => {
            let tag = format_tag(lex, el);
            let test_id = extract_test_id(el, lex);
            let static_text = extract_static_text(el, lex);
            let norm_args = el
                .args_span
                .map_or_else(String::new, |s| normalize_tokens_in_span(lex, s));
            (
                ViewNodeKind::Element,
                el.span,
                el.tag_span,
                Some(tag),
                test_id,
                static_text,
                norm_args,
            )
        }
        ViewNode::TextLit(lit) => {
            let static_text = lit.analysis.as_static().map(str::to_owned);
            let norm = normalize_tokens_in_span(lex, lit.span);
            (
                ViewNodeKind::TextLit,
                lit.span,
                lit.span,
                None,
                None,
                static_text,
                norm,
            )
        }
        ViewNode::Expr(e) => (
            ViewNodeKind::Expr,
            e.span,
            e.span,
            None,
            None,
            None,
            normalize_tokens_in_span(lex, e.expr.span),
        ),
        ViewNode::If(if_node) => {
            let mut norm = String::new();
            for (i, b) in if_node.branches.iter().enumerate() {
                if i > 0 {
                    norm.push('|');
                }
                match &b.cond {
                    nativeview_view_syntax::IfCond::Expr(e) => {
                        norm.push_str(&normalize_tokens_in_span(lex, e.span));
                    }
                    nativeview_view_syntax::IfCond::Let { pat, expr } => {
                        norm.push_str("let ");
                        norm.push_str(&normalize_tokens_in_span(lex, pat.span));
                        norm.push('=');
                        norm.push_str(&normalize_tokens_in_span(lex, expr.span));
                    }
                    nativeview_view_syntax::IfCond::LetChain(e) => {
                        norm.push_str(&normalize_tokens_in_span(lex, e.span));
                    }
                }
            }
            (
                ViewNodeKind::If,
                if_node.span,
                if_node.span,
                None,
                None,
                None,
                norm,
            )
        }
        ViewNode::Match(m) => (
            ViewNodeKind::Match,
            m.span,
            m.span,
            None,
            None,
            None,
            normalize_tokens_in_span(lex, m.scrutinee.span),
        ),
        ViewNode::For(f) => {
            let mut norm = normalize_tokens_in_span(lex, f.pat.span);
            norm.push_str(" in ");
            norm.push_str(&normalize_tokens_in_span(lex, f.iter.span));
            if let Some(ref k) = f.key {
                norm.push_str(" key ");
                norm.push_str(&normalize_tokens_in_span(lex, k.span));
            }
            (ViewNodeKind::For, f.span, f.span, None, None, None, norm)
        }
    }
}

fn format_tag(lex: &Lex<'_>, el: &ElementNode) -> String {
    let mut out = String::new();
    if el.leading_colon {
        out.push_str("::");
    }
    out.push_str(&el.path_segments.join("::"));
    if let Some(ref g) = el.generics {
        out.push_str("::");
        out.push_str(&normalize_tokens_in_span(lex, g.span));
    }
    out
}

pub(crate) fn decode_single_string_token(lex: &Lex<'_>, span: ByteSpan) -> Option<String> {
    let tok = lex.tokens.partition_point(|t| t.start < span.start);
    if tok >= lex.len() || !lex.is_string_lit(tok) {
        return None;
    }
    let t = lex.tokens[tok];
    if t.start != span.start || t.end != span.end {
        return None;
    }
    match analyze_string_literal(lex.text(tok), t.kind == Tok::RawStr) {
        Ok(StringAnalysis::Static(s)) => Some(s),
        _ => None,
    }
}

fn extract_test_id(el: &ElementNode, lex: &Lex<'_>) -> Option<String> {
    let args = el.args.as_deref()?;
    for arg in args.iter().rev() {
        if let ViewArg::Named { name, value, .. } = arg
            && name == "test_id"
        {
            return decode_single_string_token(lex, value.span);
        }
    }
    None
}

fn extract_static_text(el: &ElementNode, lex: &Lex<'_>) -> Option<String> {
    if !el.is_primitive() || el.tag_name() != "Text" {
        return None;
    }
    if let Some(ref a) = el.text_arg {
        return a.as_static().map(str::to_owned);
    }
    let args = el.args.as_deref()?;
    let first_pos = args
        .iter()
        .find(|a| matches!(a, ViewArg::Positional { .. }))?;
    decode_single_string_token(lex, first_pos.value().span)
}

pub(crate) fn normalize_tokens_in_span(lex: &Lex<'_>, span: ByteSpan) -> String {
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

/// Returns `true` when `use_tok` is immediately preceded (within `scope_start..use_tok`) by
/// `pub` or `pub(...)`.
pub(crate) fn is_pub_preceding(lex: &Lex<'_>, scope_start: usize, use_tok: usize) -> bool {
    if use_tok <= scope_start {
        return false;
    }
    if lex.is_ident(use_tok - 1, "pub") {
        return true;
    }
    if lex.is_punct(use_tok - 1, b')') {
        let mut depth = 1usize;
        let mut cur = use_tok - 1;
        while cur > scope_start {
            cur -= 1;
            match lex.punct_byte(cur) {
                Some(b')') => depth += 1,
                Some(b'(') => {
                    depth -= 1;
                    if depth == 0 {
                        return cur > scope_start && lex.is_ident(cur - 1, "pub");
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// Finds the innermost enclosing Rust `fn <name>` whose `{ ... }` body contains token `target_tok`.
fn find_enclosing_fn(lex: &Lex<'_>, target_tok: usize) -> Option<String> {
    let mut best: Option<String> = None;
    let mut pos = 0usize;
    let len = lex.len().min(target_tok);
    while pos < len {
        if lex.is_ident(pos, "fn")
            && let Some(name) = lex.ident(pos + 1)
        {
            // Scan forward to the function's `{` body (skipping `(...)`, `<...>`, `where`, etc.).
            let mut cur = pos + 2;
            while cur < lex.len() {
                if lex.is_punct(cur, b';') {
                    break;
                }
                if lex.is_punct(cur, b'{') {
                    let close = lex.close(cur);
                    if cur < target_tok && target_tok < close {
                        best = Some(name.to_owned());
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
