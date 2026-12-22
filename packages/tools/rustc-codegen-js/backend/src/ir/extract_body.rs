//! Extracting [`IrFn`] and [`IrStatic`] from `rustc_middle::mir::Body<'tcx>`.

use rustc_abi::ExternAbi;
use rustc_hir::def_id::DefId;
use rustc_middle::mir::interpret::{AllocId, GlobalAlloc, Scalar};
use rustc_middle::mir::{
    self, AggregateKind, BasicBlock, BinOp, Body, CastKind, ConstOperand, ConstValue, Operand,
    Place, PlaceElem, Rvalue, StatementKind, TerminatorKind, UnOp,
};
use rustc_middle::ty::adjustment::PointerCoercion;
use rustc_middle::ty::{self, Instance, Ty, TyCtxt, TypeFoldable};
use rustc_span::Span;

use crate::body::uses::Uses;
use crate::cgu::CguCx;
use crate::ir::body::*;
use crate::ir::TypeId;
use crate::names::LocalNames;
use crate::value::{self, typing_env};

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

struct ExtractCx<'a, 'tcx> {
    cgu: &'a CguCx<'tcx>,
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &'tcx Body<'tcx>,
    bb_map: &'a [u32],
}

impl<'tcx> ExtractCx<'_, 'tcx> {
    fn mono<T>(&self, value: T) -> T
    where
        T: TypeFoldable<TyCtxt<'tcx>> + Copy,
    {
        crate::base::monomorphize(self.tcx, self.instance, value)
    }

    fn bb(&self, target: BasicBlock) -> u32 {
        let idx = self.bb_map[target.as_usize()];
        debug_assert_ne!(idx, u32::MAX, "edge to cleanup block");
        idx
    }

    fn operand_ty(&self, op: &Operand<'tcx>) -> Ty<'tcx> {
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

    fn extract_place(&self, place: Place<'tcx>) -> IrPlace {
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

    fn extract_operand(&self, op: &Operand<'tcx>) -> IrOperand {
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

    fn extract_term(&self, term: &mir::Terminator<'tcx>) -> IrTerm {
        match &term.kind {
            TerminatorKind::Goto { target, .. } => IrTerm::Goto(self.bb(*target)),
            TerminatorKind::SwitchInt { discr, targets } => {
                let discr_ty = self.cgu.intern_type(self.operand_ty(discr));
                let branches = targets.iter().map(|(val, bb)| (val, self.bb(bb))).collect();
                IrTerm::SwitchInt {
                    discr: self.extract_operand(discr),
                    discr_ty,
                    targets: branches,
                    otherwise: self.bb(targets.otherwise()),
                }
            }
            TerminatorKind::Return => IrTerm::Return,
            TerminatorKind::Unreachable => IrTerm::Unreachable,
            TerminatorKind::Drop { place, target, .. } => {
                let ty = self.mono(place.ty(&self.mir.local_decls, self.tcx).ty);
                let is_dyn = matches!(ty.kind(), ty::Dynamic(..));
                let drop_fn = if !is_dyn && ty.needs_drop(self.tcx, typing_env()) {
                    let inst = Instance::resolve_drop_glue(self.tcx, ty);
                    match inst.def {
                        ty::InstanceKind::Shim(ty::ShimKind::DropGlue(_, None)) => None,
                        _ => Some(self.cgu.namer.fn_name(inst)),
                    }
                } else {
                    None
                };
                IrTerm::Drop {
                    place: self.extract_place(*place),
                    ty: self.cgu.intern_type(ty),
                    drop_fn,
                    is_dyn,
                    target: self.bb(*target),
                }
            }
            TerminatorKind::Call { func, args, destination, target, fn_span, .. } => {
                let func_ty = self.operand_ty(func);
                let is_rust_call = func_ty.fn_sig(self.tcx).abi() == ExternAbi::RustCall;
                let (callee, tracks_caller) = self.resolve_callee(func, func_ty);
                let caller_loc = tracks_caller.then(|| caller_loc_parts(self.tcx, *fn_span)).flatten();
                IrTerm::Call {
                    callee,
                    is_rust_call,
                    args: args.iter().map(|a| self.extract_operand(&a.node)).collect(),
                    dest: self.extract_place(*destination),
                    target: target.map(|bb| self.bb(bb)),
                    caller_loc,
                }
            }
            TerminatorKind::Assert { cond, expected, msg, target, .. } => IrTerm::Assert {
                cond: self.extract_operand(cond),
                expected: *expected,
                msg: format!("{msg:?}"),
                target: self.bb(*target),
            },
            _ => IrTerm::Unreachable,
        }
    }

    fn resolve_callee(&self, func: &Operand<'tcx>, func_ty: Ty<'tcx>) -> (IrCallee, bool) {
        match func_ty.kind() {
            ty::FnDef(def_id, generic_args) => {
                if self.tcx.is_foreign_item(def_id) {
                    let sig = func_ty.fn_sig(self.tcx);
                    if sig.abi() == ExternAbi::Rust {
                        let symbol = self.tcx.symbol_name(Instance::mono(self.tcx, def_id)).name;
                        if crate::jsast::is_plain_ident(symbol) {
                            (IrCallee::Direct(crate::item::JsName::new(symbol.to_owned())), false)
                        } else {
                            (
                                IrCallee::Unsupported(format!(
                                    "foreign symbol `{symbol}` is not supported by rustc_codegen_js"
                                )),
                                false,
                            )
                        }
                    } else {
                        let symbol_sym = self
                            .tcx
                            .codegen_fn_attrs(def_id)
                            .symbol_name
                            .unwrap_or_else(|| self.tcx.item_name(def_id));
                        let symbol = symbol_sym.as_str();
                        if crate::jsast::is_plain_ident(symbol) {
                            (IrCallee::Runtime(symbol.to_owned()), false)
                        } else {
                            (
                                IrCallee::Unsupported(format!(
                                    "foreign symbol `{symbol}` is not supported by rustc_codegen_js"
                                )),
                                false,
                            )
                        }
                    }
                } else {
                    let Some(args) = generic_args.no_bound_vars() else {
                        return (IrCallee::Unsupported(format!("bound vars in `{func_ty}`")), false);
                    };
                    let Ok(Some(inst)) =
                        Instance::try_resolve(self.tcx, typing_env(), def_id, args)
                    else {
                        return (IrCallee::Unsupported(format!("unresolved `{func_ty}`")), false);
                    };
                    let tracks = inst.def.requires_caller_location(self.tcx);
                    let callee = match inst.def {
                        ty::InstanceKind::Intrinsic(intr_id) => {
                            let name = self.tcx.item_name(intr_id).as_str().to_owned();
                            let type_args = inst
                                .args
                                .types()
                                .map(|t| self.cgu.intern_type(t))
                                .collect();
                            IrCallee::Intrinsic { name, type_args }
                        }
                        ty::InstanceKind::Virtual(_, slot) => IrCallee::Virtual { slot },
                        ty::InstanceKind::Shim(ty::ShimKind::DropGlue(_, None)) => IrCallee::Nop,
                        _ => IrCallee::Direct(self.cgu.namer.fn_name(inst)),
                    };
                    (callee, tracks)
                }
            }
            ty::FnPtr(..) => (IrCallee::Indirect(self.extract_operand(func)), false),
            _ => (IrCallee::Unsupported(format!("cannot call `{func_ty}`")), false),
        }
    }
}

fn unsize_vtable_name<'tcx>(
    cgu: &CguCx<'tcx>,
    from_ty: Ty<'tcx>,
    to_ty: Ty<'tcx>,
) -> Option<crate::item::JsName> {
    let from_pointee = value::peel_pattern(value::peel_transparent(cgu.tcx, from_ty))
        .builtin_deref(true)?;
    let to_pointee = value::peel_pattern(value::peel_transparent(cgu.tcx, to_ty))
        .builtin_deref(true)?;
    let ty::Dynamic(preds, _) = to_pointee.kind() else { return None };
    let principal =
        preds.principal().map(|p| cgu.tcx.instantiate_bound_regions_with_erased(p));
    Some(cgu.namer.vtable_name(from_pointee, principal))
}

fn caller_loc_parts(tcx: TyCtxt<'_>, span: Span) -> Option<(String, u32, u32)> {
    let loc = crate::names::location_of(tcx, span)?;
    Some((loc.file, loc.line + 1, loc.col + 1))
}

fn map_binop(op: BinOp) -> IrBinOp {
    match op {
        BinOp::Add => IrBinOp::Add,
        BinOp::AddUnchecked => IrBinOp::AddUnchecked,
        BinOp::AddWithOverflow => IrBinOp::AddWithOverflow,
        BinOp::Sub => IrBinOp::Sub,
        BinOp::SubUnchecked => IrBinOp::SubUnchecked,
        BinOp::SubWithOverflow => IrBinOp::SubWithOverflow,
        BinOp::Mul => IrBinOp::Mul,
        BinOp::MulUnchecked => IrBinOp::MulUnchecked,
        BinOp::MulWithOverflow => IrBinOp::MulWithOverflow,
        BinOp::Div => IrBinOp::Div,
        BinOp::Rem => IrBinOp::Rem,
        BinOp::BitXor => IrBinOp::BitXor,
        BinOp::BitAnd => IrBinOp::BitAnd,
        BinOp::BitOr => IrBinOp::BitOr,
        BinOp::Shl => IrBinOp::Shl,
        BinOp::ShlUnchecked => IrBinOp::ShlUnchecked,
        BinOp::Shr => IrBinOp::Shr,
        BinOp::ShrUnchecked => IrBinOp::ShrUnchecked,
        BinOp::Eq => IrBinOp::Eq,
        BinOp::Lt => IrBinOp::Lt,
        BinOp::Le => IrBinOp::Le,
        BinOp::Ne => IrBinOp::Ne,
        BinOp::Ge => IrBinOp::Ge,
        BinOp::Gt => IrBinOp::Gt,
        BinOp::Cmp => IrBinOp::Cmp,
        BinOp::Offset => IrBinOp::Offset,
    }
}

fn extract_const_value<'tcx>(
    cgu: &CguCx<'tcx>,
    val: ConstValue,
    ty: Ty<'tcx>,
    ty_id: TypeId,
) -> IrConst {
    let tcx = cgu.tcx;
    match val {
        ConstValue::ZeroSized => IrConst::Zst,
        ConstValue::Scalar(Scalar::Int(int)) => {
            let peeled = value::peel_pattern(value::peel_transparent(tcx, ty));
            match peeled.kind() {
                ty::Bool => IrConst::Bool(int.to_uint(int.size()) != 0),
                ty::Char => IrConst::Char(int.to_uint(int.size()) as u32),
                ty::Float(ft) => {
                    IrConst::Float { bits: ft.bit_width() as u16, raw_bits: int.to_uint(int.size()) as u64 }
                }
                ty::Int(_) | ty::Uint(_) => {
                    let bits = int.size().bits() as u16;
                    let signed = matches!(peeled.kind(), ty::Int(_));
                    IrConst::Int { bits, signed, value: int.to_uint(int.size()) }
                }
                _ => {
                    let bytes = int.to_uint(int.size()).to_le_bytes()[..int.size().bytes_usize()].to_vec();
                    IrConst::RawAlloc { bytes, relocs: Vec::new(), ty: ty_id }
                }
            }
        }
        ConstValue::Scalar(Scalar::Ptr(ptr, _)) => {
            let (prov, _offset) = ptr.prov_and_relative_offset();
            match tcx.global_alloc(prov.alloc_id()) {
                GlobalAlloc::Function { instance } => IrConst::FnPtr(cgu.namer.fn_name(instance)),
                GlobalAlloc::Static(def_id) => {
                    IrConst::StaticRef { name: cgu.namer.static_name(def_id), ty: ty_id }
                }
                GlobalAlloc::Memory(alloc) => extract_alloc_bytes(cgu, alloc.inner(), ty, ty_id, 0),
                GlobalAlloc::TypeId { ty: tid_ty } => {
                    let hash = tcx.type_id_hash(tid_ty).as_u128();
                    IrConst::Str(format!("{hash:032x}"))
                }
                _ => IrConst::Unsupported(format!("unsupported scalar pointer `{ty}`")),
            }
        }
        ConstValue::Slice { alloc_id, meta } => {
            if let GlobalAlloc::Memory(alloc) = tcx.global_alloc(alloc_id) {
                let raw = alloc.inner();
                let len = meta as usize;
                let end = len.min(raw.len());
                let bytes = raw.inspect_with_uninit_and_ptr_outside_interpreter(0..end);
                if matches!(ty.builtin_deref(true).map(Ty::kind), Some(ty::Str))
                    && let Ok(s) = std::str::from_utf8(bytes)
                {
                    return IrConst::Str(s.to_owned());
                }
                return IrConst::RawAlloc { bytes: bytes.to_vec(), relocs: Vec::new(), ty: ty_id };
            }
            IrConst::Unsupported(format!("unsupported slice constant `{ty}`"))
        }
        ConstValue::Indirect { alloc_id, offset } => {
            if let GlobalAlloc::Memory(alloc) = tcx.global_alloc(alloc_id) {
                let raw = alloc.inner();
                let start = offset.bytes_usize();
                let size = tcx
                    .layout_of(typing_env().as_query_input(ty))
                    .map(|l| l.size.bytes_usize())
                    .unwrap_or(raw.len().saturating_sub(start));
                let end = (start + size).min(raw.len());
                let bytes = raw.inspect_with_uninit_and_ptr_outside_interpreter(start..end).to_vec();
                let relocs = extract_relocs(cgu, raw, start, end, 0);
                return IrConst::RawAlloc { bytes, relocs, ty: ty_id };
            }
            IrConst::Unsupported(format!("unsupported indirect constant `{ty}`"))
        }
    }
}

fn extract_alloc_bytes<'tcx>(
    cgu: &CguCx<'tcx>,
    alloc: &mir::interpret::Allocation,
    _ty: Ty<'tcx>,
    ty_id: TypeId,
    depth: u8,
) -> IrConst {
    let bytes = alloc.inspect_with_uninit_and_ptr_outside_interpreter(0..alloc.len()).to_vec();
    let relocs = extract_relocs(cgu, alloc, 0, alloc.len(), depth);
    IrConst::RawAlloc { bytes, relocs, ty: ty_id }
}

fn extract_relocs<'tcx>(
    cgu: &CguCx<'tcx>,
    alloc: &mir::interpret::Allocation,
    start: usize,
    end: usize,
    depth: u8,
) -> Vec<IrReloc> {
    if depth >= 8 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (offset, prov) in alloc.provenance().ptrs().iter() {
        let off = offset.bytes_usize();
        if off < start || off >= end {
            continue;
        }
        let target = match cgu.tcx.global_alloc(prov.alloc_id()) {
            GlobalAlloc::Static(def_id) => IrRelocTarget::Static(cgu.namer.static_name(def_id)),
            GlobalAlloc::Function { instance } => IrRelocTarget::Fn(cgu.namer.fn_name(instance)),
            GlobalAlloc::Memory(sub) => {
                let raw = sub.inner();
                let bytes =
                    raw.inspect_with_uninit_and_ptr_outside_interpreter(0..raw.len()).to_vec();
                let relocs = extract_relocs(cgu, raw, 0, raw.len(), depth + 1);
                IrRelocTarget::Alloc { bytes, relocs }
            }
            GlobalAlloc::VTable(..) | GlobalAlloc::TypeId { .. } => continue,
        };
        out.push(IrReloc { offset: (off - start) as u32, target });
    }
    out
}

/// Silence unused import when `AllocId` is only needed via `prov.alloc_id()`.
const _: Option<AllocId> = None;
