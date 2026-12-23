//! Enum discriminant and fieldless/all-ZST-field enum linear-memory helpers.

use crate::classify::{ByteSet, ScalarNichePayload, scalar_niche_enum};
use crate::ir::types::{EnumByteLayout, EnumJsRepr, ScalarKind, VariantLayout};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::super::lin_static::LinStaticPool;
use super::{addr_offset, int_lit, load_linear_pooled, load_scalar, rt_member, store_scalar};

fn variant_names_expr(names: &[&str], pool: Option<&mut LinStaticPool>) -> Expr {
    match pool {
        Some(p) => p.intern_strings(names),
        None => jsast::array(names.iter().map(|s| jsast::string((*s).to_owned())).collect()),
    }
}

/// Returns `true` if `info` is a 1-byte unsigned `Direct` enum at offset 0 whose discriminants
/// are sequential `0..variants.len()`.
pub(super) fn is_simple_u8_direct_enum(info: &TypeInfo) -> Option<&[VariantLayout]> {
    let TypeKind::Enum {
        byte_layout:
            EnumByteLayout::Direct { tag_offset: 0, tag_size: 1, tag_signed: false, discriminants },
        variants,
        ..
    } = &info.kind
    else {
        return None;
    };
    let seq = variants.iter().enumerate().all(|(idx, _)| {
        discriminants
            .iter()
            .find(|(v, _)| *v == idx as u32)
            .is_none_or(|(_, d)| *d == idx as u128)
    });
    seq.then_some(variants.as_slice())
}

fn scalar_niche_meta_args(
    types: &TypeTable,
    niche: &crate::classify::ScalarNicheEnum<'_>,
    mut pool: Option<&mut LinStaticPool>,
) -> Option<Vec<Expr>> {
    let int_tags = crate::value::use_int_tags();
    let names = if int_tags {
        jsast::null()
    } else {
        let name_refs: Vec<&str> = niche.variants.iter().map(|v| v.name.as_str()).collect();
        variant_names_expr(&name_refs, pool.as_deref_mut())
    };
    let (n_start, n_end, n_val) = match niche.niche {
        Some((s, e, v)) => (f64::from(s), f64::from(e), (v as u32) as f64),
        None => (-1.0, -1.0, 0.0),
    };
    let mut args = vec![
        names,
        jsast::num(f64::from(niche.untagged_variant)),
        jsast::num(n_start),
        jsast::num(n_end),
        jsast::num(n_val),
        jsast::string(niche.field_name),
    ];
    match niche.payload {
        ScalarNichePayload::Bool => args.push(jsast::string("bool")),
        ScalarNichePayload::Int8 { signed: false } => args.push(jsast::string("u8")),
        ScalarNichePayload::Int8 { signed: true } => args.push(jsast::string("i8")),
        ScalarNichePayload::FieldlessTag(p_id) => {
            args.push(jsast::string("tag"));
            let p_info = types.get(p_id)?;
            if let TypeKind::Enum { variants: p_vs, byte_layout: p_layout, .. } = &p_info.kind {
                if int_tags {
                    args.push(jsast::null());
                } else {
                    let p_refs: Vec<&str> = p_vs.iter().map(|v| v.name.as_str()).collect();
                    args.push(variant_names_expr(&p_refs, pool));
                }
                if let EnumByteLayout::Direct { discriminants, .. } = p_layout {
                    let is_seq = p_vs.iter().enumerate().all(|(idx, _)| {
                        discriminants
                            .iter()
                            .find(|(v, _)| *v == idx as u32)
                            .is_none_or(|(_, d)| (*d as u8) == idx as u8)
                    });
                    if !is_seq {
                        let discrs: Vec<Expr> = (0..p_vs.len())
                            .map(|idx| {
                                let val = discriminants
                                    .iter()
                                    .find(|(v, _)| *v == idx as u32)
                                    .map(|(_, d)| *d)
                                    .unwrap_or(idx as u128);
                                jsast::num(f64::from(val as u8))
                            })
                            .collect();
                        args.push(jsast::array(discrs));
                    }
                }
            }
        }
    }
    Some(args)
}

pub(super) fn load_object_enum(
    types: &TypeTable,
    byte_set: &ByteSet,
    ty: TypeId,
    info: &TypeInfo,
    addr: Expr,
    mut pool: Option<&mut LinStaticPool>,
) -> Expr {
    let TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless }, variants, .. } = &info.kind else {
        return jsast::undefined();
    };
    let fieldless = *fieldless;
    let int_tags = crate::value::use_int_tags();
    let tk = crate::value::tag_key();
    if fieldless && let Some(vs) = is_simple_u8_direct_enum(info) {
        if int_tags {
            return jsast::index(rt_member("U8"), addr);
        }
        let name_refs: Vec<&str> = vs.iter().map(|v| v.name.as_str()).collect();
        let names = variant_names_expr(&name_refs, pool);
        return jsast::index(names, jsast::index(rt_member("U8"), addr));
    }
    if !fieldless
        && let Some(vs) = is_simple_u8_direct_enum(info)
        && vs.iter().all(|v| v.fields.iter().all(|f| types.get(f.ty).is_some_and(|fi| fi.is_zst)))
    {
        if int_tags {
            return jsast::object_of(vec![(tk, jsast::index(rt_member("U8"), addr))]);
        }
        let name_refs: Vec<&str> = vs.iter().map(|v| v.name.as_str()).collect();
        let names = variant_names_expr(&name_refs, pool);
        return jsast::object_of(vec![(tk, jsast::index(names, jsast::index(rt_member("U8"), addr)))]);
    }
    if !fieldless
        && let Some(niche) = scalar_niche_enum(types, ty)
        && let Some(meta) = scalar_niche_meta_args(types, &niche, pool.as_deref_mut())
    {
        let mut args = Vec::with_capacity(1 + meta.len());
        args.push(addr);
        args.extend(meta);
        return jsast::rt_call("lin_load_niche", args);
    }
    let a = jsast::id("$a");
    let mut build_variant = |idx: usize, v: &VariantLayout| -> Expr {
        let tag = if int_tags { jsast::num(idx as f64) } else { jsast::string(v.name.clone()) };
        if fieldless {
            return tag;
        }
        let mut entries = Vec::with_capacity(1 + v.fields.len());
        entries.push((tk.to_owned(), tag));
        for f in &v.fields {
            if types.get(f.ty).is_some_and(|fi| fi.is_zst) {
                continue;
            }
            entries.push((
                f.name.clone(),
                load_linear_pooled(
                    types,
                    byte_set,
                    f.ty,
                    addr_offset(a.clone(), f.offset),
                    pool.as_deref_mut(),
                ),
            ));
        }
        jsast::object(entries)
    };
    let discr = load_discriminant(info, a.clone());
    let discr_for = |idx: usize| -> Expr {
        if let TypeKind::Enum {
            byte_layout: EnumByteLayout::Direct { tag_size, tag_signed, discriminants, .. },
            ..
        } = &info.kind
        {
            let val = discriminants
                .iter()
                .find(|(v, _)| *v == idx as u32)
                .map(|(_, d)| *d)
                .unwrap_or(idx as u128);
            let fits_u32 =
                !*tag_signed && discriminants.iter().all(|(_, d)| *d <= u128::from(u32::MAX));
            if *tag_size > 4 && fits_u32 {
                return jsast::num((val as u32) as f64);
            }
            return super::super::operand::enum_discr_expr(
                val,
                u16::from(*tag_size) * 8,
                *tag_signed,
            );
        }
        jsast::num(idx as f64)
    };
    let mut expr = variants.first().map(|v| build_variant(0, v)).unwrap_or_else(jsast::undefined);
    for (idx, v) in variants.iter().enumerate().skip(1) {
        let cond = jsast::binary(BinOp::StrictEq, discr.clone(), discr_for(idx));
        expr = jsast::cond(cond, build_variant(idx, v), expr);
    }
    jsast::call(jsast::arrow(vec!["$a".to_owned()], expr), vec![addr])
}

/// Fast path for storing a scalar-like non-`ByteSet` enum (`fieldless: true` sequential u8,
/// all-ZST-field sequential u8, or 1-byte `ScalarNicheEnum`) into linear memory.
pub(super) fn try_store_simple_fieldless_enum(
    types: &TypeTable,
    ty: TypeId,
    info: &TypeInfo,
    addr: &Expr,
    value: &Expr,
    mut pool: Option<&mut LinStaticPool>,
) -> Option<Vec<Stmt>> {
    if let Some(niche) = scalar_niche_enum(types, ty)
        && let Some(meta) = scalar_niche_meta_args(types, &niche, pool.as_deref_mut())
    {
        let mut args = Vec::with_capacity(2 + meta.len());
        args.push(addr.clone());
        args.push(value.clone());
        args.extend(meta);
        return Some(vec![jsast::expr_stmt(jsast::rt_call("lin_store_niche", args))]);
    }
    let TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless }, .. } = &info.kind else {
        return None;
    };
    let variants = is_simple_u8_direct_enum(info)?;
    if !*fieldless
        && !variants
            .iter()
            .all(|v| v.fields.iter().all(|f| types.get(f.ty).is_some_and(|fi| fi.is_zst)))
    {
        return None;
    }
    if crate::value::use_int_tags() {
        let tag_val = if *fieldless {
            value.clone()
        } else {
            jsast::member(value.clone(), crate::value::tag_key())
        };
        return Some(vec![jsast::assign_stmt(
            jsast::index(rt_member("U8"), addr.clone()),
            tag_val,
        )]);
    }
    if *fieldless
        && let Expr::Str(lit) = value
        && let Some(idx) = variants.iter().position(|v| v.name == *lit)
    {
        return Some(vec![jsast::assign_stmt(
            jsast::index(rt_member("U8"), addr.clone()),
            jsast::num(idx as f64),
        )]);
    }
    let name_refs: Vec<&str> = variants.iter().map(|v| v.name.as_str()).collect();
    let names = variant_names_expr(&name_refs, pool);
    let tag_val = if *fieldless { value.clone() } else { jsast::member(value.clone(), "TAG") };
    let idx_expr = jsast::method_call(names, "indexOf", vec![tag_val]);
    Some(vec![jsast::assign_stmt(jsast::index(rt_member("U8"), addr.clone()), idx_expr)])
}

/// Reads an enum discriminant from linear memory at `addr`.
pub(in crate::lower) fn load_discriminant(info: &TypeInfo, addr: Expr) -> Expr {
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
                jsast::cond(
                    cmp,
                    jsast::num(*niche_start as f64),
                    jsast::num(*untagged_variant as f64),
                )
            } else {
                let count = (*niche_end - *niche_start) as f64;
                let sub = jsast::binary(
                    BinOp::Sub,
                    raw,
                    int_lit(u16::from(*tag_size) * 8, *niche_value_start),
                );
                let rel = match *tag_size {
                    1 => jsast::binary(BinOp::BitAnd, sub, jsast::num(0xff)),
                    2 => jsast::binary(BinOp::BitAnd, sub, jsast::num(0xffff)),
                    4 => jsast::binary(BinOp::UShr, sub, jsast::num(0)),
                    _ => sub,
                };
                let in_range = if *tag_size <= 4 {
                    jsast::binary(BinOp::Le, rel.clone(), jsast::num(count))
                } else {
                    jsast::binary(
                        BinOp::BitAnd,
                        jsast::binary(BinOp::Ge, rel.clone(), jsast::num(0)),
                        jsast::binary(BinOp::Le, rel.clone(), jsast::num(count)),
                    )
                };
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
pub(in crate::lower) fn store_discriminant(
    info: &TypeInfo,
    addr: Expr,
    variant: u32,
) -> Option<Stmt> {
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

/// Builds a live linear-memory reference slot (`__rt.lin_tag_slot`) or object view
/// (`__rt.lin_zst_enum` / `__rt.lin_niche_enum`) when taking `&E` / `&mut E` of a non-`ByteSet`
/// scalar-like enum stored inside a linear-memory aggregate.
pub(in crate::lower) fn zst_tag_enum_view_call(
    types: &TypeTable,
    ty: TypeId,
    addr: Expr,
    mut pool: Option<&mut LinStaticPool>,
) -> Option<Expr> {
    let ty = super::super::cast::peel_transparent(types, ty);
    let info = types.get(ty)?;
    if info.is_zst {
        return None;
    }
    if let Some(niche) = scalar_niche_enum(types, ty)
        && let Some(meta) = scalar_niche_meta_args(types, &niche, pool.as_deref_mut())
    {
        let mut args = Vec::with_capacity(1 + meta.len());
        args.push(addr);
        args.extend(meta);
        return Some(jsast::rt_call("lin_niche_enum", args));
    }
    let TypeKind::Enum {
        js_repr: EnumJsRepr::Tag { fieldless },
        byte_layout,
        variants,
    } = &info.kind
    else {
        return None;
    };
    if !*fieldless
        && !variants
            .iter()
            .all(|v| v.fields.iter().all(|f| types.get(f.ty).is_some_and(|fi| fi.is_zst)))
    {
        return None;
    }
    let helper = if *fieldless { "lin_tag_slot" } else { "lin_zst_enum" };
    let int_tags = crate::value::use_int_tags();
    match byte_layout {
        EnumByteLayout::Single { variant } => {
            let single = if int_tags {
                jsast::array(vec![jsast::num(f64::from(*variant))])
            } else {
                let single_name = variants.get(*variant as usize).map_or("", |v| v.name.as_str());
                variant_names_expr(&[single_name], pool)
            };
            Some(jsast::rt_call(helper, vec![addr, single]))
        }
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed, discriminants } => {
            let names = if int_tags {
                jsast::null()
            } else {
                let name_refs: Vec<&str> = variants.iter().map(|v| v.name.as_str()).collect();
                variant_names_expr(&name_refs, pool)
            };
            let tag_kind = match (*tag_size, *tag_signed) {
                (1, false) => "u8",
                (1, true) => "i8",
                (2, false) => "u16",
                (2, true) => "i16",
                (4, false) => "u32",
                (4, true) => "i32",
                (8, false) => "u64",
                (8, true) => "i64",
                _ => "u8",
            };
            let is_sequential = variants.iter().enumerate().all(|(idx, _)| {
                discriminants
                    .iter()
                    .find(|(v, _)| *v == idx as u32)
                    .is_none_or(|(_, d)| *d == idx as u128)
            });
            if *tag_offset == 0 && tag_kind == "u8" && is_sequential {
                Some(jsast::rt_call(helper, vec![addr, names]))
            } else {
                let mut args = vec![
                    addr,
                    names,
                    jsast::num(f64::from(*tag_offset)),
                    jsast::string(tag_kind),
                ];
                if !is_sequential {
                    let discrs: Vec<Expr> = (0..variants.len())
                        .map(|idx| {
                            let val = discriminants
                                .iter()
                                .find(|(v, _)| *v == idx as u32)
                                .map(|(_, d)| *d)
                                .unwrap_or(idx as u128);
                            super::super::operand::enum_discr_expr(
                                val,
                                u16::from(*tag_size) * 8,
                                *tag_signed,
                            )
                        })
                        .collect();
                    args.push(jsast::array(discrs));
                }
                Some(jsast::rt_call(helper, args))
            }
        }
        _ => None,
    }
}
