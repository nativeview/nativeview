//! Wire form of a [`TextOp`] inside a [`crate::CrdtRecord::Text`].
//!
//! `kind(u8)` then
//! - insert `0`: `id`, `parent` (optional), `side(u8)`, `body kind(u8)`, text or `count(u32)`
//! - delete `1`: `op`, `steps(u8)`, `count(u32)`, `(id, len: u32)*`
//! - mark `2`: `op`, `timestamp`, `kind(u16)`, `value` (optional), two anchors `(side(u8), id)`

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};

use super::{AnchorSide, DeleteSteps, IdSpan, TextAnchor, TextBody, TextError, TextOp, TextSide};
use crate::hlc::{HlcTimestamp, OpId};
use crate::records::CrdtWireError;
use crate::wire::{
    MAX_FIELD_BYTES, check_limit, decode_value, encode_bytes, encode_value, read_bounded_string,
};

const SPAN_BYTES: usize = crate::hlc::OP_ID_ENCODED_LEN + 4;

pub(crate) fn encode_text_op(op: &TextOp, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    match op {
        TextOp::Insert {
            id,
            parent,
            side,
            body,
        } => {
            w.write_u8(0);
            id.encode(w)?;
            parent.encode(w)?;
            w.write_u8(*side as u8);
            match body {
                TextBody::Text(text) => {
                    w.write_u8(0);
                    encode_bytes(text.as_bytes(), w)?;
                }
                TextBody::Deleted(len) => {
                    w.write_u8(1);
                    w.write_u32(*len);
                }
                TextBody::Refused(len) => {
                    w.write_u8(2);
                    w.write_u32(*len);
                }
            }
        }
        TextOp::Delete { op, steps, spans } => {
            w.write_u8(1);
            op.encode(w)?;
            w.write_u8(steps.to_wire());
            check_limit("text_spans", spans.len(), MAX_FIELD_BYTES / SPAN_BYTES)?;
            w.write_u32(spans.len() as u32);
            for span in spans {
                span.id.encode(w)?;
                w.write_u32(span.len);
            }
        }
        TextOp::Mark {
            op,
            timestamp,
            kind,
            value,
            start,
            end,
        } => {
            w.write_u8(2);
            op.encode(w)?;
            timestamp.encode(w)?;
            w.write_u16(*kind);
            w.write_bool(value.is_some());
            if let Some(value) = value {
                encode_value(value, w)?;
            }
            for anchor in [start, end] {
                w.write_u8(anchor.side as u8);
                anchor.id.encode(w)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn decode_text_op(r: &mut ByteReader<'_>) -> Result<TextOp, CrdtWireError> {
    let op = match r.read_u8()? {
        0 => TextOp::Insert {
            id: OpId::decode(r)?,
            parent: r.read_opt(OpId::decode)?,
            side: match r.read_u8()? {
                0 => TextSide::Left,
                1 => TextSide::Right,
                _ => return Err(CrdtWireError::InvalidPayload("unknown text side")),
            },
            body: match r.read_u8()? {
                0 => TextBody::Text(read_bounded_string(r)?),
                1 => TextBody::Deleted(r.read_u32()?),
                2 => TextBody::Refused(r.read_u32()?),
                _ => return Err(CrdtWireError::InvalidPayload("unknown text body")),
            },
        },
        1 => {
            let op = OpId::decode(r)?;
            let steps = match r.read_u8()? {
                0 => DeleteSteps::Once,
                1 => DeleteSteps::Forward,
                2 => DeleteSteps::Backward,
                _ => return Err(CrdtWireError::InvalidPayload("unknown text delete steps")),
            };
            let count = r.read_u32()? as usize;
            check_limit("text_spans", count, MAX_FIELD_BYTES / SPAN_BYTES)?;
            r.ensure_remaining(count * SPAN_BYTES)?;
            let mut spans = Vec::with_capacity(count);
            for _ in 0..count {
                spans.push(IdSpan::new(OpId::decode(r)?, r.read_u32()?));
            }
            TextOp::Delete { op, steps, spans }
        }
        2 => TextOp::Mark {
            op: OpId::decode(r)?,
            timestamp: HlcTimestamp::decode(r)?,
            kind: r.read_u16()?,
            value: if r.read_bool()? {
                Some(decode_value(r)?)
            } else {
                None
            },
            start: decode_anchor(r)?,
            end: decode_anchor(r)?,
        },
        _ => return Err(CrdtWireError::InvalidPayload("unknown text operation")),
    };
    op.validate().map_err(|e| {
        CrdtWireError::InvalidPayload(match e {
            TextError::InvalidOp(why) => why,
            _ => "invalid text operation",
        })
    })?;
    Ok(op)
}

fn decode_anchor(r: &mut ByteReader<'_>) -> Result<TextAnchor, CrdtWireError> {
    let side = match r.read_u8()? {
        0 => AnchorSide::Before,
        1 => AnchorSide::After,
        _ => return Err(CrdtWireError::InvalidPayload("unknown text anchor side")),
    };
    Ok(TextAnchor {
        id: OpId::decode(r)?,
        side,
    })
}
