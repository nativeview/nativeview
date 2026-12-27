//! Binary encoding/decoding for [`Inline`], [`ComponentNode`], [`SourcePos`], and AST enum tags.

use nativeview_codec::{ByteReader, ByteWriter};

use crate::ast::{
    CalloutKind, ComponentNode, ComponentProp, Inline, IslandTrigger, MdxTableAlign, PropValue,
    SourcePos,
};
use crate::highlight::MdxTokenKind;

use super::blocks::{read_blocks, write_blocks};
use super::{
    PageCodecError, check_depth, read_compact_string, read_count, read_opt_compact_string,
    read_usize, write_compact_str, write_count, write_opt_compact_str, write_usize,
};

pub(crate) fn write_component(w: &mut ByteWriter, comp: &ComponentNode) -> Result<(), PageCodecError> {
    write_compact_str(w, &comp.name)?;
    write_count(w, comp.props.len())?;
    for prop in &comp.props {
        write_compact_str(w, &prop.name)?;
        match &prop.value {
            PropValue::String(s) => {
                w.write_u8(0);
                write_compact_str(w, s)?;
            }
            PropValue::Int(v) => {
                w.write_u8(1);
                w.write_i64(*v);
            }
            PropValue::Float(v) => {
                w.write_u8(2);
                w.write_f64_raw(*v);
            }
            PropValue::Bool(v) => {
                w.write_u8(3);
                w.write_bool(*v);
            }
        }
        write_pos(w, prop.pos)?;
    }
    write_blocks(w, &comp.children)?;
    w.write_bool(comp.self_closing);
    write_pos(w, comp.pos)?;
    Ok(())
}

pub(crate) fn read_component(
    r: &mut ByteReader<'_>,
    depth: usize,
) -> Result<ComponentNode, PageCodecError> {
    check_depth(depth)?;
    let name = read_compact_string(r)?;
    let prop_count = read_count(r, 4)?;
    let mut props = Vec::with_capacity(prop_count);
    for _ in 0..prop_count {
        let pname = read_compact_string(r)?;
        let value = match r.read_u8()? {
            0 => PropValue::String(read_compact_string(r)?),
            1 => PropValue::Int(r.read_i64()?),
            2 => PropValue::Float(r.read_f64_raw()?),
            3 => PropValue::Bool(r.read_bool()?),
            raw => {
                return Err(PageCodecError::InvalidTag {
                    kind: "PropValue",
                    raw,
                });
            }
        };
        let pos = read_pos(r)?;
        props.push(ComponentProp {
            name: pname,
            value,
            pos,
        });
    }
    let children = read_blocks(r, depth + 1)?;
    let self_closing = r.read_bool()?;
    let pos = read_pos(r)?;
    Ok(ComponentNode {
        name,
        props,
        children,
        self_closing,
        pos,
    })
}

pub(crate) fn write_inlines(w: &mut ByteWriter, inlines: &[Inline]) -> Result<(), PageCodecError> {
    write_count(w, inlines.len())?;
    for inline in inlines {
        match inline {
            Inline::Text(s) => {
                w.write_u8(0);
                write_compact_str(w, s)?;
            }
            Inline::Strong(xs) => {
                w.write_u8(1);
                write_inlines(w, xs)?;
            }
            Inline::Emphasis(xs) => {
                w.write_u8(2);
                write_inlines(w, xs)?;
            }
            Inline::Strikethrough(xs) => {
                w.write_u8(3);
                write_inlines(w, xs)?;
            }
            Inline::Code(s) => {
                w.write_u8(4);
                write_compact_str(w, s)?;
            }
            Inline::Math(s) => {
                w.write_u8(5);
                write_compact_str(w, s)?;
            }
            Inline::Link {
                text,
                url,
                title,
                pos,
            } => {
                w.write_u8(6);
                write_inlines(w, text)?;
                write_compact_str(w, url)?;
                write_opt_compact_str(w, title.as_deref())?;
                write_pos(w, *pos)?;
            }
            Inline::Image {
                alt,
                url,
                title,
                width,
                height,
                pos,
            } => {
                w.write_u8(7);
                write_compact_str(w, alt)?;
                write_compact_str(w, url)?;
                write_opt_compact_str(w, title.as_deref())?;
                w.write_var_u32(width.unwrap_or(0));
                w.write_var_u32(height.unwrap_or(0));
                write_pos(w, *pos)?;
            }
            Inline::Autolink { url, pos } => {
                w.write_u8(8);
                write_compact_str(w, url)?;
                write_pos(w, *pos)?;
            }
            Inline::HardBreak => {
                w.write_u8(9);
            }
            Inline::InlineComponent(comp) => {
                w.write_u8(10);
                write_component(w, comp)?;
            }
            Inline::Underline(xs) => {
                w.write_u8(11);
                write_inlines(w, xs)?;
            }
            Inline::Highlight(xs) => {
                w.write_u8(12);
                write_inlines(w, xs)?;
            }
            Inline::Kbd(xs) => {
                w.write_u8(13);
                write_inlines(w, xs)?;
            }
            Inline::Subscript(xs) => {
                w.write_u8(14);
                write_inlines(w, xs)?;
            }
            Inline::Superscript(xs) => {
                w.write_u8(15);
                write_inlines(w, xs)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn read_inlines(
    r: &mut ByteReader<'_>,
    depth: usize,
) -> Result<Vec<Inline>, PageCodecError> {
    check_depth(depth)?;
    let next_depth = depth + 1;
    let count = read_count(r, 1)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let node = match r.read_u8()? {
            0 => Inline::Text(read_compact_string(r)?),
            1 => Inline::Strong(read_inlines(r, next_depth)?),
            2 => Inline::Emphasis(read_inlines(r, next_depth)?),
            3 => Inline::Strikethrough(read_inlines(r, next_depth)?),
            4 => Inline::Code(read_compact_string(r)?),
            5 => Inline::Math(read_compact_string(r)?),
            6 => Inline::Link {
                text: read_inlines(r, next_depth)?,
                url: read_compact_string(r)?,
                title: read_opt_compact_string(r)?,
                pos: read_pos(r)?,
            },
            7 => Inline::Image {
                alt: read_compact_string(r)?,
                url: read_compact_string(r)?,
                title: read_opt_compact_string(r)?,
                width: match r.read_var_u32()? {
                    0 => None,
                    v => Some(v),
                },
                height: match r.read_var_u32()? {
                    0 => None,
                    v => Some(v),
                },
                pos: read_pos(r)?,
            },
            8 => Inline::Autolink {
                url: read_compact_string(r)?,
                pos: read_pos(r)?,
            },
            9 => Inline::HardBreak,
            10 => Inline::InlineComponent(read_component(r, next_depth)?),
            11 => Inline::Underline(read_inlines(r, next_depth)?),
            12 => Inline::Highlight(read_inlines(r, next_depth)?),
            13 => Inline::Kbd(read_inlines(r, next_depth)?),
            14 => Inline::Subscript(read_inlines(r, next_depth)?),
            15 => Inline::Superscript(read_inlines(r, next_depth)?),
            raw => {
                return Err(PageCodecError::InvalidTag {
                    kind: "Inline",
                    raw,
                });
            }
        };
        out.push(node);
    }
    Ok(out)
}

#[inline]
fn write_pos(w: &mut ByteWriter, pos: SourcePos) -> Result<(), PageCodecError> {
    write_usize(w, pos.line)?;
    write_usize(w, pos.column)
}

#[inline]
fn read_pos(r: &mut ByteReader<'_>) -> Result<SourcePos, PageCodecError> {
    Ok(SourcePos {
        line: read_usize(r)?,
        column: read_usize(r)?,
    })
}

#[inline]
pub(crate) fn encode_table_align(a: MdxTableAlign) -> u8 {
    match a {
        MdxTableAlign::None => 0,
        MdxTableAlign::Left => 1,
        MdxTableAlign::Center => 2,
        MdxTableAlign::Right => 3,
    }
}

#[inline]
pub(crate) fn decode_table_align(raw: u8) -> Result<MdxTableAlign, PageCodecError> {
    match raw {
        0 => Ok(MdxTableAlign::None),
        1 => Ok(MdxTableAlign::Left),
        2 => Ok(MdxTableAlign::Center),
        3 => Ok(MdxTableAlign::Right),
        _ => Err(PageCodecError::InvalidTag {
            kind: "MdxTableAlign",
            raw,
        }),
    }
}

#[inline]
pub(crate) fn encode_callout_kind(k: CalloutKind) -> u8 {
    match k {
        CalloutKind::Tip => 0,
        CalloutKind::Info => 1,
        CalloutKind::Warning => 2,
        CalloutKind::Danger => 3,
        CalloutKind::Note => 4,
    }
}

#[inline]
pub(crate) fn decode_callout_kind(raw: u8) -> Result<CalloutKind, PageCodecError> {
    match raw {
        0 => Ok(CalloutKind::Tip),
        1 => Ok(CalloutKind::Info),
        2 => Ok(CalloutKind::Warning),
        3 => Ok(CalloutKind::Danger),
        4 => Ok(CalloutKind::Note),
        _ => Err(PageCodecError::InvalidTag {
            kind: "CalloutKind",
            raw,
        }),
    }
}

#[inline]
pub(crate) fn encode_island_trigger(t: IslandTrigger) -> u8 {
    match t {
        IslandTrigger::Load => 0,
        IslandTrigger::Visible => 1,
        IslandTrigger::Idle => 2,
        IslandTrigger::Interaction => 3,
        IslandTrigger::Adaptive => 4,
    }
}

#[inline]
pub(crate) fn decode_island_trigger(raw: u8) -> Result<IslandTrigger, PageCodecError> {
    match raw {
        0 => Ok(IslandTrigger::Load),
        1 => Ok(IslandTrigger::Visible),
        2 => Ok(IslandTrigger::Idle),
        3 => Ok(IslandTrigger::Interaction),
        4 => Ok(IslandTrigger::Adaptive),
        _ => Err(PageCodecError::InvalidTag {
            kind: "IslandTrigger",
            raw,
        }),
    }
}

#[inline]
pub(crate) fn encode_token_kind(k: MdxTokenKind) -> u8 {
    match k {
        MdxTokenKind::Plain => 0,
        MdxTokenKind::Keyword => 1,
        MdxTokenKind::TypeName => 2,
        MdxTokenKind::StringLit => 3,
        MdxTokenKind::Comment => 4,
        MdxTokenKind::Number => 5,
        MdxTokenKind::Function => 6,
        MdxTokenKind::Macro => 7,
        MdxTokenKind::Attribute => 8,
        MdxTokenKind::Punctuation => 9,
        MdxTokenKind::DiffAdd => 10,
        MdxTokenKind::DiffDel => 11,
    }
}

#[inline]
pub(crate) fn decode_token_kind(raw: u8) -> Result<MdxTokenKind, PageCodecError> {
    match raw {
        0 => Ok(MdxTokenKind::Plain),
        1 => Ok(MdxTokenKind::Keyword),
        2 => Ok(MdxTokenKind::TypeName),
        3 => Ok(MdxTokenKind::StringLit),
        4 => Ok(MdxTokenKind::Comment),
        5 => Ok(MdxTokenKind::Number),
        6 => Ok(MdxTokenKind::Function),
        7 => Ok(MdxTokenKind::Macro),
        8 => Ok(MdxTokenKind::Attribute),
        9 => Ok(MdxTokenKind::Punctuation),
        10 => Ok(MdxTokenKind::DiffAdd),
        11 => Ok(MdxTokenKind::DiffDel),
        _ => Err(PageCodecError::InvalidTag {
            kind: "MdxTokenKind",
            raw,
        }),
    }
}
