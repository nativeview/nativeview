//! Diagnose type erasure while the application expression still has a rustc span.
//! By link time a PtrCast seed only contains two type ids, and the hybrid lowering
//! can replace the original cast (including any ordinary lowering error).

use super::*;
use rustc_middle::mir::{Operand, Rvalue, StatementKind, TerminatorKind};
use std::collections::HashSet;

/// Follow inline fields only, as in ByteSet propagation. A raw pointer, reference or
/// boxed pointer is a handle and does not inline the value it points at.
fn resident<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    visited: &mut HashSet<Ty<'tcx>>,
) -> Option<Ty<'tcx>> {
    if !visited.insert(ty) || is_zst(tcx, ty) {
        return None;
    }
    match ty.kind() {
        ty::Adt(def, args) if !def.is_box() => {
            if tcx.lang_items().string() == Some(def.did())
                || tcx.get_diagnostic_name(def.did()).is_some_and(|name| {
                    matches!(name.as_str(), "Rc" | "Arc" | "Vec" | "HashMap" | "HashSet")
                })
            {
                return Some(ty);
            }
            def.all_fields().find_map(|field| {
                let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
                resident(tcx, field_ty, visited)
            })
        }
        ty::Tuple(fields) => fields
            .iter()
            .find_map(|field| resident(tcx, field, visited)),
        ty::Array(elem, _) | ty::Slice(elem) => resident(tcx, elem, visited),
        _ => None,
    }
}

fn word<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    matches!(
        peel_pattern(peel_transparent(tcx, ty)).kind(),
        ty::Int(_) | ty::Uint(_)
    )
}

fn words<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    matches!(peel_transparent(tcx, ty).kind(), ty::Array(elem, _) | ty::Slice(elem) if word(tcx, elem))
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// A bare u8 pointer may also be a fresh allocation. Only reject byte pointers
    /// originating in a word array or slice. Trace through locals, including the
    /// intermediate cast to u8, without looking through arbitrary function calls.
    fn has_word_origin(&self, op: &Operand<'tcx>) -> bool {
        let tcx = self.tcx;
        let mut pending = vec![op.clone()];
        let mut seen = HashSet::new();
        while let Some(operand) = pending.pop() {
            if let Some(inner) = self.operand_ty(&operand).builtin_deref(true)
                && (words(tcx, inner) || (inner != tcx.types.u8 && word(tcx, inner)))
            {
                return true;
            }
            let Some(local) = operand.place().and_then(|p| p.as_local()) else {
                continue;
            };
            if !self.uses.immutable(local) || !seen.insert(local) {
                continue;
            }
            for block in self.mir.basic_blocks.iter() {
                for stmt in &block.statements {
                    let StatementKind::Assign(assignment) = &stmt.kind else {
                        continue;
                    };
                    if assignment.0.as_local() != Some(local) {
                        continue;
                    }
                    match &assignment.1 {
                        Rvalue::Cast(_, src, _) | Rvalue::Use(src, _) => pending.push(src.clone()),
                        Rvalue::RawPtr(_, place) | Rvalue::Ref(_, _, place) => {
                            if words(
                                tcx,
                                self.monomorphize(place.ty(&self.mir.local_decls, tcx).ty),
                            ) {
                                return true;
                            }
                        }
                        _ => {}
                    }
                }
                if let TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    ..
                } = &block.terminator.kind
                    && destination.as_local() == Some(local)
                    && let ty::FnDef(id, _) = self.operand_ty(func).kind()
                    && tcx.crate_name(id.krate) == rustc_span::sym::core
                    && tcx.opt_item_name(id).is_some_and(|name| {
                        matches!(name.as_str(), "cast" | "as_ptr" | "as_mut_ptr")
                    })
                    && let Some(src) = args.first()
                {
                    pending.push(src.node.clone());
                }
            }
        }
        false
    }

    pub(crate) fn check_word_cast(&self, operand: &Operand<'tcx>, target: Ty<'tcx>) {
        let tcx = self.tcx;
        if matches!(
            tcx.crate_name(self.instance.def_id().krate).as_str(),
            "core" | "alloc" | "std"
        ) {
            return;
        }
        let Some(from) = self.operand_ty(operand).builtin_deref(true) else {
            return;
        };
        let ty::RawPtr(to, _) = target.kind() else {
            return;
        };
        if !word(tcx, from) && !words(tcx, from) {
            return;
        }
        let Some(value) = resident(tcx, to, &mut HashSet::new()) else {
            return;
        };
        if from == tcx.types.u8 && !self.has_word_origin(operand) {
            return;
        }
        let mut diag = tcx.dcx().struct_span_err(
            self.span(),
            format!(
                "rustc_codegen_js cannot store `{to}` in raw word or byte storage (`{from}`): \
                 `{value}` is JavaScript-resident"
            ),
        );
        diag.help(
            "box the value with `Box::into_raw(Box::new(value)).cast::<()>()` and store the \
             `*mut ()` handle. Recover it with `Box::from_raw` using the original type",
        );
        diag.emit();
    }
}
