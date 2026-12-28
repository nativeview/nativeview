//! The code of a style, element value, text, or live template as data.

use core::fmt;
use std::collections::HashSet;

use nativeview_codec::NvCodec;

/// Maximum nested container/component frame depth permitted inside a [`LiveTemplate`].
const MAX_TEMPLATE_DEPTH: usize = 256;

/// An expression that sets a style, such as `style.padding(8.0)`.
///
/// It has the parts of Rust that the class translation produces, and the literals and builder calls
/// that people write. Names stand for the items of `nativeview-style` they had in the source, by
/// their last two parts (`Overflow::Hidden`).
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub enum Expr {
    /// `true`
    Bool(bool),
    /// `10`, of any integer type.
    Int(i64),
    /// `0.5`
    Float(f32),
    /// `"Inter"`
    Str(String),
    /// A variable.
    Var(String),
    /// A constant, or a variant without fields: `Overflow::Hidden`.
    Const(String),
    /// A function, or a variant with fields: `Dimension::Points(4.0)`.
    Call(String, Vec<Expr>),
    /// Calls on a value, one after another: `style.padding(8.0).gap(4.0)`. A long style is one flat
    /// list and not a deep tree.
    Chain(Box<Expr>, Vec<Step>),
    /// `EdgeInsets { top: 4.0, .. }`
    Record(String, Vec<Field>),
    /// `[a, b]`
    List(Vec<Expr>),
    /// `if a { b } else { c }`
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `{ a; b }`. The value is that of the last one. What it declares ends with it.
    Block(Vec<Expr>),
    /// `let name = value;`
    Let(String, Box<Expr>),
    /// `name = value;`
    Set(String, Box<Expr>),
}

/// One call of an [`Expr::Chain`].
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub struct Step {
    /// Name of the method. A field is a method without arguments.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Expr>,
}

/// One field of an [`Expr::Record`].
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub struct Field {
    /// Name of the field.
    pub name: String,
    /// Its value.
    pub value: Expr,
}

/// Replacement structural template for a running `view!` site, preserving already-mounted compiled
/// slots and static nodes while inserting, moving, wrapping, unwrapping, or removing nodes live.
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub struct LiveTemplate {
    /// XXH64 fingerprint of the compiled `StaticTemplate` this live template targets.
    pub built_hash: u64,
    /// Ordered template operations executed by the live template reconciler.
    pub ops: Vec<TemplateOp>,
    /// Style expressions indexed by `style: Some(idx)` on node/leaf/text ops.
    pub styles: Vec<Expr>,
    /// Named prop `(name, expr)` pairs indexed by `props_start..props_start + props_len`.
    pub props: Vec<(String, Expr)>,
    /// Static text literals indexed by [`TemplateOp::Text`].
    pub texts: Vec<String>,
}

/// One instruction in a [`LiveTemplate`].
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub enum TemplateOp {
    /// Reuse an already-mounted compiled static node (prevents premature destroy & preserves
    /// scroll/focus).
    Keep(u16),
    /// Open a newly inserted container `Node`; matched by [`Self::CloseNode`].
    OpenNode {
        /// Optional index into [`LiveTemplate::styles`].
        style: Option<u16>,
        /// Start index into [`LiveTemplate::props`].
        props_start: u16,
        /// Count of prop entries starting at `props_start`.
        props_len: u16,
        /// 1-based line in the edited source.
        line: u32,
        /// 1-based column in the edited source.
        col: u32,
    },
    /// Reuse an already-mounted configured `Node` shell slot; subsequent ops until
    /// [`Self::CloseNode`] populate its children.
    OpenSlotNode(u16),
    /// Close the innermost [`Self::OpenNode`] or [`Self::OpenSlotNode`].
    CloseNode,
    /// Emit a childless `LeafNode` or childless `Node`.
    Leaf {
        /// Optional index into [`LiveTemplate::styles`].
        style: Option<u16>,
        /// Start index into [`LiveTemplate::props`].
        props_start: u16,
        /// Count of prop entries starting at `props_start`.
        props_len: u16,
        /// 1-based line in the edited source.
        line: u32,
        /// 1-based column in the edited source.
        col: u32,
    },
    /// Emit a static `Text` node with [`LiveTemplate::texts`]`[text]`.
    Text {
        /// Index into [`LiveTemplate::texts`].
        text: u16,
        /// Optional index into [`LiveTemplate::styles`].
        style: Option<u16>,
        /// Start index into [`LiveTemplate::props`].
        props_start: u16,
        /// Count of prop entries starting at `props_start`.
        props_len: u16,
        /// 1-based line in the edited source.
        line: u32,
        /// 1-based column in the edited source.
        col: u32,
    },
    /// Reuse an already-mounted compiled dynamic slot.
    Slot(u16),
    /// Construct a registered `#[component]` by name from literal props.
    NewComponent {
        /// Registered component name.
        name: String,
        /// Start index into [`LiveTemplate::props`].
        props_start: u16,
        /// Count of prop entries starting at `props_start`.
        props_len: u16,
        /// Whether subsequent ops up to [`Self::CloseComponent`] belong to this component's children.
        has_children: bool,
        /// 1-based line in the edited source.
        line: u32,
        /// 1-based column in the edited source.
        col: u32,
    },
    /// Close the innermost [`Self::NewComponent`] opened with `has_children: true`.
    CloseComponent,
}

/// Structural or built-compatibility validation error for a [`LiveTemplate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateCheckError {
    /// Compiled `built_hash` did not match the running template.
    BuiltHashMismatch {
        /// Hash of the compiled template running in the app.
        expected: u64,
        /// Hash carried by the incoming [`LiveTemplate`].
        found: u64,
    },
    /// `CloseNode` appeared with no open `OpenNode` or `OpenSlotNode` frame.
    UnexpectedCloseNode {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
    },
    /// `CloseComponent` appeared with no open `NewComponent { has_children: true }` frame.
    UnexpectedCloseComponent {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
    },
    /// A closing op did not match the innermost open frame (`Node` vs `Component`).
    MismatchedClose {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Expected closing op name.
        expected: &'static str,
        /// Actual closing op name found.
        found: &'static str,
    },
    /// One or more opened container/component frames were never closed.
    UnclosedFrame {
        /// Number of unclosed open frames at end of `ops`.
        depth: usize,
    },
    /// Container/component nesting exceeded the safety bound.
    NestingTooDeep {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Maximum allowed depth.
        max: usize,
    },
    /// Style table index was out of range.
    StyleOutOfBounds {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Out-of-bounds style index.
        index: u16,
        /// Length of [`LiveTemplate::styles`].
        len: usize,
    },
    /// Prop slice `props_start..props_start + props_len` was out of range.
    PropsOutOfBounds {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Start index.
        start: u16,
        /// Slice length.
        len: u16,
        /// Length of [`LiveTemplate::props`].
        total: usize,
    },
    /// Text table index was out of range.
    TextOutOfBounds {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Out-of-bounds text index.
        index: u16,
        /// Length of [`LiveTemplate::texts`].
        len: usize,
    },
    /// Compiled dynamic slot (`Slot` or `OpenSlotNode`) was referenced more than once.
    DuplicateSlot {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Duplicate compiled slot index.
        slot: u16,
    },
    /// Compiled static node (`Keep`) was referenced more than once.
    DuplicateKeep {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Duplicate compiled static node index.
        static_idx: u16,
    },
    /// Compiled dynamic slot (`Slot` or `OpenSlotNode`) exceeded the compiled slot count.
    SlotOutOfBounds {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Out-of-bounds slot index.
        slot: u16,
        /// Compiled slot count.
        count: u16,
    },
    /// Compiled static node (`Keep`) exceeded the compiled static node count.
    StaticOutOfBounds {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
        /// Out-of-bounds static index.
        static_idx: u16,
        /// Compiled static node count.
        count: u16,
    },
    /// `NewComponent` had an empty component name.
    EmptyComponentName {
        /// Index into [`LiveTemplate::ops`].
        op_index: usize,
    },
}

impl fmt::Display for TemplateCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuiltHashMismatch { expected, found } => {
                write!(
                    f,
                    "template built_hash mismatch: expected {expected:#x}, found {found:#x}"
                )
            }
            Self::UnexpectedCloseNode { op_index } => {
                write!(f, "unexpected CloseNode at op {op_index}")
            }
            Self::UnexpectedCloseComponent { op_index } => {
                write!(f, "unexpected CloseComponent at op {op_index}")
            }
            Self::MismatchedClose {
                op_index,
                expected,
                found,
            } => write!(
                f,
                "mismatched close at op {op_index}: expected {expected}, found {found}"
            ),
            Self::UnclosedFrame { depth } => {
                write!(f, "{depth} unclosed template frame(s) at end of ops")
            }
            Self::NestingTooDeep { op_index, max } => {
                write!(
                    f,
                    "template nesting exceeds max depth {max} at op {op_index}"
                )
            }
            Self::StyleOutOfBounds {
                op_index,
                index,
                len,
            } => write!(
                f,
                "style index {index} out of bounds (len {len}) at op {op_index}"
            ),
            Self::PropsOutOfBounds {
                op_index,
                start,
                len,
                total,
            } => write!(
                f,
                "props slice {start}..+{len} out of bounds (total {total}) at op {op_index}"
            ),
            Self::TextOutOfBounds {
                op_index,
                index,
                len,
            } => write!(
                f,
                "text index {index} out of bounds (len {len}) at op {op_index}"
            ),
            Self::DuplicateSlot { op_index, slot } => {
                write!(f, "duplicate compiled slot {slot} at op {op_index}")
            }
            Self::DuplicateKeep {
                op_index,
                static_idx,
            } => write!(f, "duplicate Keep({static_idx}) at op {op_index}"),
            Self::SlotOutOfBounds {
                op_index,
                slot,
                count,
            } => write!(
                f,
                "compiled slot {slot} out of bounds (count {count}) at op {op_index}"
            ),
            Self::StaticOutOfBounds {
                op_index,
                static_idx,
                count,
            } => write!(
                f,
                "compiled static node {static_idx} out of bounds (count {count}) at op {op_index}"
            ),
            Self::EmptyComponentName { op_index } => {
                write!(f, "empty NewComponent name at op {op_index}")
            }
        }
    }
}

impl std::error::Error for TemplateCheckError {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenFrame {
    Node,
    Component,
}

impl LiveTemplate {
    /// Validates internal structural invariants before the template is accepted by the runtime:
    /// balanced `OpenNode`/`OpenSlotNode`/`CloseNode` and `NewComponent`/`CloseComponent` frames,
    /// index bounds into `styles`, `props`, and `texts`, non-empty component names, and zero
    /// duplicate `Slot`, `OpenSlotNode`, or `Keep` references.
    pub fn check_structure(&self) -> Result<(), TemplateCheckError> {
        let mut stack: Vec<OpenFrame> = Vec::new();
        let mut seen_slots: HashSet<u16> = HashSet::new();
        let mut seen_keeps: HashSet<u16> = HashSet::new();

        let check_style = |op_index: usize, style: Option<u16>| -> Result<(), TemplateCheckError> {
            if let Some(index) = style
                && usize::from(index) >= self.styles.len()
            {
                return Err(TemplateCheckError::StyleOutOfBounds {
                    op_index,
                    index,
                    len: self.styles.len(),
                });
            }
            Ok(())
        };

        let check_props =
            |op_index: usize, start: u16, len: u16| -> Result<(), TemplateCheckError> {
                let end = usize::from(start).checked_add(usize::from(len));
                if end.is_none_or(|e| e > self.props.len()) {
                    return Err(TemplateCheckError::PropsOutOfBounds {
                        op_index,
                        start,
                        len,
                        total: self.props.len(),
                    });
                }
                Ok(())
            };

        for (op_index, op) in self.ops.iter().enumerate() {
            match op {
                TemplateOp::Keep(idx) => {
                    if !seen_keeps.insert(*idx) {
                        return Err(TemplateCheckError::DuplicateKeep {
                            op_index,
                            static_idx: *idx,
                        });
                    }
                }
                TemplateOp::OpenNode {
                    style,
                    props_start,
                    props_len,
                    ..
                } => {
                    check_style(op_index, *style)?;
                    check_props(op_index, *props_start, *props_len)?;
                    if stack.len() >= MAX_TEMPLATE_DEPTH {
                        return Err(TemplateCheckError::NestingTooDeep {
                            op_index,
                            max: MAX_TEMPLATE_DEPTH,
                        });
                    }
                    stack.push(OpenFrame::Node);
                }
                TemplateOp::OpenSlotNode(slot) => {
                    if !seen_slots.insert(*slot) {
                        return Err(TemplateCheckError::DuplicateSlot {
                            op_index,
                            slot: *slot,
                        });
                    }
                    if stack.len() >= MAX_TEMPLATE_DEPTH {
                        return Err(TemplateCheckError::NestingTooDeep {
                            op_index,
                            max: MAX_TEMPLATE_DEPTH,
                        });
                    }
                    stack.push(OpenFrame::Node);
                }
                TemplateOp::CloseNode => match stack.pop() {
                    Some(OpenFrame::Node) => {}
                    Some(OpenFrame::Component) => {
                        return Err(TemplateCheckError::MismatchedClose {
                            op_index,
                            expected: "CloseComponent",
                            found: "CloseNode",
                        });
                    }
                    None => {
                        return Err(TemplateCheckError::UnexpectedCloseNode { op_index });
                    }
                },
                TemplateOp::Leaf {
                    style,
                    props_start,
                    props_len,
                    ..
                } => {
                    check_style(op_index, *style)?;
                    check_props(op_index, *props_start, *props_len)?;
                }
                TemplateOp::Text {
                    text,
                    style,
                    props_start,
                    props_len,
                    ..
                } => {
                    if usize::from(*text) >= self.texts.len() {
                        return Err(TemplateCheckError::TextOutOfBounds {
                            op_index,
                            index: *text,
                            len: self.texts.len(),
                        });
                    }
                    check_style(op_index, *style)?;
                    check_props(op_index, *props_start, *props_len)?;
                }
                TemplateOp::Slot(slot) => {
                    if !seen_slots.insert(*slot) {
                        return Err(TemplateCheckError::DuplicateSlot {
                            op_index,
                            slot: *slot,
                        });
                    }
                }
                TemplateOp::NewComponent {
                    name,
                    props_start,
                    props_len,
                    has_children,
                    ..
                } => {
                    if name.is_empty() {
                        return Err(TemplateCheckError::EmptyComponentName { op_index });
                    }
                    check_props(op_index, *props_start, *props_len)?;
                    if *has_children {
                        if stack.len() >= MAX_TEMPLATE_DEPTH {
                            return Err(TemplateCheckError::NestingTooDeep {
                                op_index,
                                max: MAX_TEMPLATE_DEPTH,
                            });
                        }
                        stack.push(OpenFrame::Component);
                    }
                }
                TemplateOp::CloseComponent => match stack.pop() {
                    Some(OpenFrame::Component) => {}
                    Some(OpenFrame::Node) => {
                        return Err(TemplateCheckError::MismatchedClose {
                            op_index,
                            expected: "CloseNode",
                            found: "CloseComponent",
                        });
                    }
                    None => {
                        return Err(TemplateCheckError::UnexpectedCloseComponent { op_index });
                    }
                },
            }
        }

        if !stack.is_empty() {
            return Err(TemplateCheckError::UnclosedFrame { depth: stack.len() });
        }
        Ok(())
    }

    /// Validates this template against the compiled template's `(built_hash, slot_count,
    /// static_count)` in addition to [`Self::check_structure`].
    pub fn check_against_built(
        &self,
        built_hash: u64,
        slot_count: u16,
        static_count: u16,
    ) -> Result<(), TemplateCheckError> {
        if self.built_hash != built_hash {
            return Err(TemplateCheckError::BuiltHashMismatch {
                expected: built_hash,
                found: self.built_hash,
            });
        }
        self.check_structure()?;
        for (op_index, op) in self.ops.iter().enumerate() {
            match *op {
                TemplateOp::Slot(slot) | TemplateOp::OpenSlotNode(slot) if slot >= slot_count => {
                    return Err(TemplateCheckError::SlotOutOfBounds {
                        op_index,
                        slot,
                        count: slot_count,
                    });
                }
                TemplateOp::Keep(static_idx) if static_idx >= static_count => {
                    return Err(TemplateCheckError::StaticOutOfBounds {
                        op_index,
                        static_idx,
                        count: static_count,
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// What stands at a place of the source now, where the app was built with something else.
/// `nv` sends the app all of them (`HotPatchMsg::SourceEdits`).
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub struct Edit {
    /// File, as `core::panic::Location` names it.
    pub file: String,
    /// Line in the source the app was built from.
    pub line: u32,
    /// Column in that line.
    pub column: u32,
    /// The new code.
    pub code: Code,
}

/// What can stand at a place.
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub enum Code {
    /// A class string or a call on a style. The program sets [`STYLE`].
    Style(Expr),
    /// The value of an input of an element.
    Value(Expr),
    /// A text with expressions in it: `"{count} items"`.
    Text(Vec<Part>),
    /// A replacement structural template for a running `view!` site.
    Template(LiveTemplate),
}

/// A part of a text.
#[derive(Clone, Debug, PartialEq, NvCodec)]
pub enum Part {
    /// Characters.
    Str(String),
    /// The expression with this number, counted from 0 in the source the app was built from. Only
    /// the compiler can carry it out, so it has to be one that the app has.
    Hole(u32),
}

/// The variable that holds the style. A program for a place in the source starts with the style as
/// the writes before it left it, and ends with what is in this variable.
pub const STYLE: &str = "__nv_style";
/// The variable that holds the theme.
pub const THEME: &str = "__nv_theme";
/// The variable that holds platform, direction and insets.
pub const ENV: &str = "__nv_env";
