//! Memory intrinsics: reads, copies, swaps and comparisons through the pointer model.

use super::*;

/// Whether `===` on two values of this type answers the question Rust asks.
///
/// A reference is an accessor object built fresh at every borrow, so comparing two of them
/// compares identities that mean nothing. Numbers, `BigInt`s, booleans and `char`s compare by
/// value.
pub(super) fn compares_by_value(ty: Ty<'_>) -> bool {
    matches!(
        ty.kind(),
        ty::Int(_) | ty::Uint(_) | ty::Float(_) | ty::Bool | ty::Char | ty::FnPtr(..)
    )
}

// -------------------------------------------------------------------------------------------
// `#[track_caller]`
// -------------------------------------------------------------------------------------------

impl<'tcx> Intrinsic<'_, 'tcx> {
    pub(super) fn pointer(&self, name: &str) -> Option<Outcome> {
        Some(match name {
            "ptr_metadata" => Outcome::Value(self.fx.ptr_metadata(self.arg_ty(0), self.arg(0))),
            "read_via_copy" | "volatile_load" | "unaligned_volatile_load" => {
                Outcome::Value(self.read_via_copy())
            }
            "write_via_move" | "volatile_store" | "unaligned_volatile_store"
            | "nontemporal_store" => {
                Outcome::Done(ptr::deref_write(self.fx, self.type_at(0), self.arg(0), self.arg(1)))
            }
            "typed_swap_nonoverlapping" => self.typed_swap(),
            "aggregate_raw_ptr" => self.aggregate_raw_ptr(),
            "slice_get_unchecked" => self.slice_get_unchecked(),
            "transmute" | "transmute_unchecked" => Outcome::Value(codegen_transmute(
                self.fx,
                self.arg_ty(0),
                self.ret_ty(),
                self.arg(0),
            )),
            // Pointer arithmetic, in elements: `off` counts pointee units, so an offset is an
            // addition and a difference is a subtraction. `LowerIntrinsics` rewrites `offset` into
            // `BinOp::Offset` before it reaches here, so that arm serves the crate that declares
            // the intrinsic itself (`mini_core`); `arith_offset` is not rewritten and arrives.
            "offset" | "arith_offset" => match self.pointee_of(0) {
                None => self.not_a_pointer(name, 0),
                Some(pointee) => {
                    let (pointer, count) = (self.arg(0), self.arg(1));
                    Outcome::Value(if name == "offset" {
                        ptr::add(self.fx, pointee, pointer, count)
                    } else {
                        ptr::wrapping_add(self.fx, pointee, pointer, count)
                    })
                }
            },
            "ptr_offset_from" | "ptr_offset_from_unsigned" => match self.pointee_of(0) {
                None => self.not_a_pointer(name, 0),
                Some(pointee) => {
                    Outcome::Value(ptr::offset_from(self.fx, pointee, self.arg(0), self.arg(1)))
                }
            },
            // `copy` takes `(src, dst, count)` and its volatile spelling takes `(dst, src, count)`;
            // the helper takes the destination first, the way `memmove` does.
            "copy" | "copy_nonoverlapping" => self.copy(name, name == "copy", false),
            "volatile_copy_memory" | "volatile_copy_nonoverlapping_memory" => {
                self.copy(name, name == "volatile_copy_memory", true)
            }
            "write_bytes" | "volatile_set_memory" => match self.pointee_of(0) {
                None => self.not_a_pointer(name, 0),
                Some(pointee) => Outcome::Done(ptr::write_bytes(
                    self.fx,
                    pointee,
                    self.arg(0),
                    self.arg(1),
                    self.arg(2),
                )),
            },
            "compare_bytes" => {
                Outcome::Value(ptr::compare_bytes(self.arg(0), self.arg(1), self.arg(2)))
            }
            "raw_eq" => self.raw_eq(),
            // The one pointer operation with no answer here: a mask over an address says something
            // about the bits of a pointer, and a slot has no bits.
            "ptr_mask" => {
                if let Some(pointee) = self.pointee_of(0) {
                    let ty_id = self.fx.cgu.intern_type(pointee);
                    self.fx.record_seed(crate::ir::ByteSeed::ByteIntrinsic { ty: ty_id });
                }
                self.unsupported(
                    "`ptr_mask` is not supported by rustc_codegen_js: masking the bits of a pointer \
                     has no meaning in a model where a pointer is a buffer and a key rather than an \
                     address"
                        .to_string(),
                )
            }
            _ => return None,
        })
    }

    /// `read_via_copy(p)`: the value at `*p`, as `ptr::read` means it — a **copy** of the pointee
    /// that shares nothing with it.
    ///
    /// The clone is the whole point for an aggregate. `*p` is the object the place holds, and a
    /// write of a whole aggregate overwrites that object in place so every reference to it sees
    /// the new contents (`ptr::write_indirect`); a `read` that merely aliased the object would
    /// therefore be *changed* by the next write through any pointer to the same place. That is
    /// exactly the shape `core`'s insertion sort is written in — read an element aside, shift the
    /// run over it, write the saved value back — and aliasing it turns the saved element into
    /// whatever landed in its place.
    pub(super) fn read_via_copy(&self) -> Expr {
        let tcx = self.fx.tcx;
        let pointee = self.type_at(0);
        let read = ptr::deref_read(self.fx, pointee, self.arg(0));
        if value::needs_clone(tcx, pointee) {
            value::clone_expr(self.fx.cgu, pointee, read)
        } else {
            read
        }
    }

    /// `typed_swap_nonoverlapping(x, y)`: exchange the two pointees. This is `mem::swap`.
    ///
    /// The MIR fallback swaps *bytes*, one machine word at a time, which needs raw pointer
    /// arithmetic and so would zombie the whole of `mem::swap`. Swapping the two values instead is
    /// both expressible and exactly what the intrinsic means.
    ///
    /// An aggregate goes through `__rt.swap`, because which side has to be copied depends on the
    /// two places: a reference to an aggregate is written by overwriting the object in place, and
    /// an element or a field by storing the other object there.
    ///
    /// A scalar and an array are exchanged here. The saved value is *cloned* rather than aliased,
    /// since an array is written element by element into the one that is there.
    pub(super) fn typed_swap(&self) -> Outcome {
        let tcx = self.fx.tcx;
        let pointee = self.type_at(0);
        let (x, y) = (self.arg(0), self.arg(1));
        if ptr::stores_object(tcx, pointee) {
            let mut args = vec![x, y];
            if value::needs_clone(tcx, pointee) {
                args.push(value::clone_fn_expr(self.fx.cgu, pointee, "$e"));
            }
            return Outcome::Done(vec![jsast::expr_stmt(jsast::rt_call("swap", args))]);
        }
        let read = ptr::deref_read(self.fx, pointee, x.clone());
        let copy = if value::needs_clone(tcx, pointee) {
            value::clone_expr(self.fx.cgu, pointee, read)
        } else {
            read
        };
        let saved = self.temp(copy);
        let mut statements =
            ptr::deref_write(self.fx, pointee, x, ptr::deref_read(self.fx, pointee, y.clone()));
        statements.extend(ptr::deref_write(self.fx, pointee, y, saved));
        Outcome::Done(statements)
    }

    /// `copy` and `copy_nonoverlapping`, and their volatile spellings.
    ///
    /// `overlapping` picks the helper; `volatile` picks the argument order, because the volatile
    /// intrinsics take the destination first (`memmove`'s order) and the plain ones take the
    /// source first.
    pub(super) fn copy(&self, name: &str, overlapping: bool, volatile: bool) -> Outcome {
        let (source, target) = if volatile { (1, 0) } else { (0, 1) };
        let Some(pointee) = self.pointee_of(source) else {
            return self.not_a_pointer(name, source);
        };
        // The destination is evaluated first, which is the order the helper takes them in. Both
        // are operand reads of a pointer, so the swap is not observable.
        let (dst, src) = (self.arg(target), self.arg(source));
        Outcome::Done(ptr::copy(self.fx, pointee, dst, src, self.arg(2), overlapping))
    }

    /// `raw_eq(a, b)`: whether the two pointees have the same bytes.
    ///
    /// A scalar has one byte pattern per value, so `===` on the two values answers exactly — and
    /// the arguments are references, which for a scalar pointee are slots.
    ///
    /// An array of scalars is the second case, and it is not a luxury: `[T; N] == [T; N]` on a
    /// bytewise comparable element is *specialized* to a single `raw_eq` of the whole array
    /// (`core::array::equality`), so without this arm every fixed size array of numbers would
    /// compare through a zombie. An array of scalars has no padding — its stride is its element
    /// size — so comparing element by element asks exactly the question the bytes would.
    ///
    /// Anything else is a zombie. Two JavaScript objects with equal fields are `!==`, and
    /// comparing them field by field would answer a *different* question from the one `raw_eq`
    /// asks: padding, and the unread bytes of an enum's smaller variant, are part of its answer.
    pub(super) fn raw_eq(&self) -> Outcome {
        let tcx = self.fx.tcx;
        let pointee = self.type_at(0);
        if is_zst(tcx, pointee) {
            return Outcome::Value(jsast::boolean(true));
        }
        // A reference to an array is the array itself, and `every` names each element once.
        if let ty::Array(element, _) = pointee.kind()
            && compares_by_value(element) {
                let rhs = self.temp(self.arg(1));
                let same = jsast::binary(
                    JsBinOp::StrictEq,
                    jsast::id(RAW_EQ_ELEMENT),
                    jsast::index(rhs, jsast::id(RAW_EQ_INDEX)),
                );
                return Outcome::Value(jsast::method_call(
                    self.arg(0),
                    "every",
                    vec![jsast::arrow(
                        vec![RAW_EQ_ELEMENT.to_string(), RAW_EQ_INDEX.to_string()],
                        same,
                    )],
                ));
            }
        if !compares_by_value(pointee) {
            let ty_id = self.fx.cgu.intern_type(pointee);
            self.fx.record_seed(crate::ir::ByteSeed::ByteIntrinsic { ty: ty_id });
            return self.unsupported(format!(
                "`raw_eq` on `{pointee}` is not supported by rustc_codegen_js: the bytes of a \
                 value are not observable in a model where a value is a JavaScript object"
            ));
        }
        // A reference to a scalar is a slot, and reading one names the pointer twice.
        let (lhs, rhs) = (self.temp(self.arg(0)), self.temp(self.arg(1)));
        Outcome::Value(jsast::binary(
            JsBinOp::StrictEq,
            ptr::slot_element(lhs),
            ptr::slot_element(rhs),
        ))
    }

    /// `aggregate_raw_ptr(data, meta)`: a pointer built from its two halves.
    ///
    /// `LowerIntrinsics` normally rewrites this into an `AggregateKind::RawPtr` before codegen sees
    /// it, so this is the path for the calls that pass survives. Both end at `ptr::build_fat`,
    /// which owns the rule -- including the sized pointee, whose metadata is `()` and whose result
    /// is the data pointer itself.
    pub(super) fn aggregate_raw_ptr(&self) -> Outcome {
        let pointer_ty = self.ret_ty();
        let Some(pointee) = pointer_ty.builtin_deref(true) else {
            return self.unsupported(format!("`{pointer_ty}` is not a pointer"));
        };
        Outcome::Value(ptr::build_fat(self.fx, pointee, self.arg(0), self.arg(1)))
    }

    /// `slice_get_unchecked(slice, index)`: a pointer to one element of a slice.
    pub(super) fn slice_get_unchecked(&self) -> Outcome {
        let slice_ty = self.arg_ty(0);
        let Some(pointee) = slice_ty.builtin_deref(true) else {
            return self.unsupported(format!("`{slice_ty}` is not a pointer"));
        };
        let ty::Slice(element_ty) = pointee.kind() else {
            return self.unsupported(format!(
                "`slice_get_unchecked` on `{pointee}` is not supported by rustc_codegen_js"
            ));
        };
        // `{ buf, off, len }`: the element lives at `buf[off + i]`, so the pointer to it is the
        // slot naming exactly that. The index needs no temporary of its own — a slot holds the
        // key it was built with, rather than closing over the variable it came from.
        //
        // The intrinsic is generic over the pointer type, so the result is a reference as often as
        // it is a raw pointer, and a reference to an aggregate element is that element's object.
        let slice = self.arg(0);
        let index = self.arg(1);
        let element = ptr::slot(
            ptr::slot_buf(slice.clone()),
            jsast::binary(JsBinOp::Add, ptr::slot_off(slice), index),
        );
        let _ = element_ty;
        Outcome::Value(if ptr::is_slot(self.fx.tcx, self.ret_ty()) {
            element
        } else {
            ptr::slot_element(element)
        })
    }

    // ---------------------------------------------------------------------------------------
    // Atomics
    // ---------------------------------------------------------------------------------------
}
