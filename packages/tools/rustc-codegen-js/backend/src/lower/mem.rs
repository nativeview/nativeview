//! Linear-memory (`ArrayBuffer` / `DataView`) load, store, tag, and handle-table helpers.

use crate::classify::ByteSet;
use crate::ir::types::{EnumByteLayout, ScalarKind};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};

/// Whether a type's JS representation in linear memory is an in-memory byte address (composite)
/// rather than an immediate JS scalar (number / BigInt / boolean).
pub(super) fn is_linear_aggregate(types: &TypeTable, byte_set: &ByteSet, ty: TypeId) -> bool {
    if !byte_set.contains(ty) {
        return false;
    }
    let Some(info) = types.get(ty) else { return false };
    if info.is_zst {
        return false;
    }
    match &info.kind {
        TypeKind::Scalar(_) | TypeKind::Ptr { .. } | TypeKind::Zst => false,
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. } => false,
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => fields
            .get(*idx)
            .is_some_and(|f| is_linear_aggregate(types, byte_set, f.ty)),
        _ => true,
    }
}

/// Adds a constant byte offset to a linear address expression.
pub(super) fn addr_offset(base: Expr, offset: u32) -> Expr {
    if offset == 0 {
        base
    } else {
        jsast::binary(BinOp::Add, base, jsast::num(offset as f64))
    }
}

/// Reads a value of `ty` from linear memory at `addr`.
///
/// - Scalars are loaded via `__rt.U8` / `__rt.DV.get*(addr, true)`.
/// - Pointers are loaded as `u32`: returned directly if the pointee is byte-backed, or decoded
///   through `__rt.from_handle(...)` if the pointee stays in the Object model.
/// - Byte-backed aggregates evaluate to their linear address `addr` itself.
pub(super) fn load_linear(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
) -> Expr {
    let Some(info) = types.get(ty) else { return jsast::undefined() };
    if info.is_zst {
        return jsast::undefined();
    }
    match &info.kind {
        TypeKind::Zst => jsast::undefined(),
        TypeKind::Scalar(scalar) => load_scalar(*scalar, addr),
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. } => {
            load_scalar(ScalarKind::Int { bits: (info.size.max(1) as u16) * 8, signed: false }, addr)
        }
        TypeKind::Ptr { pointee, is_raw, .. } => {
            if info.size == 8 {
                match types.get(*pointee).map(|i| &i.kind) {
                    Some(TypeKind::Str) => {
                        return jsast::rt_call("lin_load_str", vec![addr]);
                    }
                    Some(TypeKind::Slice(elem)) => {
                        if byte_set.contains(*elem) {
                            return jsast::object_of(vec![
                                ("buf", rt_member("U8")),
                                ("off", dv_get("getUint32", addr.clone())),
                                ("len", dv_get("getUint32", addr_offset(addr, 4))),
                            ]);
                        }
                        if let Some(kind) = super::operand::scalar_slot_kind(types, *elem) {
                            return jsast::rt_call(
                                "lin_load_slice",
                                vec![addr, jsast::string(kind)],
                            );
                        }
                    }
                    _ => {}
                }
            }
            let raw = dv_get("getUint32", addr);
            if info.size == 4 && byte_set.contains(*pointee) {
                raw
            } else if info.size == 4
                && !*is_raw
                && let Some(kind) = super::operand::scalar_slot_kind(types, *pointee)
            {
                jsast::rt_call("from_handle_slot", vec![raw, jsast::string(kind)])
            } else {
                jsast::rt_call("from_handle", vec![raw])
            }
        }
        // Transparent wrappers over a scalar/pointer load their inner field directly.
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            if let Some(f) = fields.get(*idx) {
                load_linear(types, byte_set, f.ty, addr_offset(addr, f.offset))
            } else {
                jsast::undefined()
            }
        }
        _ => addr,
    }
}

/// Stores `value` of type `ty` into linear memory at `addr`.
pub(super) fn store_linear(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    addr: Expr,
    value: Expr,
) -> Vec<Stmt> {
    let Some(info) = types.get(ty) else { return Vec::new() };
    if info.is_zst || info.size == 0 {
        return Vec::new();
    }
    match &info.kind {
        TypeKind::Zst => Vec::new(),
        TypeKind::Scalar(scalar) => vec![store_scalar(*scalar, addr, value)],
        TypeKind::Enum { js_repr: crate::ir::types::EnumJsRepr::Number, .. } => {
            vec![store_scalar(
                ScalarKind::Int { bits: (info.size.max(1) as u16) * 8, signed: false },
                addr,
                value,
            )]
        }
        TypeKind::Ptr { pointee, .. } => {
            if info.size == 8
                && let Some(TypeKind::Slice(elem)) = types.get(*pointee).map(|i| &i.kind)
            {
                if byte_set.contains(*elem) {
                    return vec![
                        dv_set(
                            "setUint32",
                            addr.clone(),
                            jsast::binary(
                                BinOp::UShr,
                                jsast::member(value.clone(), "off"),
                                jsast::num(0),
                            ),
                        ),
                        dv_set(
                            "setUint32",
                            addr_offset(addr, 4),
                            jsast::binary(BinOp::UShr, jsast::member(value, "len"), jsast::num(0)),
                        ),
                    ];
                }
                if super::operand::scalar_slot_kind(types, *elem).is_some() {
                    return vec![jsast::expr_stmt(jsast::rt_call(
                        "lin_store_slice",
                        vec![addr, value],
                    ))];
                }
            }
            let encoded = if info.size == 4 && byte_set.contains(*pointee) {
                jsast::binary(BinOp::UShr, value, jsast::num(0))
            } else {
                jsast::rt_call("handle_of", vec![value])
            };
            vec![dv_set("setUint32", addr, encoded)]
        }
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            if let Some(f) = fields.get(*idx) {
                store_linear(types, byte_set, f.ty, addr_offset(addr, f.offset), value)
            } else {
                Vec::new()
            }
        }
        _ => {
            // Composite value is a linear address: copy its bytes into `addr`.
            vec![jsast::expr_stmt(jsast::rt_call(
                "lin_copy",
                vec![addr, value, jsast::num(info.size as f64)],
            ))]
        }
    }
}

/// Loads a scalar from linear memory at `addr`.
pub(super) fn load_scalar(scalar: ScalarKind, addr: Expr) -> Expr {
    match scalar {
        ScalarKind::Bool => jsast::binary(
            BinOp::StrictNe,
            jsast::index(rt_member("U8"), addr),
            jsast::num(0),
        ),
        ScalarKind::Char => dv_get("getUint32", addr),
        ScalarKind::FnPtr => jsast::rt_call("from_handle", vec![dv_get("getUint32", addr)]),
        ScalarKind::Float { bits: 32 } => dv_get("getFloat32", addr),
        ScalarKind::Float { .. } => dv_get("getFloat64", addr),
        ScalarKind::Int { bits: 8, signed: false } => jsast::index(rt_member("U8"), addr),
        ScalarKind::Int { bits: 8, signed: true } => dv_get("getInt8", addr),
        ScalarKind::Int { bits: 16, signed: false } => dv_get("getUint16", addr),
        ScalarKind::Int { bits: 16, signed: true } => dv_get("getInt16", addr),
        ScalarKind::Int { bits: 32, signed: false } => dv_get("getUint32", addr),
        ScalarKind::Int { bits: 32, signed: true } => dv_get("getInt32", addr),
        ScalarKind::Int { bits: 64, signed: false } => dv_get("getBigUint64", addr),
        ScalarKind::Int { bits: 64, signed: true } => dv_get("getBigInt64", addr),
        ScalarKind::Int { bits: 128, signed } => {
            // Little-endian 128-bit: lo | (hi << 64n).
            let lo = dv_get("getBigUint64", addr.clone());
            let hi = dv_get(
                if signed { "getBigInt64" } else { "getBigUint64" },
                addr_offset(addr, 8),
            );
            jsast::binary(
                BinOp::BitOr,
                lo,
                jsast::binary(BinOp::Shl, hi, jsast::bigint(64u32)),
            )
        }
        ScalarKind::Int { .. } => dv_get("getUint32", addr),
    }
}

/// Stores a scalar into linear memory at `addr`.
pub(super) fn store_scalar(scalar: ScalarKind, addr: Expr, value: Expr) -> Stmt {
    match scalar {
        ScalarKind::Bool => jsast::assign_stmt(
            jsast::index(rt_member("U8"), addr),
            jsast::cond(value, jsast::num(1), jsast::num(0)),
        ),
        ScalarKind::Char => dv_set("setUint32", addr, value),
        ScalarKind::FnPtr => dv_set("setUint32", addr, jsast::rt_call("handle_of", vec![value])),
        ScalarKind::Float { bits: 32 } => dv_set("setFloat32", addr, value),
        ScalarKind::Float { .. } => dv_set("setFloat64", addr, value),
        ScalarKind::Int { bits: 8, signed: false } => {
            jsast::assign_stmt(jsast::index(rt_member("U8"), addr), value)
        }
        ScalarKind::Int { bits: 8, signed: true } => dv_set("setInt8", addr, value),
        ScalarKind::Int { bits: 16, signed: false } => dv_set("setUint16", addr, value),
        ScalarKind::Int { bits: 16, signed: true } => dv_set("setInt16", addr, value),
        ScalarKind::Int { bits: 32, signed: false } => dv_set("setUint32", addr, value),
        ScalarKind::Int { bits: 32, signed: true } => dv_set("setInt32", addr, value),
        ScalarKind::Int { bits: 64, signed: false } => dv_set("setBigUint64", addr, value),
        ScalarKind::Int { bits: 64, signed: true } => dv_set("setBigInt64", addr, value),
        ScalarKind::Int { bits: 128, .. } => {
            let mask64 = jsast::bigint(u64::MAX);
            let lo = jsast::binary(BinOp::BitAnd, value.clone(), mask64);
            let hi = jsast::binary(BinOp::Shr, value, jsast::bigint(64u32));
            jsast::expr_stmt(jsast::seq(vec![
                dv_set_expr("setBigUint64", addr.clone(), lo),
                dv_set_expr("setBigUint64", addr_offset(addr, 8), hi),
            ]))
        }
        ScalarKind::Int { .. } => dv_set("setUint32", addr, value),
    }
}

/// Reads an enum discriminant from linear memory at `addr`.
pub(super) fn load_discriminant(info: &TypeInfo, addr: Expr) -> Expr {
    let (TypeKind::Enum { byte_layout, .. } | TypeKind::Coroutine { byte_layout, .. }) = &info.kind
    else {
        return jsast::num(0);
    };
    match byte_layout {
        EnumByteLayout::Empty => jsast::num(0),
        EnumByteLayout::Single { variant } => jsast::num(*variant as f64),
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed, discriminants } => {
            let tag_addr = addr_offset(addr, *tag_offset);
            let raw = load_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed },
                tag_addr,
            );
            if *tag_size > 4 && discriminants.iter().all(|(_, d)| *d <= u128::from(u32::MAX)) {
                jsast::call(jsast::id("Number"), vec![raw])
            } else {
                raw
            }
        }
        EnumByteLayout::Niche {
            tag_offset,
            tag_size,
            untagged_variant,
            niche_start,
            niche_end,
            niche_value_start,
        } => {
            let tag_addr = addr_offset(addr, *tag_offset);
            let raw = load_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: false },
                tag_addr,
            );
            if *niche_start == *niche_end {
                let cmp = jsast::binary(
                    BinOp::StrictEq,
                    raw,
                    int_lit(u16::from(*tag_size) * 8, *niche_value_start),
                );
                jsast::cond(cmp, jsast::num(*niche_start as f64), jsast::num(*untagged_variant as f64))
            } else {
                // Multi-niche: `(raw - niche_value_start) <= (niche_end - niche_start)`
                let count = (*niche_end - *niche_start) as f64;
                let rel = jsast::binary(
                    BinOp::Sub,
                    raw,
                    int_lit(u16::from(*tag_size) * 8, *niche_value_start),
                );
                let in_range = jsast::binary(
                    BinOp::BitAnd,
                    jsast::binary(BinOp::Ge, rel.clone(), jsast::num(0)),
                    jsast::binary(BinOp::Le, rel.clone(), jsast::num(count)),
                );
                jsast::cond(
                    in_range,
                    jsast::binary(BinOp::Add, rel, jsast::num(*niche_start as f64)),
                    jsast::num(*untagged_variant as f64),
                )
            }
        }
    }
}

/// Writes an enum variant's tag into linear memory at `addr`.
pub(super) fn store_discriminant(info: &TypeInfo, addr: Expr, variant: u32) -> Option<Stmt> {
    let (TypeKind::Enum { byte_layout, .. } | TypeKind::Coroutine { byte_layout, .. }) = &info.kind
    else {
        return None;
    };
    match byte_layout {
        EnumByteLayout::Empty | EnumByteLayout::Single { .. } => None,
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed, discriminants } => {
            let discr = discriminants
                .iter()
                .find(|(v, _)| *v == variant)
                .map(|(_, d)| *d)
                .unwrap_or(u128::from(variant));
            let tag_addr = addr_offset(addr, *tag_offset);
            Some(store_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed },
                tag_addr,
                int_lit(u16::from(*tag_size) * 8, discr),
            ))
        }
        EnumByteLayout::Niche {
            tag_offset,
            tag_size,
            untagged_variant,
            niche_start,
            niche_value_start,
            ..
        } => {
            if variant == *untagged_variant {
                return None;
            }
            let val = niche_value_start.wrapping_add(u128::from(variant - *niche_start));
            let tag_addr = addr_offset(addr, *tag_offset);
            Some(store_scalar(
                ScalarKind::Int { bits: u16::from(*tag_size) * 8, signed: false },
                tag_addr,
                int_lit(u16::from(*tag_size) * 8, val),
            ))
        }
    }
}

pub(super) fn int_lit(bits: u16, value: u128) -> Expr {
    if bits > 32 {
        jsast::bigint(value)
    } else {
        jsast::num((value as u32) as f64)
    }
}

fn rt_member(name: &str) -> Expr {
    jsast::member(jsast::id("__rt"), name)
}

fn dv_get(method: &str, addr: Expr) -> Expr {
    let args = if method == "getInt8" || method == "getUint8" {
        vec![addr]
    } else {
        vec![addr, jsast::boolean(true)]
    };
    jsast::method_call(rt_member("DV"), method, args)
}

fn dv_set_expr(method: &str, addr: Expr, value: Expr) -> Expr {
    let args = if method == "setInt8" || method == "setUint8" {
        vec![addr, value]
    } else {
        vec![addr, value, jsast::boolean(true)]
    };
    jsast::method_call(rt_member("DV"), method, args)
}

fn dv_set(method: &str, addr: Expr, value: Expr) -> Stmt {
    jsast::expr_stmt(dv_set_expr(method, addr, value))
}

/// Decodes a static `IrConst::RawAlloc` byte buffer into an Object-model JS value at link time.
pub(super) fn decode_const_bytes(
    types: &TypeTable,
    ty: TypeId,
    bytes: &[u8],
    relocs: &[crate::ir::body::IrReloc],
    offset: usize,
) -> Option<Expr> {
    let info = types.get(ty)?;
    if !info.is_sized {
        return None;
    }
    if info.is_zst || info.size == 0 {
        return Some(jsast::undefined());
    }
    let size = info.size as usize;
    if offset.checked_add(size)? > bytes.len() {
        return None;
    }
    match &info.kind {
        TypeKind::Zst => Some(jsast::undefined()),
        TypeKind::Scalar(ScalarKind::FnPtr) => {
            let reloc = relocs.iter().find(|r| r.offset as usize == offset)?;
            match &reloc.target {
                crate::ir::body::IrRelocTarget::Fn(name)
                | crate::ir::body::IrRelocTarget::Static(name) => Some(jsast::id(name.as_str())),
                crate::ir::body::IrRelocTarget::ClosureOnceFn(name) => {
                    Some(Expr::Raw(format!("((...$a) => {}(undefined, ...$a))", name.as_str())))
                }
                crate::ir::body::IrRelocTarget::Alloc { .. } => None,
            }
        }
        TypeKind::Scalar(scalar) => decode_const_scalar(*scalar, &bytes[offset..offset + size]),
        TypeKind::Ptr { pointee, is_raw, .. } => {
            if size < 4 {
                return None;
            }
            if let Some(reloc) = relocs.iter().find(|r| r.offset as usize == offset) {
                return match &reloc.target {
                    crate::ir::body::IrRelocTarget::Fn(name)
                    | crate::ir::body::IrRelocTarget::Static(name) => Some(jsast::id(name.as_str())),
                    crate::ir::body::IrRelocTarget::ClosureOnceFn(name) => Some(Expr::Raw(format!(
                        "((...$a) => {}(undefined, ...$a))",
                        name.as_str()
                    ))),
                    crate::ir::body::IrRelocTarget::Alloc {
                        bytes: inner_bytes,
                        relocs: inner_relocs,
                    } => {
                        let addend =
                            u32::from_le_bytes(bytes[offset..offset + 4].try_into().ok()?) as usize;
                        let p_info = types.get(*pointee)?;
                        match &p_info.kind {
                            TypeKind::Str if size >= 8 => {
                                let len = u32::from_le_bytes(
                                    bytes[offset + 4..offset + 8].try_into().ok()?,
                                ) as usize;
                                let end = addend.checked_add(len)?;
                                let s = std::str::from_utf8(inner_bytes.get(addend..end)?).ok()?;
                                Some(jsast::string(s))
                            }
                            TypeKind::Slice(elem) if size >= 8 => {
                                let len = u32::from_le_bytes(
                                    bytes[offset + 4..offset + 8].try_into().ok()?,
                                ) as usize;
                                let stride = types.get(*elem)?.size as usize;
                                let mut elems = Vec::with_capacity(len);
                                for i in 0..len {
                                    let el = decode_const_bytes(
                                        types,
                                        *elem,
                                        inner_bytes,
                                        inner_relocs,
                                        addend + i * stride,
                                    )?;
                                    elems.push(el);
                                }
                                Some(jsast::object_of(vec![
                                    ("buf", jsast::array(elems)),
                                    ("off", jsast::num(0)),
                                    ("len", jsast::num(len as f64)),
                                ]))
                            }
                            _ => {
                                let decoded = decode_const_bytes(
                                    types,
                                    *pointee,
                                    inner_bytes,
                                    inner_relocs,
                                    addend,
                                )?;
                                Some(if !*is_raw && p_info.is_indirect_js {
                                    decoded
                                } else {
                                    jsast::rt_call("box", vec![decoded])
                                })
                            }
                        }
                    }
                };
            }
            let addr = u32::from_le_bytes(bytes[offset..offset + 4].try_into().ok()?);
            Some(jsast::num(f64::from(addr)))
        }
        TypeKind::Struct { fields, transparent_field: Some(idx), .. }
        | TypeKind::Union { fields, transparent_field: Some(idx) } => {
            let f = fields.get(*idx)?;
            decode_const_bytes(types, f.ty, bytes, relocs, offset + f.offset as usize)
        }
        TypeKind::Struct { fields, transparent_field: None, .. } => {
            let mut entries = Vec::with_capacity(fields.len());
            for f in fields {
                let val =
                    decode_const_bytes(types, f.ty, bytes, relocs, offset + f.offset as usize)?;
                entries.push((f.name.clone(), val));
            }
            Some(jsast::object(entries))
        }
        TypeKind::Tuple { fields } => {
            let mut elems = Vec::with_capacity(fields.len());
            for f in fields {
                elems.push(decode_const_bytes(
                    types,
                    f.ty,
                    bytes,
                    relocs,
                    offset + f.offset as usize,
                )?);
            }
            Some(jsast::array(elems))
        }
        TypeKind::Array { elem, len } => {
            let stride = types.get(*elem)?.size as usize;
            let mut elems = Vec::with_capacity(*len as usize);
            for i in 0..(*len as usize) {
                elems.push(decode_const_bytes(types, *elem, bytes, relocs, offset + i * stride)?);
            }
            Some(jsast::array(elems))
        }
        TypeKind::Enum { js_repr, byte_layout, variants } => {
            let (v_idx, discr) = decode_enum_tag(byte_layout, bytes, offset)?;
            let variant = variants.get(v_idx as usize)?;
            match js_repr {
                crate::ir::types::EnumJsRepr::Number => Some(if discr > u32::MAX as u128 {
                    jsast::bigint(discr)
                } else {
                    jsast::num(discr as f64)
                }),
                crate::ir::types::EnumJsRepr::Tag { fieldless: true } => {
                    Some(jsast::string(variant.name.clone()))
                }
                crate::ir::types::EnumJsRepr::Tag { fieldless: false } => {
                    let mut entries = Vec::with_capacity(variant.fields.len() + 1);
                    entries.push(("TAG".to_owned(), jsast::string(variant.name.clone())));
                    for f in &variant.fields {
                        let val = decode_const_bytes(
                            types,
                            f.ty,
                            bytes,
                            relocs,
                            offset + f.offset as usize,
                        )?;
                        entries.push((f.name.clone(), val));
                    }
                    Some(jsast::object(entries))
                }
                crate::ir::types::EnumJsRepr::State => None,
            }
        }
        _ => None,
    }
}

fn read_le_uint(slice: &[u8]) -> Option<u128> {
    if slice.len() > 16 {
        return None;
    }
    let mut val = 0u128;
    for (i, &b) in slice.iter().enumerate() {
        val |= u128::from(b) << (i * 8);
    }
    Some(val)
}

fn decode_const_scalar(scalar: ScalarKind, slice: &[u8]) -> Option<Expr> {
    let raw = read_le_uint(slice)?;
    Some(match scalar {
        ScalarKind::Bool => jsast::boolean(raw != 0),
        ScalarKind::Char => jsast::num((raw as u32) as f64),
        ScalarKind::Float { bits: 32 } => jsast::num(f32::from_bits(raw as u32) as f64),
        ScalarKind::Float { .. } => jsast::num(f64::from_bits(raw as u64)),
        ScalarKind::Int { bits, signed } if bits <= 32 => {
            if signed {
                let shift = 32 - bits;
                let v = ((raw as u32) << shift) as i32 >> shift;
                jsast::num(f64::from(v))
            } else {
                let mask = if bits == 32 { u32::MAX } else { (1u32 << bits) - 1 };
                jsast::num(f64::from((raw as u32) & mask))
            }
        }
        ScalarKind::Int { bits: 64, signed: true } => signed_bigint(raw as i64 as i128),
        ScalarKind::Int { bits: 128, signed: true } => signed_bigint(raw as i128),
        ScalarKind::Int { .. } => jsast::bigint(raw),
        ScalarKind::FnPtr => return None,
    })
}

fn signed_bigint(v: i128) -> Expr {
    if v < 0 {
        jsast::unary(crate::jsast::UnOp::Neg, jsast::bigint(v.unsigned_abs()))
    } else {
        jsast::bigint(v as u128)
    }
}

fn decode_enum_tag(
    byte_layout: &EnumByteLayout,
    bytes: &[u8],
    offset: usize,
) -> Option<(u32, u128)> {
    match byte_layout {
        EnumByteLayout::Empty => None,
        EnumByteLayout::Single { variant } => Some((*variant, u128::from(*variant))),
        EnumByteLayout::Direct { tag_offset, tag_size, discriminants, .. } => {
            let start = offset + *tag_offset as usize;
            let end = start + *tag_size as usize;
            let raw = read_le_uint(bytes.get(start..end)?)?;
            let mask = if *tag_size >= 16 { u128::MAX } else { (1u128 << (*tag_size * 8)) - 1 };
            let (v_idx, discr) = discriminants.iter().find(|(_, d)| (*d & mask) == raw)?;
            Some((*v_idx, *discr))
        }
        EnumByteLayout::Niche {
            tag_offset,
            tag_size,
            untagged_variant,
            niche_start,
            niche_end,
            niche_value_start,
        } => {
            let start = offset + *tag_offset as usize;
            let end = start + *tag_size as usize;
            let raw = read_le_uint(bytes.get(start..end)?)?;
            let mask = if *tag_size >= 16 { u128::MAX } else { (1u128 << (*tag_size * 8)) - 1 };
            let rel = raw.wrapping_sub(*niche_value_start) & mask;
            let count = u128::from(niche_end.saturating_sub(*niche_start));
            let v_idx = if rel <= count { *niche_start + rel as u32 } else { *untagged_variant };
            Some((v_idx, u128::from(v_idx)))
        }
    }
}
