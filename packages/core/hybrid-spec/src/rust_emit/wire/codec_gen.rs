//! Shared positional `nativeview_abi::codec::{NvEncode, NvDecode}` Rust codegen helpers for method
//! arguments, returns, batch ops, WASM exports, and wire-to-direct bridges.

use crate::schema::HybridType;
use crate::writer::CodeWriter;

use super::super::type_map::rust_owned_type_with_prefix;

/// Emits a statement writing `expr` of type `ty` into writer `w: &mut impl ByteSink`.
/// Assumes enclosing scope returns `Result<_, nativeview_abi::codec::CodecError>`.
pub(crate) fn emit_wire_encode_stmt(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    expr: &str,
    ty: &HybridType,
) {
    if !matches!(ty, HybridType::Void) {
        writeln!(out, "{indent}nativeview_abi::codec::NvEncode::encode(&({expr}), {w})?;");
    }
}

/// Returns a Rust expression decoding `ty` from reader `r: &mut ByteReader<'_>` (using `?` into
/// `nativeview_abi::codec::CodecError`). When `borrow_leaf` is `true`, top-level `String` decodes as
/// `&str` and `Bytes` as `&[u8]` with zero allocation.
pub(crate) fn wire_decode_expr(r: &str, ty: &HybridType, borrow_leaf: bool) -> String {
    wire_decode_expr_with_prefix(r, ty, borrow_leaf, "")
}

/// Like [`wire_decode_expr`], prefixing user-defined struct/enum names with `ty_prefix` (e.g.
/// `"$crate::"` or `"super::"`) without substring replacement.
pub(crate) fn wire_decode_expr_with_prefix(
    r: &str,
    ty: &HybridType,
    borrow_leaf: bool,
    ty_prefix: &str,
) -> String {
    match ty {
        HybridType::Void => "()".to_owned(),
        HybridType::String if borrow_leaf => {
            format!("({r}).read_str(nativeview_abi::codec::DEFAULT_MAX_BYTES)?")
        }
        HybridType::Bytes if borrow_leaf => {
            format!("({r}).read_bytes(nativeview_abi::codec::DEFAULT_MAX_BYTES)?")
        }
        _ => format!(
            "<{} as nativeview_abi::codec::NvDecode>::decode({r})?",
            rust_owned_type_with_prefix(ty, ty_prefix)
        ),
    }
}

/// Emits an inline expression evaluating to `Result<T, nativeview_abi::codec::CodecError>` that decodes
/// an entire slice `bytes_expr` of type `ty` and asserts zero trailing bytes.
pub(crate) fn wire_decode_exact_expr(bytes_expr: &str, ty: &HybridType) -> String {
    wire_decode_exact_expr_with_prefix(bytes_expr, ty, "")
}

/// Like [`wire_decode_exact_expr`], prefixing user-defined struct/enum names with `ty_prefix`.
pub(crate) fn wire_decode_exact_expr_with_prefix(
    bytes_expr: &str,
    ty: &HybridType,
    ty_prefix: &str,
) -> String {
    format!(
        "<{} as nativeview_abi::codec::NvDecode>::decode_exact({bytes_expr})",
        rust_owned_type_with_prefix(ty, ty_prefix)
    )
}
