//! Terminator, callee-resolution, vtable-name, and binop extraction for MIR bodies.

use rustc_abi::ExternAbi;
use rustc_middle::mir::{self, BinOp, Operand, TerminatorKind, UnOp};
use rustc_middle::ty::{self, Instance, Ty, TyCtxt};

use crate::base::{assert_message, assert_panic, is_unchecked};
use crate::cgu::CguCx;
use crate::intrinsics::{caller_span, location_parts};
use crate::ir::body::*;
use crate::value::{self, typing_env};

use super::ExtractCx;

impl<'tcx> ExtractCx<'_, 'tcx> {
    pub(super) fn extract_term(&self, term: &mir::Terminator<'tcx>) -> IrTerm {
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
                let source = mir::SourceInfo { span: *fn_span, ..term.source_info };
                let caller_loc = tracks_caller.then(|| self.caller_loc(source));
                IrTerm::Call {
                    callee,
                    is_rust_call,
                    args: args.iter().map(|a| self.extract_operand(&a.node)).collect(),
                    dest: self.extract_place(*destination),
                    target: target.map(|bb| self.bb(bb)),
                    caller_loc,
                }
            }
            TerminatorKind::Assert { msg, target, .. } if is_unchecked(self.tcx, msg) => {
                IrTerm::Goto(self.bb(*target))
            }
            TerminatorKind::Assert { cond, expected, msg, target, .. } => {
                let (callee, args, tracks_caller) = match assert_panic(self.tcx, msg) {
                    Some((panic, args)) => (
                        IrCallee::Direct(self.cgu.namer.fn_name(panic)),
                        args.into_iter().map(|arg| self.extract_operand(arg)).collect(),
                        panic.def.requires_caller_location(self.tcx),
                    ),
                    None => {
                        let message = IrConst::Str(assert_message(msg).to_owned());
                        (IrCallee::Runtime("js_abort".to_owned()), vec![IrOperand::Const(message)], false)
                    }
                };
                let failed = self.add_block(IrTerm::Call {
                    callee,
                    is_rust_call: false,
                    args,
                    dest: IrPlace { local: 0, projections: Vec::new() },
                    target: None,
                    caller_loc: tracks_caller.then(|| self.caller_loc(term.source_info)),
                });
                IrTerm::SwitchInt {
                    discr: self.extract_operand(cond),
                    discr_ty: self.cgu.intern_type(self.tcx.types.bool),
                    targets: vec![(u128::from(!*expected), failed)],
                    otherwise: self.bb(*target),
                }
            }
            _ => IrTerm::Unreachable,
        }
    }

    fn caller_loc(&self, source: mir::SourceInfo) -> IrCallerLoc {
        let Some(span) = caller_span(self.tcx, self.instance, self.mir, source) else {
            return IrCallerLoc::Own;
        };
        let (file, line, column) = location_parts(self.tcx, span);
        IrCallerLoc::At { file, line, column }
    }

    fn resolve_callee(&self, func: &Operand<'tcx>, func_ty: Ty<'tcx>) -> (IrCallee, bool) {
        match func_ty.kind() {
            ty::FnDef(def_id, generic_args) => {
                if let Some(section) = self.tcx.codegen_fn_attrs(def_id).link_section {
                    let section_str = section.as_str();
                    if section_str.starts_with("rcgjs.vec.")
                        || section_str.starts_with("rcgjs.str.")
                        || section_str.starts_with("rcgjs.box.")
                        || section_str.starts_with("rcgjs.rc.")
                        || section_str.starts_with("rcgjs.hmap.")
                        || section_str.starts_with("rcgjs.map.")
                    {
                        let type_args = generic_args
                            .skip_binder()
                            .types()
                            .map(|t| self.cgu.intern_type(t))
                            .collect();
                        return (
                            IrCallee::Marker { section: section_str.to_owned(), type_args },
                            false,
                        );
                    }
                }
                if let Some(args) = generic_args.no_bound_vars()
                    && let Some((src_ty, dst_ty)) =
                        crate::intrinsics::is_same_size_transmute_copy(self.tcx, def_id, args)
                {
                    return (
                        IrCallee::Marker {
                            section: "rcgjs.transmute_copy".to_owned(),
                            type_args: vec![
                                self.cgu.intern_type(src_ty),
                                self.cgu.intern_type(dst_ty),
                            ],
                        },
                        false,
                    );
                }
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
                    let mut tracks = inst.def.requires_caller_location(self.tcx);
                    let callee = match inst.def {
                        ty::InstanceKind::Intrinsic(intr_id) => {
                            let name = self.tcx.item_name(intr_id).as_str().to_owned();
                            tracks |= name == "caller_location";
                            let type_args = inst
                                .args
                                .types()
                                .map(|t| self.cgu.intern_type(t))
                                .collect();
                            let body = crate::intrinsics::fallback_body(self.tcx, inst);
                            let body = body.map(|body| self.cgu.namer.fn_name(body));
                            IrCallee::Intrinsic { name, type_args, body }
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

fn peel_to_deref<'tcx>(tcx: TyCtxt<'tcx>, mut ty: Ty<'tcx>) -> Option<Ty<'tcx>> {
    for _ in 0..8 {
        ty = value::peel_pattern(value::peel_transparent(tcx, ty));
        if let Some(pointee) = ty.builtin_deref(true) {
            return Some(pointee);
        }
        if let ty::Adt(def, args) = ty.kind()
            && def.is_struct()
        {
            let mut live = def.non_enum_variant().fields.iter().filter_map(|field| {
                let fty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
                (!value::is_zst(tcx, fty)).then_some(fty)
            });
            let first = live.next()?;
            if live.next().is_some() {
                return None;
            }
            ty = first;
            continue;
        }
        return None;
    }
    None
}

pub(super) fn unsize_vtable_name<'tcx>(
    cgu: &CguCx<'tcx>,
    from_ty: Ty<'tcx>,
    to_ty: Ty<'tcx>,
) -> Option<crate::item::JsName> {
    let from_pointee = peel_to_deref(cgu.tcx, from_ty)?;
    let to_pointee = peel_to_deref(cgu.tcx, to_ty)?;
    let (from_tail, to_tail) =
        cgu.tcx.struct_lockstep_tails_for_codegen(from_pointee, to_pointee, typing_env());
    if matches!(from_tail.kind(), ty::Dynamic(..)) {
        return None;
    }
    let ty::Dynamic(preds, _) = to_tail.kind() else { return None };
    Some(crate::vtable::vtable(cgu, from_tail, crate::vtable::principal(cgu.tcx, preds)))
}

impl From<BinOp> for IrBinOp {
    fn from(op: BinOp) -> Self {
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
}

impl From<UnOp> for IrUnOp {
    fn from(op: UnOp) -> Self {
        match op {
            UnOp::Not => IrUnOp::Not,
            UnOp::Neg => IrUnOp::Neg,
            UnOp::PtrMetadata => IrUnOp::PtrMetadata,
        }
    }
}
