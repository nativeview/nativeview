//! Terminator, callee-resolution, vtable-name, and binop extraction for MIR bodies.

use rustc_abi::ExternAbi;
use rustc_middle::mir::{self, BinOp, Operand, TerminatorKind};
use rustc_middle::ty::{self, Instance, Ty, TyCtxt};
use rustc_span::Span;

use crate::cgu::CguCx;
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
    let principal =
        preds.principal().map(|p| cgu.tcx.instantiate_bound_regions_with_erased(p));
    let _ = crate::vtable::vtable_expr(cgu, from_tail, principal);
    Some(cgu.namer.vtable_name(from_tail, principal))
}

fn caller_loc_parts(tcx: TyCtxt<'_>, span: Span) -> Option<(String, u32, u32)> {
    let loc = crate::names::location_of(tcx, span)?;
    Some((loc.file, loc.line + 1, loc.col + 1))
}

pub(super) fn map_binop(op: BinOp) -> IrBinOp {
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
