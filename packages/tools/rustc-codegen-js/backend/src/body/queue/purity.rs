//! Purity: which expressions may move past which, and past what.

use super::*;

/// The pointer of a `p.buf[p.off]` slot dereference, when that is what this index is.
///
/// The shape matters twice: it is one read of a place rather than two of a pointer, and the
/// pointer's expression can be substituted into it *because* folding a slot literal's properties
/// away (`jsast::member`) leaves an ordinary assignable `x[0]` behind.
pub(super) fn slot_deref_name<'a>(object: &'a Expr, index: &'a Expr) -> Option<&'a str> {
    let (Expr::Member(buffer, buf), Expr::Member(offset, off)) = (object, index) else {
        return None;
    };
    if buf != crate::ptr::BUF || off != crate::ptr::OFF {
        return None;
    }
    match (&**buffer, &**offset) {
        (Expr::Ident(pointer), Expr::Ident(same)) if pointer == same => Some(pointer),
        _ => None,
    }
}

/// Whether an expression may be written twice, once in each half of `p.buf[p.off]`.
///
/// Two cases, and both cost nothing:
///
/// * a **slot literal**, because reading a property out of one folds it away entirely
///   ([`jsast::member`]), so `{ buf: x, off: 0 }.buf[{ buf: x, off: 0 }.off]` prints as `x[0]`;
/// * a **place expression** — a name, or a chain of fixed field and element reads over one — of
///   which two adjacent evaluations always agree, because a slot dereference evaluates nothing
///   between them, and which is no longer than the temporary it saves.
///
/// Anything that calls, assigns or allocates is excluded: evaluating it twice would do it twice.
pub(super) fn duplicable_pointer(value: &Expr) -> bool {
    match value {
        Expr::Object(entries) => {
            jsast::folds_property(entries, crate::ptr::BUF)
                && jsast::folds_property(entries, crate::ptr::OFF)
        }
        Expr::Ident(_) => true,
        Expr::Member(object, _) => duplicable_pointer(object),
        Expr::Index(object, index) => {
            duplicable_pointer(object)
                && matches!(&**index, Expr::Num(_) | Expr::Str(_) | Expr::Ident(_))
        }
        _ => false,
    }
}

/// Whether an expression names one of the runtime's own globals.
pub(super) fn pure_global(expr: &Expr) -> bool {
    matches!(expr, Expr::Ident(name) if PURE_GLOBALS.contains(&name.as_str()))
}

// ---------------------------------------------------------------------------
// Walking the tree of an emitted statement
// ---------------------------------------------------------------------------

/// Properties on `__rt` that mutate at runtime (stack pointer, resized linear memory views,
/// static cache) and therefore read mutable state rather than constant function references.
pub(super) fn is_mutable_rt_member(object: &Expr, prop: &str) -> bool {
    matches!(object, Expr::Ident(name) if name == "__rt")
        && matches!(
            prop,
            "sp" | "U8" | "I8" | "U16" | "I16" | "I32" | "U32" | "F32" | "F64" | "U64" | "I64" | "DV" | "_ls"
        )
}

impl Queuer {
    /// How freely `expr` may be moved.
    ///
    /// The classification is structural, over the JavaScript the lowering produced rather than
    /// over MIR, because that is what gets moved. It errs towards [`Purity::Effect`]: an
    /// expression the pass does not recognize is one it will not reorder.
    pub(super) fn purity(&self, expr: &Expr) -> Purity {
        match expr {
            Expr::Num(_)
            | Expr::BigInt(_)
            | Expr::Str(_)
            | Expr::Bool(_)
            | Expr::Undefined
            | Expr::Null => Purity::Const,
            // A function body is not evaluated where it is written. Whether it *closes over*
            // something that changes does not matter either: it closes over the variable, so
            // building the closure later still reads the same slot when it eventually runs.
            Expr::Arrow(..) => Purity::Const,
            Expr::Ident(name) => self.ident_purity(name),
            // `Math.imul` is a constant; `__rt.sp`/`__rt.DV`/`__rt.U8` mutate on stack/heap ops;
            // `p.x` is a read of memory something else may write.
            Expr::Member(object, prop) => match pure_global(object) {
                true if is_mutable_rt_member(object, prop) => Purity::Read,
                true => Purity::Const,
                false => self.purity(object).max(Purity::Read),
            },
            Expr::Index(object, index) => {
                self.purity(object).max(self.purity(index)).max(Purity::Read)
            }
            Expr::Call(callee, args) => {
                let mut purity = self.callee_purity(callee);
                for arg in args {
                    purity = purity.max(self.purity(arg));
                }
                purity
            }
            // `new Array(n)` is a fresh array and nothing else; anything else built with `new` is
            // an `Error` on its way to a `throw`.
            Expr::New(callee, args) => {
                let mut purity = match &**callee {
                    Expr::Ident(name) if name == "Array" => Purity::Read,
                    _ => Purity::Effect,
                };
                for arg in args {
                    purity = purity.max(self.purity(arg));
                }
                purity
            }
            Expr::Unary(_, operand) => self.purity(operand),
            Expr::Binary(_, lhs, rhs) => self.purity(lhs).max(self.purity(rhs)),
            Expr::Assign(..) => Purity::Effect,
            Expr::Cond(test, consequent, alternate) => {
                self.purity(test).max(self.purity(consequent)).max(self.purity(alternate))
            }
            Expr::Object(entries) => {
                entries.iter().fold(Purity::Const, |acc, (_, value)| acc.max(self.purity(value)))
            }
            Expr::Array(items) | Expr::Seq(items) => {
                items.iter().fold(Purity::Const, |acc, item| acc.max(self.purity(item)))
            }
        }
    }

    /// Reading a name: constant when the value behind it cannot change.
    ///
    /// A hoisted constant is recognised by its spelling (`naming.rs`): it is a module level
    /// `const` nothing ever assigns to, so reading it is as movable as the literal it replaced —
    /// without this, hoisting would make the queue *less* able to fold a caller location into the
    /// call that takes it than it was when the location was written out inline.
    pub(super) fn ident_purity(&self, name: &str) -> Purity {
        if self.immutable.contains(name)
            || PURE_GLOBALS.contains(&name)
            || crate::naming::is_hoisted_const(name)
        {
            Purity::Const
        } else {
            // A `static`, a compiler temporary, or a local assigned more than once.
            Purity::Read
        }
    }

    /// What calling `callee` does, ignoring its arguments.
    ///
    /// Only the handful of shapes the backend emits are recognized. A call to a compiled Rust
    /// function is opaque and so is an effect, which is what stops the queue from carrying a
    /// memory read across one.
    pub(super) fn callee_purity(&self, callee: &Expr) -> Purity {
        match callee {
            Expr::Member(object, method) => match (&**object, method.as_str()) {
                (Expr::Ident(name), _) if name == "Math" => Purity::Const,
                (Expr::Ident(name), _) if name == "BigInt" || name == "Number" => Purity::Const,
                // `Object.assign({}, v)` is how an aggregate is cloned.
                (Expr::Ident(name), "assign") if name == "Object" => Purity::Read,
                // The saturating float casts; every other shim member has effects.
                (Expr::Ident(name), "f2i" | "f2i_big") if name == "__rt" => Purity::Read,
                // The `str` conversions. Each is a function of its arguments and writes nothing a
                // program can read: `str_bytes` fills a memo, but the identity that memo restores
                // is documented as not guaranteed, so nothing may depend on where the call lands.
                // `Read` rather than `Const` because the byte buffer it hands back is a place
                // another statement may write through.
                (Expr::Ident(name), "str_bytes" | "str_len" | "bytes_str")
                    if name == "__rt" =>
                {
                    Purity::Read
                }
                // The pointer helpers that only *read*. Each is a function of the places its
                // arguments name, so moving one changes nothing that another statement between
                // here and there could observe:
                //
                // * `box` and `addr` memoize in a `WeakMap`, which is a write no program can see —
                //   the answer for one buffer is the same wherever the call lands;
                // * `ptr_eq`, `ptr_cmp` and `compare_bytes` read memory and report on it, and
                //   `compare_bytes` is a read of two runs of elements even though its siblings in
                //   the same family write;
                // * `offset`, `recast`, `unscale`, `unwindow`, `thin`, `field` and `run` build a new
                //   record out of an old one;
                // * `made`, and some of those, put an empty aggregate where nothing was written yet,
                //   which is the same wherever the call lands before the first write;
                // * `shallow_copy` and `clone_val` build a new aggregate out of an old one, which is
                //   what `Object.assign({}, v)` does above;
                // * `read_array` copies elements out, and `array_ref` names them without copying,
                //   memoizing the view it hands back the way `box` memoizes a slot.
                //
                // `Read` and not `Const` for all of them: what they read is memory another
                // statement may write, so they may not be carried across a write.
                (
                    Expr::Ident(name),
                    "box" | "addr" | "ptr_eq" | "ptr_cmp" | "compare_bytes" | "offset"
                    | "recast" | "unscale" | "unwindow" | "thin" | "field" | "run" | "made"
                    | "read_array" | "array_ref" | "lin_window"
                    | "pun"
                    | "shallow_copy" | "clone_val",
                ) if name == "__rt" => Purity::Read,
                // Everything else in the shim writes: `copy`, `copy_nonoverlapping`,
                // `write_bytes`, `write_array` and `overwrite` all store through a pointer, and a
                // store may not move at all.
                (Expr::Ident(name), _) if name == "__rt" => Purity::Effect,
                // Linear-memory DataView reads (`__rt.DV.get*`) only read linear memory and never
                // write; writes (`set*`) stay `Purity::Effect`.
                (
                    Expr::Member(rt, view),
                    "getInt8" | "getUint8" | "getInt16" | "getUint16" | "getInt32" | "getUint32"
                    | "getFloat32" | "getFloat64" | "getBigInt64" | "getBigUint64",
                ) if matches!(&**rt, Expr::Ident(name) if name == "__rt") && view == "DV" => {
                    Purity::Read
                }
                // An accessor's getter, an array copy, a fill of a fresh array.
                (object, "get" | "slice" | "fill") => self.purity(object).max(Purity::Read),
                _ => Purity::Effect,
            },
            Expr::Ident(name) if name == "BigInt" || name == "Number" => Purity::Const,
            Expr::Ident(name) if name == "Array" => Purity::Read,
            _ => Purity::Effect,
        }
    }
}
