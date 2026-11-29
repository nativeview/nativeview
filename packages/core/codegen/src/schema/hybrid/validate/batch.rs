//! Semantic validation rules R5–R11 for `#[batchable]` direct-FFI modules.

use std::collections::{BTreeMap, BTreeSet};

use super::idents::ident_key;
use super::*;

/// Reserved method names on modules with `#[batchable]` (collision-free builder & executor verbs).
const RESERVED_BATCH_MEMBERS: &[&str] = &[
    "submit_batch",
    "submit_batch_with",
    "batch",
    "batch_with",
    "execute_batch",
    "begin_batch",
    "end_batch",
    "reset_batch",
    "op_count",
    "expected_replies",
    "is_batch_empty",
    "batch_bytes",
    "batch_gen",
];

pub(super) fn validate_batchable_module(
    m: &HybridModuleSpec,
    enum_map: &BTreeMap<&str, &HybridEnumSpec>,
    struct_map: &BTreeMap<&str, &HybridStructSpec>,
) -> Result<(), CodegenError> {
    if !m.has_batchable() {
        return Ok(());
    }
    // R5 — Direct-only
    if m.binding != HybridBinding::Direct {
        return Err(CodegenError::validation(format!(
            "module '{}': #[batchable] requires binding = \"direct\"",
            m.name
        )));
    }
    // R10 — u16 opcode cap (1-based: 1..=65_535)
    if m.methods.len() > usize::from(u16::MAX) {
        return Err(CodegenError::validation(format!(
            "module '{}': batchable module exceeds 65,535 method opcodes",
            m.name
        )));
    }

    let mut unified_err: Option<String> = None;
    for method in &m.methods {
        // R11 — Reserved names on any method of a batchable module
        let key = ident_key(&method.name);
        if RESERVED_BATCH_MEMBERS.contains(&key.as_str()) {
            return Err(CodegenError::validation(format!(
                "module '{}' method '{}' collides with a reserved batch member",
                m.name, method.name
            )));
        }
        if !method.batchable {
            continue;
        }
        // R7 — Sync-only
        if method.is_async {
            return Err(CodegenError::validation(format!(
                "module '{}' method '{}': #[batchable] is not supported on async fn (annotate individual sync methods instead)",
                m.name, method.name
            )));
        }
        // R8 — Transitive wire-encodable types on all params and ok return
        for p in &method.params {
            check_batch_wire_type(&p.ty, struct_map, &mut BTreeSet::new()).map_err(|bad| {
                CodegenError::validation(format!(
                    "module '{}' method '{}': #[batchable] does not support non-wire type '{bad}'",
                    m.name, method.name
                ))
            })?;
        }
        let ok_ty = method.ok_type();
        if !matches!(ok_ty, HybridType::Void) {
            check_batch_wire_type(ok_ty, struct_map, &mut BTreeSet::new()).map_err(|bad| {
                CodegenError::validation(format!(
                    "module '{}' method '{}': #[batchable] does not support non-wire type '{bad}'",
                    m.name, method.name
                ))
            })?;
        }
        // R9 — Unified error type across all batchable methods (infallible normalizes cleanly)
        //      and custom #[repr(i32)] error discriminants must not collide with NveModStatus
        //      protocol codes (-8 InternalError, -9 SchemaMismatch, -10 NullHandle, -11 Codec).
        if let HybridType::Result { err, .. } = &method.return_type {
            if let HybridType::Enum(ename) = err.as_ref()
                && let Some(enum_spec) = enum_map.get(ename.as_str())
            {
                for v in &enum_spec.variants {
                    if let Ok(code) = i32::try_from(v.value)
                        && let Some(status) = nve_abi::NveModStatus::try_from_i32(code)
                        && nve_abi::is_batch_protocol_status(status)
                    {
                        return Err(CodegenError::validation(format!(
                            "module '{}': #[batchable] custom error enum '{}::{}' discriminant {} collides with reserved NveModStatus::{:?} protocol code",
                            m.name, enum_spec.name, v.name, code, status
                        )));
                    }
                }
            }
            let err_sig = err.canonical_signature();
            match &unified_err {
                None => unified_err = Some(err_sig),
                Some(prev) if *prev != err_sig => {
                    return Err(CodegenError::validation(format!(
                        "module '{}': #[batchable] methods must share one error type (found '{prev}' and '{err_sig}')",
                        m.name
                    )));
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}

fn check_batch_wire_type<'a>(
    ty: &'a HybridType,
    struct_map: &BTreeMap<&str, &'a HybridStructSpec>,
    visited: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    match ty {
        HybridType::Value
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_)
        | HybridType::Handle(_) => Err(ty.canonical_signature()),
        HybridType::Optional(inner)
        | HybridType::Vec(inner)
        | HybridType::FixedArray { elem: inner, .. } => {
            check_batch_wire_type(inner, struct_map, visited)
        }
        HybridType::Result { .. } => Err(ty.canonical_signature()),
        HybridType::Struct(name) => {
            let Some(s) = struct_map.get(name.as_str()) else {
                return Ok(());
            };
            if s.is_union {
                return Err(ty.canonical_signature());
            }
            if !visited.insert(s.name.as_str()) {
                return Ok(());
            }
            for f in &s.fields {
                check_batch_wire_type(&f.ty, struct_map, visited)?;
            }
            visited.remove(s.name.as_str());
            Ok(())
        }
        _ => Ok(()),
    }
}
