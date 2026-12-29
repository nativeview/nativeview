//! Record and scalar value binary encoders/decoders for [`super::NvCrdtDelta`].

use nativeview_codec::{ByteReader, ByteWriter, CodecError, NvDecode, NvEncode};

use super::{MAX_FIELD_BYTES, check_limit, decode_ids};
use crate::hlc::{HlcTimestamp, OpId, PeerId};
use crate::records::{CrdtRecord, CrdtValue, CrdtWireError};
use crate::says::{About, Say, Slot, Unsay};
use crate::text::wire::{decode_spans, decode_text_op, encode_spans, encode_text_op, invalid};

const TAG_LWW_SET: u8 = 1;
const TAG_GCOUNTER_SET: u8 = 2;
const TAG_PNCOUNTER_SET: u8 = 3;
const TAG_ORSET_ADD_U64: u8 = 4;
const TAG_ORSET_REMOVE: u8 = 5;
const TAG_RGA_INSERT: u8 = 6;
const TAG_RGA_DELETE: u8 = 7;
const TAG_ORSET_ADD_STR: u8 = 8;
const TAG_TEXT: u8 = 9;
const TAG_SKIPPED: u8 = 10;
const TAG_RGA_REFUSED: u8 = 11;
const TAG_SAY: u8 = 12;
const TAG_UNSAY: u8 = 13;

/// Least bytes of one slot in a statement.
const ABOUT_BYTES: usize = 10 + 4 + 4;

const VAL_UNIT: u8 = 0;
const VAL_BOOL: u8 = 1;
const VAL_U32: u8 = 2;
const VAL_U64: u8 = 3;
const VAL_I64: u8 = 4;
const VAL_UTF8: u8 = 5;
const VAL_BYTES: u8 = 6;

pub(crate) fn encode_bytes(bytes: &[u8], w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    check_limit("field_bytes", bytes.len(), MAX_FIELD_BYTES)?;
    w.write_bytes(bytes)?;
    Ok(())
}

pub(crate) fn encode_value(val: &CrdtValue, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    match val {
        CrdtValue::Unit => w.write_u8(VAL_UNIT),
        CrdtValue::Bool(b) => {
            w.write_u8(VAL_BOOL);
            w.write_bool(*b);
        }
        CrdtValue::U32(v) => {
            w.write_u8(VAL_U32);
            w.write_u32(*v);
        }
        CrdtValue::U64(v) => {
            w.write_u8(VAL_U64);
            w.write_u64(*v);
        }
        CrdtValue::I64(v) => {
            w.write_u8(VAL_I64);
            w.write_i64(*v);
        }
        CrdtValue::Utf8(s) => {
            w.write_u8(VAL_UTF8);
            encode_bytes(s.as_bytes(), w)?;
        }
        CrdtValue::Bytes(b) => {
            w.write_u8(VAL_BYTES);
            encode_bytes(b, w)?;
        }
    }
    Ok(())
}

pub(crate) fn decode_value(r: &mut ByteReader<'_>) -> Result<CrdtValue, CrdtWireError> {
    match r.read_u8()? {
        VAL_UNIT => Ok(CrdtValue::Unit),
        VAL_BOOL => Ok(CrdtValue::Bool(r.read_bool()?)),
        VAL_U32 => Ok(CrdtValue::U32(r.read_u32()?)),
        VAL_U64 => Ok(CrdtValue::U64(r.read_u64()?)),
        VAL_I64 => Ok(CrdtValue::I64(r.read_i64()?)),
        VAL_UTF8 => Ok(CrdtValue::Utf8(read_bounded_string(r)?)),
        VAL_BYTES => Ok(CrdtValue::Bytes(r.read_bytes(MAX_FIELD_BYTES)?.to_vec())),
        other => Err(CrdtWireError::UnknownValueTag(other)),
    }
}

pub(crate) fn read_bounded_string(r: &mut ByteReader<'_>) -> Result<String, CrdtWireError> {
    let len = r.read_u32()? as usize;
    check_limit("string_bytes", len, MAX_FIELD_BYTES)?;
    let slice = r.read_exact(len)?;
    std::str::from_utf8(slice)
        .map(str::to_owned)
        .map_err(|_| CrdtWireError::InvalidUtf8)
}

/// Encodes a single borrowed [`CrdtRecord`] into `w` without cloning.
pub fn encode_record_into(rec: &CrdtRecord, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    encode_record(rec, w)
}

pub(crate) fn encode_record(rec: &CrdtRecord, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
    match rec {
        CrdtRecord::LwwSet {
            namespace,
            entity_id,
            field_id,
            op_id,
            timestamp,
            value,
        } => {
            w.write_u8(TAG_LWW_SET);
            w.write_u16(*namespace);
            w.write_u64(*entity_id);
            w.write_u16(*field_id);
            op_id.encode(w)?;
            timestamp.encode(w)?;
            encode_value(value, w)?;
        }
        CrdtRecord::GCounterSet {
            namespace,
            entity_id,
            peer,
            op_id,
            count,
        } => {
            w.write_u8(TAG_GCOUNTER_SET);
            w.write_u16(*namespace);
            w.write_u64(*entity_id);
            peer.encode(w)?;
            op_id.encode(w)?;
            w.write_u64(*count);
        }
        CrdtRecord::PnCounterSet {
            namespace,
            entity_id,
            peer,
            op_id,
            pos,
            neg,
        } => {
            w.write_u8(TAG_PNCOUNTER_SET);
            w.write_u16(*namespace);
            w.write_u64(*entity_id);
            peer.encode(w)?;
            op_id.encode(w)?;
            w.write_u64(*pos);
            w.write_u64(*neg);
        }
        CrdtRecord::OrSetAddU64 {
            namespace,
            key,
            op_id,
        } => {
            w.write_u8(TAG_ORSET_ADD_U64);
            w.write_u16(*namespace);
            w.write_u64(*key);
            op_id.encode(w)?;
        }
        CrdtRecord::OrSetRemove {
            namespace,
            removed_tag,
            remove_op,
        } => {
            w.write_u8(TAG_ORSET_REMOVE);
            w.write_u16(*namespace);
            removed_tag.encode(w)?;
            remove_op.encode(w)?;
        }
        CrdtRecord::RgaInsert {
            namespace,
            list_id,
            id,
            after_id,
            value,
        } => {
            w.write_u8(TAG_RGA_INSERT);
            w.write_u16(*namespace);
            w.write_u64(*list_id);
            id.encode(w)?;
            after_id.encode(w)?;
            encode_value(value, w)?;
        }
        CrdtRecord::RgaDelete {
            namespace,
            list_id,
            target_id,
            remove_op,
        } => {
            w.write_u8(TAG_RGA_DELETE);
            w.write_u16(*namespace);
            w.write_u64(*list_id);
            target_id.encode(w)?;
            remove_op.encode(w)?;
        }
        CrdtRecord::OrSetAddString {
            namespace,
            key,
            op_id,
        } => {
            w.write_u8(TAG_ORSET_ADD_STR);
            w.write_u16(*namespace);
            encode_bytes(key.as_bytes(), w)?;
            op_id.encode(w)?;
        }
        CrdtRecord::Text {
            namespace,
            text_id,
            op,
        } => {
            w.write_u8(TAG_TEXT);
            w.write_u16(*namespace);
            w.write_u64(*text_id);
            encode_text_op(op, w)?;
        }
        CrdtRecord::Skipped { ids } => {
            w.write_u8(TAG_SKIPPED);
            ids.id.encode(w)?;
            w.write_u32(ids.len);
        }
        CrdtRecord::RgaRefused {
            namespace,
            list_id,
            id,
            after_id,
        } => {
            w.write_u8(TAG_RGA_REFUSED);
            w.write_u16(*namespace);
            w.write_u64(*list_id);
            id.encode(w)?;
            after_id.encode(w)?;
        }
        CrdtRecord::Say(say) => {
            w.write_u8(TAG_SAY);
            say.op.encode(w)?;
            w.write_bool(say.on);
            encode_spans(&say.answers, w)?;
            check_limit("slots", say.about.len(), MAX_FIELD_BYTES / ABOUT_BYTES)?;
            w.write_u32(say.about.len() as u32);
            for about in &say.about {
                w.write_u16(about.slot.namespace);
                w.write_u64(about.slot.entity);
                encode_spans(&about.ops, w)?;
                encode_spans(&about.chars, w)?;
            }
        }
        CrdtRecord::Unsay(unsay) => {
            w.write_u8(TAG_UNSAY);
            unsay.op.encode(w)?;
            unsay.say.encode(w)?;
            w.write_bool(unsay.taken);
        }
    }
    Ok(())
}

fn decode_say(r: &mut ByteReader<'_>) -> Result<Say, CrdtWireError> {
    let op = OpId::decode(r)?;
    let on = r.read_bool()?;
    let answers = decode_spans(r)?;
    let count = r.read_u32()? as usize;
    check_limit("slots", count, MAX_FIELD_BYTES / ABOUT_BYTES)?;
    r.ensure_remaining(count * ABOUT_BYTES)?;
    let mut about = Vec::with_capacity(count);
    for _ in 0..count {
        about.push(About {
            slot: Slot {
                namespace: r.read_u16()?,
                entity: r.read_u64()?,
            },
            ops: decode_spans(r)?,
            chars: decode_spans(r)?,
        });
    }
    let say = Say {
        op,
        on,
        about,
        answers,
    };
    say.validate().map_err(invalid)?;
    Ok(say)
}

fn decode_unsay(r: &mut ByteReader<'_>) -> Result<Unsay, CrdtWireError> {
    let unsay = Unsay {
        op: OpId::decode(r)?,
        say: OpId::decode(r)?,
        taken: r.read_bool()?,
    };
    unsay.validate().map_err(invalid)?;
    Ok(unsay)
}

fn decode_anchor(r: &mut ByteReader<'_>) -> Result<Option<OpId>, CrdtWireError> {
    r.read_opt(OpId::decode).map_err(|e| match e {
        CodecError::BadBool(_) => CrdtWireError::InvalidPayload("RGA anchor flag must be 0 or 1"),
        other => CrdtWireError::from(other),
    })
}

pub(crate) fn decode_record(r: &mut ByteReader<'_>) -> Result<CrdtRecord, CrdtWireError> {
    match r.read_u8()? {
        TAG_LWW_SET => Ok(CrdtRecord::LwwSet {
            namespace: r.read_u16()?,
            entity_id: r.read_u64()?,
            field_id: r.read_u16()?,
            op_id: OpId::decode(r)?,
            timestamp: HlcTimestamp::decode(r)?,
            value: decode_value(r)?,
        }),
        TAG_GCOUNTER_SET => Ok(CrdtRecord::GCounterSet {
            namespace: r.read_u16()?,
            entity_id: r.read_u64()?,
            peer: PeerId::decode(r)?,
            op_id: OpId::decode(r)?,
            count: r.read_u64()?,
        }),
        TAG_PNCOUNTER_SET => Ok(CrdtRecord::PnCounterSet {
            namespace: r.read_u16()?,
            entity_id: r.read_u64()?,
            peer: PeerId::decode(r)?,
            op_id: OpId::decode(r)?,
            pos: r.read_u64()?,
            neg: r.read_u64()?,
        }),
        TAG_ORSET_ADD_U64 => Ok(CrdtRecord::OrSetAddU64 {
            namespace: r.read_u16()?,
            key: r.read_u64()?,
            op_id: OpId::decode(r)?,
        }),
        TAG_ORSET_REMOVE => Ok(CrdtRecord::OrSetRemove {
            namespace: r.read_u16()?,
            removed_tag: OpId::decode(r)?,
            remove_op: OpId::decode(r)?,
        }),
        TAG_RGA_INSERT => {
            let namespace = r.read_u16()?;
            let list_id = r.read_u64()?;
            let id = OpId::decode(r)?;
            let after_id = decode_anchor(r)?;
            Ok(CrdtRecord::RgaInsert {
                namespace,
                list_id,
                id,
                after_id,
                value: decode_value(r)?,
            })
        }
        TAG_RGA_DELETE => Ok(CrdtRecord::RgaDelete {
            namespace: r.read_u16()?,
            list_id: r.read_u64()?,
            target_id: OpId::decode(r)?,
            remove_op: OpId::decode(r)?,
        }),
        TAG_ORSET_ADD_STR => Ok(CrdtRecord::OrSetAddString {
            namespace: r.read_u16()?,
            key: read_bounded_string(r)?,
            op_id: OpId::decode(r)?,
        }),
        TAG_TEXT => Ok(CrdtRecord::Text {
            namespace: r.read_u16()?,
            text_id: r.read_u64()?,
            op: decode_text_op(r)?,
        }),
        TAG_SKIPPED => Ok(CrdtRecord::Skipped {
            ids: decode_ids(r)?,
        }),
        TAG_RGA_REFUSED => Ok(CrdtRecord::RgaRefused {
            namespace: r.read_u16()?,
            list_id: r.read_u64()?,
            id: OpId::decode(r)?,
            after_id: decode_anchor(r)?,
        }),
        TAG_SAY => Ok(CrdtRecord::Say(decode_say(r)?)),
        TAG_UNSAY => Ok(CrdtRecord::Unsay(decode_unsay(r)?)),
        other => Err(CrdtWireError::UnknownOpTag(other)),
    }
}
