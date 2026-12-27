//! Plain-text extraction across parsed Markdown/MDX block trees.

use crate::ast::{Block, DirectiveBlock};
use crate::inline::append_inline_plain_text;

pub(crate) fn collect_blocks_plain_text(blocks: &[Block]) -> String {
    let mut out = String::new();
    append_blocks_plain_text(blocks, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn append_blocks_plain_text(blocks: &[Block], out: &mut String) {
    for block in blocks {
        match block {
            Block::Heading { text, .. } => {
                out.push_str(text);
                out.push(' ');
            }
            Block::Paragraph { content, .. } => {
                append_inline_plain_text(content, out);
                out.push(' ');
            }
            Block::CodeBlock(cb) => {
                out.push_str(&cb.code);
                out.push(' ');
            }
            Block::Math { latex, .. } => {
                out.push_str(latex);
                out.push(' ');
            }
            Block::List { items, .. } => {
                for item in items {
                    append_blocks_plain_text(&item.blocks, out);
                }
            }
            Block::Table { headers, rows, .. } => {
                for h in headers {
                    append_inline_plain_text(h, out);
                    out.push(' ');
                }
                for row in rows {
                    for cell in row {
                        append_inline_plain_text(cell, out);
                        out.push(' ');
                    }
                }
            }
            Block::Blockquote { blocks, .. } => append_blocks_plain_text(blocks, out),
            Block::ThematicBreak { .. } => {}
            Block::Directive(dir) => match dir {
                DirectiveBlock::Callout { title, blocks, .. }
                | DirectiveBlock::Demo { title, blocks, .. } => {
                    if let Some(t) = title {
                        out.push_str(t);
                        out.push(' ');
                    }
                    append_blocks_plain_text(blocks, out);
                }
                DirectiveBlock::Tabs { items, .. } => {
                    for item in items {
                        out.push_str(&item.label);
                        out.push(' ');
                        append_blocks_plain_text(&item.blocks, out);
                    }
                }
                DirectiveBlock::Steps { items, .. } => {
                    for item in items {
                        out.push_str(&item.title);
                        out.push(' ');
                        append_blocks_plain_text(&item.blocks, out);
                    }
                }
                DirectiveBlock::Cards { items, .. } => {
                    for item in items {
                        out.push_str(&item.title);
                        out.push(' ');
                        if let Some(d) = &item.description {
                            out.push_str(d);
                            out.push(' ');
                        }
                        append_blocks_plain_text(&item.blocks, out);
                    }
                }
                DirectiveBlock::Custom { blocks, .. } => append_blocks_plain_text(blocks, out),
            },
            Block::Component(comp) => append_blocks_plain_text(&comp.children, out),
            Block::Details {
                summary, blocks, ..
            } => {
                append_inline_plain_text(summary, out);
                out.push(' ');
                append_blocks_plain_text(blocks, out);
            }
        }
    }
}
