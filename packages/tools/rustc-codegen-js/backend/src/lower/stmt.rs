//! Statement-level lowering and local-initialization helpers for the link-time hybrid lowerer.

use crate::ir::body::*;
use crate::ir::TypeKind;
use crate::jsast::{self, BinOp, Expr, Stmt};

use super::mem::is_linear_aggregate;
use super::{LowerCx, aggregate, cast, expr, operand, place};

pub(super) fn lower_block_stmts(cx: &LowerCx<'_>, block: &IrBlock) -> Vec<Stmt> {
    let mut out = Vec::new();
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Loc(_) => {}
            IrStmt::Assign { place, rvalue } => {
                if let IrRvalue::Repeat { operand, elem_ty, count } = rvalue {
                    let (mut pre, resolved, _) = place::resolve_place(cx, place);
                    if let place::ResolvedPlace::Linear { addr, .. } = resolved {
                        out.append(&mut pre);
                        out.extend(aggregate::fill_linear_repeat(
                            cx, addr, operand, *elem_ty, *count,
                        ));
                        continue;
                    }
                }
                if let IrRvalue::Aggregate { kind, operands, ty } = rvalue
                    && is_linear_aggregate(cx.types, cx.byte_set, *ty)
                    && can_init_aggregate_in_place(cx, place, operands)
                {
                    let (mut pre, resolved, _) = place::resolve_place(cx, place);
                    if let place::ResolvedPlace::Linear { addr, .. } = resolved {
                        out.append(&mut pre);
                        out.extend(aggregate::store_linear_aggregate(
                            cx, addr, kind, operands, *ty,
                        ));
                        continue;
                    }
                }
                let (mut pre, value) = expr::lower_rvalue(cx, rvalue);
                out.append(&mut pre);
                out.extend(place::write_place(cx, place, value));
            }
            IrStmt::SetDiscriminant { place, ty, variant } => {
                out.extend(place::lower_set_discriminant(cx, place, *ty, *variant));
            }
            IrStmt::CopyNonOverlapping { src, dst, count, pointee } => {
                let (mut p1, src_e) = operand::lower_operand(cx, src);
                let (mut p2, dst_e) = operand::lower_operand(cx, dst);
                let (mut p3, cnt_e) = operand::lower_operand(cx, count);
                out.append(&mut p1);
                out.append(&mut p2);
                out.append(&mut p3);
                if cx.byte_set.contains(*pointee) {
                    let stride = cx.type_size(*pointee);
                    let bytes = if stride <= 1 {
                        cnt_e
                    } else {
                        jsast::binary(BinOp::Mul, cnt_e, jsast::num(stride as f64))
                    };
                    out.push(jsast::expr_stmt(jsast::rt_call(
                        "lin_copy",
                        vec![dst_e, src_e, bytes],
                    )));
                } else {
                    let mut args = vec![dst_e, src_e, cnt_e];
                    let clone_arg = if cx.types.get(*pointee).is_some_and(|i| i.is_indirect_js) {
                        Some(jsast::member(jsast::id("__rt"), "shallow_copy"))
                    } else {
                        None
                    };
                    if cx.type_size(*pointee) > 1
                        && let Some(kind) = operand::scalar_slot_kind(cx.types, *pointee)
                    {
                        args.push(clone_arg.unwrap_or_else(jsast::undefined));
                        args.push(jsast::string(kind));
                    } else if let Some(c) = clone_arg {
                        args.push(c);
                    }
                    out.push(jsast::expr_stmt(jsast::rt_call("copy_nonoverlapping", args)));
                }
            }
        }
    }
    out
}

/// Whether `place = Aggregate(operands)` can initialize `place`'s linear slot directly without
/// risking aliasing any operand or re-evaluating a dynamic address expression.
fn can_init_aggregate_in_place(
    cx: &LowerCx<'_>,
    place: &IrPlace,
    operands: &[IrOperand],
) -> bool {
    if place.projections.iter().any(|p| {
        matches!(p, IrPlaceElem::Deref | IrPlaceElem::Index { .. } | IrPlaceElem::Subslice { .. })
    }) {
        return false;
    }
    let dst_local = place.local;
    let dst_borrowed = cx.local_info(dst_local).bare_borrowed;
    for op in operands {
        let (IrOperand::Copy(p) | IrOperand::Move(p)) = op else { continue };
        if p.local == dst_local {
            return false;
        }
        for elem in &p.projections {
            if matches!(elem, IrPlaceElem::Index { local } if *local == dst_local) {
                return false;
            }
            if dst_borrowed && matches!(elem, IrPlaceElem::Deref) {
                return false;
            }
        }
    }
    true
}

pub(super) fn collect_proj_written_locals(ir_fn: &IrFn) -> Vec<bool> {
    let mut flags = vec![false; ir_fn.locals.len()];
    let mut mark = |place: &IrPlace| {
        if !place.projections.is_empty()
            && !matches!(place.projections.first(), Some(IrPlaceElem::Deref))
            && let Some(slot) = flags.get_mut(place.local as usize)
        {
            *slot = true;
        }
    };
    for blk in &ir_fn.blocks {
        for stmt in &blk.stmts {
            if let IrStmt::Assign { place, .. } | IrStmt::SetDiscriminant { place, .. } = stmt {
                mark(place);
            }
        }
        if let IrTerm::Call { dest, .. } = &blk.term {
            mark(dest);
        }
    }
    flags
}

pub(super) fn js_local_init(cx: &LowerCx<'_>, idx: u32, proj_written: bool) -> Option<Expr> {
    if cx.is_js_boxed(idx) {
        return Some(jsast::array(Vec::new()));
    }
    if !proj_written {
        return None;
    }
    let ty = cast::peel_transparent(cx.types, cx.local_info(idx).ty);
    let info = cx.types.get(ty)?;
    if !info.is_indirect_js {
        return None;
    }
    match info.kind {
        TypeKind::Tuple { .. } | TypeKind::Array { .. } | TypeKind::Closure { .. } => {
            Some(jsast::array(Vec::new()))
        }
        TypeKind::Struct { .. } | TypeKind::Enum { .. } | TypeKind::Union { .. } => {
            Some(jsast::object(Vec::new()))
        }
        _ => None,
    }
}
