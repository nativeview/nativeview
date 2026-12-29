//! Casts: between integers, floats and pointers.

use super::*;

/// Whether this type is a pointer, and so answers its relations through `ptr/`.
pub(super) fn is_pointer<'tcx>(ty: Ty<'tcx>) -> bool {
    matches!(value::peel_pattern(ty).kind(), ty::RawPtr(..) | ty::Ref(..))
}

/// The pointee of a pointer type, for the operators that only ever see one.
pub(super) fn pointee_of<'tcx>(ty: Ty<'tcx>) -> Ty<'tcx> {
    value::peel_pattern(ty).builtin_deref(true).unwrap_or(ty)
}

impl<'tcx> FnCx<'_, 'tcx> {
    pub(super) fn codegen_cast(&self, kind: CastKind, operand: &Operand<'tcx>, to_ty: Ty<'tcx>) -> Expr {
        let from_ty = self.operand_ty(operand);
        let value = self.codegen_operand(operand);

        match kind {
            // `bool as u8` and `char as u32` come through here too.
            CastKind::IntToInt => self.codegen_int_to_int(from_ty, to_ty, value),
            CastKind::FloatToInt => self.codegen_float_to_int(to_ty, value),
            CastKind::IntToFloat => {
                let value = match int_repr(from_ty) {
                    IntRepr::BigInt => jsast::to_number(value),
                    IntRepr::Number => value,
                };
                float_round(to_ty, value)
            }
            CastKind::FloatToFloat => float_round(to_ty, value),
            // A pointer to pointer cast is two questions, in this order.
            //
            // The first is a change of *form* rather than of pointee type: a reference to an
            // aggregate is the aggregate's own object and a raw pointer to one is a slot, so
            // `&T as *const U` boxes before it does anything else (`ptr::ref_to_raw`).
            //
            // The second is the cast matrix itself, `ptr::cast_pointer`, which owns every row
            // including the `str` ones. A cast whose two sides do not both have a pointee — a fn
            // pointer cast to a pointer — has no row: a JavaScript function is the same value
            // whichever pointer type names it.
            CastKind::PtrToPtr | CastKind::FnPtrToPtr => {
                self.check_word_cast(operand, to_ty);
                let (Some(from_pointee), Some(to_pointee)) =
                    (from_ty.builtin_deref(true), to_ty.builtin_deref(true))
                else {
                    return value;
                };
                let value = if matches!(from_ty.kind(), ty::Ref(..))
                    && matches!(to_ty.kind(), ty::RawPtr(..))
                {
                    crate::ptr::ref_to_raw(self, from_pointee, value)
                } else {
                    value
                };
                if let Some(converted) =
                    crate::ptr::cast_str_ptr(self, from_ty, to_ty, value.clone())
                {
                    return converted;
                }
                crate::ptr::cast_pointer(self, from_pointee, to_pointee, value)
            }
            // Exposing an address is the pointer to integer direction: a real pointer's synthetic
            // address comes from `__rt.addr` (see `ptr::addr`), an integer-born one passes
            // through.
            CastKind::PointerExposeProvenance => {
                let address = match from_ty.builtin_deref(true) {
                    Some(pointee) => crate::ptr::addr(self, pointee, value),
                    None => value,
                };
                mask_ty(self.tcx, to_ty, address)
            }
            // Re-materializing from an integer recovers synthetic Object-model slots (`>= _ADDR_BASE`)
            // while passing null, dangling alignments, and linear addresses (`< _ADDR_BASE`) through.
            CastKind::PointerWithExposedProvenance => {
                if let Some(converted) =
                    crate::ptr::cast_str_ptr(self, from_ty, to_ty, value.clone())
                {
                    converted
                } else if let Some(pointee) = to_ty.builtin_deref(true)
                    && crate::ptr::is_slot_pointee(self.tcx, pointee)
                {
                    let size = crate::ptr::size_of(self.tcx, pointee).unwrap_or(1).max(1);
                    jsast::rt_call("from_addr", vec![value, jsast::num(size as f64)])
                } else {
                    value
                }
            }
            CastKind::Subtype => {
                crate::ptr::cast_str_ptr(self, from_ty, to_ty, value.clone()).unwrap_or(value)
            }
            CastKind::PointerCoercion(coercion, _) => {
                use rustc_middle::ty::adjustment::PointerCoercion;
                match coercion {
                    PointerCoercion::ReifyFnPointer(_) => match from_ty.kind() {
                        ty::FnDef(def_id, generic_args) => {
                            match Instance::resolve_for_fn_ptr(
                                self.tcx,
                                typing_env(),
                                def_id,
                                generic_args.no_bound_vars().expect("a monomorphic FnDef has no bound vars"),
                            ) {
                                Some(instance) => {
                                    jsast::id(self.cgu.namer.fn_name(instance).into_string())
                                }
                                None => self
                                    .zombie(format!("cannot take a pointer to `{from_ty}`")),
                            }
                        }
                        _ => self.zombie(format!("cannot reify `{from_ty}`")),
                    },
                    PointerCoercion::ClosureFnPointer(_) => match from_ty.kind() {
                        ty::Closure(def_id, generic_args) => {
                            let instance = Instance::resolve_closure(
                                self.tcx,
                                def_id,
                                generic_args,
                                ty::ClosureKind::FnOnce,
                            );
                            let target =
                                jsast::id(self.cgu.namer.fn_name(instance).into_string());
                            // The shim that instance names is `FnOnce::call_once`, whose first
                            // parameter is the closure's environment; a `fn` pointer is called
                            // without one. Only a non-capturing closure coerces, so the
                            // environment is zero sized and `undefined` is the whole of it — but
                            // it still occupies a parameter slot, so the coercion is a wrapper
                            // that puts it back.
                            let arity =
                                self.tcx.instantiate_bound_regions_with_erased(to_ty.fn_sig(self.tcx))
                                    .inputs()
                                    .len();
                            let params: Vec<String> =
                                (0..arity).map(|i| format!("$a{i}")).collect();
                            let mut arguments = vec![jsast::undefined()];
                            arguments
                                .extend(params.iter().map(|name| jsast::id(name.clone())));
                            jsast::arrow(params, jsast::call(target, arguments))
                        }
                        _ => self.zombie(format!("cannot coerce `{from_ty}` to a fn pointer")),
                    },
                    // `*mut T` and `*const T` are the same record.
                    PointerCoercion::MutToConstPointer => value,
                    // `*const [T; N]` to `*const T`: a slot naming the array becomes a slot
                    // naming its first element, which is a reprojection *into* the array the
                    // outer slot points at rather than a change of representation.
                    PointerCoercion::ArrayToPointer => {
                        crate::ptr::slot(crate::ptr::slot_element(value), jsast::num(0))
                    }
                    PointerCoercion::Unsize => {
                        crate::unsize::coerce_unsized(self, value, from_ty, to_ty)
                    }
                    _ => self.zombie(format!(
                        "`{coercion:?}` coercions are not supported by rustc_codegen_js \
                         (`{from_ty}` to `{to_ty}`)"
                    )),
                }
            }
            // Treated as a plain transmute: the cast only adds UB when the input is not a valid
            // `Box`, and nothing here detects UB.
            CastKind::Transmute | CastKind::BoxDerefTransmute => {
                self.check_word_transmute(Some(operand), from_ty, to_ty);
                crate::intrinsics::codegen_transmute(self, from_ty, to_ty, value)
            }
        }
    }

    /// An `as` cast between two integer types, including `bool as u8` and `char as u32`.
    ///
    /// Rust defines the cast as a sign or zero extension of the source to the destination width
    /// followed by a truncation, and the four representation pairs each spell that differently:
    ///
    /// | from → to | JavaScript |
    /// |---|---|
    /// | number → number | `x \| 0`, `x >>> 0`, `x << n >> n`, `x & m` |
    /// | number → BigInt | `BigInt.asIntN(bits, BigInt(x))` |
    /// | BigInt → BigInt | `BigInt.asIntN(bits, x)` |
    /// | BigInt → number | `Number(BigInt.asIntN(bits, x))` |
    ///
    /// The truncation always happens *before* `Number()`, never after: `Number(2n ** 64n - 1n)` is
    /// rounded to `18446744073709551616`, whose low 32 bits are zero rather than the `-1` the cast
    /// owes. Truncating in `BigInt` first leaves a value the destination holds exactly.
    pub(super) fn codegen_int_to_int(&self, from_ty: Ty<'tcx>, to_ty: Ty<'tcx>, value: Expr) -> Expr {
        // `u8 as char`, the one cast Rust allows into `char`, and the identity here: a `char` is
        // its scalar value, which is a JavaScript number, and every one of the 256 `u8`s is a
        // valid scalar value — so there is nothing to check and nothing to convert. `str`'s ASCII
        // machinery is written with it, which is why leaving it out zombied most of `core`.
        if matches!(to_ty.kind(), ty::Char) {
            return value;
        }
        let Some((signed, bits)) = int_info(self.tcx, to_ty) else {
            return self.zombie(format!("`{from_ty} as {to_ty}` is not an integer cast"));
        };
        let to_repr = int_repr(to_ty);

        // `false`/`true` are `0`/`1` in every width, so they need no truncation.
        if matches!(from_ty.kind(), ty::Bool) {
            return match to_repr {
                IntRepr::BigInt => jsast::cond(value, jsast::bigint(1), jsast::bigint(0)),
                IntRepr::Number => jsast::cond(value, jsast::num(1), jsast::num(0)),
            };
        }

        let noop_mask = if matches!(from_ty.kind(), ty::Char) {
            // A Rust `char` is a 21-bit unsigned scalar (`0..=0x10FFFF`), which fits directly
            // into any `>= 32`-bit signed or unsigned integer without truncation.
            bits >= 32
        } else if let Some((from_signed, from_bits)) = int_info(self.tcx, from_ty) {
            value::int_cast_is_noop(from_signed, from_bits, signed, bits)
        } else {
            false
        };

        match (int_repr(from_ty), to_repr) {
            (IntRepr::Number, IntRepr::Number) => {
                if noop_mask { value } else { mask_ty(self.tcx, to_ty, value) }
            }
            (IntRepr::Number, IntRepr::BigInt) => {
                let wide = jsast::to_bigint(value);
                if noop_mask { wide } else { jsast::bigint_mask(signed, bits, wide) }
            }
            (IntRepr::BigInt, IntRepr::BigInt) => {
                if noop_mask { value } else { jsast::bigint_mask(signed, bits, value) }
            }
            (IntRepr::BigInt, IntRepr::Number) => {
                jsast::to_number(jsast::bigint_mask(signed, bits, value))
            }
        }
    }

    /// A float to integer `as` cast, which Rust defines as saturating, with `NaN` mapping to zero.
    ///
    /// `Math.trunc` alone would produce `Infinity` or `NaN` for an out of range input, and the
    /// truncation that follows turns those into whatever the bitwise operators happen to do, so
    /// the clamping is done up front by the shim.
    pub(super) fn codegen_float_to_int(&self, to_ty: Ty<'tcx>, value: Expr) -> Expr {
        let Some((signed, bits)) = int_info(self.tcx, to_ty) else {
            return self.zombie(format!("`{to_ty}` is not an integer"));
        };
        match int_repr(to_ty) {
            IntRepr::BigInt => {
                jsast::rt_call("f2i_big", vec![value, jsast::num(bits), jsast::boolean(signed)])
            }
            IntRepr::Number => {
                let (min, max) = if signed {
                    (-(2f64.powi(bits as i32 - 1)), 2f64.powi(bits as i32 - 1) - 1.0)
                } else {
                    (0.0, 2f64.powi(bits as i32) - 1.0)
                };
                jsast::rt_call("f2i", vec![value, jsast::num(min), jsast::num(max)])
            }
        }
    }
}
