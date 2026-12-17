//! Atomics: a single threaded host makes every ordering sequentially consistent.

use super::*;

impl<'tcx> Intrinsic<'_, 'tcx> {
    /// Atomics, lowered as the plain operations they are on a single threaded runtime.
    ///
    /// JavaScript has one thread per realm and no preemption inside a function, so a
    /// read-modify-write sequence *is* atomic and every memory ordering is a no-op.
    pub(super) fn atomic(&self, name: &str) -> Option<Outcome> {
        let mut name = name.strip_prefix("atomic_")?;
        // `atomic_cxchg_seqcst_seqcst` carries two orderings, so strip until nothing is left.
        while let Some(stripped) = ORDERINGS
            .iter()
            .find_map(|ordering| name.strip_suffix(ordering).and_then(|s| s.strip_suffix('_')))
        {
            name = stripped;
        }

        if matches!(name, "fence" | "singlethreadfence") {
            return Some(Outcome::Done(Vec::new()));
        }
        let read_modify_write = matches!(
            name,
            "xadd" | "xsub" | "and" | "nand" | "or" | "xor" | "max" | "min" | "umax" | "umin"
        );
        if !read_modify_write && !matches!(name, "load" | "store" | "xchg" | "cxchg" | "cxchgweak")
        {
            return None;
        }

        let pointee = self.type_at(0);
        let pointer = self.temp(self.arg(0));
        let read = || ptr::deref_read(self.fx, pointee, pointer.clone());
        let write = |value: Expr| ptr::deref_write(self.fx, pointee, pointer.clone(), value);

        if read_modify_write {
            let old = self.temp(read());
            let updated = match self.atomic_update(name, pointee, old.clone()) {
                Ok(updated) => updated,
                Err(outcome) => return Some(outcome),
            };
            self.prelude.borrow_mut().extend(write(updated));
            return Some(Outcome::Value(old));
        }

        Some(match name {
            "load" => Outcome::Value(read()),
            "store" => Outcome::Done(write(self.arg(1))),
            "xchg" => {
                let old = self.temp(read());
                self.prelude.borrow_mut().extend(write(self.arg(1)));
                Outcome::Value(old)
            }
            // Returns `(old, succeeded)`, which is a two element JS array.
            _ => {
                if !compares_by_value(pointee) {
                    return Some(self.unsupported(format!(
                        "an atomic compare and exchange on `{pointee}` is not supported by \
                         rustc_codegen_js: values of that type have no `===` equality"
                    )));
                }
                let old = self.temp(read());
                let matched =
                    self.temp(jsast::binary(JsBinOp::StrictEq, old.clone(), self.arg(1)));
                self.prelude.borrow_mut().push(jsast::if_(matched.clone(), write(self.arg(2))));
                Outcome::Value(jsast::array(vec![old, matched]))
            }
        })
    }

    /// The new value a read-modify-write atomic stores, given the old one.
    pub(super) fn atomic_update(
        &self,
        name: &str,
        pointee: Ty<'tcx>,
        old: Expr,
    ) -> Result<Expr, Outcome> {
        let operand = self.arg(1);
        if matches!(name, "max" | "min" | "umax" | "umin") {
            if !compares_by_value(pointee) {
                return Err(self.unsupported(format!(
                    "an atomic `{name}` on `{pointee}` is not supported by rustc_codegen_js"
                )));
            }
            // An unsigned value is already non-negative in both representations — a number is
            // masked with `>>> 0`, a `BigInt` with `asUintN` — so `<` is the right comparison for
            // the signed and unsigned forms alike.
            let take_operand = if name.ends_with("max") {
                jsast::binary(JsBinOp::Gt, operand.clone(), old.clone())
            } else {
                jsast::binary(JsBinOp::Lt, operand.clone(), old.clone())
            };
            return Ok(jsast::cond(take_operand, operand, old));
        }

        let Some((signed, bits)) = int_info(self.fx.tcx, pointee) else {
            return Err(self.unsupported(format!(
                "an atomic `{name}` on `{pointee}` is not supported by rustc_codegen_js"
            )));
        };
        let repr = int_repr(pointee);
        let combined = match name {
            "xadd" => jsast::binary(JsBinOp::Add, old, operand),
            "xsub" => jsast::binary(JsBinOp::Sub, old, operand),
            "and" => jsast::binary(JsBinOp::BitAnd, old, operand),
            "or" => jsast::binary(JsBinOp::BitOr, old, operand),
            "xor" => jsast::binary(JsBinOp::BitXor, old, operand),
            _ => jsast::bit_not(jsast::binary(JsBinOp::BitAnd, old, operand)),
        };
        Ok(mask(repr, signed, bits, combined))
    }

    // ---------------------------------------------------------------------------------------
    // Plumbing
    // ---------------------------------------------------------------------------------------
}
