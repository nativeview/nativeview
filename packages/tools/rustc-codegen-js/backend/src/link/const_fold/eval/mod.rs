//! Constant-value lattice and scalar expression evaluation for link-time `IrFn` folding.

mod ops;

pub(super) use ops::{resolve_switch_target, single_const_for_local};

use std::collections::HashMap;

use crate::ir::body::*;
use crate::ir::types::{EnumByteLayout, EnumJsRepr, ScalarKind};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::JsName;

use super::escape::{AliasState, is_valid_bool_deref};
use ops::{eval_binop, mask_bits, sign_extend};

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
