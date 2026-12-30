//! Constant binary-op evaluation, bit masking, constant materialization, and switch resolution.

use crate::ir::body::*;
use crate::ir::types::{Int, ScalarKind};
use crate::ir::{TypeKind, TypeTable};

use super::{ConstVal, Lattice, MAX_INT_SET, single_live_struct_field};

pub(super) fn eval_binop(op: IrBinOp, a: &ConstVal, b: &ConstVal) -> Option<ConstVal> {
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

pub(super) fn mask_bits(v: u128, bits: u16) -> u128 {
    if bits >= 128 { v } else { v & ((1u128 << bits) - 1) }
}

pub(super) fn sign_extend(v: u128, bits: u16) -> i128 {
    if bits == 0 || bits >= 128 {
        return v as i128;
    }
    let shift = 128 - u32::from(bits);
    ((v as i128) << shift) >> shift
}

fn cmp_ord<T: Ord>(op: IrBinOp, a: T, b: T) -> Option<bool> {
    Some(match op {
        IrBinOp::Eq => a == b,
        IrBinOp::Ne => a != b,
        IrBinOp::Lt => a < b,
        IrBinOp::Le => a <= b,
        IrBinOp::Gt => a > b,
        IrBinOp::Ge => a >= b,
        _ => return None,
    })
}

fn cmp_int(op: IrBinOp, x: u128, y: u128, bits: u16, signed: bool) -> Option<bool> {
    if signed {
        cmp_ord(op, sign_extend(x, bits), sign_extend(y, bits))
    } else {
        cmp_ord(op, mask_bits(x, bits), mask_bits(y, bits))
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

pub(in crate::link::const_fold) fn single_const_for_local(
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
            TypeKind::Scalar(ScalarKind::Int(Int { bits: tb, signed: ts })),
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
            TypeKind::Scalar(ScalarKind::Int(Int { bits: tb, signed: ts })),
        ) if vals.len() == 1
            && bits == tb
            && signed == ts
            && usize::from(*bits) == size * 8 =>
        {
            vals[0].to_le_bytes()[..size].to_vec()
        }
        _ => return None,
    };
    Some(IrConst::RawAlloc { bytes, unwritten: Vec::new(), relocs: Vec::new(), ty: orig_ty })
}

pub(in crate::link::const_fold) fn resolve_switch_target(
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
