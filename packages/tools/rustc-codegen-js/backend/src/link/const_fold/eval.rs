//! Constant-value lattice and scalar expression evaluation for link-time `IrFn` folding.

use std::collections::HashMap;

use crate::ir::body::*;
use crate::ir::types::{EnumByteLayout, EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::JsName;

use super::escape::{AliasState, is_valid_bool_deref};

const MAX_INT_SET: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ConstVal {
    Bool(bool),
    IntSet { bits: u16, signed: bool, vals: Vec<u128> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Lattice {
    Bottom,
    Known(ConstVal),
    Top,
}

impl Lattice {
    pub(super) fn join(&self, other: &Self) -> Self {
        match (self, other) {
            (Lattice::Bottom, x) | (x, Lattice::Bottom) => x.clone(),
            (Lattice::Top, _) | (_, Lattice::Top) => Lattice::Top,
            (Lattice::Known(a), Lattice::Known(b)) => match join_const(a, b) {
                Some(v) => Lattice::Known(v),
                None => Lattice::Top,
            },
        }
    }
}

fn join_const(a: &ConstVal, b: &ConstVal) -> Option<ConstVal> {
    match (a, b) {
        (ConstVal::Bool(x), ConstVal::Bool(y)) if x == y => Some(ConstVal::Bool(*x)),
        (
            ConstVal::IntSet { bits: b1, signed: s1, vals: v1 },
            ConstVal::IntSet { bits: b2, signed: s2, vals: v2 },
        ) if b1 == b2 && s1 == s2 => {
            let mut merged = v1.clone();
            for &v in v2 {
                if !merged.contains(&v) {
                    if merged.len() >= MAX_INT_SET {
                        return None;
                    }
                    merged.push(v);
                }
            }
            merged.sort_unstable();
            Some(ConstVal::IntSet { bits: *b1, signed: *s1, vals: merged })
        }
        _ => None,
    }
}

pub(super) fn eval_const_simple(c: &IrConst, types: &TypeTable) -> Option<ConstVal> {
    match c {
        IrConst::Bool(b) => Some(ConstVal::Bool(*b)),
        IrConst::Int { bits, signed, value } => Some(ConstVal::IntSet {
            bits: *bits,
            signed: *signed,
            vals: vec![mask_bits(*value, *bits)],
        }),
        IrConst::RawAlloc { bytes, relocs, ty } if relocs.is_empty() && !bytes.is_empty() && bytes.len() <= 16 => {
            decode_scalar_raw_alloc(bytes, *ty, types)
        }
        _ => None,
    }
}

fn decode_scalar_raw_alloc(bytes: &[u8], mut ty: TypeId, types: &TypeTable) -> Option<ConstVal> {
    for _ in 0..8 {
        let info = types.get(ty)?;
        match &info.kind {
            TypeKind::Scalar(ScalarKind::Bool) if bytes.len() == 1 && bytes[0] <= 1 => {
                return Some(ConstVal::Bool(bytes[0] != 0));
            }
            TypeKind::Scalar(ScalarKind::Int { bits, signed })
                if usize::from(*bits) == bytes.len() * 8 =>
            {
                let mut val = 0u128;
                for (i, &b) in bytes.iter().enumerate() {
                    val |= u128::from(b) << (i * 8);
                }
                return Some(ConstVal::IntSet {
                    bits: *bits,
                    signed: *signed,
                    vals: vec![mask_bits(val, *bits)],
                });
            }
            TypeKind::Enum { js_repr: EnumJsRepr::Number, byte_layout, .. }
                if info.size as usize == bytes.len() =>
            {
                let signed = matches!(
                    byte_layout,
                    EnumByteLayout::Direct { tag_signed: true, .. }
                );
                let bits = (info.size * 8) as u16;
                let mut val = 0u128;
                for (i, &b) in bytes.iter().enumerate() {
                    val |= u128::from(b) << (i * 8);
                }
                return Some(ConstVal::IntSet {
                    bits,
                    signed,
                    vals: vec![mask_bits(val, bits)],
                });
            }
            TypeKind::Struct { fields, transparent_field, .. } => {
                if let Some(idx) = transparent_field {
                    ty = fields.get(*idx)?.ty;
                    continue;
                }
                let mut live =
                    fields.iter().filter(|f| types.get(f.ty).is_some_and(|fi| !fi.is_zst));
                let first = live.next()?;
                if live.next().is_some() || first.offset != 0 {
                    return None;
                }
                ty = first.ty;
            }
            _ => return None,
        }
    }
    None
}

fn single_live_struct_field(ty: TypeId, types: &TypeTable) -> Option<(usize, TypeId)> {
    let info = types.get(ty)?;
    let TypeKind::Struct { fields, transparent_field, .. } = &info.kind else {
        return None;
    };
    if let Some(idx) = transparent_field {
        let f = fields.get(*idx)?;
        return Some((*idx, f.ty));
    }
    let mut live = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| types.get(f.ty).is_some_and(|fi| !fi.is_zst));
    let (idx, first) = live.next()?;
    if live.next().is_some() || first.offset != 0 {
        return None;
    }
    Some((idx, first.ty))
}

pub(super) fn eval_rvalue_simple(
    rv: &IrRvalue,
    locals: &[IrLocal],
    env: &HashMap<u32, ConstVal>,
    types: &TypeTable,
) -> Option<ConstVal> {
    let op_val = |op: &IrOperand| -> Option<ConstVal> {
        match op {
            IrOperand::Const(c) => eval_const_simple(c, types),
            IrOperand::Copy(p) | IrOperand::Move(p)
                if p.projections.is_empty() || is_single_field0_chain(locals, types, p) =>
            {
                env.get(&p.local).cloned()
            }
            _ => None,
        }
    };
    match rv {
        IrRvalue::Use(op) => op_val(op),
        IrRvalue::Aggregate { kind: IrAggregateKind::Enum { variant }, operands, ty }
            if operands.is_empty() =>
        {
            eval_number_enum_variant(*ty, *variant, types)
        }
        IrRvalue::Aggregate { kind: IrAggregateKind::Struct, operands, ty } => {
            let (idx, _) = single_live_struct_field(*ty, types)?;
            op_val(operands.get(idx)?)
        }
        IrRvalue::UnaryOp { op: IrUnOp::Not, operand, .. } => match op_val(operand)? {
            ConstVal::Bool(b) => Some(ConstVal::Bool(!b)),
            ConstVal::IntSet { bits, signed, vals } => Some(ConstVal::IntSet {
                bits,
                signed,
                vals: vals.into_iter().map(|v| mask_bits(!v, bits)).collect(),
            }),
        },
        IrRvalue::Cast { kind: IrCastKind::IntToInt, operand, to_ty, .. } => {
            eval_int_to_int_cast(&op_val(operand)?, *to_ty, types)
        }
        IrRvalue::Discriminant { place, ty }
            if place.projections.is_empty()
                && matches!(
                    types.get(*ty).map(|i| &i.kind),
                    Some(TypeKind::Enum { js_repr: EnumJsRepr::Number, .. })
                ) =>
        {
            env.get(&place.local).cloned()
        }
        IrRvalue::BinaryOp { op, lhs, rhs, .. } => eval_binop(*op, &op_val(lhs)?, &op_val(rhs)?),
        _ => None,
    }
}

pub(super) fn eval_int_to_int_cast(
    val: &ConstVal,
    to_ty: TypeId,
    types: &TypeTable,
) -> Option<ConstVal> {
    let ConstVal::IntSet { bits: src_bits, signed: src_signed, vals } = val else {
        return None;
    };
    let TypeKind::Scalar(ScalarKind::Int { bits: dst_bits, signed: dst_signed }) =
        &types.get(to_ty)?.kind
    else {
        return None;
    };
    let mut out = Vec::with_capacity(vals.len());
    for &v in vals {
        let extended = if *src_signed {
            sign_extend(v, *src_bits) as u128
        } else {
            mask_bits(v, *src_bits)
        };
        let cast = mask_bits(extended, *dst_bits);
        if !out.contains(&cast) {
            out.push(cast);
        }
    }
    out.sort_unstable();
    Some(ConstVal::IntSet { bits: *dst_bits, signed: *dst_signed, vals: out })
}

fn eval_number_enum_variant(ty: TypeId, variant: u32, types: &TypeTable) -> Option<ConstVal> {
    let info = types.get(ty)?;
    let TypeKind::Enum { js_repr: EnumJsRepr::Number, byte_layout, .. } = &info.kind else {
        return None;
    };
    let bits = (info.size * 8) as u16;
    if bits == 0 || bits > 128 {
        return None;
    }
    let (signed, discr) = match byte_layout {
        EnumByteLayout::Direct { tag_signed, discriminants, .. } => {
            let d = discriminants
                .iter()
                .find(|(v, _)| *v == variant)
                .map(|(_, d)| *d)?;
            (*tag_signed, d)
        }
        EnumByteLayout::Single { .. } => (false, u128::from(variant)),
        _ => return None,
    };
    Some(ConstVal::IntSet { bits, signed, vals: vec![mask_bits(discr, bits)] })
}

pub(super) fn eval_operand_lattice(
    locals: &[IrLocal],
    types: &TypeTable,
    op: &IrOperand,
    state: &[Lattice],
    aliases: &HashMap<u32, AliasState>,
    bool_statics: &HashMap<JsName, bool>,
) -> Lattice {
    match op {
        IrOperand::Const(c) => eval_const_simple(c, types).map_or(Lattice::Top, Lattice::Known),
        IrOperand::Copy(p) | IrOperand::Move(p) => {
            if p.projections.is_empty() || is_single_field0_chain(locals, types, p) {
                state.get(p.local as usize).cloned().unwrap_or(Lattice::Top)
            } else if let Some(AliasState::Static(s)) = aliases.get(&p.local)
                && let Some(&b) = bool_statics.get(s)
                && is_valid_bool_deref(locals, types, p)
            {
                Lattice::Known(ConstVal::Bool(b))
            } else {
                Lattice::Top
            }
        }
    }
}

fn is_single_field0_chain(locals: &[IrLocal], types: &TypeTable, place: &IrPlace) -> bool {
    let Some(mut cur) = locals.get(place.local as usize).map(|l| l.ty) else { return false };
    for elem in &place.projections {
        let IrPlaceElem::Field { index, ty } = elem else { return false };
        let Some(info) = types.get(cur) else { return false };
        let ok = match &info.kind {
            TypeKind::Struct { fields, transparent_field, .. } => {
                transparent_field == &Some(*index as usize)
                    || (fields.get(*index as usize).is_some_and(|f| f.offset == 0)
                        && fields
                            .iter()
                            .filter(|f| types.get(f.ty).is_some_and(|fi| !fi.is_zst))
                            .count()
                            == 1)
            }
            _ => false,
        };
        if !ok {
            return false;
        }
        cur = *ty;
    }
    true
}

pub(super) fn eval_rvalue_lattice(
    locals: &[IrLocal],
    types: &TypeTable,
    rv: &IrRvalue,
    state: &[Lattice],
    aliases: &HashMap<u32, AliasState>,
    bool_statics: &HashMap<JsName, bool>,
) -> Lattice {
    match rv {
        IrRvalue::Use(op) => eval_operand_lattice(locals, types, op, state, aliases, bool_statics),
        IrRvalue::UnaryOp { op: IrUnOp::Not, operand, .. } => {
            match eval_operand_lattice(locals, types, operand, state, aliases, bool_statics) {
                Lattice::Known(ConstVal::Bool(b)) => Lattice::Known(ConstVal::Bool(!b)),
                Lattice::Known(ConstVal::IntSet { bits, signed, vals }) => {
                    Lattice::Known(ConstVal::IntSet {
                        bits,
                        signed,
                        vals: vals.into_iter().map(|v| mask_bits(!v, bits)).collect(),
                    })
                }
                _ => Lattice::Top,
            }
        }
        IrRvalue::BinaryOp { op, lhs, rhs, .. } => {
            let l = eval_operand_lattice(locals, types, lhs, state, aliases, bool_statics);
            let r = eval_operand_lattice(locals, types, rhs, state, aliases, bool_statics);
            match (l, r) {
                (Lattice::Known(a), Lattice::Known(b)) => {
                    eval_binop(*op, &a, &b).map_or(Lattice::Top, Lattice::Known)
                }
                _ => Lattice::Top,
            }
        }
        IrRvalue::Aggregate { kind: IrAggregateKind::Enum { variant }, operands, ty }
            if operands.is_empty() =>
        {
            eval_number_enum_variant(*ty, *variant, types).map_or(Lattice::Top, Lattice::Known)
        }
        IrRvalue::Aggregate { kind: IrAggregateKind::Struct, operands, ty } => {
            if let Some((idx, _)) = single_live_struct_field(*ty, types)
                && let Some(op) = operands.get(idx)
            {
                eval_operand_lattice(locals, types, op, state, aliases, bool_statics)
            } else {
                Lattice::Top
            }
        }
        IrRvalue::Discriminant { place, ty }
            if place.projections.is_empty()
                && matches!(
                    types.get(*ty).map(|i| &i.kind),
                    Some(TypeKind::Enum { js_repr: EnumJsRepr::Number, .. })
                ) =>
        {
            state.get(place.local as usize).cloned().unwrap_or(Lattice::Top)
        }
        IrRvalue::Cast { kind: IrCastKind::IntToInt, operand, to_ty, .. } => {
            let Lattice::Known(val) =
                eval_operand_lattice(locals, types, operand, state, aliases, bool_statics)
            else {
                return Lattice::Top;
            };
            eval_int_to_int_cast(&val, *to_ty, types).map_or(Lattice::Top, Lattice::Known)
        }
        _ => Lattice::Top,
    }
}

fn eval_binop(op: IrBinOp, a: &ConstVal, b: &ConstVal) -> Option<ConstVal> {
    match (a, b) {
        (ConstVal::Bool(x), ConstVal::Bool(y)) => match op {
            IrBinOp::Eq => Some(ConstVal::Bool(x == y)),
            IrBinOp::Ne => Some(ConstVal::Bool(x != y)),
            IrBinOp::BitAnd => Some(ConstVal::Bool(*x & *y)),
            IrBinOp::BitOr => Some(ConstVal::Bool(*x | *y)),
            IrBinOp::BitXor => Some(ConstVal::Bool(*x ^ *y)),
            _ => None,
        },
        (
            ConstVal::IntSet { bits, signed, vals: va },
            ConstVal::IntSet { bits: b2, vals: vb, .. },
        ) => match op {
            IrBinOp::Eq | IrBinOp::Ne | IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge => {
                if *bits != *b2 {
                    return None;
                }
                let mut seen: Option<bool> = None;
                for &x in va {
                    for &y in vb {
                        let res = cmp_int(op, x, y, *bits, *signed)?;
                        if let Some(prev) = seen {
                            if prev != res {
                                return None;
                            }
                        } else {
                            seen = Some(res);
                        }
                    }
                }
                seen.map(ConstVal::Bool)
            }
            IrBinOp::BitAnd
            | IrBinOp::BitOr
            | IrBinOp::BitXor
            | IrBinOp::Shl
            | IrBinOp::ShlUnchecked
            | IrBinOp::Shr
            | IrBinOp::ShrUnchecked
            | IrBinOp::Add
            | IrBinOp::Sub
            | IrBinOp::Mul => {
                let mut out = Vec::new();
                for &x in va {
                    for &y in vb {
                        let res = arith_int(op, x, y, *bits, *signed)?;
                        if !out.contains(&res) {
                            if out.len() >= MAX_INT_SET {
                                return None;
                            }
                            out.push(res);
                        }
                    }
                }
                out.sort_unstable();
                Some(ConstVal::IntSet { bits: *bits, signed: *signed, vals: out })
            }
            _ => None,
        },
        _ => None,
    }
}

fn mask_bits(v: u128, bits: u16) -> u128 {
    if bits >= 128 { v } else { v & ((1u128 << bits) - 1) }
}

fn sign_extend(v: u128, bits: u16) -> i128 {
    if bits == 0 || bits >= 128 {
        return v as i128;
    }
    let shift = 128 - u32::from(bits);
    ((v as i128) << shift) >> shift
}

fn cmp_int(op: IrBinOp, x: u128, y: u128, bits: u16, signed: bool) -> Option<bool> {
    if signed {
        let sx = sign_extend(x, bits);
        let sy = sign_extend(y, bits);
        Some(match op {
            IrBinOp::Eq => sx == sy,
            IrBinOp::Ne => sx != sy,
            IrBinOp::Lt => sx < sy,
            IrBinOp::Le => sx <= sy,
            IrBinOp::Gt => sx > sy,
            IrBinOp::Ge => sx >= sy,
            _ => return None,
        })
    } else {
        let ux = mask_bits(x, bits);
        let uy = mask_bits(y, bits);
        Some(match op {
            IrBinOp::Eq => ux == uy,
            IrBinOp::Ne => ux != uy,
            IrBinOp::Lt => ux < uy,
            IrBinOp::Le => ux <= uy,
            IrBinOp::Gt => ux > uy,
            IrBinOp::Ge => ux >= uy,
            _ => return None,
        })
    }
}

fn arith_int(op: IrBinOp, x: u128, y: u128, bits: u16, signed: bool) -> Option<u128> {
    let ux = mask_bits(x, bits);
    let uy = mask_bits(y, bits);
    let shift_mask = u32::from(bits.saturating_sub(1));
    let res = match op {
        IrBinOp::BitAnd => ux & uy,
        IrBinOp::BitOr => ux | uy,
        IrBinOp::BitXor => ux ^ uy,
        IrBinOp::Shl | IrBinOp::ShlUnchecked => ux.wrapping_shl((y as u32) & shift_mask),
        IrBinOp::Shr | IrBinOp::ShrUnchecked => {
            let sh = (y as u32) & shift_mask;
            if signed { (sign_extend(ux, bits) >> sh) as u128 } else { ux >> sh }
        }
        IrBinOp::Add => ux.wrapping_add(uy),
        IrBinOp::Sub => ux.wrapping_sub(uy),
        IrBinOp::Mul => ux.wrapping_mul(uy),
        _ => return None,
    };
    Some(mask_bits(res, bits))
}

pub(super) fn single_const_for_local(
    locals: &[IrLocal],
    types: &TypeTable,
    local: u32,
    lat: Option<&Lattice>,
) -> Option<IrConst> {
    let orig_ty = locals.get(local as usize)?.ty;
    let orig_info = types.get(orig_ty)?;
    let val = match lat? {
        Lattice::Known(v) => v,
        _ => return None,
    };
    match (val, &orig_info.kind) {
        (ConstVal::Bool(b), TypeKind::Scalar(ScalarKind::Bool)) => {
            return Some(IrConst::Bool(*b));
        }
        (
            ConstVal::IntSet { bits, signed, vals },
            TypeKind::Scalar(ScalarKind::Int { bits: tb, signed: ts }),
        ) if vals.len() == 1 && bits == tb && signed == ts => {
            return Some(IrConst::Int { bits: *bits, signed: *signed, value: vals[0] });
        }
        _ => {}
    }
    // Single-live-field newtype struct (e.g. `EventSet<E>(u32, PhantomData<fn() -> E>)`):
    // peel to the inner scalar and materialize an exact little-endian `RawAlloc`.
    let size = orig_info.size as usize;
    if size == 0 || size > 16 {
        return None;
    }
    let mut cur = orig_ty;
    let mut peeled = false;
    for _ in 0..8 {
        if let Some((_, next)) = single_live_struct_field(cur, types) {
            cur = next;
            peeled = true;
        } else {
            break;
        }
    }
    if !peeled {
        return None;
    }
    let inner = types.get(cur)?;
    let bytes = match (val, &inner.kind) {
        (ConstVal::Bool(b), TypeKind::Scalar(ScalarKind::Bool)) if size == 1 => {
            vec![u8::from(*b)]
        }
        (
            ConstVal::IntSet { bits, signed, vals },
            TypeKind::Scalar(ScalarKind::Int { bits: tb, signed: ts }),
        ) if vals.len() == 1
            && bits == tb
            && signed == ts
            && usize::from(*bits) == size * 8 =>
        {
            vals[0].to_le_bytes()[..size].to_vec()
        }
        _ => return None,
    };
    Some(IrConst::RawAlloc { bytes, relocs: Vec::new(), ty: orig_ty })
}

pub(super) fn resolve_switch_target(
    discr: &Lattice,
    targets: &[(u128, u32)],
    otherwise: u32,
) -> Option<u32> {
    let target_for = |val: u128| {
        targets.iter().find(|(v, _)| *v == val).map_or(otherwise, |(_, bb)| *bb)
    };
    match discr {
        Lattice::Known(ConstVal::Bool(b)) => Some(target_for(u128::from(*b))),
        Lattice::Known(ConstVal::IntSet { vals, .. }) if !vals.is_empty() => {
            let first = target_for(vals[0]);
            vals.iter().all(|&v| target_for(v) == first).then_some(first)
        }
        _ => None,
    }
}
