//! Enum discriminant and fieldless/all-ZST-field enum linear-memory helpers.

use crate::classify::{ByteSet, scalar_niche_enum};
use crate::ir::types::{EnumByteLayout, EnumJsRepr, Int, Tagged, VariantLayout};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr, Stmt};
use crate::numeric;
use crate::ptr::{is_indexed, scalar_niche_meta, variant_names};

use super::super::lin_static::LinStaticPool;
use super::{
    addr_offset, intern_in, load_linear_pooled, load_scalar, rt_member, store_scalar,
};

/// Returns `true` if `info` is a 1-byte unsigned `Direct` enum at offset 0 whose discriminants
/// are sequential `0..variants.len()`.
pub(super) fn is_simple_u8_direct_enum(info: &TypeInfo) -> Option<&[VariantLayout]> {
    let TypeKind::Enum {
        byte_layout: EnumByteLayout::Direct { tag_offset: 0, tag_size: 1, tag_signed: false },
        variants,
        ..
    } = &info.kind
    else {
        return None;
    };
    is_indexed(variants).then_some(variants.as_slice())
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
        let names = variant_names(vs, &mut intern_in(pool));
        return jsast::index(names, jsast::index(rt_member("U8"), addr));
    }
    if !fieldless
        && let Some(vs) = is_simple_u8_direct_enum(info)
        && vs.iter().all(|v| v.fields.iter().all(|f| types.get(f.ty).is_some_and(|fi| fi.is_zst)))
    {
        if int_tags {
            return jsast::object_of(vec![(tk, jsast::index(rt_member("U8"), addr))]);
        }
        let names = variant_names(vs, &mut intern_in(pool));
        return jsast::object_of(vec![(tk, jsast::index(names, jsast::index(rt_member("U8"), addr)))]);
    }
    if !fieldless
        && let Some(niche) = scalar_niche_enum(types, ty)
        && let Some(meta) = scalar_niche_meta(types, &niche, &mut intern_in(pool.as_deref_mut()))
    {
        let mut args = Vec::with_capacity(1 + meta.len());
        args.push(addr);
        args.extend(meta);
        return jsast::rt_call("lin_load_niche", args);
    }
    let a = jsast::id("$a");
    let mut build_variant = |idx: usize, v: &VariantLayout| -> Expr {
        let tag = crate::value::tag_literal(&v.name, idx as u32);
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
    let Some(of) = info.kind.tagged() else { return jsast::undefined() };
    let discr = load_discriminant(of, a.clone());
    let mut expr = variants.first().map(|v| build_variant(0, v)).unwrap_or_else(jsast::undefined);
    for (idx, v) in variants.iter().enumerate().skip(1) {
        let cond = jsast::binary(BinOp::StrictEq, discr.clone(), of.discr.literal(v.discr));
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
        && let Some(meta) = scalar_niche_meta(types, &niche, &mut intern_in(pool.as_deref_mut()))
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
    let names = variant_names(variants, &mut intern_in(pool));
    let tag_val = if *fieldless { value.clone() } else { jsast::member(value.clone(), "TAG") };
    let idx_expr = jsast::method_call(names, "indexOf", vec![tag_val]);
    Some(vec![jsast::assign_stmt(jsast::index(rt_member("U8"), addr.clone()), idx_expr)])
}

/// The discriminant of the enum or coroutine in linear memory at `addr`, as an integer of its own
/// type.
pub(in crate::lower) fn load_discriminant(of: Tagged<'_>, addr: Expr) -> Expr {
    match of.byte_layout {
        EnumByteLayout::Empty => of.discr.literal(0),
        EnumByteLayout::Single { variant } => {
            of.discr.literal(of.variants.get(*variant as usize).map_or(0, |variant| variant.discr))
        }
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed } => {
            let tag = Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed };
            // A tag may be wider than the discriminants to fill up the space before a field. They
            // are its lowest bits.
            let stored = if tag.bits > of.discr.bits { of.discr } else { tag };
            let value = load_scalar(stored.into(), addr_offset(addr, *tag_offset));
            numeric::resize(stored, of.discr, value)
        }
        EnumByteLayout::Niche {
            tag_offset,
            tag_size,
            untagged_variant,
            niche_start,
            niche_end,
            niche_value_start,
        } => {
            let tag = addr_offset(addr, *tag_offset);
            let count = *niche_end - *niche_start;
            let Niche { is_inside, distance } =
                niche(&tag, u16::from(*tag_size) * 8, *niche_value_start, count);
            let variant = match count {
                0 => jsast::num(*niche_start),
                _ => jsast::binary(BinOp::Add, distance, jsast::num(*niche_start)),
            };
            jsast::cond(is_inside, variant, jsast::num(*untagged_variant))
        }
    }
}

/// Where a tag is in a range of niche values.
struct Niche {
    is_inside: Expr,
    /// From the first value of the range, as a number. Good for nothing if the tag is outside.
    distance: Expr,
}

/// The unsigned `bits` wide tag at address `tag`, seen from the `count` values after `first`.
fn niche(tag: &Expr, bits: u16, first: u128, count: u32) -> Niche {
    let load = |bits, at| {
        load_scalar(Int { bits, signed: false }.into(), addr_offset(tag.clone(), at))
    };
    let within = |distance: &Expr| {
        jsast::binary(BinOp::Le, distance.clone(), jsast::num(count))
    };
    let low = first as u32;
    if bits > 32 && low.checked_add(count).is_none() {
        // The values do not even agree in the upper words.
        let int = Int { bits, signed: false };
        let distance = jsast::binary(BinOp::Sub, load(bits, 0), int.literal(first));
        let distance = jsast::to_number(int.wrap(distance));
        return Niche { is_inside: within(&distance), distance };
    }
    let is_word = |at: u32, value: u32| {
        jsast::binary(BinOp::StrictEq, load(bits.min(32), at), jsast::num(value))
    };
    let distance = jsast::binary(BinOp::Sub, load(bits.min(32), 0), jsast::num(low));
    let distance = Int { bits: bits.min(32), signed: false }.wrap(distance);
    let lowest = if count == 0 { is_word(0, low) } else { within(&distance) };
    let is_inside = (4..u32::from(bits / 8)).step_by(4).fold(lowest, |lower, at| {
        jsast::binary(BinOp::And, lower, is_word(at, (first >> (at * 8)) as u32))
    });
    Niche { is_inside, distance }
}

/// Puts the enum or coroutine in linear memory at `addr` into `variant`, if that takes a tag.
pub(in crate::lower) fn store_discriminant(
    of: Tagged<'_>,
    addr: Expr,
    variant: u32,
) -> Option<Stmt> {
    let (offset, tag, value) = match of.byte_layout {
        EnumByteLayout::Empty | EnumByteLayout::Single { .. } => return None,
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed } => {
            let tag = Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed };
            // Of a signed one, all bits of a wider tag count.
            (*tag_offset, tag, of.discr.value(of.variants.get(variant as usize)?.discr) as u128)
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
            let tag = Int { bits: u16::from(*tag_size) * 8, signed: false };
            let distance = u128::from(variant - *niche_start);
            (*tag_offset, tag, niche_value_start.wrapping_add(distance))
        }
    };
    Some(store_scalar(tag.into(), addr_offset(addr, offset), tag.literal(value)))
}
