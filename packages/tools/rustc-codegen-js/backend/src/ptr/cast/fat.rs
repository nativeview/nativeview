//! Reference <-> raw pointer conversions and fat-pointer assembly.

use super::super::*;
use super::sequenced;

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
    data: Expr,
    meta: Expr,
) -> Expr {
    let pointee = peel_pattern(peel_transparent(fx.tcx, pointee));
    match pointee.kind() {
        ty::Dynamic(..) => fat_dyn(data, meta),
        _ if !pointee.is_sized(fx.tcx, typing_env())
            && matches!(crate::value::leaf_unsized_tail(fx.tcx, pointee).kind(), ty::Dynamic(..)) =>
        {
            let Ok(layout) = fx.tcx.layout_of(typing_env().as_query_input(pointee)) else {
                return fx.zombie(format!("missing layout for dynamic tail of `{pointee}`"));
            };
            dyn_tail(data, meta, layout.size.bytes(), layout.align.bytes())
        }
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
            let mut args = vec![data, jsast::num(size as f64)];
            if matches!(pointee.kind(), ty::Adt(def, _) if def.is_struct()) {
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

// A raw pointer aggregate supplies the new allocation and the old vtable separately.
// Both lowering passes use the same runtime representation and target layout.
pub(crate) fn dyn_tail(data: Expr, meta: Expr, prefix: u64, align: u64) -> Expr {
    jsast::rt_call(
        "dyn_tail",
        vec![data, meta, jsast::num(prefix as f64), jsast::num(align as f64)],
    )
}

pub(crate) fn dyn_tail_layout(meta: Expr, prefix: u64, align: u64, size: bool) -> Expr {
    if prefix == 0 && align == 1 {
        let slot = if size { crate::intrinsics::VTABLE_SIZE_SLOT } else { crate::intrinsics::VTABLE_ALIGN_SLOT };
        return jsast::index(meta, jsast::num(slot));
    }
    let align = jsast::num(align as f64);
    if size {
        jsast::rt_call("dyn_size", vec![meta, jsast::num(prefix as f64), align])
    } else {
        jsast::method_call(
            jsast::id("Math"),
            "max",
            vec![align, jsast::index(meta, jsast::num(crate::intrinsics::VTABLE_ALIGN_SLOT))],
        )
    }
}
