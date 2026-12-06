//! Canonical AST types for `view!` syntax and deterministic `AnchorKey` path assignment.

use crate::anchor::{compute_anchor_key, is_direct_root_patchable, AnchorKey};
use crate::interp::{analyze_string_literal, StringAnalysis};
use crate::lexer::{ByteSpan, LexTables, LineCol, Tok};
use crate::SyntaxError;

/// Raw Rust expression/pattern slice inside `view!` source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprSpan {
    pub raw: String,
    pub span: ByteSpan,
}

impl ExprSpan {
    #[inline]
    pub fn new(raw: impl Into<String>, span: ByteSpan) -> Self {
        Self {
            raw: raw.into(),
            span,
        }
    }
}

/// Ordered sequence of `view!` child nodes (a macro root, element body, or control-flow branch).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewBlock {
    pub children: Vec<ViewNode>,
    pub span: ByteSpan,
}

/// One node in a parsed `view!` tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewNode {
    Element(ElementNode),
    TextLit(TextLitNode),
    Expr(ExprNode),
    If(IfNode),
    Match(MatchNode),
    For(ForNode),
}

impl ViewNode {
    /// Static child-index path assigned within the enclosing `view!` invocation.
    pub fn path(&self) -> &[u16] {
        match self {
            Self::Element(n) => &n.path,
            Self::TextLit(n) => &n.path,
            Self::Expr(n) => &n.path,
            Self::If(n) => &n.path,
            Self::Match(n) => &n.path,
            Self::For(n) => &n.path,
        }
    }

    /// Deterministic `AnchorKey` assigned to this node (`AnchorKey::NONE` before `assign_anchors`).
    pub fn anchor(&self) -> AnchorKey {
        match self {
            Self::Element(n) => n.anchor,
            Self::TextLit(n) => n.anchor,
            Self::Expr(n) => n.anchor,
            Self::If(n) => n.anchor,
            Self::Match(n) => n.anchor,
            Self::For(n) => n.anchor,
        }
    }

    /// Returns `true` iff this node is Tier-1 direct-root patchable (`Node`, `LeafNode`, `Text`, or
    /// bare string literal).
    pub fn is_direct_root_patchable(&self) -> bool {
        match self {
            Self::Element(el) => el.is_direct_root_patchable(),
            Self::TextLit(_) => true,
            Self::Expr(_) | Self::If(_) | Self::Match(_) | Self::For(_) => false,
        }
    }

    pub fn span(&self) -> ByteSpan {
        match self {
            Self::Element(n) => n.span,
            Self::TextLit(n) => n.span,
            Self::Expr(n) => n.span,
            Self::If(n) => n.span,
            Self::Match(n) => n.span,
            Self::For(n) => n.span,
        }
    }

    /// Leading `#[...]` outer attributes attached to this node.
    pub fn attrs(&self) -> &[ByteSpan] {
        match self {
            Self::Element(n) => &n.attrs,
            Self::TextLit(n) => &n.attrs,
            Self::Expr(n) => &n.attrs,
            Self::If(n) => &n.attrs,
            Self::Match(n) => &n.attrs,
            Self::For(n) => &n.attrs,
        }
    }
}

/// Positional or named argument passed inside an element/component `(...)` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewArg {
    Positional {
        attrs: Vec<ByteSpan>,
        value: ExprSpan,
    },
    Named {
        attrs: Vec<ByteSpan>,
        name: String,
        name_span: ByteSpan,
        value: ExprSpan,
    },
}

impl ViewArg {
    /// Leading `#[...]` outer attributes attached to this argument.
    #[inline]
    pub fn attrs(&self) -> &[ByteSpan] {
        match self {
            Self::Positional { attrs, .. } | Self::Named { attrs, .. } => attrs,
        }
    }

    /// Value expression span for this argument.
    #[inline]
    pub fn value(&self) -> &ExprSpan {
        match self {
            Self::Positional { value, .. } | Self::Named { value, .. } => value,
        }
    }

    /// If this argument's value is a single Rust string/raw-string literal token, unescapes and
    /// analyzes it into [`StringAnalysis`]; returns `Ok(None)` for non-literal expressions.
    pub fn analyze_string_literal(&self) -> Result<Option<StringAnalysis>, SyntaxError> {
        let val = self.value();
        let Ok(tables) = LexTables::tokenize(&val.raw) else {
            return Ok(None);
        };
        let lex = tables.lex(&val.raw);
        if lex.len() != 1 || !lex.is_string_lit(0) {
            return Ok(None);
        }
        let is_raw = lex.kind(0) == Tok::RawStr;
        analyze_string_literal(lex.text(0), is_raw).map(Some)
    }
}

/// Element or component invocation (`Node(style: s) { ... }`, `Text("Count: {n}")`, `Button(...)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementNode {
    /// Leading `#[...]` attributes (e.g. `#[cfg(...)]`).
    pub attrs: Vec<ByteSpan>,
    /// `true` when written with a leading `::` path root (e.g. `::my_crate::Card`).
    pub leading_colon: bool,
    /// Path segments (e.g. `["Node"]` or `["ui", "Card"]`).
    pub path_segments: Vec<String>,
    /// Optional trailing turbofish generics (e.g. `<T, U>` in `Comp::<T, U>(...)`).
    pub generics: Option<ExprSpan>,
    /// Byte span covering the element path and optional generics before `(` / `{`.
    pub tag_span: ByteSpan,
    /// Arguments inside `(...)` when parentheses were written.
    pub args: Option<Vec<ViewArg>>,
    /// Byte span from `(` through closing `)` when parentheses were written.
    pub args_span: Option<ByteSpan>,
    /// Pre-computed [`StringAnalysis`] when this is an unqualified `Text("...")` literal call.
    pub text_arg: Option<StringAnalysis>,
    /// Child block inside `{ ... }` when braces were written.
    pub children: Option<ViewBlock>,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

impl ElementNode {
    /// Final identifier segment of the element/component path.
    #[inline]
    pub fn tag_name(&self) -> &str {
        self.path_segments.last().map_or("", String::as_str)
    }

    /// Returns `true` when written with a module path (`ui::Card`, `crate::Column`, `::Text`).
    #[inline]
    pub fn is_path_qualified(&self) -> bool {
        self.leading_colon || self.path_segments.len() > 1
    }

    /// Returns `true` iff this element is an unqualified, non-generic Tier-1 direct-root primitive.
    #[inline]
    pub fn is_direct_root_patchable(&self) -> bool {
        !self.is_path_qualified()
            && self.generics.is_none()
            && is_direct_root_patchable(self.tag_name())
    }

    /// Borrows the pre-computed [`StringAnalysis`] for an unqualified `Text("...")` literal arg.
    #[inline]
    pub fn text_literal(&self) -> Option<&StringAnalysis> {
        self.text_arg.as_ref()
    }
}

/// Bare string literal child (`"hello"`, `"Count: {n}"`, `r#"raw"#`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLitNode {
    pub attrs: Vec<ByteSpan>,
    pub raw: String,
    pub is_raw: bool,
    pub analysis: StringAnalysis,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// Dynamic brace expression child (`{ expr }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprNode {
    pub attrs: Vec<ByteSpan>,
    pub expr: ExprSpan,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// Condition of an `if` / `else if` branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IfCond {
    /// Boolean expression (`if ready`).
    Expr(ExprSpan),
    /// Single `if let pat = expr` (optionally followed by boolean `&&` guards).
    Let { pat: ExprSpan, expr: ExprSpan },
    /// Rust 2024 `if` let-chain containing one or more `&& let ... = ...` segments
    /// (e.g. `if ready && let Some(x) = opt` or `if let Some(a) = x && let Some(b) = y`).
    LetChain(ExprSpan),
}

/// One conditional branch of an [`IfNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfBranch {
    pub cond: IfCond,
    pub body: ViewBlock,
    pub span: ByteSpan,
}

/// `if ... { ... } (else if ... { ... })* (else { ... })?` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfNode {
    pub attrs: Vec<ByteSpan>,
    pub branches: Vec<IfBranch>,
    pub else_branch: Option<ViewBlock>,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// One arm inside a [`MatchNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchArm {
    pub attrs: Vec<ByteSpan>,
    pub pat: ExprSpan,
    pub guard: Option<ExprSpan>,
    pub body: ViewBlock,
    pub span: ByteSpan,
}

/// `match expr { pat => { ... }, ... }` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchNode {
    pub attrs: Vec<ByteSpan>,
    pub scrutinee: ExprSpan,
    pub arms: Vec<MatchArm>,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// `for pat in iter [key |x| expr] { ... }` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForNode {
    pub attrs: Vec<ByteSpan>,
    pub pat: ExprSpan,
    pub iter: ExprSpan,
    pub key: Option<ExprSpan>,
    pub body: ViewBlock,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// One `view! { ... }` / `view!(...)` / `view![...]` macro invocation discovered in a `.rs` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedViewCall {
    /// 0-based file-order ordinal of this `view!` invocation.
    pub ordinal: u32,
    /// Byte span from `view` identifier through closing delimiter (`}`, `)`, or `]`).
    pub macro_span: ByteSpan,
    /// 1-based `(line, col)` start of `view` (aligned with `proc_macro::Span`).
    pub macro_start: LineCol,
    /// 1-based `(line, col)` end immediately after the closing delimiter.
    pub macro_end: LineCol,
    /// Byte span of the inner body tokens between opening and closing delimiters.
    pub body_span: ByteSpan,
    /// Parsed AST with deterministic `path` and `anchor` populated, or per-call syntax error
    /// isolated so one invalid or unrelated `view!` invocation never aborts scanning the file.
    pub body: Result<ViewBlock, SyntaxError>,
}

/// Assigns deterministic `static_ast_path` and `AnchorKey` values to every node in `block`.
///
/// Path numbering rules:
/// - Siblings within a block receive `[0, 1, 2, ...]`.
/// - Children of an element at `P` receive `[P..., 0]`, `[P..., 1]`, ...
/// - `IfNode` at `P`: branch `i` children receive `[P..., i, j]`; `else` receives `[P..., branches.len(), j]`.
/// - `MatchNode` at `P`: arm `i` children receive `[P..., i, j]`.
/// - `ForNode` at `P`: body children receive `[P..., 0, j]`.
pub fn assign_anchors(block: &mut ViewBlock, rel_file: &str, ordinal: u32) {
    let mut stack = Vec::with_capacity(16);
    assign_block(block, rel_file, ordinal, &mut stack);
}

fn assign_block(block: &mut ViewBlock, rel_file: &str, ordinal: u32, stack: &mut Vec<u16>) {
    for (idx, child) in block.children.iter_mut().enumerate() {
        let step = u16::try_from(idx).unwrap_or(u16::MAX);
        stack.push(step);
        let key = compute_anchor_key(rel_file, ordinal, stack);
        match child {
            ViewNode::Element(el) => {
                el.path = stack.clone();
                el.anchor = key;
                if let Some(ref mut body) = el.children {
                    assign_block(body, rel_file, ordinal, stack);
                }
            }
            ViewNode::TextLit(t) => {
                t.path = stack.clone();
                t.anchor = key;
            }
            ViewNode::Expr(e) => {
                e.path = stack.clone();
                e.anchor = key;
            }
            ViewNode::If(node) => {
                node.path = stack.clone();
                node.anchor = key;
                for (bi, branch) in node.branches.iter_mut().enumerate() {
                    stack.push(u16::try_from(bi).unwrap_or(u16::MAX));
                    assign_block(&mut branch.body, rel_file, ordinal, stack);
                    stack.pop();
                }
                if let Some(ref mut else_body) = node.else_branch {
                    let else_idx = u16::try_from(node.branches.len()).unwrap_or(u16::MAX);
                    stack.push(else_idx);
                    assign_block(else_body, rel_file, ordinal, stack);
                    stack.pop();
                }
            }
            ViewNode::Match(node) => {
                node.path = stack.clone();
                node.anchor = key;
                for (ai, arm) in node.arms.iter_mut().enumerate() {
                    stack.push(u16::try_from(ai).unwrap_or(u16::MAX));
                    assign_block(&mut arm.body, rel_file, ordinal, stack);
                    stack.pop();
                }
            }
            ViewNode::For(node) => {
                node.path = stack.clone();
                node.anchor = key;
                stack.push(0);
                assign_block(&mut node.body, rel_file, ordinal, stack);
                stack.pop();
            }
        }
        stack.pop();
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::ViewNode;
    use crate::parser::parse_view_body;

    #[test]
    fn element_with_generics_is_not_direct_root_patchable() {
        let block = parse_view_body("Column(gap: 8.0) Column::<i32>(gap: 8.0) ::Column(gap: 8.0)")
            .expect("parse elements");
        assert_eq!(block.children.len(), 3);
        let ViewNode::Element(plain) = &block.children[0] else {
            panic!("expected plain Column");
        };
        let ViewNode::Element(generic) = &block.children[1] else {
            panic!("expected generic Column");
        };
        let ViewNode::Element(leading) = &block.children[2] else {
            panic!("expected ::Column");
        };
        assert!(plain.is_direct_root_patchable());
        assert!(generic.generics.is_some());
        assert!(!generic.is_direct_root_patchable());
        assert!(leading.leading_colon);
        assert!(!leading.is_direct_root_patchable());
    }
}
