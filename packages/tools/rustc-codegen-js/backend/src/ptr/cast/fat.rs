//! Reference <-> raw pointer conversions and fat-pointer assembly.

use super::super::*;
use super::{sequenced, thin};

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
    if crate::value::is_zst(fx.tcx, pointee) {
        return dangling(fx.tcx, pointee);
    }
    if !is_slot_pointee(fx.tcx, pointee) {
        return reference;
    }
    if !is_indirect(fx.tcx, pointee) {
        return reference;
    }
    to_place(&reference).unwrap_or_else(|| jsast::rt_call("box", vec![reference]))
}

/// `&*raw`: the reference a raw pointer to `pointee` becomes.
///
/// The inverse of [`ref_to_raw`]. A reference to an aggregate is the object the slot names,
/// [`slot_element`]; a reference to anything else is the slot itself.
pub(crate) fn raw_to_ref<'tcx>(fx: &FnCx<'_, 'tcx>, pointee: Ty<'tcx>, raw: Expr) -> Expr {
    if !is_slot_pointee(fx.tcx, pointee) {
        return raw;
    }
    if is_indirect(fx.tcx, pointee) {
        jsast::bind_once(raw, || fx.temp_name(), slot_element)
    } else {
        raw
    }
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
/// same shape as [`__rt.unwindow`](super::cast_pointer), and it is deliberately *not* a zombie: the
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
    is_mut: bool,
    data: Expr,
    meta: Expr,
) -> Expr {
    let pointee = peel_pattern(peel_transparent(fx.tcx, pointee));
    match pointee.kind() {
        _ if !pointee.is_sized(fx.tcx, typing_env())
            && let Some(layout) = fx.cgu.dst_layout(pointee)
            && layout.is_dyn() =>
        {
            layout.build_dyn(data, meta)
        }
        ty::Slice(element) if matches!(element.kind(), ty::Array(..)) => {
            let width = match element.kind() {
                ty::Array(_, count) => count.try_to_target_usize(fx.tcx).unwrap_or(0),
                _ => 0,
            };
            let element = element.builtin_index().unwrap_or(element);
            super::array_call(fx, "chunk_slice", vec![data, meta], width, element)
        }
        ty::Slice(element) if size_of(fx.tcx, element) == Some(1) => {
            jsast::rt_call(slice_helper(is_mut), vec![data, meta])
        }
        ty::Slice(_) => {
            let (setup, data) = reread(fx, data, &[BUF, OFF]);
            sequenced(setup, fat_slice(slot_buf(data.clone()), slot_off(data), meta))
        }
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
        // is the byte slot `cast::<u8>()` produced, and keying it back into `i32`s is the
        // whole of the round trip; for a `*const u8` it is already the slot. Nothing in the type
        // says which, so `__rt.thin` asks the record, the same way `__rt.unwindow` does.
        _ if pointee.is_sized(fx.tcx, typing_env()) => {
            let size = size_of(fx.tcx, pointee).unwrap_or(0);
            let kind = fx.cgu.elem_kind(pointee);
            let leaves = if kind.is_none() { fx.cgu.address_layout(pointee).1 } else { None };
            thin(data, size, None, kind, leaves)
        }
        // A struct with an unsized tail, rebuilt from the fresh `*mut u8` its block was allocated
        // as. `with_metadata_of` is the spelling -- `allocate_for_ptr_in` hands the raw block and
        // the metadata of the value being copied into it -- and the reshape is the same one the
        // pointer cast performs, from the other arrival state (`runtime/heap.js`).
        _ => {
            let element = tail_element_size(fx, pointee);
            match element {
                Some(element_size) => crate::alloc_support::header_and_tail(
                    fx.cgu,
                    pointee,
                    data,
                    element_size,
                    meta,
                ),
                None => fx.zombie(format!(
                    "a pointer to `{pointee}` cannot be rebuilt from a thin data pointer by \
                     rustc_codegen_js"
                )),
            }
        }
    }
}

/// What builds a slice out of a data pointer that may point at the bytes of something wider. Those
/// that nobody writes to are copied out, which makes them as fast to read as any others.
pub(crate) fn slice_helper(is_mut: bool) -> &'static str {
    if is_mut { "slice_mut" } else { "slice" }
}

/// The size of one element of the slice or `str` a struct with an unsized tail ends in, however
/// many structs deep. `None` for any other tail.
pub(super) fn tail_element_size<'tcx>(fx: &FnCx<'_, 'tcx>, ty: Ty<'tcx>) -> Option<u64> {
    match crate::value::leaf_unsized_tail(fx.tcx, ty).kind() {
        ty::Slice(element) => size_of(fx.tcx, element),
        ty::Str => Some(1),
        _ => None,
    }
}
