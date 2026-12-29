//! Operators: binary and unary operations, overflow checks and three way comparison.

use super::*;

/// Whether `===` on two values of this type answers the question Rust's `==` asks.
///
/// It does for the JS primitives and for a reified function (two reifications of one item are the
/// same identifier, so the same function object). It does not for anything represented as a JS
/// object: those compare by identity, and the backend builds a fresh object at every borrow.
///
/// An enum whose every variant is fieldless is a number or a string (`value::EnumRepr`), so two of
/// them compare exactly the way the variants do.
pub(super) fn compares_by_value<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    if value::is_primitive_enum(tcx, ty) {
        return true;
    }
    matches!(
        ty.kind(),
        ty::Int(_) | ty::Uint(_) | ty::Float(_) | ty::Bool | ty::Char | ty::FnPtr(..) | ty::FnDef(..)
    )
}

/// Rounds to `f32` precision if `ty` is `f32`, which JS arithmetic does not do on its own.
pub(super) fn float_round<'tcx>(ty: Ty<'tcx>, value: Expr) -> Expr {
    match ty.kind() {
        ty::Float(ty::FloatTy::F32) => jsast::fround(value),
        _ => value,
    }
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// `BinOp::Cmp`: the three-way comparison, whose result is a `core::cmp::Ordering`.
    ///
    /// The variants are looked up by name and built through `value/`, so that this spells
    /// `Ordering::Less` exactly the way [`FnCx::codegen_aggregate`] does. `Ordering` is a fieldless
    /// `#[repr(i8)]` enum, so each of the three is the plain number its discriminant is.
    ///
    /// Both operands are read twice. They are `Operand`s, so a read is a local, a field or a
    /// constant, and reading one twice has no more effect than reading it once.
    pub(super) fn codegen_three_way(
        &self,
        operand_ty: Ty<'tcx>,
        ordering_ty: Ty<'tcx>,
        lhs: Expr,
        rhs: Expr,
    ) -> Expr {
        let ty::Adt(def, _) = ordering_ty.kind() else {
            return self
                .zombie(format!("`Cmp` returned `{ordering_ty}`, which is not an `Ordering`"));
        };
        if int_info(self.tcx, operand_ty).is_none()
            && !matches!(operand_ty.kind(), ty::Bool | ty::Char)
        {
            return self
                .zombie(format!("`Cmp` on `{operand_ty}` is not supported by rustc_codegen_js"));
        }
        let variant = |wanted: &str| -> Option<Expr> {
            let index = def
                .variants()
                .iter_enumerated()
                .find_map(|(index, variant)| (variant.name.as_str() == wanted).then_some(index))?;
            value::enum_value(self.tcx, ordering_ty, index, Vec::new())
        };
        let (Some(less), Some(equal), Some(greater)) =
            (variant("Less"), variant("Equal"), variant("Greater"))
        else {
            return self
                .zombie(format!("`Cmp` returned `{ordering_ty}`, which is not an `Ordering`"));
        };
        jsast::cond(
            jsast::binary(JsBinOp::Lt, lhs.clone(), rhs.clone()),
            less,
            jsast::cond(jsast::binary(JsBinOp::StrictEq, lhs, rhs), equal, greater),
        )
    }

    /// `BinOp::AddWithOverflow` and its siblings: the wrapped result paired with whether it wrapped.
    ///
    /// The destination is a `(T, bool)` tuple, which is a two element JS array. The exact result is
    /// stored in a hoisted function temporary inside a comma sequence expression instead of an
    /// arrow IIFE, avoiding per-op closure allocation and call-frame overhead under `--jitless`
    /// while letting `jsast::index` fold away the tuple when only `.0` or `.1` is consumed.
    ///
    /// A 32 bit product is not exact in a double, and does not have to be — it is only compared for
    /// *equality* with the wrapped result, and a rounded product that overflowed is never equal to
    /// it.
    pub(super) fn codegen_with_overflow(
        &self,
        op: MirBinOp,
        ty: Ty<'tcx>,
        lhs: Expr,
        rhs: Expr,
    ) -> Expr {
        let Some((signed, bits)) = int_info(self.tcx, ty) else {
            return self
                .zombie(format!("`{op:?}` on `{ty}` is not supported by rustc_codegen_js"));
        };
        let repr = int_repr(ty);
        let js_op = match op {
            MirBinOp::AddWithOverflow => JsBinOp::Add,
            MirBinOp::SubWithOverflow => JsBinOp::Sub,
            _ => JsBinOp::Mul,
        };
        let exact = jsast::binary(js_op, lhs, rhs);
        let bound = jsast::id(self.temp_name());
        let wrapped = mask(repr, signed, bits, bound.clone());
        jsast::seq(vec![
            jsast::assign(bound.clone(), exact),
            jsast::array(vec![
                wrapped.clone(),
                jsast::binary(JsBinOp::StrictNe, wrapped, bound),
            ]),
        ])
    }

    pub(super) fn codegen_binop(
        &self,
        op: MirBinOp,
        ty: Ty<'tcx>,
        rhs_ty: Ty<'tcx>,
        lhs: Expr,
        rhs: Expr,
    ) -> Expr {
        let compare = |js_op: JsBinOp| jsast::binary(js_op, lhs.clone(), rhs.clone());

        // A pointer is a record rather than a value, so `===` on two of them would compare the
        // identity of two records that name the same place. `ptr/` owns what the comparison
        // means; every pointer relation goes through it.
        if is_pointer(ty) {
            let ptr_op = |js_op: JsBinOp| {
                crate::ptr::cmp(self, ty, js_op, lhs.clone(), rhs.clone())
            };
            match op {
                MirBinOp::Offset => return crate::ptr::add(self, pointee_of(ty), lhs, rhs),
                MirBinOp::Eq => return crate::ptr::eq(self, ty, lhs, rhs),
                MirBinOp::Ne => return crate::ptr::ne(self, ty, lhs, rhs),
                MirBinOp::Lt => return ptr_op(JsBinOp::Lt),
                MirBinOp::Le => return ptr_op(JsBinOp::Le),
                MirBinOp::Gt => return ptr_op(JsBinOp::Gt),
                MirBinOp::Ge => return ptr_op(JsBinOp::Ge),
                _ => {
                    return self.zombie(format!(
                        "`{op:?}` on `{ty}` is not supported by rustc_codegen_js"
                    ));
                }
            }
        }

        match op {
            // `===` on two JS objects is identity, and an aggregate is a fresh object at every
            // borrow, so comparing two of them would answer a different question than Rust asks.
            // Numbers, `BigInt`s, booleans and reified functions all compare by value (or, for a
            // function, by an identity that is stable per item).
            MirBinOp::Eq | MirBinOp::Ne if !compares_by_value(self.tcx, ty) => {
                return self.zombie(format!(
                    "`{op:?}` on `{ty}` is not supported by rustc_codegen_js"
                ));
            }
            MirBinOp::Eq => return compare(JsBinOp::StrictEq),
            MirBinOp::Ne => return compare(JsBinOp::StrictNe),
            MirBinOp::Lt => return compare(JsBinOp::Lt),
            MirBinOp::Le => return compare(JsBinOp::Le),
            MirBinOp::Gt => return compare(JsBinOp::Gt),
            MirBinOp::Ge => return compare(JsBinOp::Ge),
            _ => {}
        }

        if matches!(ty.kind(), ty::Bool) {
            return match op {
                MirBinOp::BitAnd => jsast::binary(JsBinOp::And, lhs, rhs),
                MirBinOp::BitOr => jsast::binary(JsBinOp::Or, lhs, rhs),
                MirBinOp::BitXor => jsast::binary(JsBinOp::StrictNe, lhs, rhs),
                _ => self.zombie(format!("`{op:?}` is not defined on `bool`")),
            };
        }

        if let ty::Float(float_ty) = ty.kind() {
            // An `f32` operation rounds to `f32` precision; JS arithmetic is `f64` throughout, so
            // the rounding has to be put back by hand.
            let round = |value: Expr| match float_ty {
                ty::FloatTy::F32 => jsast::fround(value),
                _ => value,
            };
            return match op {
                MirBinOp::Add => round(jsast::binary(JsBinOp::Add, lhs, rhs)),
                MirBinOp::Sub => round(jsast::binary(JsBinOp::Sub, lhs, rhs)),
                MirBinOp::Mul => round(jsast::binary(JsBinOp::Mul, lhs, rhs)),
                MirBinOp::Div => round(jsast::binary(JsBinOp::Div, lhs, rhs)),
                MirBinOp::Rem => round(jsast::binary(JsBinOp::Rem, lhs, rhs)),
                _ => self.zombie(format!("`{op:?}` is not defined on `{ty}`")),
            };
        }

        let Some((signed, bits)) = int_info(self.tcx, ty) else {
            return self.zombie(format!("`{op:?}` is not supported on `{ty}`"));
        };
        let repr = int_repr(ty);
        let mask = |value: Expr| mask(repr, signed, bits, value);

        // MIR truncates a shift amount to the width of the shifted type, and the amount arrives in
        // whatever representation *its own* type uses, which need not be the shifted type's.
        let shift_amount = |rhs: Expr| {
            let amount = match (repr, int_repr(rhs_ty)) {
                (IntRepr::BigInt, IntRepr::Number) => jsast::to_bigint(rhs),
                // Narrow first: a shift amount only ever uses its low bits, and `Number` of a
                // large `BigInt` rounds.
                (IntRepr::Number, IntRepr::BigInt) => {
                    jsast::to_number(jsast::bigint_mask(false, 32, rhs))
                }
                _ => rhs,
            };
            match repr {
                IntRepr::BigInt => {
                    jsast::binary(JsBinOp::BitAnd, amount, jsast::bigint(bits - 1))
                }
                // JavaScript's own shift operators already mask the amount to five bits.
                IntRepr::Number if bits == 32 => amount,
                IntRepr::Number => {
                    jsast::binary(JsBinOp::BitAnd, amount, jsast::num((bits - 1) as f64))
                }
            }
        };

        match op {
            MirBinOp::Add | MirBinOp::AddUnchecked => mask(jsast::binary(JsBinOp::Add, lhs, rhs)),
            MirBinOp::Sub | MirBinOp::SubUnchecked => mask(jsast::binary(JsBinOp::Sub, lhs, rhs)),
            MirBinOp::Mul | MirBinOp::MulUnchecked => {
                // A 32 bit product does not fit a double exactly; anything narrower does, and a
                // `BigInt` product is exact by construction. `Math.imul` already returns `i32`.
                if repr == IntRepr::Number && bits == 32 {
                    let product = jsast::imul(lhs, rhs);
                    if signed { product } else { mask(product) }
                } else {
                    mask(jsast::binary(JsBinOp::Mul, lhs, rhs))
                }
            }
            MirBinOp::Div => {
                // `BigInt` division truncates toward zero already; a number division does not, but
                // `| 0`, `>>> 0` and `<< n >> n` all truncate toward zero, like Rust.
                mask(jsast::binary(JsBinOp::Div, lhs, rhs))
            }
            MirBinOp::Rem => mask(jsast::binary(JsBinOp::Rem, lhs, rhs)),
            MirBinOp::BitAnd | MirBinOp::BitOr | MirBinOp::BitXor => {
                let js_op = match op {
                    MirBinOp::BitAnd => JsBinOp::BitAnd,
                    MirBinOp::BitOr => JsBinOp::BitOr,
                    _ => JsBinOp::BitXor,
                };
                let raw = jsast::binary(js_op, lhs, rhs);
                // Bitwise ops on two in-range integers preserve sign/zero extension for `BigInt`,
                // signed `i8/i16/i32`, and unsigned `u8/u16`; only `u32` needs `>>> 0` because
                // JS bitwise ops return signed 32-bit numbers.
                if repr == IntRepr::BigInt || signed || bits < 32 {
                    raw
                } else {
                    mask(raw)
                }
            }
            MirBinOp::Shl | MirBinOp::ShlUnchecked => {
                let raw = jsast::binary(JsBinOp::Shl, lhs, shift_amount(rhs));
                if repr == IntRepr::Number && signed && bits == 32 { raw } else { mask(raw) }
            }
            MirBinOp::Shr | MirBinOp::ShrUnchecked => {
                // `BigInt` has no `>>>`, and needs none: an unsigned value is a non-negative
                // `BigInt`, for which the arithmetic shift is the logical one.
                // Right shift on an already in-range integer always stays in range.
                let js_op = if signed || repr == IntRepr::BigInt {
                    JsBinOp::Shr
                } else {
                    JsBinOp::UShr
                };
                jsast::binary(js_op, lhs, shift_amount(rhs))
            }
            _ => self.zombie(format!("`{op:?}` is not supported by rustc_codegen_js (on `{ty}`)")),
        }
    }

    pub(super) fn codegen_unop(&self, op: MirUnOp, ty: Ty<'tcx>, value: Expr) -> Expr {
        match op {
            MirUnOp::Not => match ty.kind() {
                ty::Bool => jsast::not(value),
                _ => {
                    let raw = jsast::bit_not(value);
                    // `~x` on `i32` / signed `BigInt` already yields an in-range signed result.
                    if let Some((true, 32 | 64 | 128)) = int_info(self.tcx, ty) {
                        raw
                    } else {
                        mask_ty(self.tcx, ty, raw)
                    }
                }
            },
            MirUnOp::Neg => match ty.kind() {
                ty::Float(_) => jsast::neg(value),
                _ => mask_ty(self.tcx, ty, jsast::neg(value)),
            },
            // The fat pointer contract lives in `place.rs`, next to the code that builds the
            // pointers: `&[T]` is `{ buf, off, len }` and `&dyn Trait` is `{ ptr, meta }`.
            MirUnOp::PtrMetadata => self.ptr_metadata(ty, value),
        }
    }
}
