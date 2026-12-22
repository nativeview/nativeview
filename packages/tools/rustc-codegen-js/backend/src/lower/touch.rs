//! Reachability check for link-time hybrid lowering: decides whether an [`IrItem`] touches any
//! type in [`ByteSet`].

use std::collections::HashSet;

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind, TypeTable};

/// Collects unsized-tail struct types (e.g. `RcInner<dyn Trait>`, `ArcInner<dyn Trait>`,
/// `RcInner<[T]>`) that are produced by an `IrCastKind::Unsize` coercion from a `ByteSet`
/// pointee. Even though the unsized-tail struct itself is outside `ByteSet`, any function
/// dereferencing it (such as `Rc::<dyn Trait>::drop`, `drop_slow`, or `clone`) may receive a
/// linear-memory address at runtime and must therefore be lowered by Pass 2 in dual mode.
pub(crate) fn collect_linear_unsized_targets(
    ir: &IrItem,
    types: &TypeTable,
    byte_set: &ByteSet,
    out: &mut HashSet<TypeId>,
) {
    let IrItem::Fn(f) = ir else { return };
    for block in &f.blocks {
        for stmt in &block.stmts {
            if let IrStmt::Assign {
                rvalue: IrRvalue::Cast { kind: IrCastKind::Unsize { .. }, from_ty, to_ty, .. },
                ..
            } = stmt
                && let Some(from_p) = super::cast::smart_ptr_pointee(types, *from_ty)
                && let Some(to_p) = super::cast::smart_ptr_pointee(types, *to_ty)
                && byte_set.contains(from_p)
                && !byte_set.contains(to_p)
                && matches!(
                    types.get(to_p).map(|i| &i.kind),
                    Some(TypeKind::Struct { unsized_tail: Some(_), .. })
                )
            {
                out.insert(to_p);
            }
        }
    }
}

/// Collects `ByteSeed::PtrCast` seeds for `as_chunks`-style slice/element-to-array pointer casts
/// (`*const [T]` / `*const T` -> `*const [T; N]`) only when the source slice or element type is
/// already byte-backed in `byte_set`. Object-model slices cast to byte-backed scalar arrays are
/// handled directly by `lower/cast.rs` via `__rt.lin_array_view` without seeding `ByteSet`.
pub(crate) fn collect_chunk_cast_seeds(
    ir: &IrItem,
    types: &TypeTable,
    byte_set: &ByteSet,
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
                if from_elem == *arr_elem
                    && (byte_set.contains(*from_p) || byte_set.contains(*arr_elem))
                    && !byte_set.contains(*to_p)
                {
                    out.push(crate::ir::ByteSeed::PtrCast { from: *from_p, to: *to_p });
                }
            }
        }
    }
}

/// Whether `ir` mentions any non-scalar type in `byte_set`, any pointer to a type in `byte_set`,
/// or any pointer to an unsized-tail struct in `linear_unsized`.
pub(crate) fn touches_byte_set(
    ir: &IrItem,
    types: &TypeTable,
    byte_set: &ByteSet,
    linear_unsized: &HashSet<TypeId>,
) -> bool {
    if byte_set.is_empty() && linear_unsized.is_empty() {
        return false;
    }
    let hit = |mut ty: TypeId| {
        for _ in 0..8 {
            let Some(info) = types.get(ty) else { return false };
            if byte_set.contains(ty) || linear_unsized.contains(&ty) {
                return true;
            }
            match &info.kind {
                TypeKind::Ptr { pointee, .. } => {
                    return byte_set.contains(*pointee) || linear_unsized.contains(pointee);
                }
                TypeKind::Scalar(_) => return false,
                TypeKind::Struct { fields, transparent_field: Some(idx), .. }
                | TypeKind::Union { fields, transparent_field: Some(idx) } => {
                    if let Some(f) = fields.get(*idx) {
                        ty = f.ty;
                    } else {
                        return false;
                    }
                }
                _ => return false,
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
                IrCallee::Intrinsic { type_args, .. } | IrCallee::Marker { type_args, .. } => {
                    type_args.iter().copied().any(hit)
                }
                IrCallee::Indirect(op) => operand_hits(op, hit),
                _ => false,
            };
            callee_hit || args.iter().any(|a| operand_hits(a, hit)) || place_hits(dest, hit)
        }
        _ => false,
    }
}

/// Collects vtable item names referenced by `IrCastKind::Unsize` and drop-glue callees invoked by
/// a hybrid-lowered function. Both may receive a raw linear address (e.g. an unsized `self` or a
/// field offset inside a linear `ArcInner`/`Struct`) even when the concrete pointee stays out of
/// `ByteSet` (such as `Box<dyn Trait>`), so they must be lowered by Pass 2.
pub(crate) fn collect_hybrid_callees(
    ir: &IrItem,
    vtables_out: &mut Vec<crate::item::JsName>,
    forced_out: &mut Vec<crate::item::JsName>,
) {
    let IrItem::Fn(func) = ir else { return };
    for blk in &func.blocks {
        for stmt in &blk.stmts {
            if let IrStmt::Assign {
                rvalue: IrRvalue::Cast { kind: IrCastKind::Unsize { vtable: Some(vt) }, .. },
                ..
            } = stmt
            {
                vtables_out.push(vt.clone());
            }
        }
        match &blk.term {
            IrTerm::Drop { drop_fn: Some(name), .. } => {
                forced_out.push(name.clone());
            }
            IrTerm::Call { callee: IrCallee::Direct(name), .. }
                if name.as_str().contains("drop_glue")
                    || name.as_str().contains("drop_in_place") =>
            {
                forced_out.push(name.clone());
            }
            _ => {}
        }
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
        let empty_bs = ByteSet::default();
        collect_chunk_cast_seeds(&ir, &types, &empty_bs, &mut seeds);
        assert!(seeds.is_empty(), "non-byte-backed source must not seed chunk casts");

        let bs_slice = crate::classify::classify_program(
            &types,
            &[ByteSeed::ByteIntrinsic { ty: slice_u32 }],
        );
        collect_chunk_cast_seeds(&ir, &types, &bs_slice, &mut seeds);
        assert_eq!(seeds, vec![ByteSeed::PtrCast { from: slice_u32, to: arr7_u32 }]);
    }

    #[test]
    fn collect_linear_unsized_targets_marks_rc_inner_dyn_when_unsized_from_byteset() {
        use crate::ir::types::FieldLayout;

        let mut types = TypeTable::default();
        let u32_ty = TypeId(1);
        let dyn_ty = TypeId(2);
        let concrete_inner = TypeId(3);
        let dyn_inner = TypeId(4);
        let ptr_concrete = TypeId(5);
        let ptr_dyn = TypeId(6);
        let rc_concrete = TypeId(7);
        let rc_dyn = TypeId(8);

        types.insert(u32_ty, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Scalar(ScalarKind::Int { bits: 32, signed: false }) });
        types.insert(dyn_ty, TypeInfo { size: 0, align: 1, is_sized: false, is_zst: false, is_indirect_js: true, kind: TypeKind::DynTrait });
        types.insert(concrete_inner, TypeInfo { size: 12, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Struct { fields: vec![FieldLayout { name: "strong".into(), ty: u32_ty, offset: 0 }], transparent_field: None, unsized_tail: None } });
        types.insert(dyn_inner, TypeInfo { size: 8, align: 4, is_sized: false, is_zst: false, is_indirect_js: true, kind: TypeKind::Struct { fields: vec![FieldLayout { name: "strong".into(), ty: u32_ty, offset: 0 }, FieldLayout { name: "value".into(), ty: dyn_ty, offset: 8 }], transparent_field: None, unsized_tail: Some(1) } });
        types.insert(ptr_concrete, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: concrete_inner, is_raw: true, is_mut: false } });
        types.insert(ptr_dyn, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: false, kind: TypeKind::Ptr { pointee: dyn_inner, is_raw: true, is_mut: false } });
        types.insert(rc_concrete, TypeInfo { size: 4, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Struct { fields: vec![FieldLayout { name: "ptr".into(), ty: ptr_concrete, offset: 0 }], transparent_field: None, unsized_tail: None } });
        types.insert(rc_dyn, TypeInfo { size: 8, align: 4, is_sized: true, is_zst: false, is_indirect_js: true, kind: TypeKind::Struct { fields: vec![FieldLayout { name: "ptr".into(), ty: ptr_dyn, offset: 0 }], transparent_field: None, unsized_tail: None } });

        let unsize_ir = IrItem::Fn(IrFn {
            arg_count: 1,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: rc_dyn, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "r".into(), ty: rc_concrete, is_param: true, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![IrBlock {
                stmts: vec![IrStmt::Assign {
                    place: IrPlace { local: 0, projections: vec![] },
                    rvalue: IrRvalue::Cast {
                        kind: IrCastKind::Unsize { vtable: None },
                        operand: IrOperand::Move(IrPlace { local: 1, projections: vec![] }),
                        from_ty: rc_concrete,
                        to_ty: rc_dyn,
                    },
                }],
                term: IrTerm::Return,
            }],
        });
        let drop_ir = IrItem::Fn(IrFn {
            arg_count: 1,
            tracks_caller: false,
            locals: vec![
                IrLocal { name: "_0".into(), ty: u32_ty, is_param: false, bare_borrowed: false, spread_arity: None },
                IrLocal { name: "p".into(), ty: ptr_dyn, is_param: true, bare_borrowed: false, spread_arity: None },
            ],
            blocks: vec![IrBlock { stmts: vec![], term: IrTerm::Return }],
        });

        let bs = crate::classify::classify_program(
            &types,
            &[ByteSeed::ByteIntrinsic { ty: concrete_inner }],
        );
        let mut linear_unsized = HashSet::new();
        collect_linear_unsized_targets(&unsize_ir, &types, &bs, &mut linear_unsized);
        assert!(linear_unsized.contains(&dyn_inner));
        assert!(!bs.contains(dyn_inner));
        assert!(touches_byte_set(&drop_ir, &types, &bs, &linear_unsized));
    }
}
