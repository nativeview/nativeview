//! JS-native `Box::new` and `Rc`/`Arc::from_raw` markers (`#[link_section = "rcgjs.box.*"]` /
//! `"rcgjs.rc.*"`).
//!
//! - `rcgjs.box.new<T>(x)`: allocates a single-element JS box `{ buf: [x], off: 0 }` (and links
//!   `x -> slot` in `__rt._boxes`) for non-ZST `T ∉ ByteSet`, avoiding `box_new_uninit`,
//!   byte-granular `WeakMap` registration, and `unscale` + `zero_factory` boilerplate. ZST `T`
//!   returns its alignment as a dangling address with zero allocation.
//! - `rcgjs.rc.from_raw<T, Inner>(ptr, offset)`: recovers the enclosing `RcInner<T>` /
//!   `ArcInner<T>` pointer in the Object model without emitting a `PtrCast` `ByteSeed`.
//! - `rcgjs.rc.from_raw_dangling<T, Inner>(ptr)`: passes a dangling sentinel pointer through
//!   without emitting a `PtrCast` `ByteSeed`.

use rustc_hir::def_id::DefId;
use rustc_middle::mir;
use rustc_middle::ty::{self, Binder, GenericArgs, TyCtxt};
use rustc_span::Spanned;

use crate::base::FnCx;
use crate::jsast::{self, Expr, Stmt};
use crate::value::{self, typing_env};

pub(crate) const BOX_PREFIX: &str = "rcgjs.box.";
pub(crate) const RC_PREFIX: &str = "rcgjs.rc.";

pub(crate) fn box_section(tcx: TyCtxt<'_>, def_id: DefId) -> Option<String> {
    super::link_section_payload(tcx, def_id, BOX_PREFIX)
}

pub(crate) fn rc_section(tcx: TyCtxt<'_>, def_id: DefId) -> Option<String> {
    super::link_section_payload(tcx, def_id, RC_PREFIX)
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// Lowers a `#[link_section = "rcgjs.box.*"]` marker in Pass 1 (Object model).
    pub(crate) fn codegen_box_marker(
        &self,
        marker: &str,
        generic_args: Binder<'tcx, GenericArgs<'tcx>>,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let tcx = self.tcx;
        let elem_ty = generic_args.skip_binder().types().next().unwrap_or(tcx.types.u8);
        let is_zst = value::is_zst(tcx, elem_ty);
        let align = tcx
            .layout_of(typing_env().as_query_input(elem_ty))
            .map_or(1, |l| l.align.bytes().max(1));

        let lowered: Vec<Expr> =
            args.iter().map(|arg| self.at(arg.span, || self.codegen_operand(&arg.node))).collect();

        let expr = match marker {
            "new" => {
                if is_zst {
                    jsast::num(align as f64)
                } else {
                    let val = lowered.into_iter().next().unwrap_or_else(jsast::undefined);
                    jsast::rt_call("box_new", vec![val])
                }
            }
            _ => {
                return vec![jsast::expr_stmt(self.zombie(format!(
                    "`{BOX_PREFIX}{marker}` is not a `Box` marker this backend knows"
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

    /// Lowers a `#[link_section = "rcgjs.rc.*"]` marker in Pass 1 (Object model).
    pub(crate) fn codegen_rc_marker(
        &self,
        marker: &str,
        generic_args: Binder<'tcx, GenericArgs<'tcx>>,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let tcx = self.tcx;
        let bound_args = generic_args.skip_binder();
        let mut types = bound_args.types();
        let data_ty = types.next().unwrap_or(tcx.types.u8);
        let inner_ty = types.next().unwrap_or(tcx.types.u8);

        let lowered: Vec<Expr> =
            args.iter().map(|arg| self.at(arg.span, || self.codegen_operand(&arg.node))).collect();

        let expr = match marker {
            "from_raw" => {
                if matches!(value::peel_pattern(data_ty).kind(), ty::Str) {
                    return vec![jsast::expr_stmt(self.zombie(format!(
                        "rustc_codegen_js cannot cast a pointer to `{data_ty}` into a pointer to \
                         `{inner_ty}`"
                    )))];
                }
                jsast::rt_call("rc_from_raw", lowered)
            }
            "from_raw_dangling" => lowered.into_iter().next().unwrap_or_else(jsast::undefined),
            _ => {
                return vec![jsast::expr_stmt(self.zombie(format!(
                    "`{RC_PREFIX}{marker}` is not an `Rc` marker this backend knows"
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
