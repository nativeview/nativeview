//! Single-source syntactic `view!` template node classifier and canonical pre-order planner.
//!
//! - [`classify_node`] is the single-source per-node syntactic classifier shared by
//!   `nativeview-view-macros` and `nativeview-edit` (zero external dependencies).
//! - [`walk_template_block`] produces the canonical Slice 4B/4C live-template [`TemplatePlan`]
//!   (emitting [`PlanOp::OpenSlotNode`] for configured `Node(...) { children... }` and covering
//!   every [`ViewBlock`], including dynamic-only and `#[cfg]`-attributed blocks) together with a
//!   whitespace/comment/raw-string-spelling-independent `const fn xxh64` [`TemplatePlan::built_hash`].
//!   In Slice 4A, `nativeview-view-macros`'s release `StaticTemplate` lowering uses
//!   [`classify_node`] directly (treating configured `Node`s as single slots with nested templates
//!   and bypassing `StaticTemplate` for dynamic-only/`#[cfg]` blocks); Slice 4B unifies `origins`
//!   mode onto [`walk_template_block`].

use core::fmt;

use nativeview_hash::Xxh64Hasher;
pub use nativeview_hash::xxh64 as xxh64_oneshot;

use crate::ast::{ElementNode, ExprSpan, ViewArg, ViewBlock, ViewNode};
use crate::interp::{StringAnalysis, analyze_string_literal};
use crate::lexer::{ByteSpan, Lex, Tok};

/// Syntactic template classification of one [`ViewNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeClass {
    /// Bare `Node` with zero args or a single literal `class: "..."` arg (and no outer attributes
    /// on the node or any of its children).
    StaticNode {
        /// Byte span of the literal `class: "..."` value, if present.
        class_span: Option<ByteSpan>,
    },
    /// Configured `Node(props...) { children... }` with dynamic/non-class props (and no `#[cfg]`
    /// attributes on args or children): the node shell is a compiled slot while its children stay
    /// in the live-template op stream.
    OpenSlotNode {
        /// Byte span of a literal `class: "..."` value if one was passed alongside other props.
        class_span: Option<ByteSpan>,
    },
    /// `LeafNode` with zero args or a single literal `class: "..."` arg (and no children).
    StaticLeaf {
        /// Byte span of the literal `class: "..."` value, if present.
        class_span: Option<ByteSpan>,
    },
    /// Static bare text literal (`"..."`) or `Text("lit", class: "...")` with zero `{expr}`
    /// interpolations.
    StaticText {
        /// Byte span of the string literal token, or an empty span at `tag_span.start` for bare
        /// `Text()` / `Text(class: "...")`.
        text_span: ByteSpan,
        /// Byte span of the literal `class: "..."` value, if present.
        class_span: Option<ByteSpan>,
    },
    /// Dynamic slot: component calls, `if`/`match`/`for`, `{expr}`, interpolated text,
    /// `#[cfg]`-attributed nodes, configured childless `Node(...)`, or configured `LeafNode`/`Text`.
    DynamicSlot,
}

/// One deterministic pre-order template operation produced by [`walk_template_block`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanOp {
    /// Static container `Node` opening a child frame; matched by [`Self::CloseNode`].
    OpenNode {
        /// Deterministic 0-based static-node ordinal in pre-order.
        static_idx: u16,
        /// Byte span covering this element.
        span: ByteSpan,
        /// Byte span of the literal `class: "..."` value, if present.
        class_span: Option<ByteSpan>,
    },
    /// Configured `Node(props...) { children... }` shell backed by compiled slot `slot_idx`;
    /// matched by [`Self::CloseNode`].
    OpenSlotNode {
        /// Deterministic 0-based compiled slot ordinal in pre-order (shared with [`Self::Slot`]).
        slot_idx: u16,
        /// Byte span covering this element.
        span: ByteSpan,
        /// Byte span of a literal `class: "..."` value, if present.
        class_span: Option<ByteSpan>,
    },
    /// Closes the innermost [`Self::OpenNode`] or [`Self::OpenSlotNode`].
    CloseNode,
    /// Static childless `Node` or `LeafNode`.
    Leaf {
        /// Deterministic 0-based static-node ordinal in pre-order.
        static_idx: u16,
        /// Byte span covering this element.
        span: ByteSpan,
        /// Byte span of the literal `class: "..."` value, if present.
        class_span: Option<ByteSpan>,
    },
    /// Static `TextLit` or `Text("lit", class: "...")`.
    Text {
        /// Deterministic 0-based static-node ordinal in pre-order.
        static_idx: u16,
        /// Byte span covering this node.
        span: ByteSpan,
        /// Byte span of the string literal token (empty span for bare `Text()`).
        text_span: ByteSpan,
        /// Byte span of the literal `class: "..."` value, if present.
        class_span: Option<ByteSpan>,
    },
    /// Dynamic slot (component, control flow, `{expr}`, interpolated text, configured leaf/node).
    Slot {
        /// Deterministic 0-based compiled slot ordinal in pre-order (shared with
        /// [`Self::OpenSlotNode`]).
        slot_idx: u16,
        /// Byte span covering this node.
        span: ByteSpan,
    },
}

/// Error returned by [`walk_template_block`] when a `view!` block exceeds the `u16` template
/// table ordinal limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplatePlanError {
    /// More than `u16::MAX` static nodes (`OpenNode`, `Leaf`, `Text`) in a single template block.
    TooManyStaticNodes,
    /// More than `u16::MAX` compiled dynamic slots (`Slot` + `OpenSlotNode`) in a single block.
    TooManySlots,
}

impl fmt::Display for TemplatePlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooManyStaticNodes => "view! template exceeds u16::MAX static nodes",
            Self::TooManySlots => "view! template exceeds u16::MAX dynamic slots",
        })
    }
}

impl std::error::Error for TemplatePlanError {}

/// Deterministic pre-order template plan and XXH64 structural fingerprint for one [`ViewBlock`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatePlan {
    /// Ordered template operations.
    pub ops: Vec<PlanOp>,
    /// Total count of static nodes (`OpenNode`, `Leaf`, `Text`).
    pub static_count: u16,
    /// Total count of dynamic slots (`Slot` + `OpenSlotNode`).
    pub slot_count: u16,
    /// Whitespace- and comment-independent XXH64 fingerprint of this compiled template skeleton.
    pub built_hash: u64,
}

/// Classifies a single [`ViewNode`] using `lex` (zero `syn` dependency).
pub fn classify_node(node: &ViewNode, lex: &Lex<'_>) -> NodeClass {
    if !node.attrs().is_empty() {
        return NodeClass::DynamicSlot;
    }
    match node {
        ViewNode::TextLit(lit) => match lit.analysis {
            StringAnalysis::Static(_) => NodeClass::StaticText {
                text_span: lit.span,
                class_span: None,
            },
            StringAnalysis::Dynamic(_) => NodeClass::DynamicSlot,
        },
        ViewNode::Element(el) if el.is_primitive() => classify_primitive_element(el, lex),
        _ => NodeClass::DynamicSlot,
    }
}

/// Extracts the byte span of a static, interpolation-free `class: "..."` argument using `lex`.
pub fn extract_static_class_arg(arg: &ViewArg, lex: &Lex<'_>) -> Option<ByteSpan> {
    let ViewArg::Named {
        attrs, name, value, ..
    } = arg
    else {
        return None;
    };
    if !attrs.is_empty() || name != "class" {
        return None;
    }
    static_string_span(value, lex)
}

fn static_string_span(expr: &ExprSpan, lex: &Lex<'_>) -> Option<ByteSpan> {
    let tok = lex.tokens.partition_point(|t| t.start < expr.span.start);
    if tok >= lex.len() || !lex.is_string_lit(tok) {
        return None;
    }
    let token = lex.tokens[tok];
    if token.start != expr.span.start || token.end != expr.span.end {
        return None;
    }
    match analyze_string_literal(lex.text(tok), token.kind == Tok::RawStr) {
        Ok(StringAnalysis::Static(_)) => Some(expr.span),
        _ => None,
    }
}

fn unescaped_static_string(span: ByteSpan, lex: &Lex<'_>) -> String {
    if span.is_empty() {
        return String::new();
    }
    let tok = lex.tokens.partition_point(|t| t.start < span.start);
    if tok < lex.len()
        && lex.is_string_lit(tok)
        && lex.tokens[tok].start == span.start
        && lex.tokens[tok].end == span.end
        && let Ok(StringAnalysis::Static(s)) =
            analyze_string_literal(lex.text(tok), lex.kind(tok) == Tok::RawStr)
    {
        return s;
    }
    span.slice(lex.src).to_owned()
}

fn classify_primitive_element(el: &ElementNode, lex: &Lex<'_>) -> NodeClass {
    let args = el.args.as_deref().unwrap_or(&[]);
    let children = el
        .children
        .as_ref()
        .map_or(&[][..], |b| b.children.as_slice());

    match el.tag_name() {
        "Text" => {
            if !children.is_empty() {
                return NodeClass::DynamicSlot;
            }
            let (mut text_span, mut class_span) = (None, None);
            for (idx, arg) in args.iter().enumerate() {
                match arg {
                    ViewArg::Positional { attrs, value } => {
                        if !attrs.is_empty() || text_span.is_some() {
                            return NodeClass::DynamicSlot;
                        }
                        let is_static = if idx == 0
                            && let Some(ref a) = el.text_arg
                        {
                            a.is_static()
                        } else {
                            static_string_span(value, lex).is_some()
                        };
                        if !is_static {
                            return NodeClass::DynamicSlot;
                        }
                        text_span = Some(value.span);
                    }
                    ViewArg::Named { .. } => {
                        if class_span.is_some() {
                            return NodeClass::DynamicSlot;
                        }
                        let Some(cs) = extract_static_class_arg(arg, lex) else {
                            return NodeClass::DynamicSlot;
                        };
                        class_span = Some(cs);
                    }
                }
            }
            let text_span =
                text_span.unwrap_or_else(|| ByteSpan::new(el.tag_span.start, el.tag_span.start));
            NodeClass::StaticText {
                text_span,
                class_span,
            }
        }
        "LeafNode" => {
            if !children.is_empty() {
                return NodeClass::DynamicSlot;
            }
            match args {
                [] => NodeClass::StaticLeaf { class_span: None },
                [single] => {
                    extract_static_class_arg(single, lex).map_or(NodeClass::DynamicSlot, |cs| {
                        NodeClass::StaticLeaf {
                            class_span: Some(cs),
                        }
                    })
                }
                _ => NodeClass::DynamicSlot,
            }
        }
        "Node" => {
            if children.iter().any(|c| !c.attrs().is_empty()) {
                return NodeClass::DynamicSlot;
            }
            match args {
                [] => NodeClass::StaticNode { class_span: None },
                [single] => {
                    if let Some(cs) = extract_static_class_arg(single, lex) {
                        return NodeClass::StaticNode {
                            class_span: Some(cs),
                        };
                    }
                    if children.is_empty() || !single.attrs().is_empty() {
                        return NodeClass::DynamicSlot;
                    }
                    NodeClass::OpenSlotNode { class_span: None }
                }
                _ => {
                    if children.is_empty() || args.iter().any(|a| !a.attrs().is_empty()) {
                        return NodeClass::DynamicSlot;
                    }
                    let class_span = args
                        .iter()
                        .rev()
                        .find_map(|a| extract_static_class_arg(a, lex));
                    NodeClass::OpenSlotNode { class_span }
                }
            }
        }
        _ => NodeClass::DynamicSlot,
    }
}

/// Walks `block` in canonical pre-order, assigning deterministic `static_idx` and `slot_idx`
/// ordinals and computing a whitespace/comment-independent XXH64 `built_hash`.
///
/// # Errors
/// Returns [`TemplatePlanError`] if the block exceeds `u16::MAX` static nodes or dynamic slots.
pub fn walk_template_block(
    block: &ViewBlock,
    lex: &Lex<'_>,
) -> Result<TemplatePlan, TemplatePlanError> {
    let mut state = WalkState {
        lex,
        ops: Vec::new(),
        static_count: 0,
        slot_count: 0,
        hasher: Xxh64Hasher::new(0),
    };
    state.hasher.update(b"nv.template.plan.v1");
    for child in &block.children {
        state.visit(child)?;
    }
    state.hasher.update_u32(state.ops.len() as u32);
    state.hash_u16(state.static_count);
    state.hash_u16(state.slot_count);
    Ok(TemplatePlan {
        ops: state.ops,
        static_count: state.static_count,
        slot_count: state.slot_count,
        built_hash: state.hasher.digest(),
    })
}

struct WalkState<'a> {
    lex: &'a Lex<'a>,
    ops: Vec<PlanOp>,
    static_count: u16,
    slot_count: u16,
    hasher: Xxh64Hasher,
}

impl WalkState<'_> {
    #[inline]
    fn hash_u16(&mut self, v: u16) {
        self.hasher.update(&v.to_le_bytes());
    }
    fn alloc_static_idx(&mut self) -> Result<u16, TemplatePlanError> {
        let idx = self.static_count;
        self.static_count = self
            .static_count
            .checked_add(1)
            .ok_or(TemplatePlanError::TooManyStaticNodes)?;
        Ok(idx)
    }

    fn alloc_slot_idx(&mut self) -> Result<u16, TemplatePlanError> {
        let idx = self.slot_count;
        self.slot_count = self
            .slot_count
            .checked_add(1)
            .ok_or(TemplatePlanError::TooManySlots)?;
        Ok(idx)
    }

    fn hash_opt_str(&mut self, span: Option<ByteSpan>) {
        match span {
            None => self.hasher.update(&[0]),
            Some(s) => {
                let text = unescaped_static_string(s, self.lex);
                self.hasher.update(&[1]);
                self.hasher.update_u32(text.len() as u32);
                self.hasher.update(text.as_bytes());
            }
        }
    }

    fn visit(&mut self, node: &ViewNode) -> Result<(), TemplatePlanError> {
        let span = node.span();
        match classify_node(node, self.lex) {
            NodeClass::StaticText {
                text_span,
                class_span,
            } => {
                let static_idx = self.alloc_static_idx()?;
                let text = unescaped_static_string(text_span, self.lex);
                self.hasher.update(&[5]);
                self.hash_u16(static_idx);
                self.hasher.update_u32(text.len() as u32);
                self.hasher.update(text.as_bytes());
                self.hash_opt_str(class_span);
                self.ops.push(PlanOp::Text {
                    static_idx,
                    span,
                    text_span,
                    class_span,
                });
            }
            NodeClass::StaticLeaf { class_span } => {
                let static_idx = self.alloc_static_idx()?;
                self.hasher.update(&[4]);
                self.hash_u16(static_idx);
                self.hash_opt_str(class_span);
                self.ops.push(PlanOp::Leaf {
                    static_idx,
                    span,
                    class_span,
                });
            }
            NodeClass::StaticNode { class_span } => {
                let children = match node {
                    ViewNode::Element(el) => el
                        .children
                        .as_ref()
                        .map_or(&[][..], |b| b.children.as_slice()),
                    _ => &[],
                };
                let static_idx = self.alloc_static_idx()?;
                if children.is_empty() {
                    self.hasher.update(&[4]);
                    self.hash_u16(static_idx);
                    self.hash_opt_str(class_span);
                    self.ops.push(PlanOp::Leaf {
                        static_idx,
                        span,
                        class_span,
                    });
                } else {
                    self.hasher.update(&[1]);
                    self.hash_u16(static_idx);
                    self.hash_opt_str(class_span);
                    self.ops.push(PlanOp::OpenNode {
                        static_idx,
                        span,
                        class_span,
                    });
                    for child in children {
                        self.visit(child)?;
                    }
                    self.hasher.update(&[3]);
                    self.ops.push(PlanOp::CloseNode);
                }
            }
            NodeClass::OpenSlotNode { class_span } => {
                let children = match node {
                    ViewNode::Element(el) => el
                        .children
                        .as_ref()
                        .map_or(&[][..], |b| b.children.as_slice()),
                    _ => &[],
                };
                let slot_idx = self.alloc_slot_idx()?;
                self.hasher.update(&[2]);
                self.hash_u16(slot_idx);
                self.hash_opt_str(class_span);
                self.ops.push(PlanOp::OpenSlotNode {
                    slot_idx,
                    span,
                    class_span,
                });
                for child in children {
                    self.visit(child)?;
                }
                self.hasher.update(&[3]);
                self.ops.push(PlanOp::CloseNode);
            }
            NodeClass::DynamicSlot => {
                let slot_idx = self.alloc_slot_idx()?;
                self.hasher.update(&[6]);
                self.hash_u16(slot_idx);
                self.ops.push(PlanOp::Slot { slot_idx, span });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LexTables, parse_view_body};

    fn plan(src: &str) -> TemplatePlan {
        let tables = LexTables::tokenize(src).expect("lex");
        let lex = tables.lex(src);
        let block = parse_view_body(src).expect("parse");
        walk_template_block(&block, &lex).expect("plan within u16 bounds")
    }

    #[test]
    fn classifies_all_five_categories_and_assigns_deterministic_indices() {
        let src = r#"
            Node(class: "flex-col") {
                "Static bare"
                Text("Static text", class: "text-sm")
                LeafNode(class: "h-1")
                Node(gap: 8.0, class: "p-2") {
                    Text("Inside configured")
                    Button(label: "Go")
                }
                Text("Dyn {count}")
                if show { Text("cond") }
            }
            #[cfg(test)]
            Text("cfg-gated")
        "#;
        let p = plan(src);
        assert_eq!((p.static_count, p.slot_count), (5, 5));
        assert!(matches!(
            p.ops[0],
            PlanOp::OpenNode {
                static_idx: 0,
                class_span: Some(_),
                ..
            }
        ));
        assert!(matches!(
            p.ops[1],
            PlanOp::Text {
                static_idx: 1,
                class_span: None,
                ..
            }
        ));
        assert!(matches!(
            p.ops[2],
            PlanOp::Text {
                static_idx: 2,
                class_span: Some(_),
                ..
            }
        ));
        assert!(matches!(
            p.ops[3],
            PlanOp::Leaf {
                static_idx: 3,
                class_span: Some(_),
                ..
            }
        ));
        assert!(matches!(
            p.ops[4],
            PlanOp::OpenSlotNode {
                slot_idx: 0,
                class_span: Some(_),
                ..
            }
        ));
        assert!(matches!(p.ops[5], PlanOp::Text { static_idx: 4, .. }));
        assert!(matches!(p.ops[6], PlanOp::Slot { slot_idx: 1, .. }));
        assert!(matches!(p.ops[7], PlanOp::CloseNode));
        assert!(matches!(p.ops[8], PlanOp::Slot { slot_idx: 2, .. }));
        assert!(matches!(p.ops[9], PlanOp::Slot { slot_idx: 3, .. }));
        assert!(matches!(p.ops[10], PlanOp::CloseNode));
        assert!(matches!(p.ops[11], PlanOp::Slot { slot_idx: 4, .. }));
    }

    #[test]
    fn built_hash_is_invariant_to_whitespace_comments_and_raw_string_spelling() {
        let formatted = "// comment\nNode(class: r#\"p-4 gap-2\"#) { Text(r#\"Hello\"#, class: \"text-sm\") Card(title: \"X\") }";
        let compact = r#"Node(class:"p-4 gap-2"){Text("Hello",class:"text-sm") Card(title:"X")}"#;
        let different = r#"Node(class:"p-6 gap-2"){Text("Hello",class:"text-sm") Card(title:"X")}"#;
        assert_eq!(plan(formatted).built_hash, plan(compact).built_hash);
        assert_ne!(plan(formatted).built_hash, plan(different).built_hash);
    }

    #[test]
    fn edge_cases_childless_configured_node_and_cfg_children_and_qualified_tags() {
        let p = plan(
            r#"
            Node(gap: 8.0)
            Node { #[cfg(test)] Text("a") }
            ::Node { Text("b") }
            Node::<i32> { Text("c") }
            Text()
            Text(class: "text-xs")
            LeafNode(test_id: "id")
        "#,
        );
        assert_eq!((p.static_count, p.slot_count), (2, 5));
        assert!(
            matches!(p.ops[4], PlanOp::Text { text_span, class_span: None, .. } if text_span.is_empty())
        );
        assert!(
            matches!(p.ops[5], PlanOp::Text { text_span, class_span: Some(_), .. } if text_span.is_empty())
        );
    }
}
