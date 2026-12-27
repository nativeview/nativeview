//! Versioned binary `NVMQ` v2 persistence codec (`XXH64`-checksummed, symmetric encode/decode
//! bounds) for [`super::MutationQueue`].

use std::collections::BTreeMap;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS};
use nativeview_hash::xxh64;

use crate::entity::{
    decode_field_map, decode_field_patch, encode_field_map, encode_field_patch, EntityId,
};
use crate::types::MutationId;

use super::{MutationKind, MutationStatus, OutboxUndoEntry, QueuedMutation};

/// Magic bytes prefixing every persisted [`super::MutationQueue`] binary blob.
pub const NVMQ_MAGIC: &[u8; 8] = b"NVMQ_V02";

/// Current binary format version for `NVMQ` outbox snapshots.
pub const NVMQ_VERSION: u32 = 2;

/// Maximum serialized outbox size enforced identically on encode and decode (`4 MiB`).
pub const MAX_OUTBOX_BYTES: usize = 4 * 1024 * 1024;

const NVMQ_CRC_SEED: u64 = 0x4E56_4D51_5F56_3032;

pub(super) struct PersistedOutbox {
    pub client_id: u64,
    pub next_idempotency_seq: u64,
    pub queue: Vec<QueuedMutation>,
    pub id_rewrites: BTreeMap<EntityId, EntityId>,
    pub undo_stack: Vec<OutboxUndoEntry>,
    pub redo_stack: Vec<OutboxUndoEntry>,
}

pub(super) fn encode_kind(kind: &MutationKind, w: &mut ByteWriter) -> Result<(), CodecError> {
    match kind {
        MutationKind::Insert { fields } => {
            w.write_u8(1);
            encode_field_map(fields, w)?;
        }
        MutationKind::Patch { patch } => {
            w.write_u8(2);
            encode_field_patch(patch, w)?;
        }
        MutationKind::Delete => w.write_u8(3),
    }
    Ok(())
}

fn decode_kind(r: &mut ByteReader<'_>) -> Result<MutationKind, CodecError> {
    match r.read_u8()? {
        1 => Ok(MutationKind::Insert {
            fields: decode_field_map(r, 0)?,
        }),
        2 => Ok(MutationKind::Patch {
            patch: decode_field_patch(r)?,
        }),
        3 => Ok(MutationKind::Delete),
        tag => Err(CodecError::BadEnum {
            ty: "MutationKind",
            raw: i64::from(tag),
        }),
    }
}

fn encode_status(status: MutationStatus, w: &mut ByteWriter) {
    let tag = match status {
        MutationStatus::Pending => 0,
        MutationStatus::InFlight => 1,
        MutationStatus::Failed => 2,
        MutationStatus::TerminalFailed => 3,
        MutationStatus::Conflicted => 4,
    };
    w.write_u8(tag);
}

fn decode_status(r: &mut ByteReader<'_>) -> Result<MutationStatus, CodecError> {
    match r.read_u8()? {
        0 => Ok(MutationStatus::Pending),
        1 => Ok(MutationStatus::InFlight),
        2 => Ok(MutationStatus::Failed),
        3 => Ok(MutationStatus::TerminalFailed),
        4 => Ok(MutationStatus::Conflicted),
        tag => Err(CodecError::BadEnum {
            ty: "MutationStatus",
            raw: i64::from(tag),
        }),
    }
}

fn encode_mutation(m: &QueuedMutation, w: &mut ByteWriter) -> Result<(), CodecError> {
    w.write_u64(m.id.0);
    w.write_u64(m.idempotency_key);
    w.write_u64(m.attempt_token);
    w.write_str_max(&m.table, DEFAULT_MAX_BYTES)?;
    w.write_str_max(m.record_id.as_str(), DEFAULT_MAX_BYTES)?;
    encode_kind(&m.kind, w)?;
    encode_status(m.status, w);
    w.write_u32(m.attempts);
    w.write_u64(m.enqueued_at_ms);
    w.write_u64(m.retry_after_ms);
    w.write_u64(m.base_version);
    match &m.base_fields {
        Some(fields) => {
            w.write_u8(1);
            encode_field_map(fields, w)?;
        }
        None => w.write_u8(0),
    }
    match &m.last_error {
        Some(err) => {
            w.write_u8(1);
            w.write_str_max(err, DEFAULT_MAX_BYTES)?;
        }
        None => w.write_u8(0),
    }
    Ok(())
}

fn decode_mutation(r: &mut ByteReader<'_>) -> Result<QueuedMutation, CodecError> {
    let id = MutationId(r.read_u64()?);
    let idempotency_key = r.read_u64()?;
    let attempt_token = r.read_u64()?;
    let table = r.read_string(DEFAULT_MAX_BYTES)?;
    let record_id = EntityId(r.read_string(DEFAULT_MAX_BYTES)?);
    let kind = decode_kind(r)?;
    let status = decode_status(r)?;
    let attempts = r.read_u32()?;
    let enqueued_at_ms = r.read_u64()?;
    let retry_after_ms = r.read_u64()?;
    let base_version = r.read_u64()?;
    let base_fields = match r.read_u8()? {
        0 => None,
        1 => Some(decode_field_map(r, 0)?),
        tag => {
            return Err(CodecError::BadEnum {
                ty: "Option<FieldMap>",
                raw: i64::from(tag),
            });
        }
    };
    let last_error = match r.read_u8()? {
        0 => None,
        1 => Some(r.read_string(DEFAULT_MAX_BYTES)?),
        tag => {
            return Err(CodecError::BadEnum {
                ty: "Option<String>",
                raw: i64::from(tag),
            });
        }
    };
    Ok(QueuedMutation {
        id,
        idempotency_key,
        attempt_token,
        table,
        record_id,
        kind,
        status,
        attempts,
        enqueued_at_ms,
        retry_after_ms,
        base_version,
        base_fields,
        last_error,
    })
}

fn encode_undo_entry(entry: &OutboxUndoEntry, w: &mut ByteWriter) -> Result<(), CodecError> {
    w.write_u64(entry.source_mutation_id.0);
    w.write_str_max(&entry.table, DEFAULT_MAX_BYTES)?;
    w.write_str_max(entry.record_id.as_str(), DEFAULT_MAX_BYTES)?;
    encode_kind(&entry.forward, w)?;
    encode_kind(&entry.inverse, w)?;
    Ok(())
}

fn decode_undo_entry(r: &mut ByteReader<'_>) -> Result<OutboxUndoEntry, CodecError> {
    let source_mutation_id = MutationId(r.read_u64()?);
    let table = r.read_string(DEFAULT_MAX_BYTES)?;
    let record_id = EntityId(r.read_string(DEFAULT_MAX_BYTES)?);
    let forward = decode_kind(r)?;
    let inverse = decode_kind(r)?;
    Ok(OutboxUndoEntry {
        source_mutation_id,
        table,
        record_id,
        forward,
        inverse,
    })
}

pub(super) fn encode_outbox(snapshot: &PersistedOutbox) -> Result<Vec<u8>, CodecError> {
    let mut w = ByteWriter::with_capacity(256 + snapshot.queue.len() * 64);
    w.write_raw(NVMQ_MAGIC);
    w.write_u32(NVMQ_VERSION);
    w.write_u64(snapshot.client_id);
    w.write_u64(snapshot.next_idempotency_seq);

    w.write_len_max(snapshot.queue.len(), DEFAULT_MAX_ITEMS)?;
    for m in &snapshot.queue {
        encode_mutation(m, &mut w)?;
    }

    w.write_len_max(snapshot.id_rewrites.len(), DEFAULT_MAX_ITEMS)?;
    for (tmp_id, srv_id) in &snapshot.id_rewrites {
        w.write_str_max(tmp_id.as_str(), DEFAULT_MAX_BYTES)?;
        w.write_str_max(srv_id.as_str(), DEFAULT_MAX_BYTES)?;
    }

    w.write_len_max(snapshot.undo_stack.len(), DEFAULT_MAX_ITEMS)?;
    for entry in &snapshot.undo_stack {
        encode_undo_entry(entry, &mut w)?;
    }

    w.write_len_max(snapshot.redo_stack.len(), DEFAULT_MAX_ITEMS)?;
    for entry in &snapshot.redo_stack {
        encode_undo_entry(entry, &mut w)?;
    }

    let crc = xxh64(w.as_slice(), NVMQ_CRC_SEED);
    w.write_u64(crc);
    let bytes = w.into_bytes();
    if bytes.len() > MAX_OUTBOX_BYTES {
        return Err(CodecError::LenOverflow {
            len: bytes.len(),
            max: MAX_OUTBOX_BYTES,
        });
    }
    Ok(bytes)
}

pub(super) fn decode_outbox(bytes: &[u8]) -> Result<PersistedOutbox, CodecError> {
    if bytes.len() > MAX_OUTBOX_BYTES {
        return Err(CodecError::LenOverflow {
            len: bytes.len(),
            max: MAX_OUTBOX_BYTES,
        });
    }
    let min_len = NVMQ_MAGIC.len() + 4 + 8 + 8 + 8;
    if bytes.len() < min_len {
        return Err(CodecError::Truncated {
            needed: min_len,
            remaining: bytes.len(),
        });
    }
    let (body, tail) = bytes.split_at(bytes.len() - 8);
    let expected_crc = ByteReader::new(tail).read_u64()?;
    if xxh64(body, NVMQ_CRC_SEED) != expected_crc {
        return Err(CodecError::BadMagic);
    }

    let mut r = ByteReader::new(body);
    r.expect_magic(NVMQ_MAGIC)?;
    let version = r.read_u32()?;
    if version != NVMQ_VERSION {
        return Err(CodecError::BadVersion(version));
    }
    let client_id = r.read_u64()?;
    let next_idempotency_seq = r.read_u64()?;

    let q_len = r.read_len(DEFAULT_MAX_ITEMS, 16)?;
    let mut queue = Vec::with_capacity(q_len);
    for _ in 0..q_len {
        queue.push(decode_mutation(&mut r)?);
    }

    let rw_len = r.read_len(DEFAULT_MAX_ITEMS, 8)?;
    let mut id_rewrites = BTreeMap::new();
    for _ in 0..rw_len {
        let k = EntityId(r.read_string(DEFAULT_MAX_BYTES)?);
        let v = EntityId(r.read_string(DEFAULT_MAX_BYTES)?);
        id_rewrites.insert(k, v);
    }

    let u_len = r.read_len(DEFAULT_MAX_ITEMS, 12)?;
    let mut undo_stack = Vec::with_capacity(u_len);
    for _ in 0..u_len {
        undo_stack.push(decode_undo_entry(&mut r)?);
    }

    let rd_len = r.read_len(DEFAULT_MAX_ITEMS, 12)?;
    let mut redo_stack = Vec::with_capacity(rd_len);
    for _ in 0..rd_len {
        redo_stack.push(decode_undo_entry(&mut r)?);
    }

    r.finish()?;
    Ok(PersistedOutbox {
        client_id,
        next_idempotency_seq,
        queue,
        id_rewrites,
        undo_stack,
        redo_stack,
    })
}
