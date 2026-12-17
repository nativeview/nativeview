//! Float intrinsics: the `Math` functions, float to int conversion and rounding.

use super::*;

impl<'tcx> Intrinsic<'_, 'tcx> {
    pub(super) fn float(&self, name: &str) -> Option<Outcome> {
        // The one arm whose result is not a float.
        if name == "float_to_int_unchecked" {
            return Some(self.float_to_int());
        }

        let base = name.strip_suffix("f32").or_else(|| name.strip_suffix("f64")).unwrap_or(name);
        let math = |method: &str, arity: usize| {
            let args = (0..arity).map(|i| self.arg(i)).collect();
            jsast::call(jsast::member(jsast::id("Math"), method), args)
        };
        let binary = |op: JsBinOp| jsast::binary(op, self.arg(0), self.arg(1));

        let value = match base {
            "sqrt" => math("sqrt", 1),
            "sin" => math("sin", 1),
            "cos" => math("cos", 1),
            "exp" => math("exp", 1),
            "log" => math("log", 1),
            "log2" => math("log2", 1),
            "log10" => math("log10", 1),
            "floor" => math("floor", 1),
            "ceil" => math("ceil", 1),
            "trunc" => math("trunc", 1),
            "fabs" => math("abs", 1),
            // `powi` takes an `i32` exponent, which `Math.pow` is happy to take as a number.
            "pow" | "powi" => math("pow", 2),
            "exp2" => jsast::call(
                jsast::member(jsast::id("Math"), "pow"),
                vec![jsast::num(2), self.arg(0)],
            ),
            // JavaScript's `Math.min`/`Math.max` already are IEEE 754 `minimum`/`maximum`: `-0` is
            // ordered below `+0`, and a NaN operand makes the result NaN.
            "minimum" => math("min", 2),
            "maximum" => math("max", 2),
            // `minimumNumber`: the operand that is not NaN. Spelled the way `core`'s own fallback
            // body spells it, so the `-0`/`+0` tie breaks the same way.
            "minimum_number_nsz" | "maximum_number_nsz" | "minimum_number_nsz_" | "maximum_number_nsz_" => {
                let (x, y) = (self.arg(0), self.arg(1));
                let take_y = if base.starts_with("minimum") {
                    jsast::binary(JsBinOp::Le, y.clone(), x.clone())
                } else {
                    jsast::binary(JsBinOp::Ge, y.clone(), x.clone())
                };
                let x_is_nan = jsast::binary(JsBinOp::StrictNe, x.clone(), x.clone());
                jsast::cond(jsast::binary(JsBinOp::Or, x_is_nan, take_y), y, x)
            }
            // Rust rounds a tie away from zero; `Math.round` rounds it toward positive infinity.
            "round" => {
                let x = self.temp(self.arg(0));
                let round =
                    |value: Expr| jsast::call(jsast::member(jsast::id("Math"), "round"), vec![value]);
                jsast::cond(
                    jsast::binary(JsBinOp::Lt, x.clone(), jsast::num(0)),
                    jsast::neg(round(jsast::neg(x.clone()))),
                    round(x),
                )
            }
            "round_ties_even" | "round_ties_even_" => return Some(self.round_ties_even()),
            "copysign" => {
                let (x, y) = (self.arg(0), self.arg(1));
                let magnitude = jsast::call(jsast::member(jsast::id("Math"), "abs"), vec![x]);
                // `Object.is(y, -0)` is the only way to tell `-0` from `+0` in JavaScript.
                let negative = jsast::binary(
                    JsBinOp::Or,
                    jsast::binary(JsBinOp::Lt, y.clone(), jsast::num(0)),
                    jsast::call(
                        jsast::member(jsast::id("Object"), "is"),
                        vec![y, jsast::num(-0.0)],
                    ),
                );
                jsast::cond(negative, jsast::neg(magnitude.clone()), magnitude)
            }
            // A fused multiply-add rounds once; JavaScript has no way to ask for that, so this
            // rounds twice. `fmuladd` explicitly permits that, `fma` does not — the deviation is
            // at most one ulp, and is the price of not shipping a soft-float `fma`.
            "fma" | "fmuladd" => jsast::binary(
                JsBinOp::Add,
                jsast::binary(JsBinOp::Mul, self.arg(0), self.arg(1)),
                self.arg(2),
            ),
            // "fast" and "algebraic" arithmetic: the plain operations, with none of the
            // reassociation a real optimizer would be allowed to do.
            "fadd_fast" | "fadd_algebraic" => binary(JsBinOp::Add),
            "fsub_fast" | "fsub_algebraic" => binary(JsBinOp::Sub),
            "fmul_fast" | "fmul_algebraic" => binary(JsBinOp::Mul),
            "fdiv_fast" | "fdiv_algebraic" => binary(JsBinOp::Div),
            "frem_fast" | "frem_algebraic" => binary(JsBinOp::Rem),
            _ => return None,
        };

        // These map an `f32` to an `f32` exactly even when computed in double precision.
        let exact = matches!(
            base,
            "floor"
                | "ceil"
                | "trunc"
                | "round"
                | "fabs"
                | "copysign"
                | "minimum"
                | "maximum"
                | "minimum_number_nsz_"
                | "maximum_number_nsz_"
        );
        Some(Outcome::Value(if exact { value } else { self.round_to_f32(value) }))
    }

    /// `float_to_int_unchecked`: the truncation toward zero, at the destination's width.
    pub(super) fn float_to_int(&self) -> Outcome {
        let to_ty = self.ret_ty();
        let Some((signed, bits)) = int_info(self.fx.tcx, to_ty) else {
            return self.unsupported(format!(
                "`float_to_int_unchecked` to `{to_ty}` is not supported by rustc_codegen_js"
            ));
        };
        let truncated = jsast::call(jsast::member(jsast::id("Math"), "trunc"), vec![self.arg(0)]);
        let repr = int_repr(to_ty);
        let value = match repr {
            IntRepr::BigInt => jsast::to_bigint(truncated),
            IntRepr::Number => truncated,
        };
        Outcome::Value(mask(repr, signed, bits, value))
    }

    /// `round_ties_even`, the rounding a hardware `rint` does in the default mode.
    pub(super) fn round_ties_even(&self) -> Outcome {
        let x = self.temp(self.arg(0));
        let floor =
            self.temp(jsast::call(jsast::member(jsast::id("Math"), "floor"), vec![x.clone()]));
        let fraction = jsast::binary(JsBinOp::Sub, x, floor.clone());
        let up = jsast::binary(JsBinOp::Add, floor.clone(), jsast::num(1));
        // A tie goes to whichever neighbour is even. `f % 2` is zero exactly when `f` is even, and
        // is NaN for an infinity — which then takes the `f + 1` branch, and `Infinity + 1` is
        // `Infinity`.
        let tie = jsast::cond(
            jsast::binary(
                JsBinOp::StrictEq,
                jsast::binary(JsBinOp::Rem, floor.clone(), jsast::num(2)),
                jsast::num(0),
            ),
            floor.clone(),
            up.clone(),
        );
        let value = jsast::cond(
            jsast::binary(JsBinOp::Lt, fraction.clone(), jsast::num(0.5)),
            floor,
            jsast::cond(jsast::binary(JsBinOp::Gt, fraction, jsast::num(0.5)), up, tie),
        );
        Outcome::Value(self.round_to_f32(value))
    }

    /// Rounds to `f32` precision when that is what the destination holds.
    pub(super) fn round_to_f32(&self, value: Expr) -> Expr {
        match self.ret_ty().kind() {
            ty::Float(ty::FloatTy::F32) => jsast::fround(value),
            _ => value,
        }
    }

    // ---------------------------------------------------------------------------------------
    // Pointers and slices
    // ---------------------------------------------------------------------------------------
}
