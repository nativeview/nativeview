//! Binary CRDT delta wire format (`NvCrdtDelta`) with `XXH64` integrity verification.
//!
//! Layout (little-endian): `magic("NV_CRDT")` | `version(u16=3)` | `sender(u64)` |
//! `vv_len(u32)` + `(peer:u64, seq:u64)*` | `unit_count(u32)` + `(id:OpId, len:u32)*` |
//! `record_count(u32)` + `(rec_len:u32, tag:u8, body)*` |
//! `checksum(u64 XXH64 over all preceding bytes)`.

use nativeview_codec::{ByteReader, ByteWriter, CodecError, NvDecode, NvEncode};
use nativeview_hash::xxh64;

use super::hlc::{HlcTimestamp, OpId, PeerId, VersionVector};
pub use super::records::{CrdtRecord, CrdtValue, CrdtWireError, Unit};
use super::text::IdSpan;
use super::says::{About, Say, Slot, Unsay};
use super::text::wire::{decode_spans, decode_text_op, encode_spans, encode_text_op, invalid};

/// 8-byte self-documenting ASCII magic identifying `NvCrdtDelta` binary frames.
pub const NV_CRDT_DELTA_MAGIC: [u8; 8] = *b"NV_CRDT\0";
/// Current `NvCrdtDelta` wire format version.
pub const NV_CRDT_DELTA_VERSION: u16 = 4;
/// Domain-separated `XXH64` seed for `NvCrdtDelta` integrity checksums.
pub const NV_CRDT_XXH64_SEED: u64 = 0x4E56_455F_4352_4454; // "NV_CRDT"
/// Minimum valid frame size: magic(8) + ver(2) + sender(8) + vv_len(4) + unit_count(4) +
/// rec_count(4) + cksum(8).
pub const NV_CRDT_DELTA_MIN_LEN: usize = 38;
/// Maximum accepted binary `NvCrdtDelta` frame length in bytes (16 MiB).
pub const MAX_WIRE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of entries allowed in a decoded `VersionVector`.
pub const MAX_VV_ENTRIES: usize = 65_536;
/// Maximum number of [`CrdtRecord`] items allowed in a single delta frame.
pub const MAX_RECORDS: usize = 1_000_000;
/// Maximum byte size allowed for a single encoded record or string/bytes field (4 MiB).
pub const MAX_FIELD_BYTES: usize = 4 * 1024 * 1024;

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

/// Computes the canonical `XXH64` checksum over CRDT wire bytes.
#[inline]
pub fn crdt_xxh64(bytes: &[u8]) -> u64 {
    xxh64(bytes, NV_CRDT_XXH64_SEED)
}

/// Self-contained binary CRDT delta packet (`NvCrdtDelta`, `XXH64`-verified).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvCrdtDelta {
    /// Peer that originated this delta packet.
    pub sender: PeerId,
    /// Sender's causal frontier at the time the delta was constructed.
    pub version_vector: VersionVector,
    /// Units among the records, in ascending order: each is accepted or refused as a whole.
    pub units: Vec<Unit>,
    /// Ordered sequence of CRDT operation records.
    pub records: Vec<CrdtRecord>,
}

impl NvCrdtDelta {
    /// Creates an [`NvCrdtDelta`] from `sender`, `version_vector`, and `records`, without units.
    pub fn new(sender: PeerId, version_vector: VersionVector, records: Vec<CrdtRecord>) -> Self {
        Self {
            sender,
            version_vector,
            units: Vec::new(),
            records,
        }
    }

    /// Says which records belong together. `units` must be in ascending order.
    #[must_use]
    pub fn with_units(mut self, units: Vec<Unit>) -> Self {
        self.units = units;
        self
    }

    /// Encodes this delta into a freshly allocated `XXH64`-verified binary frame.
    pub fn encode(&self) -> Result<Vec<u8>, CrdtWireError> {
        let mut out = Vec::with_capacity(
            NV_CRDT_DELTA_MIN_LEN + self.version_vector.len() * 16 + self.records.len() * 32,
        );
        self.encode_into(&mut out)?;
        Ok(out)
    }

    /// Clears `out` and encodes this delta into it with zero extra buffer allocations.
    pub fn encode_into(&self, out: &mut Vec<u8>) -> Result<(), CrdtWireError> {
        out.clear();
        ByteWriter::with_buf(out, |w| self.encode_into_writer(w))
    }

    /// Encodes this delta directly into an existing [`ByteWriter`] without an intermediate buffer.
    pub fn encode_into_writer(&self, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
        self.encode_into_writer_with_limit(w, MAX_WIRE_BYTES)
    }

    /// Encodes this delta into `w`, enforcing an explicit `max_wire_bytes` cap (used by chunked
    /// snapshot transfers that span multiple 16 MiB frames).
    pub fn encode_into_writer_with_limit(
        &self,
        w: &mut ByteWriter,
        max_wire_bytes: usize,
    ) -> Result<(), CrdtWireError> {
        check_limit("version_vector", self.version_vector.len(), MAX_VV_ENTRIES)?;
        check_limit("records", self.records.len(), MAX_RECORDS)?;

        let start = w.len();
        w.write_raw(&NV_CRDT_DELTA_MAGIC);
        w.write_u16(NV_CRDT_DELTA_VERSION);
        self.sender.encode(w)?;

        w.write_u32(self.version_vector.len() as u32);
        for (peer, seq) in self.version_vector.iter() {
            peer.encode(w)?;
            w.write_u64(seq);
        }

        check_limit("units", self.units.len(), MAX_RECORDS)?;
        w.write_u32(self.units.len() as u32);
        for unit in &self.units {
            unit.ids.id.encode(w)?;
            w.write_u32(unit.ids.len);
        }

        w.write_u32(self.records.len() as u32);
        for rec in &self.records {
            let len_pos = w.len();
            w.write_u32(0);
            let body_start = w.len();
            encode_record(rec, w)?;
            let body_len = w.len() - body_start;
            check_limit("record_bytes", body_len, MAX_FIELD_BYTES)?;
            w.patch_u32(len_pos, body_len as u32)?;
        }

        let body_total = w.len() - start;
        check_limit("wire_bytes", body_total + 8, max_wire_bytes)?;
        let checksum = crdt_xxh64(&w.as_slice()[start..]);
        w.write_u64(checksum);
        Ok(())
    }

    /// Validates magic, version, bounds, and `XXH64` checksum, decoding a binary `NvCrdtDelta` frame.
    pub fn decode(bytes: &[u8]) -> Result<Self, CrdtWireError> {
        Self::decode_with_limit(bytes, MAX_WIRE_BYTES)
    }

    /// Validates magic, version, bounds, and `XXH64` checksum with an explicit `max_wire_bytes` cap
    /// (used by chunked snapshot transfers larger than `MAX_WIRE_BYTES`).
    pub fn decode_with_limit(bytes: &[u8], max_wire_bytes: usize) -> Result<Self, CrdtWireError> {
        check_limit("wire_bytes", bytes.len(), max_wire_bytes)?;
        if bytes.len() < NV_CRDT_DELTA_MIN_LEN {
            return Err(CrdtWireError::Truncated {
                expected: NV_CRDT_DELTA_MIN_LEN,
                actual: bytes.len(),
            });
        }

        let payload_end = bytes.len() - 8;
        let mut r = ByteReader::new(&bytes[..payload_end]);
        let magic = r.read_array::<8>()?;
        if magic != NV_CRDT_DELTA_MAGIC {
            return Err(CrdtWireError::InvalidMagic(magic));
        }
        let version = r.read_u16()?;
        if version != NV_CRDT_DELTA_VERSION {
            return Err(CrdtWireError::UnsupportedVersion(version));
        }

        let expected = ByteReader::new(&bytes[payload_end..]).read_u64()?;
        let actual = crdt_xxh64(&bytes[..payload_end]);
        if actual != expected {
            return Err(CrdtWireError::ChecksumMismatch { expected, actual });
        }

        let sender = PeerId::decode(&mut r)?;

        let vv_len = r.read_u32()? as usize;
        check_limit("version_vector", vv_len, MAX_VV_ENTRIES)?;
        r.ensure_remaining(vv_len.saturating_mul(16))?;
        let mut version_vector = VersionVector::new();
        for _ in 0..vv_len {
            let peer = PeerId::decode(&mut r)?;
            let seq = r.read_u64()?;
            version_vector.set_max(peer, seq);
        }

        let unit_count = r.read_u32()? as usize;
        check_limit("units", unit_count, MAX_RECORDS)?;
        r.ensure_remaining(unit_count.saturating_mul(20))?;
        let mut units: Vec<Unit> = Vec::with_capacity(unit_count);
        for _ in 0..unit_count {
            let unit = Unit {
                ids: decode_ids(&mut r)?,
            };
            if units.last().is_some_and(|last| !last.is_before(&unit)) {
                return Err(CrdtWireError::InvalidPayload("units overlap"));
            }
            units.push(unit);
        }

        let record_count = r.read_u32()? as usize;
        check_limit("records", record_count, MAX_RECORDS)?;
        r.ensure_remaining(record_count.saturating_mul(5))?;
        let mut records = Vec::with_capacity(record_count);
        for _ in 0..record_count {
            let rec_len = r.read_u32()? as usize;
            check_limit("record_bytes", rec_len, MAX_FIELD_BYTES)?;
            let mut rec_r = ByteReader::new(r.read_exact(rec_len)?);
            let rec = decode_record(&mut rec_r)?;
            rec_r.finish()?;
            records.push(rec);
        }

        r.finish()?;

        Ok(Self {
            sender,
            version_vector,
            units,
            records,
        })
    }
}

fn decode_ids(r: &mut ByteReader<'_>) -> Result<IdSpan, CrdtWireError> {
    let ids = IdSpan::new(OpId::decode(r)?, r.read_u32()?);
    ids.validate()
        .map_err(|_| CrdtWireError::InvalidPayload("id span is invalid"))?;
    Ok(ids)
}

#[inline]
pub(crate) fn check_limit(
    kind: &'static str,
    count: usize,
    max: usize,
) -> Result<(), CrdtWireError> {
    if count > max {
        Err(CrdtWireError::LimitExceeded { kind, count, max })
    } else {
        Ok(())
    }
}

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

fn encode_record(rec: &CrdtRecord, w: &mut ByteWriter) -> Result<(), CrdtWireError> {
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

fn decode_record(r: &mut ByteReader<'_>) -> Result<CrdtRecord, CrdtWireError> {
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
