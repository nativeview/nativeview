//! Link-time decoding of static `IrConst::RawAlloc` byte buffers into Object-model JS values.

use base64::Engine as _;

use crate::ir::types::{EnumByteLayout, ScalarKind};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, Expr};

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
    if matches!(info.kind, TypeKind::Array { len: 0, .. }) {
        return Some(jsast::array(Vec::new()));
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
                    Some(super::operand::closure_once_wrapper(name.as_str()))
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
                    crate::ir::body::IrRelocTarget::Fn(name) => Some(jsast::id(name.as_str())),
                    crate::ir::body::IrRelocTarget::Static(name) => {
                        let addend = u32::from_le_bytes(bytes[offset..offset + 4].try_into().ok()?);
                        let p_info = types.get(*pointee);
                        match p_info.map(|i| &i.kind) {
                            Some(TypeKind::Slice(elem)) if size >= 8 => {
                                let len = u32::from_le_bytes(
                                    bytes[offset + 4..offset + 8].try_into().ok()?,
                                );
                                let kind = super::operand::scalar_slot_kind(types, *elem);
                                let mut args =
                                    vec![jsast::id(name.as_str()), jsast::num(f64::from(len))];
                                if addend != 0 || kind.is_some_and(|k| k != "u8") {
                                    args.push(match kind {
                                        Some(k) => jsast::string(k),
                                        None => jsast::null(),
                                    });
                                }
                                if addend != 0 {
                                    let stride = types.get(*elem).map_or(1, |i| i.size.max(1));
                                    args.push(jsast::num(f64::from(addend / stride)));
                                    args.push(jsast::num(f64::from(addend)));
                                }
                                Some(jsast::rt_call("slice", args))
                            }
                            Some(TypeKind::Str) if size >= 8 => {
                                let len = u32::from_le_bytes(
                                    bytes[offset + 4..offset + 8].try_into().ok()?,
                                );
                                Some(jsast::rt_call(
                                    "bytes_str",
                                    vec![
                                        jsast::id(name.as_str()),
                                        jsast::num(f64::from(addend)),
                                        jsast::num(f64::from(len)),
                                    ],
                                ))
                            }
                            _ => Some(jsast::id(name.as_str())),
                        }
                    }
                    crate::ir::body::IrRelocTarget::ClosureOnceFn(name) => {
                        Some(super::operand::closure_once_wrapper(name.as_str()))
                    }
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
                                let buf_expr = if len > 64
                                    && matches!(
                                        types.get(*elem).map(|i| &i.kind),
                                        Some(TypeKind::Scalar(ScalarKind::Int {
                                            bits: 8,
                                            signed: false
                                        }))
                                    )
                                {
                                    let end = addend.checked_add(len)?;
                                    let raw = inner_bytes.get(addend..end)?;
                                    jsast::rt_call(
                                        "b64a",
                                        vec![jsast::string(
                                            base64::engine::general_purpose::STANDARD.encode(raw),
                                        )],
                                    )
                                } else {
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
                                    jsast::array(elems)
                                };
                                Some(jsast::object_of(vec![
                                    ("buf", buf_expr),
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
            if size >= 8 {
                let len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?);
                if len == 0 {
                    match types.get(*pointee).map(|i| &i.kind) {
                        Some(TypeKind::Str) => return Some(jsast::string("")),
                        Some(TypeKind::Slice(_)) => {
                            return Some(jsast::object_of(vec![
                                ("buf", jsast::array(Vec::new())),
                                ("off", jsast::num(0)),
                                ("len", jsast::num(0)),
                            ]));
                        }
                        _ => {}
                    }
                }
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
                if types.get(f.ty).is_some_and(|i| i.is_zst) {
                    continue;
                }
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
            let count = *len as usize;
            if count > 64
                && matches!(
                    types.get(*elem).map(|i| &i.kind),
                    Some(TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }))
                )
            {
                let raw = bytes.get(offset..offset.checked_add(count)?)?;
                return Some(jsast::rt_call(
                    "b64a",
                    vec![jsast::string(base64::engine::general_purpose::STANDARD.encode(raw))],
                ));
            }
            let stride = types.get(*elem)?.size as usize;
            let mut elems = Vec::with_capacity(count);
            for i in 0..count {
                elems.push(decode_const_bytes(types, *elem, bytes, relocs, offset + i * stride)?);
            }
            Some(jsast::array(elems))
        }
        TypeKind::Enum { js_repr, byte_layout, variants } => {
            let (v_idx, discr) = decode_enum_tag(byte_layout, bytes, relocs, offset)?;
            let variant = variants.get(v_idx as usize)?;
            match js_repr {
                crate::ir::types::EnumJsRepr::Number => {
                    let (bits, signed) = match byte_layout {
                        EnumByteLayout::Direct { tag_size, tag_signed, .. } => {
                            (u16::from(*tag_size) * 8, *tag_signed)
                        }
                        _ => ((types.get(ty)?.size.max(1) as u16) * 8, false),
                    };
                    Some(super::operand::enum_discr_expr(discr, bits, signed))
                }
                crate::ir::types::EnumJsRepr::Tag { fieldless: true } => {
                    Some(if crate::value::use_int_tags() {
                        jsast::num(f64::from(v_idx))
                    } else {
                        jsast::string(variant.name.clone())
                    })
                }
                crate::ir::types::EnumJsRepr::Tag { fieldless: false } => {
                    let mut entries = Vec::with_capacity(variant.fields.len() + 1);
                    let tag = if crate::value::use_int_tags() {
                        jsast::num(f64::from(v_idx))
                    } else {
                        jsast::string(variant.name.clone())
                    };
                    entries.push((crate::value::tag_key().to_owned(), tag));
                    for f in &variant.fields {
                        if types.get(f.ty).is_some_and(|i| i.is_zst) {
                            continue;
                        }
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
    relocs: &[crate::ir::body::IrReloc],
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
            if relocs.iter().any(|r| r.offset as usize == start) {
                return Some((*untagged_variant, u128::from(*untagged_variant)));
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::body::{IrReloc, IrRelocTarget};
    use crate::ir::types::{EnumJsRepr, FieldLayout, TypeInfo, VariantLayout};

    #[test]
    fn decode_niche_option_with_reloc_decodes_some_not_none() {
        let mut types = TypeTable::default();
        let u8_ty = TypeId(1);
        let ref_u8 = TypeId(2);
        let opt_ref_u8 = TypeId(3);
        types.insert(u8_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }) });
        types.insert(ref_u8, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u8_ty, is_mut: false, is_raw: false } });
        types.insert(opt_ref_u8, TypeInfo {
            size: 4,
            align: 4,
            is_sized: true,
            is_zst: false,
            is_indirect_js: true,
            kind: TypeKind::Enum {
                js_repr: EnumJsRepr::Tag { fieldless: false },
                byte_layout: EnumByteLayout::Niche {
                    tag_offset: 0,
                    tag_size: 4,
                    untagged_variant: 1,
                    niche_start: 0,
                    niche_end: 0,
                    niche_value_start: 0,
                },
                variants: vec![
                    VariantLayout { name: "None".into(), fields: vec![] },
                    VariantLayout { name: "Some".into(), fields: vec![FieldLayout { name: "_0".into(), ty: ref_u8, offset: 0 }] },
                ],
            },
        });
        let relocs = vec![IrReloc { offset: 0, target: IrRelocTarget::Alloc { bytes: vec![b'@'], relocs: vec![] } }];
        let some_expr = decode_const_bytes(&types, opt_ref_u8, &[0, 0, 0, 0], &relocs, 0).expect("Some(&b'@')");
        let none_expr = decode_const_bytes(&types, opt_ref_u8, &[0, 0, 0, 0], &[], 0).expect("None");
        let some_js = jsast::program_to_string_styled(&[jsast::expr_stmt(some_expr)], jsast::Style::Compact);
        let none_js = jsast::program_to_string_styled(&[jsast::expr_stmt(none_expr)], jsast::Style::Compact);
        assert!(some_js.contains("TAG:\"Some\"") && some_js.contains("__rt.box(64)"), "got: {some_js}");
        assert!(none_js.contains("TAG:\"None\""), "got: {none_js}");
    }
}
