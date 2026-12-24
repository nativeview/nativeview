//! Wire form of a [`TextOp`] inside a [`crate::CrdtRecord::Text`].
//!
//! `kind(u8)` then
//! - insert `0`: `id`, `parent` (optional), `side(u8)`, `body kind(u8)`, text or `count(u32)`
//! - delete `1`: `op`, `steps(u8)`, `count(u32)`, `(id, len: u32)*`
//! - take back `3`: `op`, `taken(bool)`, targets `count(u32)`, `(id, len: u32)*`, characters likewise,
//!   `count(u32)`, `(id, len: u32, text)*`
//! - mark `2`: `op`, `timestamp`, `kind(u16)`, `value` (optional), two anchors `(id, side(u8))`

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};

use super::{DeleteSteps, IdSpan, TextAnchor, TextBody, TextError, TextFill, TextOp, TextSide};
use crate::hlc::{HlcTimestamp, OpId};
use crate::records::CrdtWireError;
use crate::wire::{
    MAX_FIELD_BYTES, check_limit, decode_value, encode_bytes, encode_value, read_bounded_string,
};

const OP_INSERT: u8 = 0;
const OP_DELETE: u8 = 1;
const OP_MARK: u8 = 2;
const OP_TAKE_BACK: u8 = 3;

const BODY_TEXT: u8 = 0;
const BODY_WITHHELD: u8 = 1;
const BODY_REFUSED: u8 = 2;

const SPAN_BYTES: usize = crate::hlc::OP_ID_ENCODED_LEN + 4;

fn encode_span(span: IdSpan, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    span.id.encode(w)?;
    w.write_u32(span.len);
    Ok(())
}

fn encode_spans(spans: &[IdSpan], w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    check_limit("text_spans", spans.len(), MAX_FIELD_BYTES / SPAN_BYTES)?;
    w.write_u32(spans.len() as u32);
    spans.iter().try_for_each(|span| encode_span(*span, w))
}

fn decode_span(r: &mut ByteReader<'_>) -> Result<IdSpan, CrdtWireError> {
    Ok(IdSpan::new(OpId::decode(r)?, r.read_u32()?))
}

/// Number of list entries of at least [`SPAN_BYTES`] each, checked against what is there.
fn span_count(r: &mut ByteReader<'_>) -> Result<usize, CrdtWireError> {
    let count = r.read_u32()? as usize;
    check_limit("text_spans", count, MAX_FIELD_BYTES / SPAN_BYTES)?;
    r.ensure_remaining(count * SPAN_BYTES)?;
    Ok(count)
}

fn decode_spans(r: &mut ByteReader<'_>) -> Result<Vec<IdSpan>, CrdtWireError> {
    let count = span_count(r)?;
    let mut spans = Vec::with_capacity(count);
    for _ in 0..count {
        spans.push(decode_span(r)?);
    }
    Ok(spans)
}

pub(crate) fn encode_text_op(op: &TextOp, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    match op {
        TextOp::Insert {
            id,
            parent,
            side,
            body,
        } => {
            w.write_u8(OP_INSERT);
            id.encode(w)?;
            parent.encode(w)?;
            side.encode(w)?;
            match body {
                TextBody::Text(text) => {
                    w.write_u8(BODY_TEXT);
                    encode_bytes(text.as_bytes(), w)?;
                }
                TextBody::Withheld(len) => {
                    w.write_u8(BODY_WITHHELD);
                    w.write_u32(*len);
                }
                TextBody::Refused(len) => {
                    w.write_u8(BODY_REFUSED);
                    w.write_u32(*len);
                }
            }
        }
        TextOp::Delete { op, steps, spans } => {
            w.write_u8(OP_DELETE);
            op.encode(w)?;
            steps.encode(w)?;
            encode_spans(spans, w)?;
        }
        TextOp::Mark {
            op,
            timestamp,
            kind,
            value,
            start,
            end,
        } => {
            w.write_u8(OP_MARK);
            op.encode(w)?;
            timestamp.encode(w)?;
            w.write_u16(*kind);
            w.write_bool(value.is_some());
            if let Some(value) = value {
                encode_value(value, w)?;
            }
            start.encode(w)?;
            end.encode(w)?;
        }
        TextOp::TakeBack {
            op,
            taken,
            targets,
            chars,
            fill,
        } => {
            w.write_u8(OP_TAKE_BACK);
            op.encode(w)?;
            w.write_bool(*taken);
            encode_spans(targets, w)?;
            encode_spans(chars, w)?;
            check_limit("text_fill", fill.len(), MAX_FIELD_BYTES / SPAN_BYTES)?;
            w.write_u32(fill.len() as u32);
            for TextFill { span, text } in fill {
                encode_span(*span, w)?;
                encode_bytes(text.as_bytes(), w)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn decode_text_op(r: &mut ByteReader<'_>) -> Result<TextOp, CrdtWireError> {
    let op = match r.read_u8()? {
        OP_INSERT => TextOp::Insert {
            id: OpId::decode(r)?,
            parent: r.read_opt(OpId::decode)?,
            side: TextSide::decode(r)?,
            body: match r.read_u8()? {
                BODY_TEXT => TextBody::Text(read_bounded_string(r)?),
                BODY_WITHHELD => TextBody::Withheld(r.read_u32()?),
                BODY_REFUSED => TextBody::Refused(r.read_u32()?),
                _ => return Err(CrdtWireError::InvalidPayload("unknown text body")),
            },
        },
        OP_DELETE => {
            let op = OpId::decode(r)?;
            let steps = DeleteSteps::decode(r)?;
            let spans = decode_spans(r)?;
            TextOp::Delete { op, steps, spans }
        }
        OP_MARK => TextOp::Mark {
            op: OpId::decode(r)?,
            timestamp: HlcTimestamp::decode(r)?,
            kind: r.read_u16()?,
            value: if r.read_bool()? {
                Some(decode_value(r)?)
            } else {
                None
            },
            start: TextAnchor::decode(r)?,
            end: TextAnchor::decode(r)?,
        },
        OP_TAKE_BACK => TextOp::TakeBack {
            op: OpId::decode(r)?,
            taken: r.read_bool()?,
            targets: decode_spans(r)?,
            chars: decode_spans(r)?,
            fill: {
                let count = span_count(r)?;
                let mut fill = Vec::with_capacity(count);
                for _ in 0..count {
                    let span = decode_span(r)?;
                    let text = read_bounded_string(r)?;
                    fill.push(TextFill { span, text });
                }
                fill
            },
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
