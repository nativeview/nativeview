//! Reachability check for link-time hybrid lowering: decides whether an [`IrItem`] touches any
//! type in [`ByteSet`].

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind, TypeTable};

/// Collects `ByteSeed::PtrCast` seeds for `as_chunks`-style slice/element-to-array pointer casts
/// (`*const [T]` / `*const T` -> `*const [T; N]`) in hybrid programs so chunk iterators lower
/// with byte-stride arithmetic rather than falling back to Object-model `array_ref`.
pub(crate) fn collect_chunk_cast_seeds(
    ir: &IrItem,
    types: &TypeTable,
    out: &mut Vec<crate::ir::ByteSeed>,
) {
    let IrItem::Fn(f) = ir else { return };
    for block in &f.blocks {
        for stmt in &block.stmts {
            if let IrStmt::Assign {
                rvalue: IrRvalue::Cast { kind: IrCastKind::PtrToPtr, from_ty, to_ty, .. },
                ..
            } = stmt
                && let Some(TypeKind::Ptr { pointee: from_p, .. }) =
                    types.get(*from_ty).map(|i| &i.kind)
                && let Some(TypeKind::Ptr { pointee: to_p, .. }) =
                    types.get(*to_ty).map(|i| &i.kind)
                && let Some(TypeKind::Array { elem: arr_elem, .. }) =
                    types.get(*to_p).map(|i| &i.kind)
            {
                let from_elem = match types.get(*from_p).map(|i| &i.kind) {
                    Some(TypeKind::Slice(e)) => *e,
                    _ => *from_p,
                };
                if from_elem == *arr_elem {
                    out.push(crate::ir::ByteSeed::PtrCast { from: *from_p, to: *to_p });
                }
            }
        }
    }
}

/// Whether `ir` mentions any non-scalar type in `byte_set` or any pointer to a type in `byte_set`.
pub(crate) fn touches_byte_set(ir: &IrItem, types: &TypeTable, byte_set: &ByteSet) -> bool {
    if byte_set.is_empty() {
        return false;
    }
    let hit = |ty: TypeId| {
        if let Some(info) = types.get(ty) {
            match info.kind {
                TypeKind::Ptr { pointee, .. } => return byte_set.contains(pointee),
                TypeKind::Scalar(_) => return false,
                _ => return byte_set.contains(ty),
            }
        }
        false
    };
    match ir {
        IrItem::Static(s) => hit(s.ty),
        IrItem::Fn(f) => {
            if f.locals.iter().any(|l| hit(l.ty)) {
                return true;
            }
            for block in &f.blocks {
                for stmt in &block.stmts {
                    match stmt {
                        IrStmt::Assign { place, rvalue } => {
                            if place_hits(place, &hit) || rvalue_hits(rvalue, &hit) {
                                return true;
                            }
                        }
                        IrStmt::SetDiscriminant { place, ty, .. } => {
                            if place_hits(place, &hit) || hit(*ty) {
                                return true;
                            }
                        }
                        IrStmt::CopyNonOverlapping { src, dst, count, pointee } => {
                            if operand_hits(src, &hit)
                                || operand_hits(dst, &hit)
                                || operand_hits(count, &hit)
                                || hit(*pointee)
                            {
                                return true;
                            }
                        }
                        IrStmt::Loc(_) => {}
                    }
                }
                if term_hits(&block.term, &hit) {
                    return true;
                }
            }
            false
        }
    }
}

fn place_hits(place: &IrPlace, hit: &impl Fn(TypeId) -> bool) -> bool {
    place.projections.iter().any(|elem| match elem {
        IrPlaceElem::Field { ty, .. } | IrPlaceElem::OpaqueCast { ty } => hit(*ty),
        _ => false,
    })
}

fn operand_hits(op: &IrOperand, hit: &impl Fn(TypeId) -> bool) -> bool {
    match op {
        IrOperand::Copy(p) | IrOperand::Move(p) => place_hits(p, hit),
        IrOperand::Const(IrConst::RawAlloc { ty, .. } | IrConst::StaticRef { ty, .. }) => hit(*ty),
        IrOperand::Const(_) => false,
    }
}

fn rvalue_hits(rv: &IrRvalue, hit: &impl Fn(TypeId) -> bool) -> bool {
    match rv {
        IrRvalue::Use(op) => operand_hits(op, hit),
        IrRvalue::CopyForDeref(p)
        | IrRvalue::Ref { place: p, .. }
        | IrRvalue::RawPtr { place: p, .. }
        | IrRvalue::Reborrow { place: p } => place_hits(p, hit),
        IrRvalue::Cast { operand, from_ty, to_ty, .. } => {
            operand_hits(operand, hit) || hit(*from_ty) || hit(*to_ty)
        }
        IrRvalue::BinaryOp { lhs, rhs, lhs_ty, rhs_ty, res_ty, .. } => {
            operand_hits(lhs, hit)
                || operand_hits(rhs, hit)
                || hit(*lhs_ty)
                || hit(*rhs_ty)
                || hit(*res_ty)
        }
        IrRvalue::UnaryOp { operand, ty, .. } => operand_hits(operand, hit) || hit(*ty),
        IrRvalue::Discriminant { place, ty } => place_hits(place, hit) || hit(*ty),
        IrRvalue::Aggregate { operands, ty, .. } => {
            operands.iter().any(|o| operand_hits(o, hit)) || hit(*ty)
        }
        IrRvalue::Repeat { operand, elem_ty, .. } => operand_hits(operand, hit) || hit(*elem_ty),
        IrRvalue::Unsupported(_) => false,
    }
}

fn term_hits(term: &IrTerm, hit: &impl Fn(TypeId) -> bool) -> bool {
    match term {
        IrTerm::Drop { place, ty, .. } => place_hits(place, hit) || hit(*ty),
        IrTerm::SwitchInt { discr, discr_ty, .. } => operand_hits(discr, hit) || hit(*discr_ty),
        IrTerm::Assert { cond, .. } => operand_hits(cond, hit),
        IrTerm::Call { callee, args, dest, .. } => {
            let callee_hit = match callee {
                IrCallee::Intrinsic { type_args, .. } => type_args.iter().copied().any(hit),
                IrCallee::Indirect(op) => operand_hits(op, hit),
                _ => false,
            };
            callee_hit || args.iter().any(|a| operand_hits(a, hit)) || place_hits(dest, hit)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::types::ScalarKind;
    use crate::ir::{ByteSeed, TypeInfo};

    #[test]
    fn collect_chunk_cast_seeds_matches_slice_and_elem_to_array_casts() {
        let mut types = TypeTable::default();
        let unit = TypeId(0);
        let u32_ty = TypeId(1);
        let u8_ty = TypeId(2);
        let slice_u32 = TypeId(3);
        let arr7_u32 = TypeId(4);
        let ptr_slice_u32 = TypeId(5);
        let ptr_u32 = TypeId(6);
        let ptr_u8 = TypeId(7);
        let ptr_arr7_u32 = TypeId(8);
        types.insert(unit, TypeInfo { size: 0, align: 1, is_sized: true, is_zst: true, is_indirect_js: false, kind: TypeKind::Tuple { fields: vec![] } });
        types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
        types.insert(u8_ty, TypeInfo { size: 1, align: 1, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 8, signed: false }) });
        types.insert(slice_u32, TypeInfo { size: 0, align: 4, is_sized: false, is_zst: false, is_indirect_js: true, kind: TypeKind::Slice(u32_ty) });
        types.insert(arr7_u32, TypeInfo { size: 28, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Array { elem: u32_ty, len: 7 } });
        types.insert(ptr_slice_u32, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: slice_u32, is_mut: false, is_raw: true } });
        types.insert(ptr_u32, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u32_ty, is_mut: false, is_raw: true } });
        types.insert(ptr_u8, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: u8_ty, is_mut: false, is_raw: true } });
        types.insert(ptr_arr7_u32, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: arr7_u32, is_mut: false, is_raw: true } });

        let cast_stmt = |from_ty, to_ty| IrStmt::Assign {
            place: IrPlace { local: 0, projections: vec![] },
            rvalue: IrRvalue::Cast {
                kind: IrCastKind::PtrToPtr,
                operand: IrOperand::Copy(IrPlace { local: 0, projections: vec![] }),
                from_ty,
                to_ty,
            },
        };
        let ir = IrItem::Fn(IrFn {
            arg_count: 0,
            tracks_caller: false,
            locals: vec![IrLocal { name: "_0".into(), ty: unit, is_param: false, bare_borrowed: false, spread_arity: None }],
            blocks: vec![IrBlock {
                stmts: vec![
                    cast_stmt(ptr_slice_u32, ptr_arr7_u32),
                    cast_stmt(ptr_u32, ptr_arr7_u32),
                    cast_stmt(ptr_u8, ptr_arr7_u32),
                ],
                term: IrTerm::Return,
            }],
        });

        let mut seeds = Vec::new();
        collect_chunk_cast_seeds(&ir, &types, &mut seeds);
        assert_eq!(
            seeds,
            vec![
                ByteSeed::PtrCast { from: slice_u32, to: arr7_u32 },
                ByteSeed::PtrCast { from: u32_ty, to: arr7_u32 },
            ]
        );
    }
}
