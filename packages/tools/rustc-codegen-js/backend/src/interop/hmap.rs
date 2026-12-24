//! JS-native `std::collections::{HashMap, HashSet}` markers (`#[link_section = "rcgjs.hmap.*"]`).
//!
//! Tier 1 vs Tier 2 dispatch lives in `library/std/src/collections/hash/raw.rs` via
//! `min_specialization` (`IsStdHasher` + `DirectKey`), so the backend only maps each
//! `rcgjs.hmap.<op>` marker directly to its corresponding `__rt.hmap_*` runtime helper
//! (or identity passthrough for `key_prim`).

use rustc_hir::def_id::DefId;
use rustc_middle::mir::{Operand, Place};
use rustc_middle::ty::TyCtxt;
use rustc_span::Spanned;

use crate::base::FnCx;
use crate::jsast::{self, Expr, Stmt};

pub(crate) const HMAP_PREFIX: &str = "rcgjs.hmap.";

/// Returns the operation name after `"rcgjs.hmap."` if `def_id` is a `HashMap` kernel marker.
pub(crate) fn hmap_section(tcx: TyCtxt<'_>, def_id: DefId) -> Option<String> {
    super::link_section_payload(tcx, def_id, HMAP_PREFIX)
}

/// Lowers a `rcgjs.hmap.<op>` call given already-lowered JS argument expressions.
/// Shared by Pass 1 (`FnCx`) and Pass 2 (`lower::marker`).
pub(crate) fn lower_hmap_expr(op: &str, args: Vec<Expr>) -> Option<Expr> {
    match op {
        "key_prim" => Some(args.into_iter().next().unwrap_or_else(jsast::undefined)),
        "key_str" => Some(jsast::rt_call("as_str", args)),
        "key_typeid" => Some(jsast::rt_call("hmap_typeid", args)),
        "new" => Some(jsast::rt_call("hmap_new", Vec::new())),
        "len" => Some(jsast::rt_call("hmap_len", args)),
        "clear" => Some(jsast::rt_call("hmap_clear", args)),
        "dget" => Some(jsast::rt_call("hmap_dget", args)),
        "dset" => Some(jsast::rt_call("hmap_dset", args)),
        "ddel" => Some(jsast::rt_call("hmap_ddel", args)),
        "wrap_key" => Some(jsast::rt_call("hmap_wrap_key", args)),
        "dset_tok" => Some(jsast::rt_call("hmap_dset_tok", args)),
        "ddel_tok" => Some(jsast::rt_call("hmap_ddel_tok", args)),
        "blen" => Some(jsast::rt_call("hmap_blen", args)),
        "bget" => Some(jsast::rt_call("hmap_bget", args)),
        "bpush" => Some(jsast::rt_call("hmap_bpush", args)),
        "bdel" => Some(jsast::rt_call("hmap_bdel", args)),
        "bpush_tok" => Some(jsast::rt_call("hmap_bpush_tok", args)),
        "bdel_tok" => Some(jsast::rt_call("hmap_bdel_tok", args)),
        "entries" => Some(jsast::rt_call("hmap_entries", args)),
        "pairs" => Some(jsast::rt_call("hmap_pairs", args)),
        "del_kp" => Some(jsast::rt_call("hmap_del_kp", args)),
        "arr_len" => Some(jsast::rt_call("hmap_arr_len", args)),
        "arr_get" => Some(jsast::rt_call("hmap_arr_get", args)),
        _ => None,
    }
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// Lowers a call to a `#[link_section = "rcgjs.hmap.*"]` marker in Pass 1 (Object model).
    pub(crate) fn codegen_hmap_marker(
        &self,
        marker: &str,
        args: &[Spanned<Operand<'tcx>>],
        destination: Place<'tcx>,
    ) -> Vec<Stmt> {
        let lowered: Vec<Expr> =
            args.iter().map(|a| self.at(a.span, || self.codegen_operand(&a.node))).collect();
        let Some(expr) = lower_hmap_expr(marker, lowered) else {
            return vec![jsast::expr_stmt(self.zombie(format!(
                "unknown `{HMAP_PREFIX}{marker}` marker"
            )))];
        };
        let (_, dest_ty) = self.codegen_place(destination);
        if crate::value::is_zst(self.tcx, dest_ty) {
            vec![jsast::expr_stmt(expr)]
        } else {
            self.write_place(destination, expr)
        }
    }
}
