//! Operators: on pointers here, on everything else in `numeric`.

use super::*;

impl<'tcx> FnCx<'_, 'tcx> {
    /// `BinOp::AddWithOverflow` and its siblings: the wrapped result paired with whether it wrapped.
    ///
    /// The destination is a `(T, bool)` tuple, which is a two element JS array. The exact result is
    /// stored in a hoisted function temporary inside a comma sequence expression instead of an
    /// arrow IIFE, avoiding per-op closure allocation and call-frame overhead under `--jitless`
    /// while letting `jsast::index` fold away the tuple when only `.0` or `.1` is consumed.
    fn codegen_with_overflow(&self, op: MirBinOp, ty: Ty<'tcx>, lhs: Expr, rhs: Expr) -> Expr {
        let exact = || jsast::id(self.temp_name());
        let parts = value::int_of(self.tcx, ty)
            .and_then(|int| numeric::overflowing(op.into(), int, lhs, rhs, exact()));
        match parts {
            Some(parts) => jsast::seq(vec![
                parts.exact,
                jsast::array(vec![parts.wrapped, parts.overflowed]),
            ]),
            None => self.no_operator(&op, ty),
        }
    }

    pub(super) fn codegen_binop(
        &self,
        op: MirBinOp,
        ty: Ty<'tcx>,
        rhs_ty: Ty<'tcx>,
        lhs: Expr,
        rhs: Expr,
    ) -> Expr {
        // A pointer is a record rather than a value, so `===` on two of them would compare the
        // identity of two records that name the same place. `ptr/` owns what the comparison
        // means; every pointer relation goes through it.
        if is_pointer(ty) {
            let ptr_op = |js_op: JsBinOp| crate::ptr::cmp(self, ty, js_op, lhs.clone(), rhs.clone());
            return match op {
                MirBinOp::Offset => crate::ptr::add(self, pointee_of(ty), lhs, rhs),
                MirBinOp::Eq => crate::ptr::eq(self, ty, lhs, rhs),
                MirBinOp::Ne => crate::ptr::ne(self, ty, lhs, rhs),
                MirBinOp::Lt => ptr_op(JsBinOp::Lt),
                MirBinOp::Le => ptr_op(JsBinOp::Le),
                MirBinOp::Gt => ptr_op(JsBinOp::Gt),
                MirBinOp::Ge => ptr_op(JsBinOp::Ge),
                _ => self.no_operator(&op, ty),
            };
        }
        if matches!(
            op,
            MirBinOp::AddWithOverflow | MirBinOp::SubWithOverflow | MirBinOp::MulWithOverflow
        ) {
            return self.codegen_with_overflow(op, ty, lhs, rhs);
        }
        // The two operands do not always have the same type: a shift takes its amount at whatever
        // width the source wrote it, so `i64 << u32` has a `BigInt` on the left and a number on the
        // right.
        let kinds = value::scalar_kind(self.tcx, ty).zip(value::scalar_kind(self.tcx, rhs_ty));
        kinds
            .and_then(|(kind, amount)| numeric::binary(op.into(), kind, lhs, rhs, amount))
            .unwrap_or_else(|| self.no_operator(&op, ty))
    }

    pub(super) fn codegen_unop(&self, op: MirUnOp, ty: Ty<'tcx>, value: Expr) -> Expr {
        if op == MirUnOp::PtrMetadata {
            // The fat pointer contract lives in `place.rs`, next to the code that builds the
            // pointers: `&[T]` is `{ buf, off, len }` and `&dyn Trait` is `{ ptr, meta }`.
            return self.ptr_metadata(ty, value);
        }
        value::scalar_kind(self.tcx, ty)
            .and_then(|kind| numeric::unary(op.into(), kind, value))
            .unwrap_or_else(|| self.no_operator(&op, ty))
    }

    fn no_operator(&self, op: &dyn std::fmt::Debug, ty: Ty<'tcx>) -> Expr {
        self.zombie(format!("`{op:?}` on `{ty}` is not supported by rustc_codegen_js"))
    }
}
