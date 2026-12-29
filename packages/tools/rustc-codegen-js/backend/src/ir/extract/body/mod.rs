//! Extracting [`IrFn`] and [`IrStatic`] from `rustc_middle::mir::Body<'tcx>`.

mod term;

use rustc_hir::def_id::DefId;
use rustc_middle::mir::{
    self, AggregateKind, BasicBlock, Body, CastKind, ConstOperand, Operand, Place, PlaceElem,
    Rvalue, StatementKind, UnOp,
};
use rustc_middle::ty::adjustment::PointerCoercion;
use rustc_middle::ty::{self, Instance, Ty, TyCtxt, TypeFoldable};

use crate::body::uses::Uses;
use crate::cgu::CguCx;
use crate::ir::body::*;
use crate::names::LocalNames;
use crate::value::{self, typing_env};

use super::const_eval::{extract_alloc_bytes, extract_const_value};
use term::{map_binop, unsize_vtable_name};

/// Extracts a serializable [`IrFn`] from a monomorphized `Instance`.
pub(crate) fn extract_fn<'tcx>(cgu: &CguCx<'tcx>, instance: Instance<'tcx>) -> IrFn {
    let tcx = cgu.tcx;
    let mir = tcx.instance_mir(instance.def);
    let uses = Uses::of(tcx, instance, mir);
    let names = LocalNames::new(mir, cgu.opts.names);

    let mono = |ty: Ty<'tcx>| crate::base::monomorphize(tcx, instance, ty);

    let locals: Vec<IrLocal> = mir
        .local_decls
        .indices()
        .map(|local| {
            let ty = mono(mir.local_decls[local].ty);
            let is_param = local.as_usize() >= 1 && local.as_usize() <= mir.arg_count;
            let spread_arity = if mir.spread_arg == Some(local) {
                match ty.kind() {
                    ty::Tuple(elems) => Some(elems.len()),
                    _ => None,
                }
            } else {
                None
            };
            IrLocal {
                name: names.get(local).to_owned(),
                ty: cgu.intern_type(ty),
                is_param,
                spread_arity,
                bare_borrowed: uses.bare_borrowed(local),
            }
        })
        .collect();

    // Map non-cleanup MIR basic blocks to dense indices 0..N.
    let mut bb_map = vec![u32::MAX; mir.basic_blocks.len()];
    let mut live_bbs = Vec::new();
    for (bb, data) in mir.basic_blocks.iter_enumerated() {
        if !data.is_cleanup {
            bb_map[bb.as_usize()] = live_bbs.len() as u32;
            live_bbs.push(bb);
        }
    }

    let cx = ExtractCx { cgu, tcx, instance, mir, bb_map: &bb_map };
    let blocks = live_bbs.into_iter().map(|bb| cx.extract_block(bb)).collect();

    IrFn {
        locals,
        arg_count: mir.arg_count,
        tracks_caller: instance.def.requires_caller_location(tcx),
        blocks,
    }
}

/// Extracts a serializable [`IrStatic`] from a static `DefId`.
pub(crate) fn extract_static<'tcx>(cgu: &CguCx<'tcx>, def_id: DefId) -> IrStatic {
    let tcx = cgu.tcx;
    let ty = tcx.normalize_erasing_regions(typing_env(), tcx.type_of(def_id).instantiate_identity());
    let ty_id = cgu.intern_type(ty);
    let init = match tcx.eval_static_initializer(def_id) {
        Ok(alloc) => extract_alloc_bytes(cgu, alloc.inner(), ty, ty_id, 0),
        Err(_) => IrConst::Unsupported(format!("could not evaluate static `{def_id:?}`")),
    };
    IrStatic { ty: ty_id, init }
}

pub(super) struct ExtractCx<'a, 'tcx> {
    pub(super) cgu: &'a CguCx<'tcx>,
    pub(super) tcx: TyCtxt<'tcx>,
    pub(super) instance: Instance<'tcx>,
    pub(super) mir: &'tcx Body<'tcx>,
    pub(super) bb_map: &'a [u32],
}

impl<'tcx> ExtractCx<'_, 'tcx> {
    pub(super) fn mono<T>(&self, value: T) -> T
    where
        T: TypeFoldable<TyCtxt<'tcx>> + Copy,
    {
        crate::base::monomorphize(self.tcx, self.instance, value)
    }

    pub(super) fn bb(&self, target: BasicBlock) -> u32 {
        let idx = self.bb_map[target.as_usize()];
        debug_assert_ne!(idx, u32::MAX, "edge to cleanup block");
        idx
    }

    pub(super) fn operand_ty(&self, op: &Operand<'tcx>) -> Ty<'tcx> {
        self.mono(op.ty(&self.mir.local_decls, self.tcx))
    }

    fn extract_block(&self, bb: BasicBlock) -> IrBlock {
        let data = &self.mir.basic_blocks[bb];
        let mut stmts = Vec::with_capacity(data.statements.len());
        for stmt in &data.statements {
            if let Some(loc) = crate::names::location_of(self.tcx, stmt.source_info.span) {
                stmts.push(IrStmt::Loc(loc));
            }
            match &stmt.kind {
                StatementKind::Assign(assign) => {
                    stmts.push(IrStmt::Assign {
                        place: self.extract_place(assign.0),
                        rvalue: self.extract_rvalue(&assign.1),
                    });
                }
                StatementKind::SetDiscriminant { place, variant_index } => {
                    let ty = self.mono(place.ty(&self.mir.local_decls, self.tcx).ty);
                    stmts.push(IrStmt::SetDiscriminant {
                        place: self.extract_place(**place),
                        ty: self.cgu.intern_type(ty),
                        variant: variant_index.as_u32(),
                    });
                }
                StatementKind::Intrinsic(intr) => {
                    if let mir::NonDivergingIntrinsic::CopyNonOverlapping(copy) = &**intr {
                        let ptr_ty = self.operand_ty(&copy.src);
                        let pointee = ptr_ty.builtin_deref(true).unwrap_or(self.tcx.types.u8);
                        stmts.push(IrStmt::CopyNonOverlapping {
                            src: self.extract_operand(&copy.src),
                            dst: self.extract_operand(&copy.dst),
                            count: self.extract_operand(&copy.count),
                            pointee: self.cgu.intern_type(pointee),
                        });
                    }
                }
                _ => {}
            }
        }
        let term = self.extract_term(&data.terminator);
        IrBlock { stmts, term }
    }

    pub(super) fn extract_place(&self, place: Place<'tcx>) -> IrPlace {
        let projections = place
            .projection
            .iter()
            .filter_map(|elem| match elem {
                PlaceElem::Deref => Some(IrPlaceElem::Deref),
                PlaceElem::Field(idx, ty) => Some(IrPlaceElem::Field {
                    index: idx.as_u32(),
                    ty: self.cgu.intern_type(self.mono(ty)),
                }),
                PlaceElem::Index(local) => Some(IrPlaceElem::Index { local: local.as_u32() }),
                PlaceElem::ConstantIndex { offset, min_length, from_end } => {
                    Some(IrPlaceElem::ConstantIndex { offset, min_length, from_end })
                }
                PlaceElem::Subslice { from, to, from_end } => {
                    Some(IrPlaceElem::Subslice { from, to, from_end })
                }
                PlaceElem::Downcast(_, idx) => Some(IrPlaceElem::Downcast { variant: idx.as_u32() }),
                PlaceElem::OpaqueCast(ty) => {
                    Some(IrPlaceElem::OpaqueCast { ty: self.cgu.intern_type(self.mono(ty)) })
                }
                PlaceElem::UnwrapUnsafeBinder(_)
                | PlaceElem::Wrap(_)
                | PlaceElem::PhantomDeref => None,
            })
            .collect();
        IrPlace { local: place.local.as_u32(), projections }
    }

    pub(super) fn extract_operand(&self, op: &Operand<'tcx>) -> IrOperand {
        match op {
            Operand::Copy(place) => IrOperand::Copy(self.extract_place(*place)),
            Operand::Move(place) => IrOperand::Move(self.extract_place(*place)),
            Operand::Constant(konst) => IrOperand::Const(self.extract_const(konst)),
            Operand::RuntimeChecks(checks) => {
                IrOperand::Const(IrConst::Bool(checks.value(self.tcx.sess)))
            }
        }
    }

    fn extract_const(&self, constant: &ConstOperand<'tcx>) -> IrConst {
        let konst = self.instance.instantiate_mir_and_normalize_erasing_regions(
            self.tcx,
            typing_env(),
            ty::EarlyBinder::bind(self.tcx, constant.const_),
        );
        let ty = konst.ty();
        let ty_id = self.cgu.intern_type(ty);
        if value::is_zst(self.tcx, ty) {
            return IrConst::Zst;
        }
        let Ok(val) = konst.eval(self.tcx, typing_env(), constant.span) else {
            return IrConst::Unsupported(format!("could not evaluate constant `{ty}`"));
        };
        extract_const_value(self.cgu, val, ty, ty_id)
    }

    fn extract_rvalue(&self, rv: &Rvalue<'tcx>) -> IrRvalue {
        match rv {
            Rvalue::Use(op, _) => IrRvalue::Use(self.extract_operand(op)),
            Rvalue::CopyForDeref(place) => IrRvalue::CopyForDeref(self.extract_place(*place)),
            Rvalue::Ref(_, kind, place) => IrRvalue::Ref {
                place: self.extract_place(*place),
                is_mut: matches!(kind, mir::BorrowKind::Mut { .. }),
            },
            Rvalue::RawPtr(kind, place) => IrRvalue::RawPtr {
                place: self.extract_place(*place),
                is_mut: matches!(kind, mir::RawPtrKind::Mut),
            },
            Rvalue::Reborrow(_, _, place) => IrRvalue::Reborrow { place: self.extract_place(*place) },
            Rvalue::BinaryOp(op, ops) => {
                let lhs_ty = self.cgu.intern_type(self.operand_ty(&ops.0));
                let rhs_ty = self.cgu.intern_type(self.operand_ty(&ops.1));
                let res_ty = self.cgu.intern_type(self.mono(rv.ty(&self.mir.local_decls, self.tcx)));
                IrRvalue::BinaryOp {
                    op: map_binop(*op),
                    lhs: self.extract_operand(&ops.0),
                    rhs: self.extract_operand(&ops.1),
                    lhs_ty,
                    rhs_ty,
                    res_ty,
                }
            }
            Rvalue::UnaryOp(op, operand) => {
                let ty = self.cgu.intern_type(self.operand_ty(operand));
                IrRvalue::UnaryOp {
                    op: match op {
                        UnOp::Not => IrUnOp::Not,
                        UnOp::Neg => IrUnOp::Neg,
                        UnOp::PtrMetadata => IrUnOp::PtrMetadata,
                    },
                    operand: self.extract_operand(operand),
                    ty,
                }
            }
            Rvalue::Cast(kind, operand, to_ty) => {
                let from_ty = self.operand_ty(operand);
                let to_ty = self.mono(*to_ty);
                IrRvalue::Cast {
                    kind: self.map_cast_kind(*kind, from_ty, to_ty),
                    operand: self.extract_operand(operand),
                    from_ty: self.cgu.intern_type(from_ty),
                    to_ty: self.cgu.intern_type(to_ty),
                }
            }
            Rvalue::Discriminant(place) => {
                let ty = self.mono(place.ty(&self.mir.local_decls, self.tcx).ty);
                IrRvalue::Discriminant {
                    place: self.extract_place(*place),
                    ty: self.cgu.intern_type(ty),
                }
            }
            Rvalue::Aggregate(kind, operands) => {
                let ty = self.mono(rv.ty(&self.mir.local_decls, self.tcx));
                let ir_kind = match **kind {
                    AggregateKind::Array(_) => IrAggregateKind::Array,
                    AggregateKind::Tuple => IrAggregateKind::Tuple,
                    AggregateKind::Closure(..) => IrAggregateKind::Closure,
                    AggregateKind::Coroutine(..) => IrAggregateKind::Coroutine,
                    AggregateKind::RawPtr(..) => IrAggregateKind::RawPtr,
                    AggregateKind::Adt(def_id, variant, _, _, active) => {
                        let def = self.tcx.adt_def(def_id);
                        if def.is_enum() {
                            IrAggregateKind::Enum { variant: variant.as_u32() }
                        } else if let Some(field) = active {
                            IrAggregateKind::Union { active_field: field.as_u32() }
                        } else {
                            IrAggregateKind::Struct
                        }
                    }
                    AggregateKind::CoroutineClosure(..) => IrAggregateKind::Closure,
                };
                IrRvalue::Aggregate {
                    kind: ir_kind,
                    operands: operands.iter().map(|op| self.extract_operand(op)).collect(),
                    ty: self.cgu.intern_type(ty),
                }
            }
            Rvalue::Repeat(operand, count) => {
                let elem_ty = self.cgu.intern_type(self.operand_ty(operand));
                let count = self.mono(*count).try_to_target_usize(self.tcx).unwrap_or(0);
                IrRvalue::Repeat { operand: self.extract_operand(operand), elem_ty, count }
            }
            Rvalue::WrapUnsafeBinder(operand, _) => IrRvalue::Use(self.extract_operand(operand)),
            Rvalue::ThreadLocalRef(def_id) => {
                let pointee = self.tcx.normalize_erasing_regions(
                    typing_env(),
                    self.tcx.type_of(*def_id).instantiate_identity(),
                );
                let ty = self.cgu.intern_type(rustc_middle::ty::Ty::new_imm_ptr(self.tcx, pointee));
                IrRvalue::Use(IrOperand::Const(IrConst::StaticRef {
                    name: self.cgu.namer.static_name(*def_id),
                    ty,
                }))
            }
        }
    }

    fn map_cast_kind(&self, kind: CastKind, from_ty: Ty<'tcx>, to_ty: Ty<'tcx>) -> IrCastKind {
        match kind {
            CastKind::IntToInt => IrCastKind::IntToInt,
            CastKind::IntToFloat => IrCastKind::IntToFloat,
            CastKind::FloatToInt => IrCastKind::FloatToInt,
            CastKind::FloatToFloat => IrCastKind::FloatToFloat,
            CastKind::FnPtrToPtr => IrCastKind::FnPtrToPtr,
            CastKind::PtrToPtr => IrCastKind::PtrToPtr,
            CastKind::PointerExposeProvenance => IrCastKind::PointerExposeProvenance,
            CastKind::PointerWithExposedProvenance => IrCastKind::PointerWithExposedProvenance,
            CastKind::Transmute | CastKind::BoxDerefTransmute => IrCastKind::Transmute,
            CastKind::PointerCoercion(coercion, _) => match coercion {
                PointerCoercion::ReifyFnPointer(_) => match from_ty.kind() {
                    ty::FnDef(def_id, args) => match args.no_bound_vars().and_then(|a| {
                        Instance::try_resolve(self.tcx, typing_env(), def_id, a).ok().flatten()
                    }) {
                        Some(inst) => IrCastKind::ReifyFnPointer(self.cgu.namer.fn_name(inst)),
                        None => IrCastKind::Unsupported(format!("unresolved fn ptr `{from_ty}`")),
                    },
                    _ => IrCastKind::Unsupported(format!("non-fn reify `{from_ty}`")),
                },
                PointerCoercion::ClosureFnPointer(_) => match from_ty.kind() {
                    ty::Closure(def_id, args) => {
                        let inst = Instance::resolve_closure(
                            self.tcx,
                            def_id,
                            args,
                            ty::ClosureKind::FnOnce,
                        );
                        IrCastKind::ClosureFnPointer(self.cgu.namer.fn_name(inst))
                    }
                    _ => IrCastKind::Unsupported(format!("non-closure fn ptr `{from_ty}`")),
                },
                PointerCoercion::MutToConstPointer => IrCastKind::MutToConstPointer,
                PointerCoercion::ArrayToPointer => IrCastKind::ArrayToPointer,
                PointerCoercion::Unsize => {
                    let vtable = unsize_vtable_name(self.cgu, from_ty, to_ty);
                    IrCastKind::Unsize { vtable }
                }
                _ => IrCastKind::Unsupported(format!("coercion `{coercion:?}`")),
            },
            _ => IrCastKind::Unsupported(format!("cast `{kind:?}`")),
        }
    }
}
