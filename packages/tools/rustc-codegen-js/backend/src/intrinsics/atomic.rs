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
            let updated = value::int_of(self.fx.tcx, pointee)
                .and_then(|int| numeric::update(name, int, old.clone(), self.arg(1)));
            let Some(updated) = updated else {
                return Some(self.unsupported(format!(
                    "an atomic `{name}` on `{pointee}` is not supported by rustc_codegen_js"
                )));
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
}
