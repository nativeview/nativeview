//! Integer intrinsics: wrapping, saturating and overflowing arithmetic, rotations, comparisons and
//! the bit operations, on both the number and the `BigInt` representation.

use super::*;

impl<'tcx> Intrinsic<'_, 'tcx> {
    pub(super) fn integer(&self, name: &str) -> Option<Outcome> {
        let bit_op = matches!(
            name,
            "ctpop" | "ctlz" | "ctlz_nonzero" | "cttz" | "cttz_nonzero" | "bswap" | "bitreverse"
        );
        let arithmetic = matches!(
            name,
            "wrapping_add"
                | "wrapping_sub"
                | "wrapping_mul"
                | "unchecked_add"
                | "unchecked_sub"
                | "unchecked_mul"
                | "unchecked_div"
                | "unchecked_rem"
                | "unchecked_shl"
                | "unchecked_shr"
                | "exact_div"
                | "disjoint_bitor"
                | "saturating_add"
                | "saturating_sub"
                | "add_with_overflow"
                | "sub_with_overflow"
                | "mul_with_overflow"
                | "rotate_left"
                | "rotate_right"
        );
        if !bit_op && !arithmetic && name != "three_way_compare" {
            return None;
        }

        // The type the operation happens at: the first operand's. It is not the destination's —
        // `ctpop` returns a `u32` whatever it counted, and `three_way_compare` an `Ordering`.
        let operand_ty = self.arg_ty(0);
        if name == "three_way_compare" {
            return Some(self.three_way_compare(operand_ty));
        }

        // `disjoint_bitor` is defined on `bool` as well as on the integers, and there it is the
        // ordinary `||`: the operands are promised to share no bit, and with one bit each that
        // means at most one of them is `true`. `Option`'s niche helpers reach it.
        if name == "disjoint_bitor" && matches!(operand_ty.kind(), ty::Bool) {
            return Some(Outcome::Value(jsast::binary(JsBinOp::Or, self.arg(0), self.arg(1))));
        }
        let Some((signed, bits)) = int_info(self.fx.tcx, operand_ty) else {
            return Some(self.unsupported(format!(
                "`{name}` on `{operand_ty}` is not supported by rustc_codegen_js"
            )));
        };
        let int = Int { repr: int_repr(operand_ty), signed, bits };

        Some(if bit_op { self.bit_op(name, int) } else { self.arithmetic(name, int) })
    }

    /// `wrapping_*`, `unchecked_*`, `saturating_*`, `*_with_overflow`, `rotate_*`.
    pub(super) fn arithmetic(&self, name: &str, int: Int) -> Outcome {
        let lhs = self.arg(0);
        let rhs = self.arg(1);
        let truncate = |value: Expr| mask(int.repr, int.signed, int.bits, value);

        match name {
            "wrapping_add" | "unchecked_add" => {
                Outcome::Value(truncate(jsast::binary(JsBinOp::Add, lhs, rhs)))
            }
            "wrapping_sub" | "unchecked_sub" => {
                Outcome::Value(truncate(jsast::binary(JsBinOp::Sub, lhs, rhs)))
            }
            "wrapping_mul" | "unchecked_mul" => Outcome::Value(truncate(int.multiply(lhs, rhs))),
            // `| 0`, `>>> 0` and `<< n >> n` all truncate toward zero, and a `BigInt` division
            // already does; `exact_div` promises the division came out exact anyway.
            "unchecked_div" | "exact_div" => {
                Outcome::Value(truncate(jsast::binary(JsBinOp::Div, lhs, rhs)))
            }
            "unchecked_rem" => Outcome::Value(truncate(jsast::binary(JsBinOp::Rem, lhs, rhs))),
            // The operands are promised to have no bit in common, so `|` is the sum.
            "disjoint_bitor" => Outcome::Value(truncate(jsast::binary(JsBinOp::BitOr, lhs, rhs))),
            "unchecked_shl" => {
                let amount = self.shift_amount(int, rhs);
                Outcome::Value(truncate(jsast::binary(JsBinOp::Shl, lhs, amount)))
            }
            "unchecked_shr" => {
                let amount = self.shift_amount(int, rhs);
                Outcome::Value(truncate(int.shift_right(lhs, amount)))
            }
            "saturating_add" | "saturating_sub" => self.saturating(name == "saturating_add", int),
            "add_with_overflow" | "sub_with_overflow" | "mul_with_overflow" => {
                self.with_overflow(name, int)
            }
            "rotate_left" | "rotate_right" => self.rotate(name == "rotate_left", int),
            _ => self.unsupported(format!("`{name}` is not supported by rustc_codegen_js")),
        }
    }

    /// `saturating_add` / `saturating_sub`: the exact result, clamped to the type's range.
    ///
    /// The sum of two values of at most 32 bits is exact in a double, and a `BigInt` sum is exact
    /// by construction, so the clamp only has to compare.
    pub(super) fn saturating(&self, add: bool, int: Int) -> Outcome {
        let op = if add { JsBinOp::Add } else { JsBinOp::Sub };
        let sum = self.temp(jsast::binary(op, self.arg(0), self.arg(1)));
        let (min, max) = int.range();
        Outcome::Value(jsast::cond(
            jsast::binary(JsBinOp::Gt, sum.clone(), max.clone()),
            max,
            jsast::cond(jsast::binary(JsBinOp::Lt, sum.clone(), min.clone()), min, sum),
        ))
    }

    /// `add_with_overflow` and its siblings: the wrapped result paired with whether it wrapped.
    /// The destination is a `(T, bool)` tuple, which is a two element JS array.
    pub(super) fn with_overflow(&self, name: &str, int: Int) -> Outcome {
        let lhs = self.arg(0);
        let rhs = self.arg(1);
        let exact = match name {
            "add_with_overflow" => jsast::binary(JsBinOp::Add, lhs, rhs),
            "sub_with_overflow" => jsast::binary(JsBinOp::Sub, lhs, rhs),
            // A 32 bit product overflows a double's 53 bit mantissa, so this is not always the
            // exact product. It does not have to be: it is only compared for *equality* with the
            // wrapped result, and a rounded product that overflowed is never equal to it.
            _ => jsast::binary(JsBinOp::Mul, lhs, rhs),
        };
        let exact = self.temp(exact);
        let wrapped = self.temp(mask(int.repr, int.signed, int.bits, exact.clone()));
        Outcome::Value(jsast::array(vec![
            wrapped.clone(),
            jsast::binary(JsBinOp::StrictNe, wrapped, exact),
        ]))
    }

    /// `rotate_left` / `rotate_right`, as the pair of shifts JavaScript spells directly.
    pub(super) fn rotate(&self, left: bool, int: Int) -> Outcome {
        let value = self.temp(int.zero_extend(self.arg(0)));
        // The rotate amount is a `u32` and the width is a power of two, so masking is the modulo.
        let amount =
            self.temp(jsast::binary(JsBinOp::BitAnd, self.arg(1), jsast::num((int.bits - 1) as f64)));
        let amount = match int.repr {
            IntRepr::BigInt => jsast::to_bigint(amount),
            IntRepr::Number => amount,
        };
        let width = int.literal(int.bits as i128);
        let (up, down) = if left {
            (amount.clone(), jsast::binary(JsBinOp::Sub, width, amount))
        } else {
            (jsast::binary(JsBinOp::Sub, width, amount.clone()), amount)
        };
        // A rotate by zero comes out right on its own: `x >>> 32` is `x` for a 32 bit number (the
        // shift amount is masked to five bits) and `x >>> bits` is zero for anything narrower,
        // because the value was zero extended first.
        Outcome::Value(mask(
            int.repr,
            int.signed,
            int.bits,
            jsast::binary(
                JsBinOp::BitOr,
                jsast::binary(JsBinOp::Shl, value.clone(), up),
                int.unsigned().shift_right(value, down),
            ),
        ))
    }

    /// `three_way_compare`, whose result is a `core::cmp::Ordering`.
    ///
    /// `Ordering` is a fieldless `#[repr(i8)]` enum, so each of the three is the plain number its
    /// discriminant is. The variants are looked up by name and built through `value/`, so that
    /// this spells them exactly the way `rvalue/`'s `Rvalue::Aggregate` does.
    pub(super) fn three_way_compare(&self, operand_ty: Ty<'tcx>) -> Outcome {
        let ordering_ty = self.ret_ty();
        let ty::Adt(def, _) = ordering_ty.kind() else {
            return self.unsupported(format!(
                "`three_way_compare` returned `{ordering_ty}`, which is not an `Ordering`"
            ));
        };
        let variant = |wanted: &str| -> Option<Expr> {
            let index = def
                .variants()
                .iter_enumerated()
                .find_map(|(index, variant)| (variant.name.as_str() == wanted).then_some(index))?;
            value::enum_value(self.fx.tcx, ordering_ty, index, Vec::new())
        };
        let (Some(less), Some(equal), Some(greater)) =
            (variant("Less"), variant("Equal"), variant("Greater"))
        else {
            return self.unsupported(format!(
                "`three_way_compare` returned `{ordering_ty}`, which is not an `Ordering`"
            ));
        };
        if int_info(self.fx.tcx, operand_ty).is_none()
            && !matches!(operand_ty.kind(), ty::Bool | ty::Char)
        {
            return self.unsupported(format!(
                "`three_way_compare` on `{operand_ty}` is not supported by rustc_codegen_js"
            ));
        }
        Outcome::Value(jsast::cond(
            jsast::binary(JsBinOp::Lt, self.arg(0), self.arg(1)),
            less,
            jsast::cond(
                jsast::binary(JsBinOp::StrictEq, self.arg(0), self.arg(1)),
                equal,
                greater,
            ),
        ))
    }

    pub(super) fn bit_op(&self, name: &str, int: Int) -> Outcome {
        match int.repr {
            IntRepr::Number => self.bit_op_number(name, int),
            IntRepr::BigInt => self.bit_op_bigint(name, int),
        }
    }

    /// `ctpop`, `ctlz`, `cttz`, `bswap` and `bitreverse` on a number, as the 32 bit folklore.
    pub(super) fn bit_op_number(&self, name: &str, int: Int) -> Outcome {
        let value = int.zero_extend(self.arg(0));
        let truncate = |value: Expr| mask(int.repr, int.signed, int.bits, value);
        let and = |lhs: Expr, rhs: u32| jsast::binary(JsBinOp::BitAnd, lhs, jsast::num(rhs as f64));
        let ushr = |lhs: Expr, rhs: u32| jsast::binary(JsBinOp::UShr, lhs, jsast::num(rhs as f64));
        let shl = |lhs: Expr, rhs: u32| jsast::binary(JsBinOp::Shl, lhs, jsast::num(rhs as f64));
        let or = |lhs: Expr, rhs: Expr| jsast::binary(JsBinOp::BitOr, lhs, rhs);
        let math = |method: &str, arg: Expr| {
            jsast::call(jsast::member(jsast::id("Math"), method), vec![arg])
        };

        match name {
            // `Math.clz32` counts over 32 bits; a narrower type has that many leading zeros fewer.
            "ctlz" | "ctlz_nonzero" => {
                let leading = math("clz32", value);
                Outcome::Value(if int.bits == 32 {
                    leading
                } else {
                    jsast::binary(JsBinOp::Sub, leading, jsast::num((32 - int.bits) as f64))
                })
            }
            // `x & -x` isolates the lowest set bit, whose index is `31 - clz32`.
            "cttz" | "cttz_nonzero" => {
                let value = self.temp(value);
                let lowest =
                    jsast::binary(JsBinOp::BitAnd, value.clone(), jsast::neg(value.clone()));
                Outcome::Value(jsast::cond(
                    jsast::binary(JsBinOp::StrictEq, value, jsast::num(0)),
                    jsast::num(int.bits as f64),
                    jsast::binary(JsBinOp::Sub, jsast::num(31), math("clz32", lowest)),
                ))
            }
            "ctpop" => {
                let slot = self.temp(value);
                let set = |expr: Expr| jsast::assign_stmt(slot.clone(), expr);
                self.prelude.borrow_mut().extend([
                    set(jsast::binary(
                        JsBinOp::Sub,
                        slot.clone(),
                        and(ushr(slot.clone(), 1), 0x5555_5555),
                    )),
                    set(jsast::binary(
                        JsBinOp::Add,
                        and(slot.clone(), 0x3333_3333),
                        and(ushr(slot.clone(), 2), 0x3333_3333),
                    )),
                    set(and(
                        jsast::binary(JsBinOp::Add, slot.clone(), ushr(slot.clone(), 4)),
                        0x0f0f_0f0f,
                    )),
                ]);
                // The four byte sums, summed into the top byte by one multiply.
                Outcome::Value(ushr(jsast::imul(slot, jsast::num(0x0101_0101u32 as f64)), 24))
            }
            "bswap" => match int.bits {
                8 => Outcome::Value(self.arg(0)),
                16 => {
                    let value = self.temp(value);
                    Outcome::Value(truncate(or(ushr(value.clone(), 8), shl(value, 8))))
                }
                _ => {
                    let value = self.temp(value);
                    Outcome::Value(truncate(or(
                        or(ushr(value.clone(), 24), and(ushr(value.clone(), 8), 0x0000_ff00)),
                        or(and(shl(value.clone(), 8), 0x00ff_0000), shl(value, 24)),
                    )))
                }
            },
            "bitreverse" => {
                let slot = self.temp(value);
                let set = |expr: Expr| jsast::assign_stmt(slot.clone(), expr);
                let swap = |width: u32, pattern: u32| {
                    or(and(ushr(slot.clone(), width), pattern), shl(and(slot.clone(), pattern), width))
                };
                self.prelude.borrow_mut().extend([
                    set(swap(1, 0x5555_5555)),
                    set(swap(2, 0x3333_3333)),
                    set(swap(4, 0x0f0f_0f0f)),
                    set(swap(8, 0x00ff_00ff)),
                    set(or(ushr(slot.clone(), 16), shl(slot.clone(), 16))),
                ]);
                // The reversal happened over 32 bits, so a narrower value ends up in the high bits
                // and has to come back down.
                Outcome::Value(truncate(if int.bits == 32 {
                    slot
                } else {
                    ushr(slot, 32 - int.bits)
                }))
            }
            _ => self.unsupported(format!("`{name}` is not supported by rustc_codegen_js")),
        }
    }

    /// The same operations on a `BigInt`, as small loops.
    ///
    /// There is no 128 bit bit twiddling in JavaScript to borrow, and none of these is on a hot
    /// path: a loop that is obviously right beats a clever split into 32 bit halves.
    pub(super) fn bit_op_bigint(&self, name: &str, int: Int) -> Outcome {
        let zero = jsast::bigint(0u32);
        let one = jsast::bigint(1u32);
        let value = self.temp(int.zero_extend(self.arg(0)));
        let shift_down = |by: u32| {
            jsast::assign_stmt(
                value.clone(),
                jsast::binary(JsBinOp::Shr, value.clone(), jsast::bigint(by)),
            )
        };
        let step = |counter: &Expr, by: f64| {
            jsast::assign_stmt(
                counter.clone(),
                jsast::binary(JsBinOp::Add, counter.clone(), jsast::num(by)),
            )
        };

        match name {
            "ctpop" => {
                let count = self.temp(jsast::num(0));
                self.prelude.borrow_mut().push(jsast::while_(
                    jsast::binary(JsBinOp::StrictNe, value.clone(), zero),
                    vec![
                        jsast::assign_stmt(
                            count.clone(),
                            jsast::binary(
                                JsBinOp::Add,
                                count.clone(),
                                jsast::to_number(jsast::binary(
                                    JsBinOp::BitAnd,
                                    value.clone(),
                                    one,
                                )),
                            ),
                        ),
                        shift_down(1),
                    ],
                ));
                Outcome::Value(count)
            }
            "ctlz" | "ctlz_nonzero" => {
                let count = self.temp(jsast::num(int.bits as f64));
                self.prelude.borrow_mut().push(jsast::while_(
                    jsast::binary(JsBinOp::StrictNe, value.clone(), zero),
                    vec![step(&count, -1.0), shift_down(1)],
                ));
                Outcome::Value(count)
            }
            "cttz" | "cttz_nonzero" => {
                let count = self.temp(jsast::num(0));
                self.prelude.borrow_mut().push(jsast::if_else(
                    jsast::binary(JsBinOp::StrictEq, value.clone(), zero.clone()),
                    vec![jsast::assign_stmt(count.clone(), jsast::num(int.bits as f64))],
                    vec![jsast::while_(
                        jsast::binary(
                            JsBinOp::StrictEq,
                            jsast::binary(JsBinOp::BitAnd, value.clone(), one),
                            zero,
                        ),
                        vec![step(&count, 1.0), shift_down(1)],
                    )],
                ));
                Outcome::Value(count)
            }
            // Both are the same loop over a different chunk width: take the low chunk off one end
            // and push it onto the other.
            "bswap" | "bitreverse" => {
                let (width, chunk, chunks) = if name == "bswap" {
                    (8u32, jsast::bigint(255u32), int.bits / 8)
                } else {
                    (1u32, one, int.bits)
                };
                let out = self.temp(zero);
                let index = self.temp(jsast::num(0));
                self.prelude.borrow_mut().push(jsast::while_(
                    jsast::binary(JsBinOp::Lt, index.clone(), jsast::num(chunks as f64)),
                    vec![
                        jsast::assign_stmt(
                            out.clone(),
                            jsast::binary(
                                JsBinOp::BitOr,
                                jsast::binary(JsBinOp::Shl, out.clone(), jsast::bigint(width)),
                                jsast::binary(JsBinOp::BitAnd, value.clone(), chunk),
                            ),
                        ),
                        shift_down(width),
                        step(&index, 1.0),
                    ],
                ));
                Outcome::Value(mask(int.repr, int.signed, int.bits, out))
            }
            _ => self.unsupported(format!("`{name}` is not supported by rustc_codegen_js")),
        }
    }

    /// A shift amount, converted into the representation the shifted type uses.
    pub(super) fn shift_amount(&self, int: Int, amount: Expr) -> Expr {
        match (int.repr, int_repr(self.arg_ty(1))) {
            (IntRepr::BigInt, IntRepr::Number) => jsast::to_bigint(amount),
            // Narrow first: a shift amount only ever uses its low bits, and `Number` of a large
            // `BigInt` rounds.
            (IntRepr::Number, IntRepr::BigInt) => {
                jsast::to_number(jsast::bigint_mask(false, 32, amount))
            }
            _ => amount,
        }
    }

    // ---------------------------------------------------------------------------------------
    // Floats
    // ---------------------------------------------------------------------------------------
}
