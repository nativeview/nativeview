//! Places and operands: the JavaScript that reads and writes a MIR `Place`.
//!
//! Value and reference representation is documented in `value/`.
//!
//! # Fat pointers
//!
//! Three pointee types are not a single JavaScript value, so a pointer to them carries metadata
//! beside the pointer (`unsize.rs` builds them, `vtable.rs` builds the vtable half):
//!
//! * `&[T]` / `&mut [T]` is `{ buf, off, len }` — a backing JS array, a start offset into it and a
//!   length. The offset is what makes `Subslice` a constant time projection: a subslice shares the
//!   same `buf` and only moves `off`/`len`, so a write through it is visible in the original.
//! * `&dyn Trait` is `{ ptr, meta }` — the concrete value and its vtable array.
//! * a reference to a **struct with an unsized tail** is `{ ptr, meta }` too -- the record and the
//!   length of the tail (`value/::unsized_tail`). This one is not the identity all the way
//!   through: a `Deref` names the record, and the projection that reads the tail field is where
//!   `meta` comes back to build the fat slice the tail's type is.
//!
//! `Deref` of the first two keeps the whole object: it is the place walk's *later* projections that
//! read `buf`/`off`/`len` or `ptr`. `&*p` where `*p` is unsized is therefore the identity, which is
//! exactly what MIR's `&raw const (fake) (*_1)` (`RawPtrKind::FakeForPtrMetadata`, the shape a
//! bounds check is built out of) needs it to be.
//!
//! # Slots
//!
//! Every other pointer is a `{ buf, off }` slot (`ptr/` owns the model), and a `Deref` of one is
//! `p.buf[p.off]` — an ordinary assignable JavaScript place, which is what lets the walk keep
//! going through a pointer without a special case for writing.
//!
//! Taking a reference is therefore the walk run *backwards*: the walk produces `A[B]` or `A.k`,
//! and `&place` takes it apart again into `{ buf: A, off: B }` or `{ buf: A, off: "k" }`. A slot
//! captures its key **by value** at the moment it is built, so `&mut xs[i]` keeps pointing at the
//! element `i` named then even if `i` moves afterwards; the accessor closures this replaced closed
//! over `i` instead, and needed the index hoisted into a temporary to be sound.
//!
//! A bare local has no container to be the `buf` of, so a local whose address is taken is
//! **boxed**: declared `let x = []`, used as `x[0]`, and pointed at with `{ buf: x, off: 0 }`. See
//! `body/uses.rs` for how that is decided and `base/` for where it is declared.

mod refs;

pub(crate) use refs::{borrowed_str, str_home};

use rustc_abi::VariantIdx;
use rustc_middle::mir::{Place, PlaceElem};
use rustc_middle::ty::{self, Ty};
use rustc_span::bug;

use crate::base::FnCx;
use crate::jsast::{self, BinOp as JsBinOp, Expr, Stmt};
use crate::ptr;
use crate::value::{FieldKey, field_expr, field_key, is_indirect};

/// A place, lowered to the JavaScript that reads and writes it.
pub(crate) enum JsPlace {
    /// A JS assignment target: a local, a property, an element, or the `p.buf[p.off]` a pointer
    /// names.
    Var(Expr),
    /// The pointee of a reference to an aggregate, or a local that raw pointers go to. Reading is the
    /// value itself; writing has to overwrite in place, because rebinding the JS variable would break the
    /// aliasing.
    Deref(Expr),
    /// The `N` elements a pointer to `[E; N]` names, or a pattern like `[_, rest @ ..]` binds,
    /// reached through `__rt.read_array` and `__rt.write_array`. The expression is the *pointer*, not the place, because which elements
    /// it names is a question only the record can answer: a plain slot holds the whole array at
    /// `p.buf[p.off]`, and the window slot a `as *const [E; N]` cast produces spans `w`
    /// consecutive elements of somebody else's buffer (`ptr/`, "Forms").
    Array(Expr, u64),
}

/// What a walk knows about the unsized tail of the struct it stands in: the data half of the wide
/// pointer that struct was reached through, which `__rt.tail_slice` finds the elements by, and the
/// metadata that measures them.
struct Tail {
    owner: Expr,
    meta: Expr,
}

/// The result of walking a place: where it is and what type it has.
struct Walk<'tcx> {
    place: JsPlace,
    ty: Ty<'tcx>,
    /// The pointer a `&`-of-this-place is, when the place is the pointee of a fat pointer. `&*p`
    /// on an unsized pointee is `p` itself, metadata included.
    identity: Option<Expr>,
    /// Byte offset of the final struct/tuple field and its enclosing aggregate type, when known.
    field_offset: Option<(u64, Ty<'tcx>)>,
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// Walks a place's projections, tracking the JS expression that reaches it and its type.
    pub(crate) fn codegen_place(&self, place: Place<'tcx>) -> (JsPlace, Ty<'tcx>) {
        let walk = self.walk_place(place, false);
        (walk.place, walk.ty)
    }

    /// The place walk. `is_written` says that somebody is about to write there, or is given a pointer to
    /// do so, and so what is around the place has to be there.
    fn walk_place(&self, place: Place<'tcx>, is_written: bool) -> Walk<'tcx> {
        self.walk_place_pin(place, is_written, None)
    }

    /// Place walk with optional interior-aggregate pinning for `&` (`Some(false)`) and `&raw` (`Some(true)`).
    fn walk_place_pin(&self, place: Place<'tcx>, is_written: bool, pin: Option<bool>) -> Walk<'tcx> {
        let mut ty = self.monomorphize(self.mir.local_decls[place.local].ty);
        let mut current = if self.keeps_object(place.local) {
            JsPlace::Deref(self.local_expr(place.local))
        } else {
            JsPlace::Var(self.local_expr(place.local))
        };
        let mut variant: Option<VariantIdx> = None;
        let mut identity = None;
        let mut field_offset: Option<(u64, Ty<'tcx>)> = None;
        // Whether nothing may have been written yet where the walk stands. That is so behind a pointer
        // to write through, and in a union (`MaybeUninit`). One that a `Box` is taken apart for is not
        // such a pointer: it is `*const`, which nobody can write through.
        let mut may_be_unwritten = false;
        // Where the tail of the struct a `Deref` of a `{ ptr, meta }` named actually lives. Only
        // the projection that reads that tail needs it, and the steps that may sit in between -- a
        // transparent field, a downcast, a cast that changes nothing -- leave the place alone and
        // carry it along; every other projection drops it.
        let mut tail: Option<Tail> = None;

        let projection = place.projection;
        for (step, elem) in projection.iter().enumerate() {
            // Whether the place is settled here: nothing left in the projection produces any
            // JavaScript of its own. A field of a transparent wrapper is the wrapper (`value/`)
            // and a downcast is a no-op, so a `Deref` followed only by those still names what the
            // `Deref` named -- which is what makes `(*b).value = v` on a `Box<[E; N]>` reach the
            // array store rather than an assignment to one place.
            let settles = projection[step + 1..].iter().all(|elem| {
                matches!(
                    elem,
                    PlaceElem::Field(..)
                        | PlaceElem::Downcast(..)
                        | PlaceElem::OpaqueCast(_)
                        | PlaceElem::UnwrapUnsafeBinder(_)
                        | PlaceElem::Wrap(_)
                )
            });
            // Only a `Deref` of an unsized pointee sets this; every other projection clears it.
            identity = None;
            let carried_tail = tail.take();

            match elem {
                PlaceElem::Deref => {
                    let Some(pointee) = ty.builtin_deref(true) else {
                        return Walk {
                            place: JsPlace::Var(self.zombie(format!("cannot deref `{ty}`"))),
                            ty,
                            identity: None,
                            field_offset: None,
                        };
                    };
                    let value = self.read(&current);
                    let pointer = crate::value::peel_pattern(crate::value::peel_transparent(self.tcx, ty));
                    may_be_unwritten = is_written && matches!(pointer.kind(), ty::RawPtr(_, mutability) if mutability.is_mut());
                    // A transparent wrapper *is* its field (`value/`), so the shape questions
                    // below are asked of what the pointee's JavaScript value actually is.
                    // `MaybeUninit<[E; N]>` is how `Box::new([1, 2, 3])` spells the place it
                    // writes into, and it has to reach the array row rather than the scalar one.
                    let shape = crate::value::peel_pattern(
                        crate::value::peel_transparent(self.tcx, pointee),
                    );
                    current = match shape.kind() {
                        // A trait object: the place *is* the `{ ptr, meta }` fat pointer, so both
                        // `&*p` (`identity`) and by-value `Move(*self)` (`Box<dyn FnOnce>::call_once`)
                        // preserve `.meta` for virtual dispatch.
                        ty::Dynamic(..) => {
                            identity = Some(value.clone());
                            JsPlace::Deref(value)
                        }
                        // A slice: the place *is* the fat pointer, because the projections that
                        // follow need all three of `buf`, `off` and `len`.
                        ty::Slice(_) => {
                            identity = Some(value.clone());
                            JsPlace::Deref(value)
                        }
                        // A struct with an unsized tail: the record lives behind `.ptr`, exactly
                        // as a trait object's concrete value does, and `.meta` measures the tail.
                        // Where the tail itself is depends on the record -- see `__rt.tail_slice`.
                        _ if crate::value::unsized_tail(self.tcx, shape).is_some() => {
                            identity = Some(value.clone());
                            let meta = jsast::member(value.clone(), ptr::META);
                            let record = jsast::member(value, ptr::PTR);
                            tail = Some(Tail { owner: record.clone(), meta });
                            // A reference-derived raw pointer still carries a bare record.
                            JsPlace::Deref(jsast::rt_call("tail_rec", vec![record]))
                        }
                        // A pointer to an array, dereferenced as a whole: the elements it names
                        // are `p.buf[p.off]` for a plain slot and `buf[off .. off + w]` for the
                        // window slot an `as *const [E; N]` cast produced, and the two are told
                        // apart at run time by `__rt.read_array`/`__rt.write_array`. A projection
                        // *out of* the array goes through `__rt.array_ref`, which tells them apart
                        // too.
                        ty::Array(elem, count) if ptr::is_slot(self.tcx, ty) => {
                            let width = count.try_to_target_usize(self.tcx).unwrap_or(0);
                            if settles {
                                JsPlace::Array(value, width)
                            } else {
                                JsPlace::Deref(ptr::array_ref(value, width, ptr::size_of(self.tcx, elem)))
                            }
                        }
                        // A slot whose pointee is an aggregate: the place is the object at
                        // `p.buf[p.off]`, and it is a `Deref` rather than a `Var` because a write
                        // of the *whole* pointee has to overwrite that object in place. Assigning
                        // `p.buf[p.off]` would rebind the one container the pointer came from —
                        // for a raw pointer taken from a local, the `__rt.box` array that nothing
                        // else reads — and the local it aliases would keep its old value. The
                        // projections that follow are unaffected: reading a `Deref` is the object,
                        // exactly as reading a `Var` was.
                        _ if ptr::is_slot(self.tcx, ty) && is_indirect(self.tcx, pointee) => {
                            let has_more = self.has_real_more(pointee, None, &projection[step + 1..]);
                            let elem = if pin.is_some()
                                && !crate::value::is_zst(self.tcx, pointee)
                                && !refs::is_rc_inner(self.tcx, pointee)
                                && (!has_more || !may_be_unwritten || self.made_count(pointee).is_none())
                                && let Some(size) = ptr::size_of(self.tcx, pointee)
                            {
                                jsast::rt_call("_pin_slot", vec![value, jsast::num(size as f64)])
                            } else {
                                ptr::slot_element(value)
                            };
                            JsPlace::Deref(elem)
                        }
                        // A slot to a primitive: `p.buf[p.off]` is the place, and it is assignable,
                        // so the projections that follow and a write both work without a special
                        // case.
                        _ if ptr::is_slot(self.tcx, ty) => {
                            JsPlace::Var(ptr::slot_element(value))
                        }
                        // A reference to an aggregate, which is the aggregate's own object.
                        _ => JsPlace::Deref(value),
                    };
                    ty = pointee;
                    variant = None;
                    field_offset = None;
                }
                PlaceElem::Field(field, field_ty) => {
                    let key = field_key(self.tcx, ty, variant, field).unwrap_or_else(|| {
                        self.zombie(format!("cannot take a field of `{ty}`"));
                        FieldKey::Index(field.as_usize())
                    });
                    let field_ty = self.monomorphize(field_ty);
                    // The one field of a transparent wrapper *is* the wrapper, so the projection
                    // leaves the place exactly as it was. Reading it and re-wrapping the result
                    // would not: it would turn a place into a value, and an array place read that
                    // way is a copy of the elements rather than the place they live in.
                    // `MaybeUninit::write` is the case -- `(*p).value = v` on a `Box<[E; N]>` has
                    // to reach the same store `*p = v` does.
                    if matches!(key, FieldKey::Transparent) {
                        may_be_unwritten |= is_written && ty.is_union();
                        tail = carried_tail;
                    } else if !field_ty.is_sized(self.tcx, crate::value::typing_env()) {
                        // The unsized tail of the record a `Deref` of a `{ ptr, meta }` named.
                        // Rebuilding the fat pointer the tail's type is needs the metadata and
                        // where the elements live, which is what the walk carried here.
                        let base = self.read(&current);
                        let (next_place, next_tail, next_identity) =
                            self.tail_place(base, key, field_ty, carried_tail);
                        current = next_place;
                        tail = next_tail;
                        identity = next_identity;
                        field_offset = None;
                    } else if crate::value::is_zst(self.tcx, field_ty) {
                        current = JsPlace::Var(jsast::undefined());
                        field_offset = None;
                    } else {
                        let off = matches!(key, FieldKey::Name(_) | FieldKey::Index(_))
                            .then(|| field_byte_offset(self.tcx, ty, variant, field));
                        field_offset = off.map(|o| (o, ty));
                        let base = self.container(&current, ty, may_be_unwritten, pin);
                        let has_more = self.has_real_more(field_ty, None, &projection[step + 1..]);
                        let expr = self.pin_field_expr(
                            base,
                            key,
                            (ty, field_ty, off, variant.is_none()),
                            pin,
                            has_more,
                            may_be_unwritten,
                        );
                        current = JsPlace::Var(expr);
                    }
                    ty = field_ty;
                    variant = None;
                }
                PlaceElem::Index(index) => {
                    let elem = self.element_ty(ty);
                    if crate::value::is_zst(self.tcx, elem) {
                        // A ZST array is never written, so indexing it would read `undefined`.
                        current = JsPlace::Var(jsast::undefined());
                    } else {
                        let base = self.container(&current, ty, may_be_unwritten, pin);
                        let index = self.local_expr(index);
                        let indexed = self.element_expr(ty, base, index);
                        let has_more = self.has_real_more(elem, None, &projection[step + 1..]);
                        let expr = self.maybe_pin_elem(indexed, elem, pin, has_more, may_be_unwritten);
                        current = JsPlace::Var(expr);
                    }
                    ty = elem;
                    variant = None;
                    field_offset = None;
                }
                PlaceElem::ConstantIndex { offset, min_length: _, from_end } => {
                    let elem = self.element_ty(ty);
                    if crate::value::is_zst(self.tcx, elem) {
                        current = JsPlace::Var(jsast::undefined());
                    } else {
                        let base = self.container(&current, ty, may_be_unwritten, pin);
                        let index = self.constant_index(ty, base.clone(), offset, from_end);
                        let indexed = self.element_expr(ty, base, index);
                        let has_more = self.has_real_more(elem, None, &projection[step + 1..]);
                        let expr = self.maybe_pin_elem(indexed, elem, pin, has_more, may_be_unwritten);
                        current = JsPlace::Var(expr);
                    }
                    ty = elem;
                    variant = None;
                    field_offset = None;
                }
                PlaceElem::Subslice { from, to, from_end } => {
                    let base = self.read(&current);
                    (current, ty) = self.subslice(ty, base, from, to, from_end);
                    // An element of it is written in place, so it is not looked for in a copy.
                    if !settles && let JsPlace::Array(window, width) = current {
                        let elem_sz = match crate::value::peel_pattern(crate::value::peel_transparent(self.tcx, ty)).kind() {
                            ty::Array(elem, _) => ptr::size_of(self.tcx, elem),
                            _ => None,
                        };
                        current = JsPlace::Deref(ptr::array_ref(window, width, elem_sz));
                    }
                    variant = None;
                    field_offset = None;
                }
                // Neither produces JavaScript of its own, so the place -- and the metadata of the
                // fat pointer it came through -- is exactly what it was.
                PlaceElem::Downcast(_, index) => {
                    variant = Some(index);
                    tail = carried_tail;
                }
                PlaceElem::OpaqueCast(cast_ty) | PlaceElem::UnwrapUnsafeBinder(cast_ty) => {
                    ty = self.monomorphize(cast_ty);
                    tail = carried_tail;
                }
                // A wrapper type around the place (`Pin<&mut T>` from a reborrow): a transparent
                // wrapper is its field (`value/`), so only the type changes.
                PlaceElem::Wrap(kind) => {
                    ty = self.monomorphize(kind.wrap_type(self.tcx, ty));
                    tail = carried_tail;
                }
                PlaceElem::PhantomDeref => bug!("encountered PhantomDeref in codegen"),
            }
        }

        Walk { place: current, ty, identity, field_offset }
    }

    /// Whether `rest` contains a real JS projection beyond transparent wrappers, downcasts, or casts.
    fn has_real_more(
        &self,
        mut ty: Ty<'tcx>,
        mut variant: Option<VariantIdx>,
        rest: &[PlaceElem<'tcx>],
    ) -> bool {
        for &elem in rest {
            match elem {
                PlaceElem::Field(field, field_ty) => {
                    if !matches!(field_key(self.tcx, ty, variant, field), Some(FieldKey::Transparent)) {
                        return true;
                    }
                    ty = self.monomorphize(field_ty);
                    variant = None;
                }
                PlaceElem::Downcast(_, v) => variant = Some(v),
                PlaceElem::OpaqueCast(t) | PlaceElem::UnwrapUnsafeBinder(t) => {
                    ty = self.monomorphize(t);
                }
                PlaceElem::Wrap(kind) => ty = self.monomorphize(kind.wrap_type(self.tcx, ty)),
                PlaceElem::Deref
                | PlaceElem::Index(_)
                | PlaceElem::ConstantIndex { .. }
                | PlaceElem::Subslice { .. }
                | PlaceElem::PhantomDeref => return true,
            }
        }
        false
    }

    /// Whether `ty` is a non-enum aggregate that `__rt.made` can lazily create (`Some(None)` for
    /// struct/union, `Some(Some(len))` for tuple/array, `None` for enums/primitives).
    pub(super) fn made_count(&self, ty: Ty<'tcx>) -> Option<Option<u64>> {
        let shape = crate::value::peel_pattern(crate::value::peel_transparent(self.tcx, ty));
        match shape.kind() {
            ty::Adt(def, _) if !def.is_enum() => Some(None),
            ty::Tuple(parts) => Some(Some(parts.len() as u64)),
            ty::Array(_, count) => Some(count.try_to_target_usize(self.tcx)),
            _ => None,
        }
    }

    /// The aggregate at `place`, a `ty` of which a part is about to be named. If it `may_be_unwritten`, it
    /// is made now, so that there is something to write the part into (`__rt.made`).
    fn container(&self, place: &JsPlace, ty: Ty<'tcx>, may_be_unwritten: bool, pin: Option<bool>) -> Expr {
        let value = self.read(place);
        if !may_be_unwritten {
            return value;
        }
        let Some(count) = self.made_count(ty) else { return value };
        let Some(pointer) = ptr::to_place(&value) else { return value };
        let mut args = vec![pointer];
        let want_fs = pin.is_some()
            && !crate::value::is_zst(self.tcx, ty)
            && !refs::is_rc_inner(self.tcx, ty);
        if want_fs && let Some(size) = ptr::size_of(self.tcx, ty) {
            args.push(count.map_or_else(jsast::undefined, |c| jsast::num(c as f64)));
            args.push(jsast::num(size as f64));
        } else {
            args.extend(count.map(|count| jsast::num(count as f64)));
        }
        jsast::rt_call("made", args)
    }

    /// The place a struct's **unsized tail** is, given the record it was projected out of, the key
    /// of the tail field, and where the walk says the tail lives.
    ///
    /// Either way the answer is the fat pointer the tail's type is, built out of the elements and
    /// the metadata the two halves carry between them. A slice tail spans elements,
    /// while a trait object keeps one field and dispatches through the original vtable.
    fn tail_place(
        &self,
        record: Expr,
        key: FieldKey,
        tail_ty: Ty<'tcx>,
        tail: Option<Tail>,
    ) -> (JsPlace, Option<Tail>, Option<Expr>) {
        let Some(tail) = tail else {
            return (
                JsPlace::Var(self.zombie(format!(
                    "the `{tail_ty}` tail of a struct was projected out of a place that is not \
                     behind a `{{ ptr, meta }}` pointer, so its length is not known here"
                ))),
                None,
                None,
            );
        };
        let leaf = crate::value::leaf_unsized_tail(self.tcx, tail_ty);
        let is_slice = matches!(leaf.kind(), ty::Slice(_));
        let is_str = matches!(leaf.kind(), ty::Str);
        let is_dyn_tail = matches!(leaf.kind(), ty::Dynamic(..));
        if !is_slice && !is_str && !is_dyn_tail {
            return (
                JsPlace::Var(self.zombie(format!(
                    "a struct with a `{tail_ty}` tail is not supported by rustc_codegen_js; only \
                     a slice, `str`, or `dyn` tail is supported"
                ))),
                None,
                None,
            );
        }
        let key_expr = |k: FieldKey| match k {
            FieldKey::Name(name) => jsast::string(name),
            FieldKey::Index(i) => jsast::num(i as f64),
            FieldKey::Transparent => jsast::undefined(),
        };
        let Tail { owner, meta } = tail;
        let is_nested = crate::value::unsized_tail(self.tcx, tail_ty).is_some();
        if is_dyn_tail {
            let field = jsast::rt_call("dyn_field", vec![record, key_expr(key)]);
            let fat = ptr::fat_dyn(field.clone(), meta.clone());
            if is_nested {
                let record = jsast::rt_call("tail_rec", vec![field.clone()]);
                return (JsPlace::Deref(record), Some(Tail { owner: field, meta }), Some(fat));
            }
            return (JsPlace::Deref(fat.clone()), None, Some(fat));
        }
        if is_nested {
            let field = field_expr(record, key);
            let fat = ptr::fat_dyn(field.clone(), meta.clone());
            return (JsPlace::Deref(field.clone()), Some(Tail { owner: field, meta }), Some(fat));
        }
        let place = JsPlace::Deref(jsast::rt_call("tail_slice", vec![owner, key_expr(key), meta]));
        (place, None, None)
    }

    /// How a local is read: `x`, or `x[0]` when it is boxed (see `body/uses.rs`).
    pub(crate) fn local_expr(&self, local: rustc_middle::mir::Local) -> Expr {
        let name = jsast::id(self.local_name(local));
        if self.is_boxed(local) { jsast::index(name, jsast::num(0)) } else { name }
    }

    /// One element of an array or a slice: `base[i]` or `base.buf[base.off + i]`.
    fn element_expr(&self, base_ty: Ty<'tcx>, base: Expr, index: Expr) -> Expr {
        match base_ty.kind() {
            ty::Slice(_) => jsast::index(
                ptr::slot_buf(base.clone()),
                offset(ptr::slot_off(base), index),
            ),
            _ => jsast::index(base, index),
        }
    }

    /// The index a `ConstantIndex` projection reads, counted from the far end when asked.
    fn constant_index(&self, base_ty: Ty<'tcx>, base: Expr, offset: u64, from_end: bool) -> Expr {
        if !from_end {
            return jsast::num(offset as f64);
        }
        // `[-k of n]` is the k-th element from the end. A slice's length is its own field; an
        // array's is the JS array's.
        let length = match base_ty.kind() {
            ty::Slice(_) => ptr::slot_len(base),
            _ => jsast::member(base, "length"),
        };
        jsast::binary(JsBinOp::Sub, length, jsast::num(offset as f64))
    }

    /// A `Subslice` projection, `xs[from .. len - to]`: of a slice the fat pointer sharing `xs`'s
    /// buffer, and of an array the window over those elements of it.
    fn subslice(
        &self,
        base_ty: Ty<'tcx>,
        base: Expr,
        from: u64,
        to: u64,
        from_end: bool,
    ) -> (JsPlace, Ty<'tcx>) {
        let tcx = self.tcx;
        match base_ty.kind() {
            ty::Slice(element) => {
                // `[from:-to]` keeps the same buffer and moves the window; the length shrinks by
                // `from` at the start and, when counted from the end, by `to` at the tail.
                // ZST slices carry dangling provenance with `off: 0` so alignment never shifts.
                let len = ptr::slot_len(base.clone());
                let len = if from_end {
                    let trimmed = from + to;
                    if trimmed == 0 {
                        len
                    } else {
                        jsast::binary(JsBinOp::Sub, len, jsast::num(trimmed as f64))
                    }
                } else {
                    jsast::num(to.saturating_sub(from) as f64)
                };
                let off = if crate::value::is_zst(tcx, element) {
                    jsast::num(0)
                } else {
                    offset(ptr::slot_off(base.clone()), jsast::num(from as f64))
                };
                let value = ptr::fat_slice(ptr::slot_buf(base), off, len);
                (JsPlace::Deref(value), base_ty)
            }
            ty::Array(_, size) => {
                let size = size.try_to_target_usize(tcx).unwrap_or(0);
                let end = if from_end { size.saturating_sub(to) } else { to };
                let element = self.element_ty(base_ty);
                let width = end.saturating_sub(from);
                let rest_ty = Ty::new_array(tcx, element, width);
                if crate::value::is_zst(tcx, rest_ty) {
                    return (JsPlace::Var(jsast::undefined()), rest_ty);
                }
                let window = ptr::window_slot(base, jsast::num(from as f64), width);
                (JsPlace::Array(window, width), rest_ty)
            }
            _ => (JsPlace::Var(self.zombie(format!("cannot subslice `{base_ty}`"))), base_ty),
        }
    }

    pub(crate) fn element_ty(&self, ty: Ty<'tcx>) -> Ty<'tcx> {
        match ty.builtin_index() {
            Some(element) => self.monomorphize(element),
            None => {
                self.zombie(format!("cannot index `{ty}`"));
                ty
            }
        }
    }

    /// The expression that reads a place.
    pub(crate) fn read(&self, place: &JsPlace) -> Expr {
        match place {
            JsPlace::Var(expr) | JsPlace::Deref(expr) => expr.clone(),
            // A copy of the elements: a plain slot hands back the array it holds, a window slot
            // the `n` elements it spans.
            JsPlace::Array(pointer, width) => {
                jsast::rt_call("read_array", vec![pointer.clone(), jsast::num(*width as f64)])
            }
        }
    }

    /// The statements that write `value` to a place.
    ///
    /// A write to a local, a field, an element or a slot is an assignment; a write through a
    /// reference to an aggregate has to overwrite the object in place, which is
    /// [`crate::ptr::write_indirect`].
    pub(crate) fn write_place(&self, place: Place<'tcx>, value: Expr) -> Vec<Stmt> {
        let Walk { place: target, ty, .. } = self.walk_place(place, true);
        if crate::value::is_zst(self.tcx, ty) || matches!(target, JsPlace::Var(Expr::Undefined)) {
            return if jsast::is_effect_free(&value) {
                Vec::new()
            } else {
                vec![jsast::expr_stmt(value)]
            };
        }
        match target {
            JsPlace::Var(target) => vec![jsast::assign_stmt(target, value)],
            JsPlace::Deref(target) => ptr::write_indirect(self, ty, target, value),
            // Element by element for a window, an in place overwrite for a plain slot: never a
            // rebind, because the elements live in a buffer other pointers share.
            JsPlace::Array(pointer, _) => {
                vec![jsast::expr_stmt(jsast::rt_call("write_array", vec![pointer, value]))]
            }
        }
    }
}

/// `base + index`, with the `+ 0` of an unshifted slice folded away.
fn offset(base: Expr, index: Expr) -> Expr {
    if index == jsast::num(0) {
        return base;
    }
    jsast::binary(JsBinOp::Add, base, index)
}

/// Byte offset of `field` inside `base_ty` (already downcast to `variant`), or 0 if unavailable.
pub(super) fn field_byte_offset<'tcx>(
    tcx: rustc_middle::ty::TyCtxt<'tcx>,
    base_ty: Ty<'tcx>,
    variant: Option<VariantIdx>,
    field: rustc_abi::FieldIdx,
) -> u64 {
    let env = crate::value::typing_env();
    let Ok(layout) = tcx.layout_of(env.as_query_input(base_ty)) else {
        return 0;
    };
    let layout = match variant {
        Some(v) => layout.for_variant(&rustc_middle::ty::layout::LayoutCx::new(tcx, env), v),
        None => layout,
    };
    layout.fields.offset(field.as_usize()).bytes()
}
