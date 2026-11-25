//! Packed wire records (`#[nve_hybrid_record(size = N)]`) and enum string-attribute tables.
//!
//! A record is a little-endian byte layout without padding: every field carries an explicit
//! `#[offset(N)]`, fields are contiguous in declaration order and cover exactly `size` bytes.
//! Field types are fixed-width scalars, `&[u8]` with `#[len(N)]`, or an earlier-declared record
//! (which also rules out recursion).

use std::collections::BTreeSet;

use super::validate::validate_ident;
use super::*;

/// Byte size of a record field, or `None` when the type is not allowed in a record (or refers to a
/// record missing from `records`).
pub fn record_field_size(field: &HybridFieldSpec, records: &[HybridStructSpec]) -> Option<usize> {
    match &field.ty {
        HybridType::U8 => Some(1),
        HybridType::U16 => Some(2),
        HybridType::U32 | HybridType::I32 | HybridType::F32 => Some(4),
        HybridType::U64 | HybridType::I64 | HybridType::F64 => Some(8),
        HybridType::Bytes => field.len.filter(|&n| n > 0),
        HybridType::Struct(name) => records
            .iter()
            .find(|r| &r.name == name)
            .and_then(|r| r.expected_size),
        _ => None,
    }
}

/// Wire type name of a record field: `u8`..`f64`, `bytes:N`, or the nested record's name.
pub fn record_field_type_name(field: &HybridFieldSpec) -> String {
    match (&field.ty, field.len) {
        (HybridType::Bytes, Some(n)) => format!("bytes:{n}"),
        (HybridType::Struct(name), _) => name.clone(),
        (ty, _) => ty.canonical_signature(),
    }
}

impl HybridFileSpec {
    pub(super) fn validate_records(&self) -> Result<(), CodegenError> {
        let mut names: BTreeSet<&str> = BTreeSet::new();
        names.extend(self.structs.iter().map(|s| s.name.as_str()));
        names.extend(self.enums.iter().map(|e| e.name.as_str()));
        names.extend(self.aliases.iter().map(|a| a.name.as_str()));
        for (idx, rec) in self.records.iter().enumerate() {
            validate_ident("record", &rec.name)?;
            if !names.insert(rec.name.as_str()) {
                return Err(CodegenError::validation(format!(
                    "duplicate type name '{}'",
                    rec.name
                )));
            }
            validate_record(rec, &self.records[..idx])?;
        }
        Ok(())
    }

    pub(super) fn validate_str_consts(&self) -> Result<(), CodegenError> {
        let mut names: BTreeSet<&str> = self.consts.iter().map(|c| c.name.as_str()).collect();
        for c in &self.str_consts {
            validate_ident("string const", &c.name)?;
            if !names.insert(c.name.as_str()) {
                return Err(CodegenError::validation(format!(
                    "duplicate const name '{}'",
                    c.name
                )));
            }
        }
        Ok(())
    }
}

fn validate_record(rec: &HybridStructSpec, earlier: &[HybridStructSpec]) -> Result<(), CodegenError> {
    let name = &rec.name;
    let size = rec.expected_size.unwrap_or(0);
    if size == 0 {
        return Err(CodegenError::validation(format!(
            "record '{name}' must declare #[nve_hybrid_record(size = N)] with N > 0"
        )));
    }
    if rec.is_union || rec.align.is_some() || rec.expected_size_64.is_some() {
        return Err(CodegenError::validation(format!(
            "record '{name}' is a packed wire layout: unions, align and size_64 are not allowed"
        )));
    }
    if rec.fields.is_empty() {
        return Err(CodegenError::validation(format!(
            "record '{name}' must declare at least one field"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut cursor = 0usize;
    for f in &rec.fields {
        let fname = &f.name;
        validate_ident("record field", fname)?;
        if fname == "size" {
            return Err(CodegenError::validation(format!(
                "record '{name}' field 'size' collides with the generated '_SIZE' constant"
            )));
        }
        if !seen.insert(fname.as_str()) {
            return Err(CodegenError::validation(format!(
                "duplicate field '{fname}' in record '{name}'"
            )));
        }
        let Some(offset) = f.offset else {
            return Err(CodegenError::validation(format!(
                "record '{name}' field '{fname}' must declare #[offset(N)]"
            )));
        };
        if f.offset_64.is_some() {
            return Err(CodegenError::validation(format!(
                "record '{name}' field '{fname}': #[offset64] is not allowed on records"
            )));
        }
        if f.len.is_some() && f.ty != HybridType::Bytes {
            return Err(CodegenError::validation(format!(
                "record '{name}' field '{fname}': #[len(N)] is only valid on &[u8] fields"
            )));
        }
        let Some(field_size) = record_field_size(f, earlier) else {
            return Err(CodegenError::validation(match &f.ty {
                HybridType::Bytes => format!(
                    "record '{name}' field '{fname}': &[u8] requires #[len(N)] with N > 0"
                ),
                HybridType::Struct(other) => format!(
                    "record '{name}' field '{fname}': '{other}' is not a record declared before '{name}'"
                ),
                other => format!(
                    "record '{name}' field '{fname}': type {} is not allowed in a record \
                     (use u8, u16, u32, u64, i32, i64, f32, f64, &[u8] with #[len(N)], or a record)",
                    other.canonical_signature()
                ),
            }));
        };
        if offset != cursor {
            return Err(CodegenError::validation(format!(
                "record '{name}' field '{fname}' offset {offset} must be {cursor} \
                 (fields are contiguous in declaration order)"
            )));
        }
        cursor += field_size;
    }
    if cursor != size {
        return Err(CodegenError::validation(format!(
            "record '{name}' fields cover {cursor} bytes but declare size = {size}"
        )));
    }
    Ok(())
}

/// Enum string tables: when any variant carries attribute `K`, every variant must carry it
/// exactly once.
pub(super) fn validate_enum_string_tables(e: &HybridEnumSpec) -> Result<(), CodegenError> {
    let keys: BTreeSet<&str> = e
        .variants
        .iter()
        .flat_map(|v| v.strings.iter().map(|(k, _)| k.as_str()))
        .collect();
    for key in keys {
        for v in &e.variants {
            let count = v.strings.iter().filter(|(k, _)| k == key).count();
            if count != 1 {
                return Err(CodegenError::validation(format!(
                    "enum '{}' variant '{}' must carry string attribute '{key}' exactly once \
                     (found {count}); a string table needs one value per variant",
                    e.name, v.name
                )));
            }
        }
    }
    Ok(())
}
