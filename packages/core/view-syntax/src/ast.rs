//! The tree of `view!` syntax.

use crate::interp::{analyze_string_literal, StringAnalysis};
use crate::lexer::{ByteSpan, LexTables, LineCol, Tok};
use crate::SyntaxError;

/// Raw Rust expression/pattern slice inside `view!` source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprSpan {
    /// Trimmed raw Rust source text of the expression or pattern.
    pub raw: String,
    /// Byte span in the original `view!` source.
    pub span: ByteSpan,
}

impl ExprSpan {
    /// Creates an [`ExprSpan`] from its raw source text and byte span.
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
    /// Child nodes in source order.
    pub children: Vec<ViewNode>,
    /// Byte span covering this block.
    pub span: ByteSpan,
}

/// One node in a parsed `view!` tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewNode {
    /// Element or component invocation (`Node(...) { ... }`, `Text("...")`, `Button(...)`).
    Element(ElementNode),
    /// Bare string literal text child (`"Hello"`).
    TextLit(TextLitNode),
    /// Braced dynamic Rust view expression (`{ expr }`).
    Expr(ExprNode),
    /// Conditional `if` / `else if` / `else` control-flow node.
    If(IfNode),
    /// Pattern-matching `match` control-flow node.
    Match(MatchNode),
    /// Keyed or unkeyed `for` loop control-flow node.
    For(ForNode),
}

impl ViewNode {
    /// Byte span covering this node in the original `view!` source.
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
    /// Positional argument (e.g. `"Hello"` in `Text("Hello")`).
    Positional {
        /// Leading `#[...]` outer attributes attached to this argument.
        attrs: Vec<ByteSpan>,
        /// Expression value of the positional argument.
        value: ExprSpan,
    },
    /// Named property argument (e.g. `test_id: "card"`).
    Named {
        /// Leading `#[...]` outer attributes attached to this argument.
        attrs: Vec<ByteSpan>,
        /// Property identifier name.
        name: String,
        /// Byte span of the property identifier.
        name_span: ByteSpan,
        /// Expression value assigned to the property.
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

/// A path with its argument list, in `view!` or in plain Rust (`Card(title: "A")`, `Card::new("A")`,
/// `padding(4.0)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallNode {
    /// `true` when written with a leading `::` path root.
    pub leading_colon: bool,
    /// Path segments (e.g. `["Card", "new"]`).
    pub path_segments: Vec<String>,
    /// Generic arguments behind the path.
    pub generics: Option<ExprSpan>,
    /// Byte span of the path and its generics.
    pub path_span: ByteSpan,
    /// Arguments, when parentheses were written.
    pub args: Option<Vec<ViewArg>>,
    /// Byte span from `(` through the closing `)`.
    pub args_span: Option<ByteSpan>,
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
    /// Full byte span of this element invocation.
    pub span: ByteSpan,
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

    /// Whether this is an element of `nativeview-view` itself, whose inputs are values of a node. All
    /// others are components.
    pub fn is_primitive(&self) -> bool {
        !self.is_path_qualified()
            && self.generics.is_none()
            && matches!(self.tag_name(), "Node" | "LeafNode" | "Text")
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
    /// Leading `#[...]` attributes attached to this literal node.
    pub attrs: Vec<ByteSpan>,
    /// Raw Rust string token text including delimiters.
    pub raw: String,
    /// Whether the token was a raw string literal (`r#"..."#`).
    pub is_raw: bool,
    /// Pre-computed static vs interpolated string analysis.
    pub analysis: StringAnalysis,
    /// Byte span in the original `view!` source.
    pub span: ByteSpan,
}

/// Dynamic brace expression child (`{ expr }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExprNode {
    /// Leading `#[...]` attributes attached to this expression node.
    pub attrs: Vec<ByteSpan>,
    /// Inner Rust expression inside `{ ... }`.
    pub expr: ExprSpan,
    /// Byte span covering `{ ... }`.
    pub span: ByteSpan,
}

/// Condition of an `if` / `else if` branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IfCond {
    /// Boolean expression (`if ready`).
    Expr(ExprSpan),
    /// Single `if let pat = expr` (optionally followed by boolean `&&` guards).
    Let {
        /// Pattern on the left-hand side of `=`.
        pat: ExprSpan,
        /// Scrutinee expression (and any trailing `&&` boolean guards) on the right-hand side of `=`.
        expr: ExprSpan,
    },
    /// Rust 2024 `if` let-chain containing one or more `&& let ... = ...` segments
    /// (e.g. `if ready && let Some(x) = opt` or `if let Some(a) = x && let Some(b) = y`).
    LetChain(ExprSpan),
}

/// One conditional branch of an [`IfNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfBranch {
    /// Branch condition expression, `let` binding, or let-chain.
    pub cond: IfCond,
    /// Child view block mounted when this branch matches.
    pub body: ViewBlock,
    /// Byte span covering this branch.
    pub span: ByteSpan,
}

/// `if ... { ... } (else if ... { ... })* (else { ... })?` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfNode {
    /// Leading `#[...]` attributes attached to this `if` node.
    pub attrs: Vec<ByteSpan>,
    /// Ordered `if` and `else if` branches.
    pub branches: Vec<IfBranch>,
    /// Optional trailing `else { ... }` block.
    pub else_branch: Option<ViewBlock>,
    /// Full byte span covering the entire `if` chain.
    pub span: ByteSpan,
}

/// One arm inside a [`MatchNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchArm {
    /// Leading `#[...]` attributes attached to this arm.
    pub attrs: Vec<ByteSpan>,
    /// Arm match pattern.
    pub pat: ExprSpan,
    /// Optional `if <guard>` expression.
    pub guard: Option<ExprSpan>,
    /// Child view block mounted when this arm matches.
    pub body: ViewBlock,
    /// Byte span covering this match arm.
    pub span: ByteSpan,
}

/// `match expr { pat => { ... }, ... }` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchNode {
    /// Leading `#[...]` attributes attached to this `match` node.
    pub attrs: Vec<ByteSpan>,
    /// Scrutinee expression being matched.
    pub scrutinee: ExprSpan,
    /// Match arms in source order.
    pub arms: Vec<MatchArm>,
    /// Full byte span covering the entire `match` expression.
    pub span: ByteSpan,
}

/// `for pat in iter [key |x| expr] { ... }` control-flow node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForNode {
    /// Leading `#[...]` attributes attached to this `for` node.
    pub attrs: Vec<ByteSpan>,
    /// Loop item binding pattern.
    pub pat: ExprSpan,
    /// Iterable expression after `in`.
    pub iter: ExprSpan,
    /// Optional `key` extractor closure or expression for keyed reconciliation.
    pub key: Option<ExprSpan>,
    /// Loop body view block rendered per item.
    pub body: ViewBlock,
    /// Full byte span covering the entire `for` loop.
    pub span: ByteSpan,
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
    /// The parsed body, or its syntax error, isolated so one invalid or unrelated `view!` invocation never aborts scanning the file.
    pub body: Result<ViewBlock, SyntaxError>,
}

#[cfg(test)]
mod tests {
    use crate::ast::ViewNode;
    use crate::parser::parse_view_body;

    #[test]
    fn element_with_generics_is_not_primitive() {
        let block = parse_view_body("Node(gap: 8.0) Node::<i32>(gap: 8.0) ::Node(gap: 8.0)")
            .expect("parse elements");
        assert_eq!(block.children.len(), 3);
        let ViewNode::Element(plain) = &block.children[0] else {
            panic!("expected plain Node");
        };
        let ViewNode::Element(generic) = &block.children[1] else {
            panic!("expected generic Node");
        };
        let ViewNode::Element(leading) = &block.children[2] else {
            panic!("expected ::Node");
        };
        assert!(plain.is_primitive());
        assert!(generic.generics.is_some());
        assert!(!generic.is_primitive());
        assert!(leading.leading_colon);
        assert!(!leading.is_primitive());
    }
}
