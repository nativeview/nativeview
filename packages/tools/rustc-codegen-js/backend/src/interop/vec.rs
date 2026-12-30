//! JS-native `Vec<T>` / `RawVec<T, Global>` markers (`#[link_section = "rcgjs.vec.*"]`).
//!
//! Pass 1 (Object-model) lowering for the `rcgjs.vec.*` marker functions declared in the
//! patched `library/alloc/src/raw_vec/mod.rs`. Every non-ZST `T ∉ ByteSet` allocates a direct
//! JavaScript `Array` (`{ buf: new Array(cap), off: 0 }`) without byte-granular retyping or
//! `WeakMap` registration; ZST elements allocate nothing and stay on a frozen dangling buffer.
//!
//! When a `RawVec<T, Global>` instantiation touches a type in `ByteSet`, Pass 2
//! (`crate::lower::marker`) re-lowers the same `IrCallee::Marker` calls against linear
//! `ArrayBuffer` memory (`lin_alloc` / `lin_realloc` / `lin_dealloc`).

use rustc_hir::def_id::DefId;
use rustc_middle::mir;
use rustc_middle::ty::{Binder, GenericArgs, TyCtxt};
use rustc_span::Spanned;

use crate::base::FnCx;
use crate::jsast::{self, Expr, Stmt};
use crate::value::{self, typing_env};

/// The `link_section` prefix every `RawVec` marker carries.
pub(crate) const VEC_PREFIX: &str = "rcgjs.vec.";

/// Returns the marker operation name after `rcgjs.vec.`, if `def_id` carries one.
pub(crate) fn vec_section(tcx: TyCtxt<'_>, def_id: DefId) -> Option<String> {
    super::link_section_payload(tcx, def_id, VEC_PREFIX)
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// Lowers a call to a `#[link_section = "rcgjs.vec.*"]` marker in Pass 1 (Object model).
    pub(crate) fn codegen_vec_marker(
        &self,
        marker: &str,
        generic_args: Binder<'tcx, GenericArgs<'tcx>>,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let tcx = self.tcx;
        let elem_ty = generic_args
            .skip_binder()
            .types()
            .next()
            .unwrap_or(tcx.types.u8);
        let is_zst = value::is_zst(tcx, elem_ty);
        let layout = tcx.layout_of(typing_env().as_query_input(elem_ty)).ok();
        let elem_size = layout.map_or(1, |l| l.size.bytes());
        let elem_align = layout.map_or(1, |l| l.align.bytes().max(1));

        let lowered: Vec<Expr> =
            args.iter().map(|arg| self.at(arg.span, || self.codegen_operand(&arg.node))).collect();

        let expr = match marker {
            "alloc" => {
                if is_zst {
                    jsast::num(elem_align as f64)
                } else {
                    let cap = lowered.into_iter().next().unwrap_or_else(|| jsast::num(0));
                    jsast::rt_call("vec_alloc", vec![cap])
                }
            }
            "alloc_zeroed" => {
                if is_zst {
                    jsast::num(elem_align as f64)
                } else {
                    let cap = lowered.into_iter().next().unwrap_or_else(|| jsast::num(0));
                    let zero = crate::alloc_support::vec_zero_arg(self.cgu, elem_ty);
                    jsast::rt_call("vec_alloc_zeroed", vec![cap, zero])
                }
            }
            "realloc" => {
                let mut it = lowered.into_iter();
                let ptr = it.next().unwrap_or_else(jsast::undefined);
                if is_zst {
                    ptr
                } else {
                    let old_cap = it.next().unwrap_or_else(|| jsast::num(0));
                    let new_cap = it.next().unwrap_or_else(|| jsast::num(0));
                    let mut args = vec![
                        ptr,
                        old_cap,
                        new_cap,
                        jsast::num(elem_size as f64),
                        jsast::num(elem_align as f64),
                    ];
                    args.extend(self.cgu.elem_kind(elem_ty));
                    jsast::rt_call("vec_realloc", args)
                }
            }
            "realloc_sized" => {
                let mut it = lowered.into_iter();
                let ptr = it.next().unwrap_or_else(jsast::undefined);
                if is_zst {
                    ptr
                } else {
                    let old_cap = it.next().unwrap_or_else(|| jsast::num(0));
                    let new_cap = it.next().unwrap_or_else(|| jsast::num(0));
                    let sz = it.next().unwrap_or_else(|| jsast::num(elem_size as f64));
                    let al = it.next().unwrap_or_else(|| jsast::num(elem_align as f64));
                    let mut args = vec![ptr, old_cap, new_cap, sz, al];
                    args.extend(self.cgu.elem_kind(elem_ty));
                    jsast::rt_call("vec_realloc", args)
                }
            }
            "dealloc" => {
                if is_zst {
                    return Vec::new();
                }
                let mut it = lowered.into_iter();
                let ptr = it.next().unwrap_or_else(jsast::undefined);
                let cap = it.next().unwrap_or_else(|| jsast::num(0));
                return vec![jsast::expr_stmt(jsast::rt_call(
                    "vec_dealloc",
                    vec![ptr, cap, jsast::num(elem_size as f64), jsast::num(elem_align as f64)],
                ))];
            }
            "dealloc_sized" => {
                if is_zst {
                    return Vec::new();
                }
                let mut it = lowered.into_iter();
                let ptr = it.next().unwrap_or_else(jsast::undefined);
                let cap = it.next().unwrap_or_else(|| jsast::num(0));
                let sz = it.next().unwrap_or_else(|| jsast::num(elem_size as f64));
                let al = it.next().unwrap_or_else(|| jsast::num(elem_align as f64));
                return vec![jsast::expr_stmt(jsast::rt_call(
                    "vec_dealloc",
                    vec![ptr, cap, sz, al],
                ))];
            }
            "ptr" => {
                let ptr = lowered.into_iter().next().unwrap_or_else(jsast::undefined);
                jsast::rt_call("vec_ptr", vec![ptr])
            }
            "from_raw" => {
                let mut it = lowered.into_iter();
                let ptr = it.next().unwrap_or_else(jsast::undefined);
                if is_zst {
                    jsast::rt_call("vec_ptr", vec![ptr])
                } else {
                    let cap = it.next().unwrap_or_else(|| jsast::num(0));
                    let mut args = vec![ptr, cap, jsast::num(elem_size as f64)];
                    args.extend(self.cgu.elem_kind(elem_ty));
                    jsast::rt_call("vec_from_raw", args)
                }
            }
            "clear_slot" => {
                if is_zst {
                    return Vec::new();
                }
                let ptr = lowered.into_iter().next().unwrap_or_else(jsast::undefined);
                return vec![jsast::expr_stmt(jsast::rt_call("vec_clear_slot", vec![ptr]))];
            }
            _ => {
                return vec![jsast::expr_stmt(self.zombie(format!(
                    "`{VEC_PREFIX}{marker}` is not a `Vec` marker this backend knows"
                )))];
            }
        };

        let (_, dest_ty) = self.codegen_place(destination);
        if value::is_zst(tcx, dest_ty) {
            vec![jsast::expr_stmt(expr)]
        } else {
            self.write_place(destination, expr)
        }
    }
}
