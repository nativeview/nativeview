//! Converting between pointer forms: casts, references to raw pointers and back, fat pointers.

use super::*;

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
/// | same size, same indirectness | identity |
/// | element to array of elements | a [`window_slot`] |
/// | array of elements to anything | `__rt.unwindow`, then the element's answer |
/// | aggregate to its single non zero sized field | reproject: `{ buf: p.buf[p.off], off: "<field>" }` |
/// | size N to size 1 | a scaled slot over the same buffer |
/// | size 1 to size N | `__rt.unscale`: a fresh heap block is retyped to that element size, a scaled slot is re-keyed, anything else throws |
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
    cast_pointer_at(fx, from_pointee, from_pointee, to_pointee, value, 0)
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
        let reference = if is_slot_pointee(tcx, from) && is_indirect(tcx, from) {
            // Preserve numeric/dangling addresses (`null()`, `Weak::new()`'s `usize::MAX`,
            // `NonNull::dangling()`) while unwrapping live slots to bare aggregate references.
            jsast::rt_call("tail_rec", vec![value])
        } else {
            raw_to_ref(fx, from, value)
        };
        // What the erasure loses is the element size, and one caller needs it back:
        // `<*const T>::addr` is `transmute(self.cast::<()>())`, so by the time the address is
        // taken the pointee is `()` and the offset is still counted in `T`s. `__rt.erase` records
        // the size on the record, where it is inert to every other operation.
        match size_of(tcx, from) {
            Some(size) if size > 1 && !is_indirect(tcx, from) => {
                jsast::rt_call("erase", vec![reference, jsast::num(size as f64)])
            }
            _ => reference,
        }
    } else if is_zst(tcx, from) {
        if is_indirect(tcx, to) {
            jsast::rt_call("unref", vec![value])
        } else {
            ref_to_raw(fx, to, value)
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
        return reshape_to_tail(fx, from, to, to_pointee, value);
    }
    // The way back, which is how such a block is freed: the fat pointer's `ptr` half is the slot
    // naming the block's start, and that is what `dealloc` reads. The header sits at that slot and
    // the tail after it, so there is no byte view of the whole to hand over and none is asked for.
    if crate::value::unsized_tail(tcx, from).is_some() {
        return jsast::member(value, PTR);
    }

    // The unsized sources. A fat record is a slot with an extra key, so the rows below read `buf`
    // and `off` off one without knowing it is fat, and `len` rides along inert.
    match (from.kind(), to.kind()) {
        (ty::Slice(from_element), ty::Slice(to_element)) => {
            // `[T]` to `[U]`: the length is a count of elements, so it means the same thing only
            // while the elements are the same size.
            return if size_of(tcx, from_element) == size_of(tcx, to_element) {
                value
            } else {
                unsupported()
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
        let element_size = size_of(tcx, element);
        let keyed = if element == from {
            Some(value.clone())
        } else if from_size == 1 && !is_indirect(tcx, from) && element_size.is_some() {
            Some(jsast::rt_call(
                "unscale",
                vec![
                    value.clone(),
                    jsast::num(element_size.unwrap_or(1) as f64),
                    crate::alloc_support::zero_factory(fx.cgu, element),
                ],
            ))
        } else {
            None
        };
        if let Some(keyed) = keyed {
            let (setup, pointer) = reread(fx, keyed, &[BUF, OFF]);
            let window = window_slot(slot_buf(pointer.clone()), slot_off(pointer), width);
            return sequenced(setup, window);
        }
    }
    // The other direction: a pointer to an array becomes a pointer to its first element, and only
    // the record knows whether that means stepping into the array it holds or keeping the window
    // it already is.
    if let ty::Array(element, _) = from.kind() {
        let unwindowed = jsast::rt_call("unwindow", vec![value]);
        return cast_pointer_at(fx, seed_from, element, to, unwindowed, depth + 1);
    }

    // One byte to a different one byte. The record needs no re-keying, so this would be the
    // identity row below -- but a heap block is born byte granular, so a one byte element is the
    // one case where the *first* read of a block needs no re-keying either. A block from
    // `alloc_zeroed` holds the number zero in every byte, and that is only the right value if the
    // element's zero is the byte zero: `vec![false; n]` owes `false`. `__rt.retype` fills such a
    // block and is the identity for every other pointer.
    if from_size == 1 && to_size == 1 && !is_indirect(tcx, from) && !is_indirect(tcx, to)
        && let Some(zero) = crate::alloc_support::non_byte_zero_factory(fx.cgu, to_pointee) {
            return jsast::rt_call("retype", vec![value, jsast::num(1), zero]);
        }
    // A wrapper or `#[repr(C)]` prefix-header cast: `*const NonNull<T>` to `*const *const T`,
    // `*const ReprCOpsAndCtx<T>` to `*const T` (field 0 at offset 0), or `*const SubOps` to
    // `*const DirectOpsHeader` (flattened `#[repr(C)]` prefix with identical field names, offsets,
    // and types). Checked before the same-size identity row so a same-size non-transparent wrapper
    // around an aggregate reprojects into its field instead of leaving the outer object in place.
    if let Some(reprojected) = reproject_to_field(fx, from, to, &value, depth) {
        return reprojected;
    }

    // The same number of bytes held in the same shape of JavaScript value: the record already
    // names a place of the target type.
    if from_size == to_size && is_indirect(tcx, from) == is_indirect(tcx, to) {
        return value;
    }

    // `p as *const u8`: a byte offset view of a buffer of `from_size` byte elements. Not
    // dereferenceable — it exists to be offset and cast back.
    //
    // `__rt.scale` rather than the record literal, because a pointer that is an *address* has to
    // come out an address: `ptr::null::<i32>()` is the number `0`, and `is_null` is written as
    // `self.cast::<u8>().addr() == 0`, so a record built out of `0..buf` would turn the one
    // pointer whose address is knowable into a record naming nothing.
    if to_size == 1 && !is_indirect(tcx, to) {
        return jsast::rt_call("scale", vec![value, jsast::num(from_size as f64)]);
    }
    // The way back. `__rt.unscale` answers for a scaled slot of exactly this element size whose
    // byte offset lands on an element, and for a **fresh heap block**, which it retypes to this
    // element size (`CONTRACT.md`, "Allocation"). Anything else throws — which is what makes an
    // aligned `byte_add` honest, and byte punning of a buffer that really is bytes a run time error
    // at the mistake rather than a wrong value.
    //
    // The third argument is how a *zeroed* block is filled once it is retyped: only the compiler
    // knows what a zero `to_pointee` looks like, so the cast carries a factory for one.
    if from_size == 1 && !is_indirect(tcx, from) {
        return jsast::rt_call(
            "unscale",
            vec![
                value,
                jsast::num(to_size as f64),
                crate::alloc_support::zero_factory(fx.cgu, to_pointee),
            ],
        );
    }

    unsupported()
}

/// The row of [`cast_pointer`] that reshapes a heap block into a **header plus an unsized tail**.
///
/// `Rc<[T]>` and `Arc<[T]>` are the whole of it: `allocate_for_slice` allocates a byte granular
/// block, casts it to the element type, rebuilds it as a `*mut [T]` of the tail's length and then
/// casts *that* to a `*mut RcInner<[T]>`. So the length arrives on the source record and nowhere
/// else -- a thin source has no metadata at all, and there is nothing to reshape by.
///
/// `__rt.retype_rc` does the reshape and returns the `{ ptr, meta }` a pointer to such a struct is;
/// `runtime/shim.js` documents the block layout and the two arrival states it accepts.
pub(super) fn reshape_to_tail<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    value: Expr,
) -> Expr {
    let tail = crate::value::unsized_tail(fx.tcx, to).expect("the caller matched on the tail");
    let element_size = match tail.kind() {
        ty::Slice(element) => size_of(fx.tcx, element),
        ty::Str => Some(1),
        _ => {
            return fx.zombie(format!(
                "rustc_codegen_js cannot build a pointer to `{to_pointee}`: only a slice or `str` \
                 tail is supported, and a `{tail}` tail is not"
            ));
        }
    };
    let Some(element_size) = element_size else {
        return fx.zombie(format!("the elements of `{tail}` have no size here"));
    };
    if !matches!(from.kind(), ty::Slice(_) | ty::Str) {
        return fx.zombie(format!(
            "rustc_codegen_js cannot cast a pointer to `{from}` into a pointer to `{to_pointee}`: \
             the length of the tail is not carried by the source pointer"
        ));
    }
    let (setup, pointer) = reread(fx, value, &[BUF, OFF, LEN]);
    let reshaped = jsast::rt_call(
        "retype_rc",
        vec![
            pointer.clone(),
            crate::alloc_support::header_factory(fx.cgu, to),
            jsast::num(element_size as f64),
            slot_len(pointer),
        ],
    );
    sequenced(setup, reshaped)
}

/// The reprojection row of [`cast_pointer`]: a pointer to a wrapper or `#[repr(C)]` struct, cast
/// to a pointer to its single non-ZST field, its offset-0 prefix field, or a `#[repr(C)]` struct
/// whose fields form an exact name/offset/type prefix of the source struct.
///
/// The chain is walked to see whether `to` is reached before anything is emitted, so a cast whose
/// target the chain never reaches falls through to the size rows rather than ending up pointing at
/// a field of the wrong type. Each step is `{ buf: p.buf[p.off], off: "<field>" }`.
pub(super) fn reproject_to_field<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from: Ty<'tcx>,
    to: Ty<'tcx>,
    value: &Expr,
    depth: u32,
) -> Option<Expr> {
    let tcx = fx.tcx;
    let mut chain = Vec::new();
    let mut current = from;
    for _ in depth..CAST_DEPTH {
        if is_repr_c_prefix_struct(tcx, current, to) {
            return Some(apply_reproject_chain(value.clone(), chain));
        }
        let (field_ty, key) = crate::intrinsics::sole_field(fx, current)
            .or_else(|| first_repr_c_field(fx, current))?;
        chain.push(key);
        current = peel_pattern(peel_transparent(tcx, field_ty));
        if current == to {
            return Some(apply_reproject_chain(value.clone(), chain));
        }
    }
    None
}

fn apply_reproject_chain(mut pointer: Expr, chain: Vec<crate::value::FieldKey>) -> Expr {
    for key in chain {
        pointer = match key {
            crate::value::FieldKey::Name(name) => slot(slot_element(pointer), jsast::string(name)),
            crate::value::FieldKey::Index(index) => {
                slot(slot_element(pointer), jsast::num(index as f64))
            }
            crate::value::FieldKey::Transparent => pointer,
        };
    }
    pointer
}

/// First non-ZST field at byte offset 0 of a `#[repr(C)]` struct (for C-style prefix-field casts
/// such as `*mut ReprCOpsAndCtx<T> -> *mut T` or `*const RustServiceOps -> *const DirectOpsHeader`).
fn first_repr_c_field<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    ty: Ty<'tcx>,
) -> Option<(Ty<'tcx>, crate::value::FieldKey)> {
    let tcx = fx.tcx;
    let ty::Adt(def, args) = ty.kind() else { return None };
    if !def.is_struct() || !def.repr().c() {
        return None;
    }
    let layout = tcx.layout_of(typing_env().as_query_input(ty)).ok()?;
    let variant = def.non_enum_variant();
    for (idx, field) in variant.fields.iter_enumerated() {
        let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
        if is_zst(tcx, field_ty) {
            continue;
        }
        if layout.fields.offset(idx.as_usize()) == rustc_abi::Size::ZERO {
            return Some((
                field_ty,
                crate::value::FieldKey::Name(crate::naming::Namer::field_name(variant, idx)),
            ));
        }
        return None;
    }
    None
}

/// Whether `from` and `to` are `#[repr(C)]` structs where every non-ZST field of `to` appears at
/// the same field index, JS property name, byte offset, and peeled representation type in `from`
/// (e.g. `*const NvMod<Name>HostOps -> *const DirectOpsHeader`).
fn is_repr_c_prefix_struct<'tcx>(tcx: TyCtxt<'tcx>, from: Ty<'tcx>, to: Ty<'tcx>) -> bool {
    let (ty::Adt(from_def, from_args), ty::Adt(to_def, to_args)) = (from.kind(), to.kind()) else {
        return false;
    };
    if !from_def.is_struct() || !to_def.is_struct() || !from_def.repr().c() || !to_def.repr().c() {
        return false;
    }
    let (Ok(from_layout), Ok(to_layout)) = (
        tcx.layout_of(typing_env().as_query_input(from)),
        tcx.layout_of(typing_env().as_query_input(to)),
    ) else {
        return false;
    };
    if !from_layout.is_sized() || !to_layout.is_sized() || from_layout.size < to_layout.size {
        return false;
    }
    let from_variant = from_def.non_enum_variant();
    let to_variant = to_def.non_enum_variant();
    if from_variant.fields.len() < to_variant.fields.len() {
        return false;
    }
    for (idx, to_field) in to_variant.fields.iter_enumerated() {
        let to_ty = tcx.normalize_erasing_regions(typing_env(), to_field.ty(tcx, to_args));
        if is_zst(tcx, to_ty) {
            continue;
        }
        let Some(from_field) = from_variant.fields.get(idx) else { return false };
        if crate::naming::Namer::field_name(from_variant, idx)
            != crate::naming::Namer::field_name(to_variant, idx)
        {
            return false;
        }
        if from_layout.fields.offset(idx.as_usize()) != to_layout.fields.offset(idx.as_usize()) {
            return false;
        }
        let from_ty = tcx.normalize_erasing_regions(typing_env(), from_field.ty(tcx, from_args));
        if peel_pattern(peel_transparent(tcx, from_ty))
            != peel_pattern(peel_transparent(tcx, to_ty))
        {
            return false;
        }
    }
    true
}

/// `value`, preceded by the assignment [`reread`] asked for, if it asked for one.
pub(super) fn sequenced(setup: Option<Expr>, value: Expr) -> Expr {
    match setup {
        Some(setup) => jsast::seq(vec![setup, value]),
        None => value,
    }
}

/// `&value as *const T`: the raw pointer a reference to `pointee` becomes.
///
/// A reference that is already a slot is one. A reference to an aggregate is a bare object, whose
/// raw pointer is `__rt.box(x)`: that helper keeps one slot per object in a `WeakMap`, so two raw
/// pointers taken from one object are the same record and `ptr::eq` on them is true, and its
/// `buf[0]` *is* the object, so a write through the pointer reaches every alias.
///
/// A reference to something that has no slot form at all — a `&str`, an unsized pointee, a zero
/// sized one — is handed back unchanged.
///
/// The box is the *last* resort. When the reference is a read out of a container —
/// `points[i]`, `pair.first` — the slot naming that place is `{ buf: points, off: i }`, and
/// building it instead keeps the pointer inside the buffer its element lives in. That is what
/// makes `ptr::copy` of a run of aggregates work at all: a boxed element is a buffer of one, and
/// offsetting away from it names nothing. Two raw pointers taken this way from one element are
/// still equal, because `__rt.ptr_eq` compares the buffer and the key rather than the record.
pub(crate) fn ref_to_raw<'tcx>(fx: &FnCx<'_, 'tcx>, pointee: Ty<'tcx>, reference: Expr) -> Expr {
    if !is_slot_pointee(fx.tcx, pointee) {
        return reference;
    }
    if !is_indirect(fx.tcx, pointee) {
        return reference;
    }
    match reference {
        Expr::Index(base, key) => slot(*base, *key),
        Expr::Member(base, name) => slot(*base, jsast::string(name)),
        reference => jsast::rt_call("box", vec![reference]),
    }
}

/// `&*raw`: the reference a raw pointer to `pointee` becomes.
///
/// The inverse of [`ref_to_raw`]. A reference to an aggregate is the object the slot names,
/// [`slot_element`]; a reference to anything else is the slot itself.
pub(crate) fn raw_to_ref<'tcx>(fx: &FnCx<'_, 'tcx>, pointee: Ty<'tcx>, raw: Expr) -> Expr {
    if !is_slot_pointee(fx.tcx, pointee) {
        return raw;
    }
    if is_indirect(fx.tcx, pointee) { slot_element(raw) } else { raw }
}

/// A fat pointer built from its two halves: `aggregate_raw_ptr(data, meta)`, and the tail of an
/// unsizing coercion.
///
/// `pointee` is the unsized pointee: `[T]` or `dyn Trait`.
///
/// A slice pointer keeps the buffer and offset of the data pointer and takes the length from the
/// metadata, `{ buf: d.buf, off: d.off, len: m }`, which is what makes `from_raw_parts` on a slot
/// work.
///
/// A **chunk granularity** rebuild — the element type of the result is itself an array, which is
/// what `as_chunks` asks for — is a question the type cannot answer, so it is asked at run time by
/// `__rt.chunk_slice`. A pointer into a buffer whose elements really are those arrays rebuilds
/// into a slice over them; a pointer into a flat buffer (the window slot an `as *const [E; N]`
/// cast produced, or a buffer of bare elements) has no such elements in it and throws. That is the
/// same shape as [`__rt.unwindow`](cast_pointer), and it is deliberately *not* a zombie: the
/// unreachable-at-run-time half of `str::count::do_count_chars` is on the static call graph of
/// every `Display for str`, so a zombie there would reject `write!` itself. The cast that feeds it
/// (`*const u8` to `*const usize`) throws first, so nothing silently reads bytes as words.
///
/// A `str` is a JavaScript string rather than a buffer, so rebuilding one from a byte pointer is
/// `__rt.bytes_str` over the data slot and the length — a decode rather than a re-wrapping, which
/// is the price of the hybrid.
///
/// A **sized** pointee is not a rebuild at all: its metadata is `()`, and the result is the data
/// pointer, keyed back out of whatever erased form it arrived in.
pub(crate) fn build_fat<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    pointee: Ty<'tcx>,
    data: Expr,
    meta: Expr,
) -> Expr {
    match pointee.kind() {
        ty::Dynamic(..) => fat_dyn(data, meta),
        ty::Slice(element) if matches!(element.kind(), ty::Array(..)) => {
            let width = match element.kind() {
                ty::Array(_, count) => count.try_to_target_usize(fx.tcx).unwrap_or(0),
                _ => 0,
            };
            jsast::rt_call("chunk_slice", vec![data, meta, jsast::num(width as f64)])
        }
        ty::Slice(element) if size_of(fx.tcx, element) == Some(1) => {
            jsast::rt_call("slice", vec![data, meta])
        }
        ty::Slice(_) => fat_slice(slot_buf(data.clone()), slot_off(data), meta),
        // `str::from_raw_parts(p, n)`: the `n` bytes at `p`, decoded back into the JavaScript
        // string a `&str` is.
        ty::Str => {
            let (setup, data) = reread(fx, data, &[BUF, OFF]);
            let decoded =
                jsast::rt_call("bytes_str", vec![slot_buf(data.clone()), slot_off(data), meta]);
            sequenced(setup, decoded)
        }
        // A **sized** pointee has `()` for its metadata, so nothing is being rebuilt: a thin
        // pointer is its data pointer, and the metadata operand is `undefined`.
        //
        // The work is in the erasure the data pointer arrived through. `from_raw_parts` takes a
        // `*const impl Thin`, and `with_metadata_of` -- which is how `byte_offset`, `byte_add` and
        // `byte_sub` are all written -- passes `self as *const ()`. For a `*const i32` that value
        // is the scaled byte slot `cast::<u8>()` produced, and keying it back into `i32`s is the
        // whole of the round trip; for a `*const u8` it is already the slot. Nothing in the type
        // says which, so `__rt.thin` asks the record, the same way `__rt.unwindow` does.
        _ if pointee.is_sized(fx.tcx, typing_env()) => {
            let size = size_of(fx.tcx, pointee).unwrap_or(0);
            let peeled = peel_pattern(peel_transparent(fx.tcx, pointee));
            let mut args = vec![data, jsast::num(size as f64)];
            if matches!(peeled.kind(), ty::Adt(def, _) if def.is_struct()) {
                args.push(jsast::num(1.0));
            }
            jsast::rt_call("thin", args)
        }
        // A struct with an unsized tail, rebuilt from the fresh `*mut u8` its block was allocated
        // as. `with_metadata_of` is the spelling -- `allocate_for_ptr_in` hands the raw block and
        // the metadata of the value being copied into it -- and the reshape is the same one the
        // pointer cast performs, from the other arrival state (`runtime/shim.js`).
        _ => {
            let element = crate::value::unsized_tail(fx.tcx, pointee).and_then(|tail| match tail
                .kind()
            {
                ty::Slice(element) => size_of(fx.tcx, element),
                ty::Str => Some(1),
                _ => None,
            });
            match element {
                Some(element_size) => jsast::rt_call(
                    "retype_rc",
                    vec![
                        data,
                        crate::alloc_support::header_factory(fx.cgu, pointee),
                        jsast::num(element_size as f64),
                        meta,
                    ],
                ),
                None => fx.zombie(format!(
                    "a pointer to `{pointee}` cannot be rebuilt from a thin data pointer by \
                     rustc_codegen_js"
                )),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The `str` hybrid
// ---------------------------------------------------------------------------------------------
