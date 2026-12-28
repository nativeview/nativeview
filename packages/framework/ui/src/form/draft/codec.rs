//! Shared `NV_FORM_DRAFT_V02` binary encoder/decoder, header peek, and single reusable
//! [`DraftBudgetValidator`] accumulator shared across every encoder and restoration path.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_abi::xxh64;
use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS};

use crate::form::controller::FormController;
use crate::form::draft::DEFAULT_MAX_FORM_DRAFT_BYTES;
use crate::form::draft_scope::{
    DraftMetadata, FORM_DRAFT_V2_MAGIC, FORM_DRAFT_V2_SCHEMA_VERSION, MAX_DRAFT_MATERIALIZED_CELLS,
    TypedFormDraft,
};
use crate::form::ref_key::{
    ArrayRowId, DraftArraySnapshot, DraftPolicy, should_redact_array_cell, should_redact_field,
};
use crate::form::value::{
    DraftValue, FieldPathIter, FormPathSegment, MAX_FORM_ARRAY_PROJECTION_INDEX,
    is_valid_field_path, parse_array_path,
};

fn header_encoded_len(metadata: DraftMetadata) -> usize {
    FORM_DRAFT_V2_MAGIC.len()
        + 4
        + 1
        + if metadata.saved_at_ms.is_some() { 9 } else { 1 }
        + if metadata.ttl_ms.is_some() { 9 } else { 1 }
        + 8
        + 8
}

fn write_v2_header(w: &mut ByteWriter, metadata: DraftMetadata, cleared: bool) {
    w.write_raw(FORM_DRAFT_V2_MAGIC);
    w.write_u32(FORM_DRAFT_V2_SCHEMA_VERSION);
    w.write_bool(cleared);
    match metadata.saved_at_ms {
        Some(ts) => {
            w.write_bool(true);
            w.write_u64(ts);
        }
        None => w.write_bool(false),
    }
    match metadata.ttl_ms {
        Some(ttl) => {
            w.write_bool(true);
            w.write_u64(ttl);
        }
        None => w.write_bool(false),
    }
    w.write_u64(metadata.revision);
    w.write_u64(metadata.writer_id);
}

fn finish_v2_envelope(mut w: ByteWriter) -> Result<Vec<u8>, CodecError> {
    let checksum = xxh64(w.as_slice(), 0);
    w.write_u64(checksum);
    let bytes = w.into_bytes();
    if bytes.len() > DEFAULT_MAX_FORM_DRAFT_BYTES {
        return Err(CodecError::LenOverflow {
            len: bytes.len(),
            max: DEFAULT_MAX_FORM_DRAFT_BYTES,
        });
    }
    Ok(bytes)
}

pub(crate) fn encode_cleared_tombstone_v2(metadata: DraftMetadata) -> Result<Vec<u8>, CodecError> {
    let cap = header_encoded_len(metadata) + 4 + 4 + 8;
    let mut w = ByteWriter::with_capacity(cap);
    write_v2_header(&mut w, metadata, true);
    w.write_len_max(0, MAX_DRAFT_MATERIALIZED_CELLS)?;
    w.write_len_max(0, DEFAULT_MAX_ITEMS)?;
    finish_v2_envelope(w)
}

/// Verifies envelope magic, version, length cap, and XXH64 checksum in O(payload bytes) time and
/// O(1) auxiliary space without decoding scalar or array payloads.
pub(crate) fn peek_v2_header(bytes: &[u8]) -> Option<(DraftMetadata, bool)> {
    let min_len = FORM_DRAFT_V2_MAGIC.len() + 4 + 1 + 1 + 1 + 8 + 8 + 4 + 4 + 8;
    if bytes.len() > DEFAULT_MAX_FORM_DRAFT_BYTES
        || bytes.len() < min_len
        || !bytes.starts_with(FORM_DRAFT_V2_MAGIC)
    {
        return None;
    }
    let (body, crc_bytes) = bytes.split_at(bytes.len() - 8);
    if xxh64(body, 0) != ByteReader::new(crc_bytes).read_u64().ok()? {
        return None;
    }
    let mut r = ByteReader::new(body);
    r.expect_magic(FORM_DRAFT_V2_MAGIC).ok()?;
    if r.read_u32().ok()? != FORM_DRAFT_V2_SCHEMA_VERSION {
        return None;
    }
    let cleared = r.read_bool().ok()?;
    let saved_at_ms = if r.read_bool().ok()? {
        Some(r.read_u64().ok()?)
    } else {
        None
    };
    let ttl_ms = if r.read_bool().ok()? {
        Some(r.read_u64().ok()?)
    } else {
        None
    };
    let (revision, writer_id) = (r.read_u64().ok()?, r.read_u64().ok()?);
    Some((
        DraftMetadata {
            saved_at_ms,
            ttl_ms,
            revision,
            writer_id,
        },
        cleared,
    ))
}

/// Strict unique nonzero `row_ids` check (NO all-zero exception: every persisted row MUST have
/// its own unique nonzero [`ArrayRowId`]).
fn validate_strict_row_ids(row_ids: &[ArrayRowId], row_count: usize) -> Result<(), CodecError> {
    if row_ids.len() != row_count {
        return Err(CodecError::BadEnum {
            ty: "DraftArrayRowIds",
            raw: 0,
        });
    }
    let mut seen = BTreeSet::new();
    for &id in row_ids {
        if id.0 == 0 || !seen.insert(id) {
            return Err(CodecError::BadEnum {
                ty: "DraftArrayRowId",
                raw: 0,
            });
        }
    }
    Ok(())
}

/// Single reusable structural, conflict, strict `row_ids`, subfield-syntax, and exact per-row
/// expansion budget accumulator shared identically by ALL encoders and restoration.
/// Always charges indexed expansion (`1.max(populated_cells)` + empty gaps) symmetrically
/// regardless of whether the target array is already registered, and charges every further
/// (chained or nested) `[i]` segment its full `i + 1` expansion so no bracket path escapes the
/// [`MAX_DRAFT_MATERIALIZED_CELLS`] budget.
struct DraftBudgetValidator<'a> {
    cells: usize,
    indexed: BTreeMap<&'a str, (usize, BTreeMap<usize, usize>)>,
}

impl<'a> DraftBudgetValidator<'a> {
    #[inline]
    fn new() -> Self {
        Self {
            cells: 0,
            indexed: BTreeMap::new(),
        }
    }

    fn charge_cells(&mut self, delta: usize) -> Result<(), CodecError> {
        self.cells = self.cells.saturating_add(delta);
        if self.cells > MAX_DRAFT_MATERIALIZED_CELLS {
            return Err(CodecError::LenOverflow {
                len: self.cells,
                max: MAX_DRAFT_MATERIALIZED_CELLS,
            });
        }
        Ok(())
    }

    fn add_scalar_key(
        &mut self,
        key: &'a str,
        has_explicit_array: impl Fn(&str) -> bool,
        has_registered_array: impl Fn(&str) -> bool,
    ) -> Result<(), CodecError> {
        if !is_valid_field_path(key) || has_explicit_array(key) || has_registered_array(key) {
            return Err(CodecError::BadEnum {
                ty: "DraftFieldPath",
                raw: 0,
            });
        }
        let primary = parse_array_path(key);
        let (mut nested_expansion, mut primary_index_seen) = (0usize, false);
        for seg in FieldPathIter::new(key) {
            let FormPathSegment::Index(idx) = seg else {
                continue;
            };
            if idx > MAX_FORM_ARRAY_PROJECTION_INDEX {
                return Err(CodecError::LenOverflow {
                    len: idx,
                    max: MAX_FORM_ARRAY_PROJECTION_INDEX,
                });
            }
            if primary.is_some() && !primary_index_seen {
                primary_index_seen = true;
                continue;
            }
            nested_expansion = nested_expansion.saturating_add(idx + 1);
        }
        self.charge_cells(nested_expansion)?;
        if let Some((arr, idx, _)) = primary {
            if has_explicit_array(arr) {
                return Err(CodecError::LenOverflow {
                    len: idx,
                    max: MAX_FORM_ARRAY_PROJECTION_INDEX,
                });
            }
            let entry = self
                .indexed
                .entry(arr)
                .or_insert_with(|| (0, BTreeMap::new()));
            entry.0 = entry.0.max(idx + 1);
            *entry.1.entry(idx).or_insert(0) += 1;
            return Ok(());
        }
        self.charge_cells(1)
    }

    fn finish_indexed(&mut self) -> Result<(), CodecError> {
        let indexed = core::mem::take(&mut self.indexed);
        for (_, (expanded_rows, per_row)) in indexed {
            let populated_sum: usize = per_row.values().map(|&c| c.max(1)).sum();
            let empty_gaps = expanded_rows.saturating_sub(per_row.len());
            self.charge_cells(populated_sum.saturating_add(empty_gaps))?;
        }
        Ok(())
    }

    fn validate_array_header(&self, arr_name: &str, row_count: usize) -> Result<(), CodecError> {
        if !is_valid_field_path(arr_name) {
            return Err(CodecError::BadEnum {
                ty: "DraftArrayName",
                raw: 0,
            });
        }
        if row_count > MAX_FORM_ARRAY_PROJECTION_INDEX + 1 {
            return Err(CodecError::LenOverflow {
                len: row_count,
                max: MAX_FORM_ARRAY_PROJECTION_INDEX + 1,
            });
        }
        Ok(())
    }

    fn add_array_row(&mut self, row_kept_cells: usize) -> Result<(), CodecError> {
        self.charge_cells(row_kept_cells.max(1))
    }
}

/// Streams string entries directly into `NV_FORM_DRAFT_V02` via [`DraftBudgetValidator`].
pub(crate) fn encode_string_entries_v2(
    fields: &BTreeMap<String, String>,
    metadata: DraftMetadata,
    policy: &DraftPolicy,
) -> Result<Vec<u8>, CodecError> {
    let mut scratch = String::with_capacity(64);
    let mut v = DraftBudgetValidator::new();
    let (mut kept, mut body_bytes) = (0usize, 0usize);
    for (k, val) in fields {
        if should_redact_field(policy, None, k, &mut scratch) {
            continue;
        }
        v.add_scalar_key(k, |_| false, |_| false)?;
        kept += 1;
        body_bytes = body_bytes.saturating_add(4 + k.len() + 5 + val.len());
    }
    v.finish_indexed()?;
    let cap = header_encoded_len(metadata) + 4 + body_bytes + 4 + 8;
    let mut w = ByteWriter::with_capacity(cap);
    write_v2_header(&mut w, metadata, false);
    w.write_len_max(kept, MAX_DRAFT_MATERIALIZED_CELLS)?;
    for (k, val) in fields {
        if !should_redact_field(policy, None, k, &mut scratch) {
            w.write_str_max(k, DEFAULT_MAX_BYTES)?;
            w.write_u8(4);
            w.write_str_max(val, DEFAULT_MAX_BYTES)?;
        }
    }
    w.write_len_max(0, DEFAULT_MAX_ITEMS)?;
    finish_v2_envelope(w)
}

/// Encodes typed scalar fields AND explicit dynamic array snapshots via [`DraftBudgetValidator`]
/// (sequential `&mut scratch` usage, strict unique nonzero `row_ids`, exact pre-sized buffer).
pub(crate) fn encode_typed_form_draft_with_arrays_v2(
    fields: &BTreeMap<String, DraftValue>,
    arrays: &BTreeMap<String, DraftArraySnapshot>,
    metadata: DraftMetadata,
    policy: &DraftPolicy,
) -> Result<Vec<u8>, CodecError> {
    let mut scratch = String::with_capacity(64);
    let mut v = DraftBudgetValidator::new();
    let (mut kept, mut body_bytes) = (0usize, 0usize);
    for (k, val) in fields {
        if should_redact_field(policy, None, k, &mut scratch) {
            continue;
        }
        v.add_scalar_key(k, |n| arrays.contains_key(n), |_| false)?;
        kept += 1;
        body_bytes = body_bytes.saturating_add(4 + k.len() + val.encoded_len());
    }
    v.finish_indexed()?;
    for (arr_name, snap) in arrays {
        v.validate_array_header(arr_name, snap.rows.len())?;
        validate_strict_row_ids(&snap.row_ids, snap.rows.len())?;
        body_bytes = body_bytes.saturating_add(4 + arr_name.len() + 4);
        for (idx, row) in snap.rows.iter().enumerate() {
            let mut row_kept = 0usize;
            body_bytes = body_bytes.saturating_add(8 + 4);
            for (sub, val) in row {
                if !sub.is_empty() && !is_valid_field_path(sub) {
                    return Err(CodecError::BadEnum {
                        ty: "DraftSubfield",
                        raw: 0,
                    });
                }
                if !should_redact_array_cell(policy, None, arr_name, idx, sub, &mut scratch) {
                    row_kept += 1;
                    body_bytes = body_bytes.saturating_add(4 + sub.len() + val.encoded_len());
                }
            }
            v.add_array_row(row_kept)?;
        }
    }
    let cap = header_encoded_len(metadata) + 4 + 4 + body_bytes + 8;
    let mut w = ByteWriter::with_capacity(cap);
    write_v2_header(&mut w, metadata, false);
    w.write_len_max(kept, MAX_DRAFT_MATERIALIZED_CELLS)?;
    for (k, val) in fields {
        if !should_redact_field(policy, None, k, &mut scratch) {
            w.write_str_max(k, DEFAULT_MAX_BYTES)?;
            val.encode(&mut w)?;
        }
    }
    w.write_len_max(arrays.len(), DEFAULT_MAX_ITEMS)?;
    for (arr_name, snap) in arrays {
        w.write_str_max(arr_name, DEFAULT_MAX_BYTES)?;
        w.write_len_max(snap.rows.len(), MAX_FORM_ARRAY_PROJECTION_INDEX + 1)?;
        for (idx, row) in snap.rows.iter().enumerate() {
            let row_kept = row
                .keys()
                .filter(|sub| {
                    !should_redact_array_cell(policy, None, arr_name, idx, sub, &mut scratch)
                })
                .count();
            w.write_u64(snap.row_ids[idx].0);
            w.write_len_max(row_kept, MAX_DRAFT_MATERIALIZED_CELLS)?;
            for (sub, val) in row {
                if !should_redact_array_cell(policy, None, arr_name, idx, sub, &mut scratch) {
                    w.write_str_max(sub, DEFAULT_MAX_BYTES)?;
                    val.encode(&mut w)?;
                }
            }
        }
    }
    finish_v2_envelope(w)
}

/// Streams borrowed [`FormController`] state directly into `NV_FORM_DRAFT_V02` using one reusable
/// scratch buffer, shared [`DraftBudgetValidator`], and exact precomputed [`ByteWriter`] capacity
/// (O(1) buffer allocations regardless of row count). Scalars with unpersistable paths and every
/// field the mounted control marked sensitive (`secure` / `type="password"`) are never written.
pub(crate) fn encode_controller_draft_v2(
    ctrl: &FormController,
    metadata: DraftMetadata,
) -> Result<Vec<u8>, CodecError> {
    let (policy, schema) = (&ctrl.draft_policy, ctrl.schema.as_ref());
    let mut scratch = String::with_capacity(64);
    let mut keep_scalar = |id: &str| {
        is_valid_field_path(id)
            && !ctrl.is_sensitive_scalar(id)
            && !should_redact_field(policy, schema, id, &mut scratch)
    };
    let mut v = DraftBudgetValidator::new();
    let (mut scalar_kept, mut body_bytes) = (0usize, 0usize);
    for id in ctrl.state.field_ids() {
        let val_len = if let Some(dv) = ctrl.state.value::<DraftValue>(id) {
            dv.encoded_len()
        } else if let Some(s) = ctrl.state.value::<String>(id) {
            5 + s.len()
        } else {
            continue;
        };
        if !keep_scalar(id) {
            continue;
        }
        v.add_scalar_key(
            id,
            |n| ctrl.arrays.contains_key(n),
            |n| ctrl.arrays.contains_key(n),
        )?;
        scalar_kept += 1;
        body_bytes = body_bytes.saturating_add(4 + id.len() + val_len);
    }
    v.finish_indexed()?;
    let mut scratch = String::with_capacity(64);
    let mut keep_cell =
        |arr_name: &str, idx: usize, row: &crate::form::arrays::ArrayRowState, sub: &str| {
            !row.is_untouched_schema_default(sub)
                && row.field(sub).is_some()
                && !ctrl.is_sensitive_cell(arr_name, row.id(), sub)
                && !should_redact_array_cell(policy, schema, arr_name, idx, sub, &mut scratch)
        };
    let mut array_count = 0usize;
    for arr_name in &ctrl.array_order {
        let Some(arr) = ctrl.arrays.get(arr_name) else {
            continue;
        };
        v.validate_array_header(arr_name, arr.len())?;
        array_count += 1;
        body_bytes = body_bytes.saturating_add(4 + arr_name.len() + 4);
        for (idx, row) in arr.rows().iter().enumerate() {
            if row.id().0 == 0 {
                return Err(CodecError::BadEnum {
                    ty: "DraftArrayRowId",
                    raw: 0,
                });
            }
            let mut row_kept = 0usize;
            body_bytes = body_bytes.saturating_add(8 + 4);
            for sub in row.subfield_names() {
                if row.is_untouched_schema_default(sub) {
                    continue;
                }
                if !sub.is_empty() && !is_valid_field_path(sub) {
                    return Err(CodecError::BadEnum {
                        ty: "DraftSubfield",
                        raw: 0,
                    });
                }
                if let Some(field) = row.field(sub)
                    && keep_cell(arr_name, idx, row, sub)
                {
                    row_kept += 1;
                    body_bytes =
                        body_bytes.saturating_add(4 + sub.len() + field.value().encoded_len());
                }
            }
            v.add_array_row(row_kept)?;
        }
    }
    let cap = header_encoded_len(metadata) + 4 + 4 + body_bytes + 8;
    let mut w = ByteWriter::with_capacity(cap);
    write_v2_header(&mut w, metadata, false);
    w.write_len_max(scalar_kept, MAX_DRAFT_MATERIALIZED_CELLS)?;
    for id in ctrl.state.field_ids() {
        let has_val = ctrl.state.value::<DraftValue>(id).is_some()
            || ctrl.state.value::<String>(id).is_some();
        if has_val && keep_scalar(id) {
            w.write_str_max(id, DEFAULT_MAX_BYTES)?;
            if let Some(dv) = ctrl.state.value::<DraftValue>(id) {
                dv.encode(&mut w)?;
            } else if let Some(s) = ctrl.state.value::<String>(id) {
                w.write_u8(4);
                w.write_str_max(s, DEFAULT_MAX_BYTES)?;
            }
        }
    }
    w.write_len_max(array_count, DEFAULT_MAX_ITEMS)?;
    for arr_name in &ctrl.array_order {
        let Some(arr) = ctrl.arrays.get(arr_name) else {
            continue;
        };
        w.write_str_max(arr_name, DEFAULT_MAX_BYTES)?;
        w.write_len_max(arr.len(), MAX_FORM_ARRAY_PROJECTION_INDEX + 1)?;
        for (idx, row) in arr.rows().iter().enumerate() {
            let row_kept = row
                .subfield_names()
                .iter()
                .filter(|sub| keep_cell(arr_name, idx, row, sub))
                .count();
            w.write_u64(row.id().0);
            w.write_len_max(row_kept, MAX_DRAFT_MATERIALIZED_CELLS)?;
            for sub in row.subfield_names() {
                if keep_cell(arr_name, idx, row, sub)
                    && let Some(field) = row.field(sub)
                {
                    w.write_str_max(sub, DEFAULT_MAX_BYTES)?;
                    field.value().encode(&mut w)?;
                }
            }
        }
    }
    finish_v2_envelope(w)
}

pub(crate) fn decode_typed_form_draft_raw(bytes: &[u8]) -> Option<TypedFormDraft> {
    let min_len = FORM_DRAFT_V2_MAGIC.len() + 4 + 1 + 1 + 1 + 8 + 8 + 4 + 4 + 8;
    if bytes.len() > DEFAULT_MAX_FORM_DRAFT_BYTES
        || bytes.len() < min_len
        || !bytes.starts_with(FORM_DRAFT_V2_MAGIC)
    {
        return None;
    }
    let (body, crc_bytes) = bytes.split_at(bytes.len() - 8);
    if xxh64(body, 0) != ByteReader::new(crc_bytes).read_u64().ok()? {
        return None;
    }
    let mut r = ByteReader::new(body);
    r.expect_magic(FORM_DRAFT_V2_MAGIC).ok()?;
    if r.read_u32().ok()? != FORM_DRAFT_V2_SCHEMA_VERSION {
        return None;
    }
    let cleared = r.read_bool().ok()?;
    let saved_at_ms = if r.read_bool().ok()? {
        Some(r.read_u64().ok()?)
    } else {
        None
    };
    let ttl_ms = if r.read_bool().ok()? {
        Some(r.read_u64().ok()?)
    } else {
        None
    };
    let (revision, writer_id) = (r.read_u64().ok()?, r.read_u64().ok()?);
    let count = r.read_len(MAX_DRAFT_MATERIALIZED_CELLS, 5).ok()?;
    let (mut total_cells, mut fields) = (0usize, BTreeMap::new());
    for _ in 0..count {
        let key = r.read_string(DEFAULT_MAX_BYTES).ok()?;
        let val = DraftValue::decode(&mut r).ok()?;
        total_cells = total_cells.checked_add(1)?;
        if total_cells > MAX_DRAFT_MATERIALIZED_CELLS {
            return None;
        }
        if fields.insert(key, val).is_some() {
            return None;
        }
    }
    let arr_count = r.read_len(DEFAULT_MAX_ITEMS, 8).ok()?;
    let mut arrays = BTreeMap::new();
    for _ in 0..arr_count {
        let arr_name = r.read_string(DEFAULT_MAX_BYTES).ok()?;
        let row_count = r.read_len(MAX_FORM_ARRAY_PROJECTION_INDEX + 1, 12).ok()?;
        let (mut row_ids, mut rows) =
            (Vec::with_capacity(row_count), Vec::with_capacity(row_count));
        for _ in 0..row_count {
            let rid = r.read_u64().ok()?;
            let cell_count = r.read_len(MAX_DRAFT_MATERIALIZED_CELLS, 5).ok()?;
            total_cells = total_cells.checked_add(cell_count.max(1))?;
            if total_cells > MAX_DRAFT_MATERIALIZED_CELLS {
                return None;
            }
            let mut row = BTreeMap::new();
            for _ in 0..cell_count {
                let sub = r.read_string(DEFAULT_MAX_BYTES).ok()?;
                if row.insert(sub, DraftValue::decode(&mut r).ok()?).is_some() {
                    return None;
                }
            }
            row_ids.push(ArrayRowId(rid));
            rows.push(row);
        }
        if arrays
            .insert(arr_name, DraftArraySnapshot { row_ids, rows })
            .is_some()
        {
            return None;
        }
    }
    r.finish().ok()?;
    Some(TypedFormDraft {
        metadata: DraftMetadata {
            saved_at_ms,
            ttl_ms,
            revision,
            writer_id,
        },
        fields,
        arrays,
        cleared,
    })
}

pub(crate) fn validate_draft_atomic_budget(
    draft: &TypedFormDraft,
    registered_arrays: &BTreeSet<&str>,
) -> bool {
    let mut v = DraftBudgetValidator::new();
    for k in draft.fields.keys() {
        if v.add_scalar_key(
            k,
            |n| draft.arrays.contains_key(n),
            |n| registered_arrays.contains(n),
        )
        .is_err()
        {
            return false;
        }
    }
    if v.finish_indexed().is_err() {
        return false;
    }
    for (arr_name, snap) in &draft.arrays {
        if v.validate_array_header(arr_name, snap.rows.len()).is_err() {
            return false;
        }
        if validate_strict_row_ids(&snap.row_ids, snap.rows.len()).is_err() {
            return false;
        }
        for row in &snap.rows {
            if row
                .keys()
                .any(|sub| !sub.is_empty() && !is_valid_field_path(sub))
            {
                return false;
            }
            if v.add_array_row(row.len()).is_err() {
                return false;
            }
        }
    }
    true
}
