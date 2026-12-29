//! Positional `nativeview-codec` wire sizing, zero-waste payload shape classification, and
//! camelCase `WireWriter` method tables shared across Rust and foreign-host emitters.

use super::direct::enum_repr;
use crate::schema::{HybridFileSpec, HybridParamSpec, HybridType};

/// Positional `nativeview-codec` wire byte size if `ty` has a fixed, statically known encoded size.
pub fn fixed_wire_size(ty: &HybridType, spec: &HybridFileSpec) -> Option<usize> {
    match ty {
        HybridType::Bool | HybridType::U8 => Some(1),
        HybridType::U16 => Some(2),
        HybridType::I32 | HybridType::U32 | HybridType::F32 | HybridType::ModStatus => Some(4),
        HybridType::I64 | HybridType::U64 | HybridType::Usize | HybridType::F64 => Some(8),
        HybridType::Handle(name) if spec.is_serializable_handle(name) => Some(8),
        HybridType::Enum(name) => Some(match enum_repr(spec, name) {
            "u8" => 1,
            "u16" => 2,
            _ => 4,
        }),
        HybridType::Struct(name) => {
            let s = spec.find_struct(name)?;
            if s.is_union {
                return None;
            }
            let mut total = 0usize;
            for f in &s.fields {
                total = total.checked_add(fixed_wire_size(&f.ty, spec)?)?;
            }
            Some(total)
        }
        HybridType::FixedArray { elem, len } => fixed_wire_size(elem, spec)?.checked_mul(*len),
        _ => None,
    }
}

/// Conservative minimum encoded byte size of `ty` on the positional `nativeview-codec` wire
/// (used across Rust and foreign hosts to bound `Vec<T>` pre-allocation against DoS).
pub fn wire_min_bytes(ty: &HybridType, spec: &HybridFileSpec) -> usize {
    if let Some(fixed) = fixed_wire_size(ty, spec) {
        return fixed;
    }
    match ty {
        HybridType::Void | HybridType::Box(_) => 0,
        HybridType::Optional(_) | HybridType::TaggedEnum(_) => 1,
        HybridType::String | HybridType::Bytes | HybridType::Vec(_) => 4,
        HybridType::Struct(name) => spec
            .find_struct(name)
            .map_or(0, |s| s.fields.iter().map(|f| wire_min_bytes(&f.ty, spec)).sum()),
        HybridType::FixedArray { elem, len } => wire_min_bytes(elem, spec).saturating_mul(*len),
        _ => 1,
    }
}

/// Zero-waste wire payload encoding strategy for `ByteTransport` requests, replies, and push events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WirePayloadShape {
    /// Zero bytes (`&[]`).
    Empty,
    /// Single raw UTF-8 slice (zero length prefix; slice length IS string length).
    RawStr,
    /// Single raw byte slice (zero length prefix; slice length IS byte length).
    RawBytes,
    /// `Option<String>`: `&[0]` for `None`, `[1, utf8...]` for `Some` (zero 4-byte len prefix).
    OptRawStr,
    /// `Option<Vec<u8>>`: `&[0]` for `None`, `[1, bytes...]` for `Some` (zero 4-byte len prefix).
    OptRawBytes,
    /// Single fixed scalar/enum/bool encoded directly into a stack `[u8; 1|2|4|8]`.
    FixedScalar(HybridType),
    /// Single fixed-size struct encoded into a stack `[u8; N]` (`N <= 512`).
    FixedStruct {
        /// Spec struct name.
        name: String,
        /// Fixed positional wire byte size (`<= 512`).
        size: usize,
    },
    /// General positional `nativeview-codec` stream (uses `try_with_stack_writer::<512>`).
    Positional,
}

/// Classifies a single `HybridType` payload (reply or single-param request/event).
pub fn classify_wire_single(ty: &HybridType, spec: &HybridFileSpec) -> WirePayloadShape {
    match ty {
        HybridType::Void => WirePayloadShape::Empty,
        HybridType::String => WirePayloadShape::RawStr,
        HybridType::Bytes => WirePayloadShape::RawBytes,
        HybridType::Optional(inner) => match inner.as_ref() {
            HybridType::String => WirePayloadShape::OptRawStr,
            HybridType::Bytes => WirePayloadShape::OptRawBytes,
            _ => WirePayloadShape::Positional,
        },
        HybridType::Handle(name) if spec.is_serializable_handle(name) => {
            WirePayloadShape::FixedScalar(ty.clone())
        }
        HybridType::Bool
        | HybridType::U8
        | HybridType::U16
        | HybridType::Usize
        | HybridType::I32
        | HybridType::U32
        | HybridType::I64
        | HybridType::U64
        | HybridType::F32
        | HybridType::F64
        | HybridType::Enum(_)
        | HybridType::ModStatus => WirePayloadShape::FixedScalar(ty.clone()),
        HybridType::Struct(name) => match fixed_wire_size(ty, spec) {
            Some(size) if size <= 512 => WirePayloadShape::FixedStruct {
                name: name.clone(),
                size,
            },
            _ => WirePayloadShape::Positional,
        },
        _ => WirePayloadShape::Positional,
    }
}

/// Classifies a parameter list (request or event) into a zero-waste wire shape.
pub fn classify_wire_params(params: &[HybridParamSpec], spec: &HybridFileSpec) -> WirePayloadShape {
    match params {
        [] => WirePayloadShape::Empty,
        [only] => classify_wire_single(&only.ty, spec),
        _ => WirePayloadShape::Positional,
    }
}

/// Canonical camelCase `WireWriter` scalar/string/bytes method name shared across
/// Dart, TypeScript, and Kotlin emitters (single source of truth).
pub fn camel_wire_write_method(ty: &HybridType) -> Option<&'static str> {
    Some(match ty {
        HybridType::Bool => "putBool",
        HybridType::U8 => "putU8",
        HybridType::U16 => "putU16",
        HybridType::U32 => "putU32",
        HybridType::I32 | HybridType::ModStatus => "putI32",
        HybridType::Usize => "putUsize",
        HybridType::U64 => "putU64",
        HybridType::I64 => "putI64",
        HybridType::F32 => "putF32",
        HybridType::F64 => "putF64",
        HybridType::String => "putStr",
        HybridType::Bytes => "putBytes",
        _ => return None,
    })
}

/// Canonical camelCase `WireWriter` method name for an enum's underlying integer repr.
pub fn camel_enum_wire_write_method(spec: &HybridFileSpec, name: &str) -> &'static str {
    match enum_repr(spec, name) {
        "u8" => "putU8",
        "u16" => "putU16",
        "i32" => "putI32",
        _ => "putU32",
    }
}
