//! Shared positional `nve_abi::codec` wire-encoding/decoding Rust codegen helpers used by
//! `types_emitter`, `direct_emitter`, `direct_host_emitter`, and `wire_emitter`.

use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::fixed_wire_size;
use crate::writer::CodeWriter;

use super::type_map::RESULT;

/// How an expression being encoded is held in Rust scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValAccess {
    /// Owned value (`T`: scalar by value, `String`, `Vec<u8>`, `Struct`, `Option<T>`, etc.).
    Owned,
    /// Shared reference (`&T`, e.g., `&self.field` or loop item `_nve_item`).
    Ref,
    /// Trait parameter (`&str` for `String`, `&[u8]` for `Bytes`, owned for everything else).
    Param,
}

/// Conservative minimum byte size of `ty` on the positional wire (bounds `ByteReader::read_vec`).
pub(super) fn wire_min_bytes(ty: &HybridType, spec: &HybridFileSpec) -> usize {
    if let Some(fixed) = fixed_wire_size(ty, spec) {
        return fixed;
    }
    match ty {
        HybridType::Void => 0,
        HybridType::Optional(_) => 1,
        HybridType::String | HybridType::Bytes | HybridType::Vec(_) => 4,
        HybridType::Struct(name) => spec
            .find_struct(name)
            .map_or(0, |s| s.fields.iter().map(|f| wire_min_bytes(&f.ty, spec)).sum()),
        HybridType::FixedArray { elem, len } => wire_min_bytes(elem, spec).saturating_mul(*len),
        _ => 1,
    }
}

/// Emits statements writing `expr` of type `ty` into writer `_nve_w: &mut impl ByteSink`.
/// Assumes enclosing scope returns `Result<_, nve_abi::codec::CodecError>`.
pub(super) fn emit_wire_encode_stmt(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
    access: ValAccess,
) {
    let scalar = || match access {
        ValAccess::Ref => format!("*({expr})"),
        ValAccess::Owned | ValAccess::Param => expr.to_owned(),
    };
    let as_ref = || match access {
        ValAccess::Ref => expr.to_owned(),
        ValAccess::Owned | ValAccess::Param => format!("&({expr})"),
    };
    match ty {
        HybridType::Void => {}
        HybridType::Bool => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_bool({w}, {})?;", scalar()),
        HybridType::U8 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_u8({w}, {})?;", scalar()),
        HybridType::U16 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_u16({w}, {})?;", scalar()),
        HybridType::U32 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_u32({w}, {})?;", scalar()),
        HybridType::I32 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_i32({w}, {})?;", scalar()),
        HybridType::U64 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_u64({w}, {})?;", scalar()),
        HybridType::I64 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_i64({w}, {})?;", scalar()),
        HybridType::Usize => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_u64({w}, ({}) as u64)?;", scalar()),
        HybridType::F32 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_f32({w}, {})?;", scalar()),
        HybridType::F64 => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_f64({w}, {})?;", scalar()),
        HybridType::ModStatus => writeln!(out, "{indent}nve_abi::codec::ByteSink::put_i32({w}, ({}).as_i32())?;", scalar()),
        HybridType::String => {
            let s = match access {
                ValAccess::Param => expr.to_owned(),
                ValAccess::Owned | ValAccess::Ref => format!("({expr}).as_str()"),
            };
            writeln!(
                out,
                "{indent}nve_abi::codec::ByteSink::put_str_max({w}, {s}, nve_abi::codec::DEFAULT_MAX_BYTES)?;"
            );
        }
        HybridType::Bytes => {
            let b = match access {
                ValAccess::Param => expr.to_owned(),
                ValAccess::Owned | ValAccess::Ref => format!("({expr}).as_slice()"),
            };
            writeln!(
                out,
                "{indent}nve_abi::codec::ByteSink::put_bytes_max({w}, {b}, nve_abi::codec::DEFAULT_MAX_BYTES)?;"
            );
        }
        HybridType::Enum(_) | HybridType::Struct(_) => {
            writeln!(out, "{indent}({}).encode_wire({w})?;", as_ref());
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{indent}match {} {{", as_ref());
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_opt_v) => {{");
            writeln!(out, "{indent}        nve_abi::codec::ByteSink::put_bool({w}, true)?;");
            let child = format!("{indent}        ");
            emit_wire_encode_stmt(out, &child, w, "_nve_opt_v", inner, ValAccess::Ref);
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    ::core::option::Option::None => {{");
            writeln!(out, "{indent}        nve_abi::codec::ByteSink::put_bool({w}, false)?;");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(
                out,
                "{indent}nve_abi::codec::ByteSink::put_len_max({w}, ({}).len(), nve_abi::codec::DEFAULT_MAX_ITEMS)?;",
                as_ref()
            );
            writeln!(out, "{indent}for _nve_item in ({}).iter() {{", as_ref());
            let child = format!("{indent}    ");
            emit_wire_encode_stmt(out, &child, w, "_nve_item", inner, ValAccess::Ref);
            writeln!(out, "{indent}}}");
        }
        HybridType::FixedArray { elem, .. } => {
            writeln!(out, "{indent}for _nve_item in ({}).iter() {{", as_ref());
            let child = format!("{indent}    ");
            emit_wire_encode_stmt(out, &child, w, "_nve_item", elem, ValAccess::Ref);
            writeln!(out, "{indent}}}");
        }
        _ => {}
    }
}

/// Returns a Rust expression decoding `ty` from reader `r: &mut ByteReader<'_>` (using `?` into
/// `nve_abi::codec::CodecError`). When `borrow_leaf` is `true`, top-level `String` decodes as
/// `&str` and `Bytes` as `&[u8]` with zero allocation.
pub(super) fn wire_decode_expr(
    r: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    borrow_leaf: bool,
) -> String {
    wire_decode_expr_with_prefix(r, ty, spec, borrow_leaf, "")
}

/// Like [`wire_decode_expr`], prefixing user-defined struct/enum names with `ty_prefix` (e.g.
/// `"$crate::"` or `"super::"`) without substring replacement.
pub(super) fn wire_decode_expr_with_prefix(
    r: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    borrow_leaf: bool,
    ty_prefix: &str,
) -> String {
    match ty {
        HybridType::Void => "()".to_owned(),
        HybridType::Bool => format!("{r}.read_bool()?"),
        HybridType::U8 => format!("{r}.read_u8()?"),
        HybridType::U16 => format!("{r}.read_u16()?"),
        HybridType::U32 => format!("{r}.read_u32()?"),
        HybridType::I32 => format!("{r}.read_i32()?"),
        HybridType::U64 => format!("{r}.read_u64()?"),
        HybridType::I64 => format!("{r}.read_i64()?"),
        HybridType::Usize => format!(
            "<usize as ::core::convert::TryFrom<u64>>::try_from({r}.read_u64()?).map_err(|_| nve_abi::codec::CodecError::LenOverflow {{ len: usize::MAX, max: usize::MAX }})?"
        ),
        HybridType::F32 => format!("{r}.read_f32()?"),
        HybridType::F64 => format!("{r}.read_f64()?"),
        HybridType::ModStatus => format!(
            "{{ let _nve_raw = {r}.read_i32()?; nve_abi::NveModStatus::try_from_i32(_nve_raw).ok_or(nve_abi::codec::CodecError::BadEnum {{ ty: \"NveModStatus\", raw: _nve_raw as i64 }})? }}"
        ),
        HybridType::String if borrow_leaf => {
            format!("{r}.read_str(nve_abi::codec::DEFAULT_MAX_BYTES)?")
        }
        HybridType::String => {
            format!("{r}.read_string(nve_abi::codec::DEFAULT_MAX_BYTES)?")
        }
        HybridType::Bytes if borrow_leaf => {
            format!("{r}.read_bytes(nve_abi::codec::DEFAULT_MAX_BYTES)?")
        }
        HybridType::Bytes => {
            format!("{r}.read_bytes(nve_abi::codec::DEFAULT_MAX_BYTES)?.to_vec()")
        }
        HybridType::Enum(name) | HybridType::Struct(name) => {
            format!("{ty_prefix}{name}::decode_wire({r})?")
        }
        HybridType::Optional(inner) => {
            let inner_expr = wire_decode_expr_with_prefix("_nve_ir", inner, spec, false, ty_prefix);
            format!(
                "{r}.read_opt(|_nve_ir| {RESULT}::<_, nve_abi::codec::CodecError>::Ok({inner_expr}))?"
            )
        }
        HybridType::Vec(inner) => {
            let min_bytes = wire_min_bytes(inner, spec);
            let inner_expr = wire_decode_expr_with_prefix("_nve_ir", inner, spec, false, ty_prefix);
            format!(
                "{r}.read_vec(nve_abi::codec::DEFAULT_MAX_ITEMS, {min_bytes}, |_nve_ir| {RESULT}::<_, nve_abi::codec::CodecError>::Ok({inner_expr}))?"
            )
        }
        HybridType::FixedArray { elem, len } => {
            let inner_expr = wire_decode_expr_with_prefix("_nve_ir", elem, spec, false, ty_prefix);
            format!(
                "nve_abi::read_fixed_array::<_, {len}>({r}, |_nve_ir| {RESULT}::<_, nve_abi::codec::CodecError>::Ok({inner_expr}))?"
            )
        }
        _ => "()".to_owned(),
    }
}

/// Emits an inline expression evaluating to `Result<T, nve_abi::codec::CodecError>` that decodes
/// an entire slice `bytes_expr` of type `ty` and asserts `r.finish()?` (no trailing bytes).
pub(super) fn wire_decode_exact_expr(
    bytes_expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) -> String {
    wire_decode_exact_expr_with_prefix(bytes_expr, ty, spec, "")
}

/// Like [`wire_decode_exact_expr`], prefixing user-defined struct/enum names with `ty_prefix`.
pub(super) fn wire_decode_exact_expr_with_prefix(
    bytes_expr: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    ty_prefix: &str,
) -> String {
    let inner = wire_decode_expr_with_prefix("_nve_r", ty, spec, false, ty_prefix);
    format!(
        "(|| -> {RESULT}<{}, nve_abi::codec::CodecError> {{ let mut _nve_rb = nve_abi::codec::ByteReader::new({bytes_expr}); let _nve_r = &mut _nve_rb; let _nve_v = {inner}; _nve_rb.finish()?; {RESULT}::Ok(_nve_v) }})()",
        super::type_map::rust_owned_type_with_prefix(ty, ty_prefix)
    )
}
