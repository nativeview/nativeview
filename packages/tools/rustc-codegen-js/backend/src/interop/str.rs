//! JS-native dual-state `String` markers (`#[link_section = "rcgjs.str.*"]`).
//!
//! `alloc::string::String` keeps a native JS `string` on the fast path (`as_str`, `push_str`,
//! `push`, `clone`, `len`, `as_bytes`) and lazily demotes to a real `Vec<u8>` via `str_into_raw`
//! only when mutable byte access (`as_mut_vec`, `as_mut_str`, `into_bytes`, etc.) is requested.

use rustc_hir::def_id::DefId;
use rustc_middle::mir::{Operand, Place};
use rustc_middle::ty::TyCtxt;
use rustc_span::Spanned;

use crate::base::FnCx;
use crate::jsast::{self, Stmt};

const STR_SECTION_PREFIX: &str = "rcgjs.str.";

/// Returns the operation name after `"rcgjs.str."` if `def_id` is a `String` marker function.
pub(crate) fn str_section(tcx: TyCtxt<'_>, def_id: DefId) -> Option<String> {
    super::link_section_payload(tcx, def_id, STR_SECTION_PREFIX)
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// Lowers a call to a `#[link_section = "rcgjs.str.*"]` marker in Pass 1 (Object model).
    pub(crate) fn codegen_str_marker(
        &self,
        marker: &str,
        args: &[Spanned<Operand<'tcx>>],
        destination: Place<'tcx>,
    ) -> Vec<Stmt> {
        let member = match marker {
            "as_str" => "str_as_str",
            "from_str" => "str_from_str",
            "push_str" => "str_push_str",
            "push_char" => "str_push_char",
            "into_raw" => "str_into_raw",
            _ => {
                return vec![jsast::expr_stmt(self.zombie(format!(
                    "unknown `rcgjs.str.{marker}` marker"
                )))];
            }
        };
        let lowered: Vec<_> = args.iter().map(|a| self.codegen_operand(&a.node)).collect();
        let expr = jsast::rt_call(member, lowered);
        let (_, dest_ty) = self.codegen_place(destination);
        if crate::value::is_zst(self.tcx, dest_ty) {
            vec![jsast::expr_stmt(expr)]
        } else {
            self.write_place(destination, expr)
        }
    }
}
