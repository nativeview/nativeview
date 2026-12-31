//! Converting between pointer forms: casts, references to raw pointers and back, fat pointers.

mod fat;
mod reproject;

pub(crate) use fat::{build_fat, raw_to_ref, ref_to_raw, slice_helper};

use super::*;
use reproject::{apply, elements, reproject, reshape_to_tail};

/// `value as *const to_pointee`, where `value` points at `from_pointee`.
///
/// Every pointer to pointer cast goes through here: `CastKind::PtrToPtr`, `FnPtrToPtr`,
/// `ArrayToPointer`, `MutToConstPointer` and the pointer arms of a `transmute`.
///
/// The matrix, in the order the arms are tried:
///
/// | from -> to | result |
/// |---|---|
/// | either side is a `str` | [`cast_str`], the UTF-8 view; see below |
/// | the same pointee | identity, which covers `*const T` to `*mut T` |
/// | zero sized pointee on either side | identity |
/// | `[T]` to a sized pointee | the element's answer, with `len` riding along inert |
/// | `dyn Trait` to a sized pointee | `p.ptr`, the data half of the fat pointer |
/// | two element kinds | [`recast`]: the same values, read as another type |
/// | same size, same indirectness, no two structs with other names | identity |
/// | element to array of elements | a [`window_slot`] |
/// | array of elements to anything | `__rt.unwindow`, then the element's answer |
/// | struct to what is at its start | `__rt.field`: `{ buf: p.buf[p.off], off: "<field>" }` |
/// | struct to the first of several in a row | `__rt.run`: a view of all that is there |
/// | struct to one with the same fields up to its end | identity |
/// | struct to one with its fields in the same places | `__rt.restruct`: the object under other names |
/// | value to an aggregate of nothing else | `__rt.wrap`: such an aggregate, around that place |
/// | size N to size 1 | `__rt.scale`: a byte pointer into the same buffer |
/// | size 1 to size N | `__rt.unscale`: the element at that byte, or a view of the bytes there; a fresh heap block takes that type |
/// | anything else | a zombie naming both types, recorded at the cast |
///
/// A `str` on either side is decided before any of that, by [`cast_str`]: it is a JavaScript string
/// rather than a buffer, so its byte view is encoded rather than reinterpreted and the sizes the
/// rest of the matrix reasons about say nothing about it.
///
/// Three of the rows want their reasoning spelled out.
///
/// **A transparent union is peeled off both sides first**, so `*const MaybeUninit<u8>` to
/// `*const u8` is the identity rather than a reprojection: the union *is* its field (`value/`).
///
/// **The array rows come before the size rows, and `__rt.unwindow` is a run time question.** A
/// pointer to `[E; N]` is either a plain slot whose one element is the whole array or the window
/// slot an earlier `as *const [E; N]` cast produced over `N` consecutive elements of somebody
/// else's buffer, and nothing in the type says which. The helper looks: a record with a `w` keeps
/// its buffer and offset, a record without one steps into the array it holds.
///
/// **`[u8; N]` to `uN` is not a pointer cast.** A slot names a place, and no place in a byte
/// buffer holds the integer those bytes spell, so there is no record to answer with. The
/// conversion is a *value* operation and lives where the value is in hand — the transmute
/// lowering in `intrinsics/`, which is what `u32::from_le_bytes` and `fmt`'s
/// `cast_array().read()` reach. A pointer cast between the two lands on the last row and says so.
///
/// The rows that take a record apart read `value` twice, and hoist it into a temporary first when
/// re-reading it would not be free (`reread`).
pub(crate) fn cast_pointer<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from_pointee: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    value: Expr,
) -> Expr {
    if let Some(converted) = cast_str(fx, from_pointee, to_pointee, value.clone()) {
        return converted;
    }
    record_pointees(fx, from_pointee, to_pointee);
    cast_pointer_at(fx, from_pointee, from_pointee, to_pointee, value, 0)
}

/// Records what a `from` that is taken for a `to` asks of the structs behind the pointers in it.
pub(crate) fn record_pointees<'tcx>(fx: &FnCx<'_, 'tcx>, from: Ty<'tcx>, to: Ty<'tcx>) {
    if from != to {
        fx.cgu.behind_pointers(from, to).into_iter().for_each(|seed| fx.record_seed(seed));
    }
}

/// The depth at which a cast stops peeling and reports. A window, a slice and a wrapper each strip
/// one layer off a finite type, so the bound is belt and braces against a shape this has not been
/// taught about.
pub(super) const CAST_DEPTH: u32 = 16;

/// [`cast_pointer`] once the `str` rows are behind it, with the recursion depth the array and
/// wrapper rows spend. `seed_from` preserves an outer fixed-size array pointee (e.g.
/// `[MaybeUninit<u64>; N]`) so a failing cast seeds the array itself into `ByteSet` instead of
/// losing it to a scalar element boundary.
pub(super) fn cast_pointer_at<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    seed_from: Ty<'tcx>,
    from_pointee: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    value: Expr,
    depth: u32,
) -> Expr {
    let tcx = fx.tcx;
    let unsupported = || {
        let from_id = fx.cgu.intern_type(seed_from);
        let to_id = fx.cgu.intern_type(to_pointee);
        fx.record_seed(crate::ir::ByteSeed::PtrCast { from: from_id, to: to_id });
        fx.zombie(format!(
            "rustc_codegen_js cannot cast a pointer to `{from_pointee}` into a pointer to \
             `{to_pointee}`"
        ))
    };
    if depth >= CAST_DEPTH {
        return unsupported();
    }

    // Both sides are asked in the shape their JavaScript value actually has: a pattern type is its
    // base, and a transparent union is its field.
    let from = peel_pattern(peel_transparent(tcx, from_pointee));
    let to = peel_pattern(peel_transparent(tcx, to_pointee));

    // The same place named differently, which is `*const T` to `*mut T` and every cast whose two
    // pointees survive the peeling as one type.
    if from == to {
        return value;
    }
    if !from.is_sized(tcx, typing_env())
        && let Some(layout) = fx.cgu.dst_layout(from)
        && layout.is_dyn()
    {
        let target_layout = (!to.is_sized(tcx, typing_env()))
            .then(|| fx.cgu.dst_layout(to))
            .flatten()
            .filter(crate::ptr::DstLayout::is_dyn);
        if target_layout.is_some() || is_zst(tcx, to) || to == tcx.types.u8 {
            let (setup, value) = reread(fx, value, &[PTR, META]);
            let result = if let Some(target) = target_layout {
                layout.wide_cast(value, &target)
            } else if to == tcx.types.u8 {
                layout.bytes(value)
            } else {
                layout.erase(value)
            };
            return sequenced(setup, result);
        }
    }
    // A pointer to a zero sized pointee names no place of its own, so what it carries is decided
    // by what it is *for*: it exists to be cast back, and the one thing every user of one does
    // with it is hand it to something expecting a reference. `*const T` to `*const ()` is
    // therefore the **reference form** of `T` — the object for an aggregate, the slot for a
    // primitive — and the way back re-derives the raw pointer from it.
    //
    // `core::fmt` is what makes this the rule rather than a nicety. `rt::Argument::new` erases
    // `&T` to a `NonNull<()>` and its `fn(&T, &mut Formatter)` to a `fn(NonNull<()>, ...)` with a
    // `transmute`, then *calls* the erased function with the erased value. The two are one bit
    // pattern on a real machine; here they are one value only if the erased pointer to nothing is
    // exactly what a `&T` is. Boxing an aggregate on the way in — which is right for a raw pointer
    // to it, because a raw pointer can be offset — would hand `<T as Display>::fmt` a slot where
    // it expects its `self`, and every field read would answer `undefined`.
    if is_zst(tcx, to) {
        if let ty::Slice(element) = from.kind() {
            return cast_pointer_at(fx, element, element, to, value, depth + 1);
        }
        // A pointer to an array counts in the element type of the outer pointer (`from_size`) for
        // past-the-end `tail_rec` (`P1-2`), while `_erased` records the innermost element `kind`
        // (including `None` for arrays of aggregates like `[[S; 2]; 2]`, `P0-8`).
        let from_size = size_of(tcx, from).unwrap_or(0);
        let mut unit = from;
        while let ty::Array(elem, _) = peel_pattern(peel_transparent(tcx, unit)).kind() {
            unit = elem;
        }
        let size = size_of(tcx, unit).unwrap_or(0);
        let reference = if is_slot_pointee(tcx, from) && is_indirect(tcx, from) {
            // Preserve numeric/dangling addresses (`null()`, `Weak::new()`'s `usize::MAX`,
            // `NonNull::dangling()`) while unwrapping live slots to bare aggregate references.
            jsast::rt_call("tail_rec", vec![value, jsast::num(from_size as f64)])
        } else {
            raw_to_ref(fx, from, value)
        };
        // What the erasure loses is the element size, and one caller needs it back:
        // `<*const T>::addr` is `transmute(self.cast::<()>())`, so by the time the address is
        // taken the pointee is `()` and the offset is still counted in `T`s. `__rt.erase` records
        // the size on the record, where it is inert to every other operation.
        let kind = fx.cgu.elem_kind(unit);
        let is_marked = !is_indirect(tcx, from) || unit != from;
        let leaves = if is_indirect(tcx, from) && unit == from {
            fx.cgu.address_layout(from).1
        } else {
            None
        };
        let erase_size = if leaves.is_some() {
            from_size
        } else if is_marked {
            size
        } else {
            0
        };
        erase(reference, erase_size, kind, leaves)
    } else if is_zst(tcx, from) {
        let target = match to.kind() {
            ty::Array(elem, len) => fx.cgu.elem_kind(elem).zip(len.try_to_target_usize(tcx)),
            _ => None,
        };
        match (fx.cgu.elem_kind(to), target) {
            (Some(kind), _) => unerase_scalar(value, kind),
            (None, Some((kind, len))) => unerase_array(value, len, kind),
            (None, None) if is_indirect(tcx, to) => {
                let shape = crate::alloc_support::shape(fx.cgu, to);
                let (_, leaves) = fx.cgu.address_layout(to);
                thin(value, size_of(tcx, to).unwrap_or(0), shape, None, leaves)
            }
            (None, None) => ref_to_raw(fx, to, value),
        }
    } else {
        cast_pointer_sized(fx, seed_from, from_pointee, to_pointee, from, to, value, depth)
    }
}

/// [`cast_pointer_at`] once the rows that do not depend on the two sizes are behind it.
#[allow(clippy::too_many_arguments)]
pub(super) fn cast_pointer_sized<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    seed_from: Ty<'tcx>,
    from_pointee: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    value: Expr,
    depth: u32,
) -> Expr {
    let tcx = fx.tcx;
    let unsupported = || {
        let from_id = fx.cgu.intern_type(seed_from);
        let to_id = fx.cgu.intern_type(to_pointee);
        fx.record_seed(crate::ir::ByteSeed::PtrCast { from: from_id, to: to_id });
        fx.zombie(format!(
            "rustc_codegen_js cannot cast a pointer to `{from_pointee}` into a pointer to \
             `{to_pointee}`"
        ))
    };
    // A **struct with an unsized tail** on the target side: the block is reshaped into the header
    // plus its tail, which is what `Rc<[T]>` and `Arc<[T]>` allocate. This comes before the
    // unsized-source rows below, because the length of the tail is exactly what the fat source
    // record carries and unwrapping it to its element would throw that away --
    // `allocate_for_slice` casts the fresh block to `T`, then to `[T]`, then to `*mut RcInner<[T]>`
    // and the `len` on the middle step is the whole of the metadata.
    if crate::value::unsized_tail(tcx, to).is_some() {
        // Between two such structs the metadata is the length either way: `Header<[u8]>` to
        // `Header<str>`, or `RcInner<[MaybeUninit<T>]>` to `RcInner<[T]>`.
        if let (Some(source), Some(target)) = (fx.cgu.dst_layout(from), fx.cgu.dst_layout(to))
            && source.has_header()
            && source.same_elements(&target)
        {
            let (setup, value) = reread(fx, value, &[PTR, META]);
            return sequenced(setup, source.wide_cast(value, &target));
        }
        return reshape_to_tail(fx, from, to, to_pointee, value);
    }
    // The way back, which is how such a block is freed: the fat pointer's `ptr` half is the slot
    // naming the block's start, and that is what `dealloc` reads. The header sits at that slot and
    // the tail after it, so there is no byte view of the whole to hand over and none is asked for.
    if crate::value::unsized_tail(tcx, from).is_some() {
        return if to.is_sized(tcx, typing_env()) { jsast::member(value, PTR) } else { unsupported() };
    }

    // The unsized sources. A fat record is a slot with an extra key, so the rows below read `buf`
    // and `off` off one without knowing it is fat, and `len` rides along inert.
    match (from.kind(), to.kind()) {
        (ty::Slice(from_element), ty::Slice(to_element)) => {
            // `[T]` to `[U]`: the length is a count of elements, so it means the same thing only
            // while the elements are the same size, or known well enough to convert.
            let kinds = (fx.cgu.elem_kind(from_element), fx.cgu.elem_kind(to_element));
            if let (Some(from_kind), Some(to_kind)) = kinds {
                return if from_kind == to_kind {
                    value
                } else {
                    jsast::rt_call("recast", vec![value, from_kind, to_kind])
                };
            }
            if size_of(tcx, from_element) != size_of(tcx, to_element) {
                return unsupported();
            }
            if !fx.cgu.are_named_apart(from_element, to_element) {
                return value;
            }
            return match fx.cgu.reproject(from_element, to_element) {
                Some(found) if found.is_each() => apply(fx, found, to_element, value),
                _ => unsupported(),
            };
        }
        (ty::Slice(element), _) => return cast_pointer_at(fx, element, element, to, value, depth + 1),
        // The data half of a trait object, which is the *reference* form of the concrete value —
        // an object for an aggregate, a slot for anything else. The cast asks for the raw pointer
        // that reference denotes, and the target type cannot say which form it has: the concrete
        // type is gone, and `to` is whatever the caller is casting to. `*mut dyn Trait as *mut u8`
        // is that case, and it is how a `Box<dyn Trait>` is freed. So the record is asked, the way
        // `__rt.unwindow` is asked.
        (ty::Dynamic(..), _) => return jsast::rt_call("unref", vec![jsast::member(value, PTR)]),
        // Nothing thin carries the metadata a fat pointer needs.
        (_, ty::Slice(_) | ty::Dynamic(..)) => return unsupported(),
        _ => {}
    }

    let (Some(from_size), Some(to_size)) = (size_of(tcx, from), size_of(tcx, to)) else {
        return unsupported();
    };

    // `p as *const [E; N]`: a window over the `N` elements at `p`, which is how `cast_array` and
    // the array reads built on it stay inside the buffer those elements live in.
    //
    // The array rows come first, ahead of the size row below, and a one element array is why: an
    // `[E; 1]` is the size of an `E` and both are indirect, so the size row would call the cast the
    // identity — and a record naming the place an *array* lives is not a record naming the place
    // its first element lives. `Arguments::new` casts `&[rt::Argument; 1]` to a
    // `NonNull<rt::Argument>` for every single-argument `write!` in a program, so that identity is
    // the difference between `args.buf` and `undefined`.
    if let ty::Array(element, count) = to.kind() {
        let element = peel_pattern(peel_transparent(tcx, element));
        let width = count.try_to_target_usize(tcx).unwrap_or(0);
        // The window is over elements of `to`, so a byte view has to be keyed to the element
        // first. `Box::new([1, 2, 3])` is that cast: `alloc` hands back a byte granular block and
        // the very next thing done to it is a cast to `*mut [i32; 3]`. Keying it to the *array*
        // instead would leave the block holding one element that is the whole array, and the
        // slice `Box<[i32]>` unsizes to would name that inner array rather than the allocation.
        let keyed = if element == from {
            Some(value.clone())
        } else if let Some(element_size) = size_of(tcx, element) {
            scalar_cast(fx, value.clone(), (from, from_size), (element, element_size)).or_else(|| {
                (from_size == 1 && !is_indirect(tcx, from))
                    .then(|| unscale(fx, value.clone(), from, (element_size, element)))
            }).or_else(|| elements(fx, from, to, (element, width), &value))
        } else {
            None
        };
        if let Some(keyed) = keyed {
            let mut args = vec![keyed, jsast::num(width as f64)];
            if let Some(kind) = fx.cgu.elem_kind(element) {
                args.push(kind);
            } else if width == 0
                && let Some(es) = size_of(tcx, element)
                && es > 0
            {
                args.push(jsast::num(es as f64));
            }
            return jsast::rt_call("window", args);
        }
    }
    // The other direction: a pointer to an array becomes a pointer to its first element, and only
    // the record knows whether that means stepping into the array it holds or keeping the window
    // it already is.
    if let ty::Array(element, count) = from.kind() {
        let width = count.try_to_target_usize(tcx).unwrap_or(0);
        let unwindowed = array_call(fx, "unwindow", vec![value], width, element);
        return cast_pointer_at(fx, seed_from, element, to, unwindowed, depth + 1);
    }

    // Two types whose values are known: the same place, read as another type.
    if let Some(cast) = scalar_cast(fx, value.clone(), (from, from_size), (to, to_size)) {
        return cast;
    }
    // A struct as what is at its start or as another struct over the same fields. Checked before the
    // same-size identity row so a same-size non-transparent wrapper around an aggregate reprojects
    // into its field instead of leaving the outer object in place.
    if let Some(reprojected) = reproject(fx, from, to, &value) {
        return reprojected;
    }

    // The same number of bytes held in the same shape of JavaScript value: the record already
    // names a place of the target type.
    let is_object = is_indirect(tcx, to);
    if from_size == to_size
        && is_indirect(tcx, from) == is_object
        && !fx.cgu.are_named_apart(from, to)
    {
        if is_object {
            let (from, to) = (fx.cgu.intern_type(from), fx.cgu.intern_type(to));
            fx.record_seed(crate::ir::ByteSeed::Alias { from, to });
        }
        // In linear memory the place is bytes, and the target type is another way to read them.
        return match fx.cgu.elem_kind(to) {
            Some(kind) => jsast::rt_call("lin_slot", vec![value, kind]),
            None => value,
        };
    }

    // `p as *const u8`: a byte offset into a buffer of `from_size` byte aggregates, which have no
    // byte form. Not dereferenceable — it exists to be offset and cast back.
    //
    // `__rt.scale` rather than the record literal, because a pointer that is an *address* has to
    // come out an address: `ptr::null::<i32>()` is the number `0`, and `is_null` is written as
    // `self.cast::<u8>().addr() == 0`, so a record built out of `0..buf` would turn the one
    // pointer whose address is knowable into a record naming nothing.
    if to_size == 1 && !is_indirect(tcx, to) {
        let mut args = vec![value, jsast::num(from_size as f64)];
        let to_kind = fx.cgu.elem_kind(to).filter(|k| *k != jsast::string("u8"));
        let leaves = (!crate::value::is_rc_inner_ty(tcx, from))
            .then(|| fx.cgu.address_layout(from).1)
            .flatten();
        if to_kind.is_some() || leaves.is_some() {
            args.push(jsast::undefined());
            args.push(to_kind.unwrap_or_else(jsast::undefined));
            if let Some(leaves) = leaves {
                args.push(leaves);
            }
        }
        return jsast::rt_call("scale", args);
    }
    // The way back. `__rt.unscale` answers with the element at that byte, with a view of the bytes
    // there if no element of this type starts at it, and for a **fresh heap block**, which this
    // cast gives its type (`CONTRACT.md`, "Allocation"). An aggregate that is not there throws.
    //
    // The third argument is how a *zeroed* block is filled once it is retyped: only the compiler
    // knows what a zero `to_pointee` looks like, so the cast carries a factory for one.
    if from_size == 1 && !is_indirect(tcx, from) {
        return unscale(fx, value, from, (to_size, to_pointee));
    }

    unsupported()
}

/// A runtime call about the elements of an array: `args`, how many there are, their size, and their kind if
/// they have one.
pub(crate) fn array_call<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    helper: &str,
    mut args: Vec<Expr>,
    width: u64,
    element: Ty<'tcx>,
) -> Expr {
    let size = size_of(fx.tcx, element).unwrap_or(0);
    args.extend([jsast::num(width as f64), jsast::num(size as f64)]);
    if helper == "chunk_slice" && width == 0 {
        let (kind, leaves) = fx.cgu.address_layout(element);
        if kind.is_some() || leaves.is_some() {
            args.push(kind.unwrap_or_else(jsast::undefined));
            args.extend(leaves);
        }
    } else {
        args.extend(fx.cgu.elem_kind(element));
    }
    jsast::rt_call(helper, args)
}

/// [`recast`] between two types that both have an element kind.
fn scalar_cast<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    value: Expr,
    (from, from_size): (Ty<'tcx>, u64),
    (to, to_size): (Ty<'tcx>, u64),
) -> Option<Expr> {
    let from_kind = fx.cgu.elem_kind(from)?;
    let to_kind = fx.cgu.elem_kind(to)?;
    let zero = || crate::alloc_support::zero_factory(fx.cgu, to);
    Some(recast(value, (from_kind, from_size), (to_kind, to_size), zero))
}

/// A pointer to nothing that remembers the `size`, `kind`, and (for bare aggregates) `leaves`
/// of what it pointed at, so `addr`, `recast`, and `thin` recover the exact source layout (`P0-4`).
pub(crate) fn erase(
    reference: Expr,
    size: u64,
    kind: Option<Expr>,
    leaves: Option<Expr>,
) -> Expr {
    if let Some(leaves) = leaves
        && size > 0
    {
        return jsast::rt_call(
            "erase",
            vec![reference, jsast::num(size as f64), kind.unwrap_or_else(jsast::undefined), leaves],
        );
    }
    if size == 0 || kind == Some(jsast::string("u8")) {
        return reference;
    }
    let mut args = vec![reference, jsast::num(size as f64)];
    args.extend(kind);
    jsast::rt_call("erase", args)
}

/// The way back from [`erase`] to a pointer to a scalar of this kind. Code that no longer knew what
/// lives there may have handed over an address.
pub(crate) fn unerase_scalar(value: Expr, kind: Expr) -> Expr {
    jsast::rt_call("recast", vec![value, jsast::undefined(), kind])
}

/// `ptr::mask` of `value`, a pointer to elements of this `kind` and `size`. `zero` makes one of them.
pub(crate) fn mask(
    value: Expr,
    mask: Expr,
    kind: Option<Expr>,
    size: u64,
    zero: impl FnOnce() -> Expr,
) -> Expr {
    let rt = jsast::rt_call;
    let number = jsast::num(size as f64);
    let bytes = match size {
        0 => unerase_scalar(value, jsast::string("u8")),
        1 => value,
        _ => rt("scale", [value, number.clone()].into_iter().chain(kind.clone()).collect()),
    };
    let masked = rt("mask", vec![bytes, mask]);
    if size <= 1 {
        return masked;
    }
    rt("unscale", [masked, number, zero()].into_iter().chain(kind).collect())
}

/// The way back from [`erase`] to a pointer to `len` scalars of this kind. What was erased is the
/// array itself, or a pointer to its first element or byte.
pub(crate) fn unerase_array(value: Expr, len: u64, kind: Expr) -> Expr {
    let first = unerase_scalar(value, kind.clone());
    jsast::rt_call("window", vec![first, jsast::num(len as f64), kind])
}

/// The way back from [`erase`] to a pointer to a value of `size` bytes, which `__rt.thin` finds from
/// what the pointer still says: a byte of it, the place it lives in, or the value itself. A struct
/// has a `shape`, for a value that is the first field of what the pointer was taken from
/// (`alloc_support::shape`).
pub(crate) fn thin(
    value: Expr,
    size: u64,
    shape: Option<Expr>,
    kind: Option<Expr>,
    leaves: Option<Expr>,
) -> Expr {
    let mut args = vec![value, jsast::num(size as f64)];
    if let Some(leaves) = leaves {
        args.push(shape.unwrap_or_else(jsast::undefined));
        args.push(kind.unwrap_or_else(jsast::undefined));
        args.push(leaves);
    } else if let Some(shape) = shape {
        args.push(shape);
    } else if let Some(kind) = kind {
        args.extend([jsast::undefined(), kind]);
    }
    jsast::rt_call("thin", args)
}

/// What `__rt.unscale` is told to look for: what makes a zero of the type, or else the names it has. Bytes
/// that are fresh memory have no names yet, and any other `u8`s are those of a struct of its size. So
/// it only takes the names if the struct has one field, which is as large and starts there, too, or if
/// the pointer is to something else than a `u8` (a `*const c_void`), which is never one to fresh memory.
pub(crate) fn sought(zero: Expr, shape: Option<Expr>, is_byte: bool) -> Expr {
    let is_sole = |shape: &Expr| matches!(shape, Expr::Object(names) if names.len() == 1);
    match zero {
        Expr::Null => shape.filter(|shape| !is_byte || is_sole(shape)).unwrap_or_else(jsast::null),
        zero => zero,
    }
}

/// `__rt.unscale`: a pointer to bytes, as a pointer to the `size`-byte `to` they hold.
fn unscale<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    value: Expr,
    from: Ty<'tcx>,
    (size, to): (u64, Ty<'tcx>),
) -> Expr {
    let zero = crate::alloc_support::zero_factory(fx.cgu, to);
    let shape = crate::alloc_support::shape(fx.cgu, to);
    let sought = sought(zero, shape, from == fx.tcx.types.u8);
    let mut args = vec![value, jsast::num(size as f64), sought];
    let (kind, leaves) = fx.cgu.address_layout(to);
    if kind.is_some() || leaves.is_some() {
        args.push(kind.unwrap_or_else(jsast::undefined));
        args.extend(leaves);
    }
    jsast::rt_call("unscale", args)
}

/// `value`, preceded by the assignment [`reread`] asked for, if it asked for one.
pub(super) fn sequenced(setup: Option<Expr>, value: Expr) -> Expr {
    match setup {
        Some(setup) => jsast::seq(vec![setup, value]),
        None => value,
    }
}
