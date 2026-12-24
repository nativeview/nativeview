//! Binary encoding/decoding for [`Inline`], [`ComponentNode`], [`SourcePos`], and AST enum tags.

use nativeview_codec::{ByteReader, ByteWriter};

use crate::ast::{ComponentNode, ComponentProp, Inline, PropValue, SourcePos};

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
                pos,
            } => {
                w.write_u8(7);
                write_compact_str(w, alt)?;
                write_compact_str(w, url)?;
                write_opt_compact_str(w, title.as_deref())?;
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
                pos: read_pos(r)?,
            },
            8 => Inline::Autolink {
                url: read_compact_string(r)?,
                pos: read_pos(r)?,
            },
            9 => Inline::HardBreak,
            10 => Inline::InlineComponent(read_component(r, next_depth)?),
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

/// Reads the discriminant byte of an enum whose variants are `all`, numbered from zero.
#[inline]
pub(crate) fn read_tag<T: Copy>(
    r: &mut ByteReader<'_>,
    kind: &'static str,
    all: &[T],
) -> Result<T, PageCodecError> {
    let raw = r.read_u8()?;
    all.get(usize::from(raw)).copied().ok_or(PageCodecError::InvalidTag { kind, raw })
}
