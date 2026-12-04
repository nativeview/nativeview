//! Canonical AST types for `view!` syntax and deterministic `AnchorKey` path assignment.

use crate::anchor::{compute_anchor_key, is_direct_root_patchable, AnchorKey};
use crate::interp::StringAnalysis;
use crate::lexer::ByteSpan;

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

    /// Returns `true` iff this node is Tier-1 direct-root patchable (`Node`, `LeafNode`, `Text`,
    /// `Pressable`, `ScrollView`, `Column`, `Row`, or bare string literal).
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
}

/// Positional or named argument passed inside an element/component `(...)` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewArg {
    Positional(ExprSpan),
    Named {
        name: String,
        name_span: ByteSpan,
        value: ExprSpan,
    },
}

/// Element or component invocation (`Node(style: s) { ... }`, `Text("Count: {n}")`, `Button(...)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementNode {
    /// Path segments (e.g. `["Node"]` or `["ui", "Card"]`).
    pub path_segments: Vec<String>,
    /// Arguments inside `(...)` when parentheses were written.
    pub args: Option<Vec<ViewArg>>,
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

    /// Returns `true` when written with a module path (`ui::Card`, `crate::Column`).
    #[inline]
    pub fn is_path_qualified(&self) -> bool {
        self.path_segments.len() > 1
    }

    /// Returns `true` iff this element is an unqualified Tier-1 direct-root primitive.
    #[inline]
    pub fn is_direct_root_patchable(&self) -> bool {
        !self.is_path_qualified() && is_direct_root_patchable(self.tag_name())
    }
}

/// Bare string literal child (`"hello"`, `"Count: {n}"`, `r#"raw"#`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLitNode {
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
    /// Pattern match (`if let Some(x) = opt`, including `&&` let chains).
    Let { pat: ExprSpan, expr: ExprSpan },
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
    pub branches: Vec<IfBranch>,
    pub else_branch: Option<ViewBlock>,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// One arm inside a [`MatchNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchArm {
    pub pat: ExprSpan,
    pub guard: Option<ExprSpan>,
    pub body: ViewBlock,
    pub span: ByteSpan,
}

/// `match expr { pat => { ... }, ... }` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchNode {
    pub scrutinee: ExprSpan,
    pub arms: Vec<MatchArm>,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// `for pat in iter [key |x| expr] { ... }` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForNode {
    pub pat: ExprSpan,
    pub iter: ExprSpan,
    pub key: Option<ExprSpan>,
    pub body: ViewBlock,
    pub span: ByteSpan,
    pub path: Vec<u16>,
    pub anchor: AnchorKey,
}

/// One parsed `view! { ... }` macro invocation discovered in a `.rs` source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedViewCall {
    /// 0-based file-order ordinal of this `view!` invocation.
    pub ordinal: u32,
    /// Span from `view` identifier through closing `}`.
    pub macro_span: ByteSpan,
    /// Span of the inner body tokens between `{` and `}`.
    pub body_span: ByteSpan,
    /// Parsed AST with deterministic `path` and `anchor` populated on every node.
    pub root: ViewBlock,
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
