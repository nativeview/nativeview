//! Scalars: which of rustc's types are numbers, and the literals of their values.

use super::*;
use crate::ir::types::{Int, ScalarKind};

/// `ty` as a scalar. A function pointer is one, any other pointer is not.
pub(crate) fn scalar_kind<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<ScalarKind> {
    let int = |bits: Option<u64>, signed| {
        let bits = bits.unwrap_or_else(|| tcx.data_layout.pointer_size().bits());
        ScalarKind::Int(Int { bits: bits as u16, signed })
    };
    Some(match ty.kind() {
        ty::Bool => ScalarKind::Bool,
        ty::Char => ScalarKind::Char,
        ty::Int(ty) => int(ty.bit_width(), true),
        ty::Uint(ty) => int(ty.bit_width(), false),
        ty::Float(ty) => ScalarKind::Float { bits: ty.bit_width() as u16 },
        ty::FnPtr(..) => ScalarKind::FnPtr,
        _ => return None,
    })
}

pub(crate) fn int_of<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<Int> {
    scalar_kind(tcx, ty)?.int()
}

/// The literal of a bit pattern of the integer type `ty`, or `None` if it is not one.
pub(crate) fn int_literal<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, raw: u128) -> Option<Expr> {
    Some(int_of(tcx, ty)?.literal(raw))
}
