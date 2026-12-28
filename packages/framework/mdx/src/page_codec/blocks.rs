//! Binary encoding/decoding for recursive MDX AST [`Block`], [`Inline`], [`DirectiveBlock`], and
//! [`ComponentNode`] trees with strict nesting-depth checks.

use std::collections::BTreeMap;

use nativeview_codec::{ByteReader, ByteWriter};

use crate::ast::{
    Block, CalloutKind, CardItem, CodeBlock, DirectiveBlock, IslandTrigger, ListItem,
    MdxTableAlign, StepItem, TabItem,
};
use crate::highlight::{HighlightLine, HighlightSpan, HighlightedCode, MdxTokenKind};

use super::inlines::{
    decode_tag, encode_callout_kind, encode_island_trigger, encode_table_align, encode_token_kind,
    read_component, read_inlines, write_component, write_inlines,
};
use super::{
    PageCodecError, check_depth, read_compact_string, read_count, read_opt_compact_string,
    read_usize, write_compact_str, write_count, write_opt_compact_str, write_usize,
};

pub(crate) fn write_blocks(w: &mut ByteWriter, blocks: &[Block]) -> Result<(), PageCodecError> {
    write_count(w, blocks.len())?;
    for block in blocks {
        write_block(w, block)?;
    }
    Ok(())
}

pub(crate) fn read_blocks(
    r: &mut ByteReader<'_>,
    depth: usize,
) -> Result<Vec<Block>, PageCodecError> {
    check_depth(depth)?;
    let count = read_count(r, 1)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(read_block(r, depth)?);
    }
    Ok(out)
}

fn write_block(w: &mut ByteWriter, block: &Block) -> Result<(), PageCodecError> {
    match block {
        Block::Heading {
            level,
            id,
            content,
            text,
            line,
        } => {
            w.write_u8(0);
            w.write_u8(*level);
            write_compact_str(w, id)?;
            write_inlines(w, content)?;
            write_compact_str(w, text)?;
            write_usize(w, *line)?;
        }
        Block::Paragraph { content, line } => {
            w.write_u8(1);
            write_inlines(w, content)?;
            write_usize(w, *line)?;
        }
        Block::CodeBlock(cb) => {
            w.write_u8(2);
            write_code_block(w, cb)?;
        }
        Block::Math { latex, line } => {
            w.write_u8(3);
            write_compact_str(w, latex)?;
            write_usize(w, *line)?;
        }
        Block::List {
            ordered,
            start,
            items,
            line,
        } => {
            w.write_u8(4);
            w.write_bool(*ordered);
            write_usize(w, *start)?;
            write_count(w, items.len())?;
            for item in items {
                match item.checked {
                    None => w.write_u8(0),
                    Some(false) => w.write_u8(1),
                    Some(true) => w.write_u8(2),
                }
                write_blocks(w, &item.blocks)?;
                write_usize(w, item.line)?;
            }
            write_usize(w, *line)?;
        }
        Block::Table {
            alignments,
            headers,
            rows,
            line,
        } => {
            w.write_u8(5);
            write_count(w, alignments.len())?;
            for align in alignments {
                w.write_u8(encode_table_align(*align));
            }
            write_count(w, headers.len())?;
            for h in headers {
                write_inlines(w, h)?;
            }
            write_count(w, rows.len())?;
            for row in rows {
                write_count(w, row.len())?;
                for cell in row {
                    write_inlines(w, cell)?;
                }
            }
            write_usize(w, *line)?;
        }
        Block::Blockquote { blocks, line } => {
            w.write_u8(6);
            write_blocks(w, blocks)?;
            write_usize(w, *line)?;
        }
        Block::ThematicBreak { line } => {
            w.write_u8(7);
            write_usize(w, *line)?;
        }
        Block::Directive(dir) => {
            w.write_u8(8);
            write_directive(w, dir)?;
        }
        Block::Component(comp) => {
            w.write_u8(9);
            write_component(w, comp)?;
        }
        Block::Details {
            summary,
            blocks,
            open,
            line,
        } => {
            w.write_u8(10);
            write_inlines(w, summary)?;
            write_blocks(w, blocks)?;
            w.write_bool(*open);
            write_usize(w, *line)?;
        }
    }
    Ok(())
}

fn read_block(r: &mut ByteReader<'_>, depth: usize) -> Result<Block, PageCodecError> {
    check_depth(depth)?;
    let next_depth = depth + 1;
    let tag = r.read_u8()?;
    match tag {
        0 => Ok(Block::Heading {
            level: r.read_u8()?,
            id: read_compact_string(r)?,
            content: read_inlines(r, next_depth)?,
            text: read_compact_string(r)?,
            line: read_usize(r)?,
        }),
        1 => Ok(Block::Paragraph {
            content: read_inlines(r, next_depth)?,
            line: read_usize(r)?,
        }),
        2 => Ok(Block::CodeBlock(read_code_block(r)?)),
        3 => Ok(Block::Math {
            latex: read_compact_string(r)?,
            line: read_usize(r)?,
        }),
        4 => {
            let ordered = r.read_bool()?;
            let start = read_usize(r)?;
            let count = read_count(r, 2)?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                let checked = match r.read_u8()? {
                    0 => None,
                    1 => Some(false),
                    2 => Some(true),
                    raw => {
                        return Err(PageCodecError::InvalidTag {
                            kind: "ListItem.checked",
                            raw,
                        });
                    }
                };
                let blocks = read_blocks(r, next_depth)?;
                let line = read_usize(r)?;
                items.push(ListItem {
                    checked,
                    blocks,
                    line,
                });
            }
            let line = read_usize(r)?;
            Ok(Block::List {
                ordered,
                start,
                items,
                line,
            })
        }
        5 => {
            let align_count = read_count(r, 1)?;
            let mut alignments = Vec::with_capacity(align_count);
            for _ in 0..align_count {
                alignments.push(decode_tag(r.read_u8()?, "MdxTableAlign", MdxTableAlign::try_from_u32)?);
            }
            let header_count = read_count(r, 1)?;
            let mut headers = Vec::with_capacity(header_count);
            for _ in 0..header_count {
                headers.push(read_inlines(r, next_depth)?);
            }
            let row_count = read_count(r, 1)?;
            let mut rows = Vec::with_capacity(row_count);
            for _ in 0..row_count {
                let cell_count = read_count(r, 1)?;
                let mut cells = Vec::with_capacity(cell_count);
                for _ in 0..cell_count {
                    cells.push(read_inlines(r, next_depth)?);
                }
                rows.push(cells);
            }
            let line = read_usize(r)?;
            Ok(Block::Table {
                alignments,
                headers,
                rows,
                line,
            })
        }
        6 => Ok(Block::Blockquote {
            blocks: read_blocks(r, next_depth)?,
            line: read_usize(r)?,
        }),
        7 => Ok(Block::ThematicBreak {
            line: read_usize(r)?,
        }),
        8 => Ok(Block::Directive(read_directive(r, next_depth)?)),
        9 => Ok(Block::Component(read_component(r, next_depth)?)),
        10 => Ok(Block::Details {
            summary: read_inlines(r, next_depth)?,
            blocks: read_blocks(r, next_depth)?,
            open: r.read_bool()?,
            line: read_usize(r)?,
        }),
        raw => Err(PageCodecError::InvalidTag { kind: "Block", raw }),
    }
}

fn write_code_block(w: &mut ByteWriter, cb: &CodeBlock) -> Result<(), PageCodecError> {
    write_opt_compact_str(w, cb.lang.as_deref())?;
    write_opt_compact_str(w, cb.title.as_deref())?;
    write_count(w, cb.highlight_lines.len())?;
    for &ln in &cb.highlight_lines {
        write_usize(w, ln)?;
    }
    w.write_bool(cb.show_line_numbers);
    w.write_bool(cb.live);
    write_compact_str(w, &cb.meta)?;
    write_compact_str(w, &cb.code)?;
    write_highlighted(w, &cb.highlighted)?;
    write_usize(w, cb.line)?;
    Ok(())
}

fn read_code_block(r: &mut ByteReader<'_>) -> Result<CodeBlock, PageCodecError> {
    let lang = read_opt_compact_string(r)?;
    let title = read_opt_compact_string(r)?;
    let hl_line_count = read_count(r, 1)?;
    let mut highlight_lines = Vec::with_capacity(hl_line_count);
    for _ in 0..hl_line_count {
        highlight_lines.push(read_usize(r)?);
    }
    let show_line_numbers = r.read_bool()?;
    let live = r.read_bool()?;
    let meta = read_compact_string(r)?;
    let code = read_compact_string(r)?;
    let highlighted = read_highlighted(r, &code)?;
    let line = read_usize(r)?;
    Ok(CodeBlock {
        lang,
        title,
        highlight_lines,
        show_line_numbers,
        live,
        meta,
        code,
        highlighted,
        line,
    })
}

/// Spans index `CodeBlock::code`, so the wire carries each span as `(kind, gap since the previous
/// span's end, byte length)` and never repeats the token text.
pub(crate) fn write_highlighted(w: &mut ByteWriter, hl: &HighlightedCode) -> Result<(), PageCodecError> {
    write_count(w, hl.len())?;
    let mut cursor = 0u32;
    for (line, spans) in hl.iter_lines() {
        w.write_var_u32(line.line_no);
        w.write_bool(line.highlighted);
        write_count(w, spans.len())?;
        for span in spans {
            let gap = span.start.checked_sub(cursor).ok_or(PageCodecError::InvalidSpan)?;
            let len = span.end.checked_sub(span.start).ok_or(PageCodecError::InvalidSpan)?;
            w.write_u8(encode_token_kind(span.kind));
            write_usize(w, gap as usize)?;
            write_usize(w, len as usize)?;
            cursor = span.end;
        }
    }
    Ok(())
}

/// Rebuilds the flat span table, rejecting spans outside `code` or off a UTF-8 boundary.
pub(crate) fn read_highlighted(
    r: &mut ByteReader<'_>,
    code: &str,
) -> Result<HighlightedCode, PageCodecError> {
    let line_count = read_count(r, 3)?;
    let mut out = HighlightedCode::new();
    out.lines.reserve_exact(line_count);
    let mut cursor = 0usize;
    for _ in 0..line_count {
        let line_no = r.read_var_u32()?;
        let highlighted = r.read_bool()?;
        let span_count = read_count(r, 3)?;
        out.spans.reserve(span_count);
        let span_start = span_index(out.spans.len())?;
        for _ in 0..span_count {
            let kind = decode_tag(r.read_u8()?, "MdxTokenKind", MdxTokenKind::try_from_u32)?;
            let start = cursor.checked_add(read_usize(r)?).ok_or(PageCodecError::InvalidSpan)?;
            let end = start.checked_add(read_usize(r)?).ok_or(PageCodecError::InvalidSpan)?;
            if code.get(start..end).is_none() {
                return Err(PageCodecError::InvalidSpan);
            }
            out.spans.push(HighlightSpan {
                kind,
                start: span_index(start)?,
                end: span_index(end)?,
            });
            cursor = end;
        }
        out.lines.push(HighlightLine {
            line_no,
            highlighted,
            span_start,
            span_end: span_index(out.spans.len())?,
        });
    }
    Ok(out)
}

fn span_index(value: usize) -> Result<u32, PageCodecError> {
    u32::try_from(value).map_err(|_| PageCodecError::InvalidSpan)
}

fn write_directive(w: &mut ByteWriter, dir: &DirectiveBlock) -> Result<(), PageCodecError> {
    match dir {
        DirectiveBlock::Callout {
            kind,
            title,
            blocks,
            line,
        } => {
            w.write_u8(0);
            w.write_u8(encode_callout_kind(*kind));
            write_opt_compact_str(w, title.as_deref())?;
            write_blocks(w, blocks)?;
            write_usize(w, *line)?;
        }
        DirectiveBlock::Tabs { items, line } => {
            w.write_u8(1);
            write_count(w, items.len())?;
            for item in items {
                write_compact_str(w, &item.label)?;
                write_blocks(w, &item.blocks)?;
                write_usize(w, item.line)?;
            }
            write_usize(w, *line)?;
        }
        DirectiveBlock::Steps { items, line } => {
            w.write_u8(2);
            write_count(w, items.len())?;
            for item in items {
                write_compact_str(w, &item.title)?;
                write_blocks(w, &item.blocks)?;
                write_usize(w, item.line)?;
            }
            write_usize(w, *line)?;
        }
        DirectiveBlock::Cards { items, cols, line } => {
            w.write_u8(3);
            write_count(w, items.len())?;
            for item in items {
                write_compact_str(w, &item.title)?;
                write_opt_compact_str(w, item.href.as_deref())?;
                write_opt_compact_str(w, item.description.as_deref())?;
                write_opt_compact_str(w, item.icon.as_deref())?;
                write_blocks(w, &item.blocks)?;
                write_usize(w, item.line)?;
            }
            match cols {
                Some(c) => {
                    w.write_bool(true);
                    w.write_u8(*c);
                }
                None => w.write_bool(false),
            }
            write_usize(w, *line)?;
        }
        DirectiveBlock::Demo {
            id,
            hydrate,
            height,
            title,
            blocks,
            line,
        } => {
            w.write_u8(4);
            write_compact_str(w, id)?;
            w.write_u8(encode_island_trigger(*hydrate));
            match height {
                Some(h) => {
                    w.write_bool(true);
                    w.write_var_u32(*h);
                }
                None => w.write_bool(false),
            }
            write_opt_compact_str(w, title.as_deref())?;
            write_blocks(w, blocks)?;
            write_usize(w, *line)?;
        }
        DirectiveBlock::Custom {
            name,
            attrs,
            blocks,
            line,
        } => {
            w.write_u8(5);
            write_compact_str(w, name)?;
            write_count(w, attrs.len())?;
            for (k, v) in attrs {
                write_compact_str(w, k)?;
                write_compact_str(w, v)?;
            }
            write_blocks(w, blocks)?;
            write_usize(w, *line)?;
        }
    }
    Ok(())
}

fn read_directive(
    r: &mut ByteReader<'_>,
    depth: usize,
) -> Result<DirectiveBlock, PageCodecError> {
    check_depth(depth)?;
    let next_depth = depth + 1;
    let tag = r.read_u8()?;
    match tag {
        0 => Ok(DirectiveBlock::Callout {
            kind: decode_tag(r.read_u8()?, "CalloutKind", CalloutKind::try_from_u32)?,
            title: read_opt_compact_string(r)?,
            blocks: read_blocks(r, next_depth)?,
            line: read_usize(r)?,
        }),
        1 => {
            let count = read_count(r, 3)?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(TabItem {
                    label: read_compact_string(r)?,
                    blocks: read_blocks(r, next_depth)?,
                    line: read_usize(r)?,
                });
            }
            Ok(DirectiveBlock::Tabs {
                items,
                line: read_usize(r)?,
            })
        }
        2 => {
            let count = read_count(r, 3)?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(StepItem {
                    title: read_compact_string(r)?,
                    blocks: read_blocks(r, next_depth)?,
                    line: read_usize(r)?,
                });
            }
            Ok(DirectiveBlock::Steps {
                items,
                line: read_usize(r)?,
            })
        }
        3 => {
            let count = read_count(r, 5)?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(CardItem {
                    title: read_compact_string(r)?,
                    href: read_opt_compact_string(r)?,
                    description: read_opt_compact_string(r)?,
                    icon: read_opt_compact_string(r)?,
                    blocks: read_blocks(r, next_depth)?,
                    line: read_usize(r)?,
                });
            }
            let cols = if r.read_bool()? {
                Some(r.read_u8()?)
            } else {
                None
            };
            Ok(DirectiveBlock::Cards {
                items,
                cols,
                line: read_usize(r)?,
            })
        }
        4 => {
            let id = read_compact_string(r)?;
            let hydrate = decode_tag(r.read_u8()?, "IslandTrigger", |v| {
                IslandTrigger::ALL.get(v as usize).copied()
            })?;
            let height = if r.read_bool()? {
                Some(r.read_var_u32()?)
            } else {
                None
            };
            let title = read_opt_compact_string(r)?;
            let blocks = read_blocks(r, next_depth)?;
            let line = read_usize(r)?;
            Ok(DirectiveBlock::Demo {
                id,
                hydrate,
                height,
                title,
                blocks,
                line,
            })
        }
        5 => {
            let name = read_compact_string(r)?;
            let attr_count = read_count(r, 2)?;
            let mut attrs = BTreeMap::new();
            for _ in 0..attr_count {
                let k = read_compact_string(r)?;
                let v = read_compact_string(r)?;
                attrs.insert(k, v);
            }
            let blocks = read_blocks(r, next_depth)?;
            let line = read_usize(r)?;
            Ok(DirectiveBlock::Custom {
                name,
                attrs,
                blocks,
                line,
            })
        }
        raw => Err(PageCodecError::InvalidTag {
            kind: "DirectiveBlock",
            raw,
        }),
    }
}
