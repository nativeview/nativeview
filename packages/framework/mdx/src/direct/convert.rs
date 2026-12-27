//! Lossless AST, directive, highlight, and frontmatter conversions between `nativeview-mdx`
//! crate types and `crate::spec` Hybrid FFI types.

use crate::ast::{
    Block as NativeBlock, CalloutKind as NativeCalloutKind, CardItem as NativeCardItem,
    CodeBlock as NativeCodeBlock, ComponentNode as NativeComponentNode,
    ComponentProp as NativeComponentProp, DirectiveBlock as NativeDirectiveBlock,
    Frontmatter as NativeFrontmatter, Inline as NativeInline, IslandTrigger as NativeIslandTrigger,
    ListItem as NativeListItem, MdxTableAlign as NativeMdxTableAlign, PropValue as NativePropValue,
    SourcePos as NativeSourcePos, StepItem as NativeStepItem, TabItem as NativeTabItem,
};
use crate::highlight::{
    HighlightSpan as NativeHighlightSpan, HighlightedCode as NativeHighlightedCode,
    MdxTokenKind as NativeMdxTokenKind,
};
use crate::spec::{
    Block, CalloutKind, CardItem, CodeBlock, ComponentNode, ComponentProp, DirectiveBlock,
    HighlightLine, HighlightSpan, Inline, IslandTrigger, KeyValue, ListItem, MdxTableAlign,
    MdxTokenKind, PropValue, SourcePos, StepItem, TabItem, TableCell, TableRow,
};

#[inline]
pub(super) fn to_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

#[inline]
const fn to_wire_token_kind(k: NativeMdxTokenKind) -> MdxTokenKind {
    match k {
        NativeMdxTokenKind::Plain => MdxTokenKind::Plain,
        NativeMdxTokenKind::Keyword => MdxTokenKind::Keyword,
        NativeMdxTokenKind::TypeName => MdxTokenKind::TypeName,
        NativeMdxTokenKind::StringLit => MdxTokenKind::StringLit,
        NativeMdxTokenKind::Comment => MdxTokenKind::Comment,
        NativeMdxTokenKind::Number => MdxTokenKind::Number,
        NativeMdxTokenKind::Function => MdxTokenKind::Function,
        NativeMdxTokenKind::Macro => MdxTokenKind::Macro,
        NativeMdxTokenKind::Attribute => MdxTokenKind::Attribute,
        NativeMdxTokenKind::Punctuation => MdxTokenKind::Punctuation,
        NativeMdxTokenKind::DiffAdd => MdxTokenKind::DiffAdd,
        NativeMdxTokenKind::DiffDel => MdxTokenKind::DiffDel,
    }
}

#[inline]
const fn to_wire_table_align(a: NativeMdxTableAlign) -> MdxTableAlign {
    match a {
        NativeMdxTableAlign::None => MdxTableAlign::Unset,
        NativeMdxTableAlign::Left => MdxTableAlign::Left,
        NativeMdxTableAlign::Center => MdxTableAlign::Center,
        NativeMdxTableAlign::Right => MdxTableAlign::Right,
    }
}

#[inline]
const fn to_wire_callout_kind(k: NativeCalloutKind) -> CalloutKind {
    match k {
        NativeCalloutKind::Tip => CalloutKind::Tip,
        NativeCalloutKind::Info => CalloutKind::Info,
        NativeCalloutKind::Warning => CalloutKind::Warning,
        NativeCalloutKind::Danger => CalloutKind::Danger,
        NativeCalloutKind::Note => CalloutKind::Note,
    }
}

#[inline]
const fn to_wire_island_trigger(t: NativeIslandTrigger) -> IslandTrigger {
    match t {
        NativeIslandTrigger::Load => IslandTrigger::Load,
        NativeIslandTrigger::Visible => IslandTrigger::Visible,
        NativeIslandTrigger::Idle => IslandTrigger::Idle,
        NativeIslandTrigger::Interaction => IslandTrigger::Interaction,
        NativeIslandTrigger::Adaptive => IslandTrigger::Adaptive,
    }
}

#[inline]
fn to_wire_pos(pos: NativeSourcePos) -> SourcePos {
    SourcePos {
        line: to_u32(pos.line),
        column: to_u32(pos.column),
    }
}

pub(super) fn to_wire_highlight_lines(
    code: &str,
    highlighted: &NativeHighlightedCode,
) -> Vec<HighlightLine> {
    highlighted
        .iter_lines()
        .map(|(line, spans)| HighlightLine {
            line_no: line.line_no,
            highlighted: line.highlighted,
            tokens: spans
                .iter()
                .map(|t: &NativeHighlightSpan| HighlightSpan {
                    kind: to_wire_token_kind(t.kind),
                    text: t.text(code).to_owned(),
                })
                .collect(),
        })
        .collect()
}

fn to_wire_prop_value(v: &NativePropValue) -> PropValue {
    match v {
        NativePropValue::String(s) => PropValue::Text(s.clone()),
        NativePropValue::Int(i) => PropValue::Integer(*i),
        NativePropValue::Float(f) => PropValue::Number(*f),
        NativePropValue::Bool(b) => PropValue::Flag(*b),
    }
}

fn to_wire_component(node: &NativeComponentNode) -> ComponentNode {
    ComponentNode {
        name: node.name.clone(),
        props: node
            .props
            .iter()
            .map(|p: &NativeComponentProp| ComponentProp {
                name: p.name.clone(),
                value: to_wire_prop_value(&p.value),
                pos: to_wire_pos(p.pos),
            })
            .collect(),
        children: node.children.iter().map(to_wire_block).collect(),
        self_closing: node.self_closing,
        pos: to_wire_pos(node.pos),
    }
}

fn to_wire_inline(inline: &NativeInline) -> Inline {
    match inline {
        NativeInline::Text(s) => Inline::Text(s.clone()),
        NativeInline::Strong(children) => {
            Inline::Strong(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Emphasis(children) => {
            Inline::Emphasis(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Strikethrough(children) => {
            Inline::Strikethrough(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Underline(children) => {
            Inline::Underline(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Highlight(children) => {
            Inline::Highlight(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Kbd(children) => {
            Inline::Kbd(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Subscript(children) => {
            Inline::Subscript(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Superscript(children) => {
            Inline::Superscript(children.iter().map(to_wire_inline).collect())
        }
        NativeInline::Code(s) => Inline::Code(s.clone()),
        NativeInline::Math(s) => Inline::Math(s.clone()),
        NativeInline::Link {
            text,
            url,
            title,
            pos,
        } => Inline::Link {
            text: text.iter().map(to_wire_inline).collect(),
            url: url.clone(),
            title: title.clone(),
            pos: to_wire_pos(*pos),
        },
        NativeInline::Image {
            alt,
            url,
            title,
            width,
            height,
            pos,
        } => Inline::Image {
            alt: alt.clone(),
            url: url.clone(),
            title: title.clone(),
            width: *width,
            height: *height,
            pos: to_wire_pos(*pos),
        },
        NativeInline::Autolink { url, pos } => Inline::Autolink {
            url: url.clone(),
            pos: to_wire_pos(*pos),
        },
        NativeInline::HardBreak => Inline::HardBreak,
        NativeInline::InlineComponent(node) => {
            Inline::InlineComponent(Box::new(to_wire_component(node)))
        }
    }
}

fn to_wire_directive(dir: &NativeDirectiveBlock) -> DirectiveBlock {
    match dir {
        NativeDirectiveBlock::Callout {
            kind,
            title,
            blocks,
            line,
        } => DirectiveBlock::Callout {
            kind: to_wire_callout_kind(*kind),
            title: title.clone(),
            blocks: blocks.iter().map(to_wire_block).collect(),
            line: to_u32(*line),
        },
        NativeDirectiveBlock::Tabs { items, line } => DirectiveBlock::Tabs {
            items: items
                .iter()
                .map(|t: &NativeTabItem| TabItem {
                    label: t.label.clone(),
                    blocks: t.blocks.iter().map(to_wire_block).collect(),
                    line: to_u32(t.line),
                })
                .collect(),
            line: to_u32(*line),
        },
        NativeDirectiveBlock::Steps { items, line } => DirectiveBlock::Steps {
            items: items
                .iter()
                .map(|s: &NativeStepItem| StepItem {
                    title: s.title.clone(),
                    blocks: s.blocks.iter().map(to_wire_block).collect(),
                    line: to_u32(s.line),
                })
                .collect(),
            line: to_u32(*line),
        },
        NativeDirectiveBlock::Cards { items, cols, line } => DirectiveBlock::Cards {
            items: items
                .iter()
                .map(|c: &NativeCardItem| CardItem {
                    title: c.title.clone(),
                    href: c.href.clone(),
                    description: c.description.clone(),
                    icon: c.icon.clone(),
                    blocks: c.blocks.iter().map(to_wire_block).collect(),
                    line: to_u32(c.line),
                })
                .collect(),
            cols: *cols,
            line: to_u32(*line),
        },
        NativeDirectiveBlock::Demo {
            id,
            hydrate,
            height,
            title,
            blocks,
            line,
        } => DirectiveBlock::Demo {
            id: id.clone(),
            hydrate: to_wire_island_trigger(*hydrate),
            height: *height,
            title: title.clone(),
            blocks: blocks.iter().map(to_wire_block).collect(),
            line: to_u32(*line),
        },
        NativeDirectiveBlock::Custom {
            name,
            attrs,
            blocks,
            line,
        } => DirectiveBlock::Custom {
            name: name.clone(),
            attrs: attrs
                .iter()
                .map(|(k, v)| KeyValue {
                    key: k.clone(),
                    value: v.clone(),
                })
                .collect(),
            blocks: blocks.iter().map(to_wire_block).collect(),
            line: to_u32(*line),
        },
    }
}

fn to_wire_code_block(cb: &NativeCodeBlock) -> CodeBlock {
    CodeBlock {
        lang: cb.lang.clone(),
        title: cb.title.clone(),
        highlight_lines: cb.highlight_lines.iter().copied().map(to_u32).collect(),
        show_line_numbers: cb.show_line_numbers,
        live: cb.live,
        meta: cb.meta.clone(),
        code: cb.code.clone(),
        highlighted: to_wire_highlight_lines(&cb.code, &cb.highlighted),
        line: to_u32(cb.line),
    }
}

pub(super) fn to_wire_block(block: &NativeBlock) -> Block {
    match block {
        NativeBlock::Heading {
            level,
            id,
            content,
            text,
            line,
        } => Block::Heading {
            level: *level,
            id: id.clone(),
            content: content.iter().map(to_wire_inline).collect(),
            text: text.clone(),
            line: to_u32(*line),
        },
        NativeBlock::Paragraph { content, line } => Block::Paragraph {
            content: content.iter().map(to_wire_inline).collect(),
            line: to_u32(*line),
        },
        NativeBlock::CodeBlock(cb) => Block::CodeBlock(to_wire_code_block(cb)),
        NativeBlock::Math { latex, line } => Block::Math {
            latex: latex.clone(),
            line: to_u32(*line),
        },
        NativeBlock::List {
            ordered,
            start,
            items,
            line,
        } => Block::List {
            ordered: *ordered,
            start: to_u32(*start),
            items: items
                .iter()
                .map(|it: &NativeListItem| ListItem {
                    checked: it.checked,
                    blocks: it.blocks.iter().map(to_wire_block).collect(),
                    line: to_u32(it.line),
                })
                .collect(),
            line: to_u32(*line),
        },
        NativeBlock::Table {
            alignments,
            headers,
            rows,
            line,
        } => Block::Table {
            alignments: alignments.iter().copied().map(to_wire_table_align).collect(),
            headers: headers
                .iter()
                .map(|cell| TableCell {
                    inlines: cell.iter().map(to_wire_inline).collect(),
                })
                .collect(),
            rows: rows
                .iter()
                .map(|row| TableRow {
                    cells: row
                        .iter()
                        .map(|cell| TableCell {
                            inlines: cell.iter().map(to_wire_inline).collect(),
                        })
                        .collect(),
                })
                .collect(),
            line: to_u32(*line),
        },
        NativeBlock::Blockquote { blocks, line } => Block::Blockquote {
            blocks: blocks.iter().map(to_wire_block).collect(),
            line: to_u32(*line),
        },
        NativeBlock::ThematicBreak { line } => Block::ThematicBreak {
            line: to_u32(*line),
        },
        NativeBlock::Directive(dir) => Block::Directive(Box::new(to_wire_directive(dir))),
        NativeBlock::Component(node) => Block::Component(Box::new(to_wire_component(node))),
        NativeBlock::Details {
            summary,
            blocks,
            open,
            line,
        } => Block::Details {
            summary: summary.iter().map(to_wire_inline).collect(),
            blocks: blocks.iter().map(to_wire_block).collect(),
            open: *open,
            line: to_u32(*line),
        },
    }
}

pub(super) fn flatten_frontmatter(fm: &NativeFrontmatter) -> Vec<KeyValue> {
    let mut out = Vec::new();
    if let Some(title) = &fm.title {
        out.push(KeyValue { key: "title".to_owned(), value: title.clone() });
    }
    if let Some(desc) = &fm.description {
        out.push(KeyValue { key: "description".to_owned(), value: desc.clone() });
    }
    if let Some(order) = fm.order {
        out.push(KeyValue { key: "order".to_owned(), value: order.to_string() });
    }
    if let Some(badge) = &fm.badge {
        out.push(KeyValue { key: "badge".to_owned(), value: badge.clone() });
    }
    if let Some(icon) = &fm.icon {
        out.push(KeyValue { key: "icon".to_owned(), value: icon.clone() });
    }
    if !fm.toc {
        out.push(KeyValue { key: "toc".to_owned(), value: "false".to_owned() });
    }
    if fm.draft {
        out.push(KeyValue { key: "draft".to_owned(), value: "true".to_owned() });
    }
    if let Some(canonical) = &fm.canonical {
        out.push(KeyValue { key: "canonical".to_owned(), value: canonical.clone() });
    }
    if !fm.tags.is_empty() {
        out.push(KeyValue { key: "tags".to_owned(), value: fm.tags.join(", ") });
    }
    for (k, v) in &fm.meta {
        out.push(KeyValue { key: k.clone(), value: v.clone() });
    }
    for (k, arr) in &fm.arrays {
        out.push(KeyValue { key: k.clone(), value: arr.join(", ") });
    }
    out
}
