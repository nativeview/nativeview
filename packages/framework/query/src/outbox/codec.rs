//! Versioned binary `NVMQ` v3 persistence codec (`XXH64`-checksummed, symmetric encode/decode
//! bounds) for [`super::MutationQueue`].

use std::collections::BTreeMap;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS};
use nativeview_hash::xxh64;

use crate::entity::{
    decode_field_map, decode_field_patch, encode_field_map, encode_field_patch, EntityId,
};
use crate::types::MutationId;

use super::types::{MutationKind, MutationStatus, QueuedMutation, UndoEntry, UndoStep};

/// Magic bytes prefixing every persisted [`super::MutationQueue`] binary blob.
pub const NVMQ_MAGIC: &[u8; 8] = b"NVMQ_V03";

/// Current binary format version for `NVMQ` outbox snapshots.
pub const NVMQ_VERSION: u32 = 3;

/// Maximum serialized outbox size enforced identically on encode and decode (`4 MiB`).
pub const MAX_OUTBOX_BYTES: usize = 4 * 1024 * 1024;

const NVMQ_CRC_SEED: u64 = 0x4E56_4D51_5F56_3033;

/// What is saved of an outbox. Queue and history can lie in two parts each, so that a change is
/// measured before it is made.
pub(super) struct OutboxImage<'a> {
    pub client_id: u64,
    pub next_idempotency_seq: u64,
    pub queue: [&'a [QueuedMutation]; 2],
    pub id_rewrites: &'a BTreeMap<EntityId, EntityId>,
    pub undo: [&'a [UndoStep]; 2],
    pub redo: [&'a [UndoStep]; 2],
}

pub(super) struct PersistedOutbox {
    pub client_id: u64,
    pub next_idempotency_seq: u64,
    pub queue: Vec<QueuedMutation>,
    pub id_rewrites: BTreeMap<EntityId, EntityId>,
    pub undo_stack: Vec<UndoStep>,
    pub redo_stack: Vec<UndoStep>,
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
    w.write_u8(status as u8);
}

fn decode_status(r: &mut ByteReader<'_>) -> Result<MutationStatus, CodecError> {
    let tag = r.read_u8()?;
    MutationStatus::try_from_u8(tag).ok_or(CodecError::BadEnum {
        ty: "MutationStatus",
        raw: i64::from(tag),
    })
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

fn encode_undo_entry(entry: &UndoEntry, w: &mut ByteWriter) -> Result<(), CodecError> {
    w.write_u64(entry.source_mutation_id.0);
    w.write_u64(entry.last_mutation_id.0);
    w.write_str_max(&entry.table, DEFAULT_MAX_BYTES)?;
    w.write_str_max(entry.record_id.as_str(), DEFAULT_MAX_BYTES)?;
    encode_kind(&entry.forward, w)?;
    encode_kind(&entry.inverse, w)?;
    Ok(())
}

fn decode_undo_entry(r: &mut ByteReader<'_>) -> Result<UndoEntry, CodecError> {
    let source_mutation_id = MutationId(r.read_u64()?);
    let last_mutation_id = MutationId(r.read_u64()?);
    let table = r.read_string(DEFAULT_MAX_BYTES)?;
    let record_id = EntityId(r.read_string(DEFAULT_MAX_BYTES)?);
    let forward = decode_kind(r)?;
    let inverse = decode_kind(r)?;
    Ok(UndoEntry {
        source_mutation_id,
        last_mutation_id,
        table,
        record_id,
        forward,
        inverse,
    })
}

fn encode_undo_step(step: &UndoStep, w: &mut ByteWriter) -> Result<(), CodecError> {
    encode_list([step, &[]], w, encode_undo_entry)
}

fn decode_undo_step(r: &mut ByteReader<'_>) -> Result<UndoStep, CodecError> {
    decode_list(r, 16, decode_undo_entry)
}

fn encode_list<T>(
    parts: [&[T]; 2],
    w: &mut ByteWriter,
    encode: impl Fn(&T, &mut ByteWriter) -> Result<(), CodecError>,
) -> Result<(), CodecError> {
    w.write_len_max(parts[0].len() + parts[1].len(), DEFAULT_MAX_ITEMS)?;
    parts.into_iter().flatten().try_for_each(|item| encode(item, w))
}

/// Reads a list whose items take at least `min_item_bytes` each.
fn decode_list<T>(
    r: &mut ByteReader<'_>,
    min_item_bytes: usize,
    decode: impl Fn(&mut ByteReader<'_>) -> Result<T, CodecError>,
) -> Result<Vec<T>, CodecError> {
    let len = r.read_len(DEFAULT_MAX_ITEMS, min_item_bytes)?;
    (0..len).map(|_| decode(r)).collect()
}

/// How many bytes some mutations and a step add to a saved outbox.
pub(super) fn added_size(queue: &[QueuedMutation], step: &UndoStep) -> Result<usize, CodecError> {
    let mut w = ByteWriter::with_capacity(256);
    encode_list([queue, &[]], &mut w, encode_mutation)?;
    encode_undo_step(step, &mut w)?;
    Ok(w.as_slice().len())
}

pub(super) fn encode_outbox(image: &OutboxImage<'_>) -> Result<Vec<u8>, CodecError> {
    let queued = image.queue[0].len() + image.queue[1].len();
    let mut w = ByteWriter::with_capacity(256 + queued * 64);
    w.write_raw(NVMQ_MAGIC);
    w.write_u32(NVMQ_VERSION);
    w.write_u64(image.client_id);
    w.write_u64(image.next_idempotency_seq);

    encode_list(image.queue, &mut w, encode_mutation)?;

    w.write_len_max(image.id_rewrites.len(), DEFAULT_MAX_ITEMS)?;
    for (tmp_id, srv_id) in image.id_rewrites {
        w.write_str_max(tmp_id.as_str(), DEFAULT_MAX_BYTES)?;
        w.write_str_max(srv_id.as_str(), DEFAULT_MAX_BYTES)?;
    }

    encode_list(image.undo, &mut w, encode_undo_step)?;
    encode_list(image.redo, &mut w, encode_undo_step)?;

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

    let queue = decode_list(&mut r, 16, decode_mutation)?;

    let rw_len = r.read_len(DEFAULT_MAX_ITEMS, 8)?;
    let mut id_rewrites = BTreeMap::new();
    for _ in 0..rw_len {
        let k = EntityId(r.read_string(DEFAULT_MAX_BYTES)?);
        let v = EntityId(r.read_string(DEFAULT_MAX_BYTES)?);
        id_rewrites.insert(k, v);
    }

    let undo_stack = decode_list(&mut r, 4, decode_undo_step)?;
    let redo_stack = decode_list(&mut r, 4, decode_undo_step)?;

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
