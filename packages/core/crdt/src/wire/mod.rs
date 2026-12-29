//! Binary CRDT delta wire format (`NvCrdtDelta`) with `XXH64` integrity verification.
//!
//! Layout (little-endian): `magic("NV_CRDT")` | `version(u16=5)` | `sender(u64)` |
//! `vv_len(u32)` + `(peer:u64, seq:u64)*` | `unit_count(u32)` + `(id:OpId, len:u32, proposed:bool)*` |
//! `record_count(u32)` + `(rec_len:u32, tag:u8, body)*` |
//! `checksum(u64 XXH64 over all preceding bytes)`.

mod records;

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_hash::xxh64;

use super::hlc::{OpId, PeerId, VersionVector};
pub use super::records::{CrdtRecord, CrdtValue, CrdtWireError, Unit};
use super::text::IdSpan;
pub use records::encode_record_into;
pub(crate) use records::{
    decode_record, decode_value, encode_bytes, encode_record, encode_value, read_bounded_string,
};

/// 8-byte self-documenting ASCII magic identifying `NvCrdtDelta` binary frames.
pub const NV_CRDT_DELTA_MAGIC: [u8; 8] = *b"NV_CRDT\0";
/// Current `NvCrdtDelta` wire format version.
pub const NV_CRDT_DELTA_VERSION: u16 = 5;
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
            w.write_bool(unit.proposed);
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
        r.ensure_remaining(unit_count.saturating_mul(21))?;
        let mut units: Vec<Unit> = Vec::with_capacity(unit_count);
        for _ in 0..unit_count {
            let unit = Unit {
                ids: decode_ids(&mut r)?,
                proposed: r.read_bool()?,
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

pub(super) fn decode_ids(r: &mut ByteReader<'_>) -> Result<IdSpan, CrdtWireError> {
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
