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
            // `bool as u8` and `char as u32` are `IntToInt`, too.
            CastKind::IntToInt
            | CastKind::FloatToInt
            | CastKind::IntToFloat
            | CastKind::FloatToFloat => value::scalar_kind(self.tcx, from_ty)
                .zip(value::scalar_kind(self.tcx, to_ty))
                .and_then(|(from, to)| numeric::cast(from, to, value))
                .unwrap_or_else(|| {
                    self.zombie(format!(
                        "`{from_ty} as {to_ty}` is not supported by rustc_codegen_js"
                    ))
                }),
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
            // address comes from `__rt.expose` (see `ptr::expose`), an integer-born one passes
            // through. An address is a `usize`, whichever integer the program asked for.
            CastKind::PointerExposeProvenance => {
                // A function has no pointee, and any size will do for it.
                let pointee = from_ty.builtin_deref(true).unwrap_or(self.tcx.types.unit);
                let address = crate::ptr::expose(self, pointee, value);
                match value::int_of(self.tcx, to_ty) {
                    Some(to) => numeric::resize(Int::U32, to, address),
                    None => self.zombie(format!("`{from_ty} as {to_ty}` is not an address")),
                }
            }
            // Re-materializing from an integer recovers synthetic Object-model slots (`>= _ADDR_BASE`)
            // while passing null, dangling alignments, and linear addresses (`< _ADDR_BASE`) through.
            CastKind::PointerWithExposedProvenance => {
                let value = match value::int_of(self.tcx, from_ty) {
                    Some(from) => numeric::resize(from, Int::U32, value),
                    None => value,
                };
                if let Some(converted) =
                    crate::ptr::cast_str_ptr(self, from_ty, to_ty, value.clone())
                {
                    converted
                } else if let Some(pointee) = to_ty.builtin_deref(true)
                    && !matches!(value::peel_pattern(pointee).kind(), ty::Str)
                    && pointee.is_sized(self.tcx, typing_env())
                {
                    let size = crate::ptr::size_of(self.tcx, pointee).unwrap_or(1).max(1);
                    let mut args = vec![value, jsast::num(size as f64)];
                    let (kind, leaves) = self.cgu.address_layout(pointee);
                    if kind.is_some() || leaves.is_some() {
                        args.push(kind.unwrap_or_else(jsast::undefined));
                        args.extend(leaves);
                    }
                    jsast::rt_call("from_addr", args)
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
}
