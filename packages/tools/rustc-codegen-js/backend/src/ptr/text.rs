//! The `str` hybrid: a JavaScript string that is also a run of UTF-8 bytes.

use super::*;

/// `s.as_bytes()`: the `{ buf, off, len }` byte view of a `&str`.
///
/// A `&str` is a JavaScript string, which has no bytes to point at, so the byte view is *made* —
/// `__rt.str_bytes` encodes the string to UTF-8 and hands back a fat slice over a plain array. That
/// is a conversion, not a reinterpretation, and it is why this is the one pointer cast in the model
/// that costs anything at run time.
///
/// The helper memoizes the last few strings, so two `as_bytes()` calls on one string give back the
/// same record and comparing their pointers answers `true`. Identity across independent calls is a
/// convenience and not a guarantee: nothing here may depend on it, and `CONTRACT.md` says so.
pub(crate) fn str_to_bytes(string: Expr) -> Expr {
    jsast::rt_call("str_bytes", vec![string])
}

/// `s.as_ptr()`: the thin `*const u8` at the start of a `&str`'s bytes.
///
/// The same byte view as [`str_to_bytes`], reduced to a slot: a thin pointer carries no length, and
/// leaving one on the record would put a `len` on a pointer that is about to be offset past it.
pub(crate) fn str_to_byte_ptr(string: Expr) -> Expr {
    jsast::rt_call("slice_ptr", vec![string])
}

/// `str::from_utf8_unchecked(v)`: the JavaScript string `v`'s bytes spell.
///
/// `bytes` is a fat slice of one byte elements, so the three halves of it are what the decoder
/// reads. The record is read three times, which is free for the place expression an operand always
/// is and goes through a temporary for anything else.
///
/// `form` picks the decoder, because a one byte element is not always a number; see
/// [`ByteElement`].
pub(crate) fn bytes_to_str<'tcx>(fx: &FnCx<'_, 'tcx>, form: ByteElement, bytes: Expr) -> Expr {
    let (setup, bytes) = reread(fx, bytes, &[BUF, OFF, LEN]);
    let decoded = jsast::rt_call(
        form.decoder(),
        vec![slot_buf(bytes.clone()), slot_off(bytes.clone()), slot_len(bytes)],
    );
    sequenced(setup, decoded)
}

/// `__rt.str_len(s)`: the UTF-8 byte length of a `&str`, which is its pointer metadata.
pub(crate) fn str_len(string: Expr) -> Expr {
    jsast::rt_call("str_len", vec![string])
}

/// The `str` arms of the pointer cast matrix, over the two **pointee** types.
///
/// `None` when neither side is a `str`, which is the answer that lets [`cast_pointer`] go on to the
/// rest of its matrix; everything else is decided here, including the zombie for a cast this model
/// gives no meaning to.
///
/// | from -> to | result |
/// |---|---|
/// | `str` -> `str` | identity, which covers `*const str` to `*mut str` |
/// | `str` -> `[u8]` | [`str_to_bytes`] |
/// | `str` -> `u8` | [`str_to_byte_ptr`] |
/// | `[E]` -> `str`, `E` one byte | [`bytes_to_str`] |
/// | anything else with a `str` on one side | a zombie naming both types |
///
/// The element of the slice being decoded is any [one byte element](ByteElement) rather than a
/// `u8`, and `core` needs it to be: `char`'s `Debug` escapes through a buffer of `AsciiChar`, whose
/// `as_str` is this cast. Every panic that names a `char` is downstream of that, which is `&s[a..b]`
/// on a `str`, `contains`, `find` with a `&str` pattern, and the float formatter.
pub(crate) fn cast_str<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from_pointee: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    value: Expr,
) -> Option<Expr> {
    cast_str_with_flags(fx, from_pointee, to_pointee, false, false, false, false, value)
}

#[allow(clippy::too_many_arguments)]
fn cast_str_with_flags<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from_pointee: Ty<'tcx>,
    to_pointee: Ty<'tcx>,
    from_is_raw: bool,
    to_is_raw: bool,
    from_is_mut: bool,
    to_is_mut: bool,
    value: Expr,
) -> Option<Expr> {
    let from = peel_pattern(peel_transparent(fx.tcx, from_pointee));
    let to = peel_pattern(peel_transparent(fx.tcx, to_pointee));
    let (from_str, to_str) = (matches!(from.kind(), ty::Str), matches!(to.kind(), ty::Str));
    if !from_str && !to_str {
        return None;
    }
    if crate::value::unsized_tail(fx.tcx, to).is_some()
        || crate::value::unsized_tail(fx.tcx, from).is_some()
    {
        return None;
    }
    let unsupported = || {
        fx.zombie(format!(
            "rustc_codegen_js cannot cast a pointer to `{from_pointee}` into a pointer to \
             `{to_pointee}`: a `str` is a JavaScript string, whose only byte view is the UTF-8 \
             one `as_bytes` produces"
        ))
    };
    Some(match (from_str, to_str) {
        (true, true) => {
            if !to_is_raw && !to_is_mut && (from_is_raw || from_is_mut) {
                jsast::rt_call("as_str", vec![value])
            } else {
                value
            }
        }
        (true, false) => match to.kind() {
            ty::Slice(element) if is_u8(element) => str_to_bytes(value),
            _ if is_u8(to) => str_to_byte_ptr(value),
            _ => unsupported(),
        },
        (false, true) => match from.kind() {
            ty::Slice(element) => match ByteElement::of(fx.tcx, element) {
                Some(_) if to_is_mut || to_is_raw => value,
                Some(form) => bytes_to_str(fx, form, value),
                None => unsupported(),
            },
            _ => unsupported(),
        },
        (false, false) => unreachable!("neither side is a `str`"),
    })
}

/// [`cast_str`] over the two **pointer** types, for the callers that have those in hand.
///
/// `rvalue/`'s cast arm and `intrinsics/`'s `transmute` both reach the `str` conversions
/// through here, so that neither has to take a pointer type apart itself. `None` when either side
/// is not a pointer at all, or when neither pointee is a `str`.
pub(crate) fn cast_str_ptr<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from_ty: Ty<'tcx>,
    to_ty: Ty<'tcx>,
    value: Expr,
) -> Option<Expr> {
    let from_p = peel_pattern(from_ty);
    let to_p = peel_pattern(to_ty);
    let from_pointee = from_p.builtin_deref(true)?;
    let to_pointee = to_p.builtin_deref(true)?;
    let from_is_raw = matches!(from_p.kind(), ty::RawPtr(..));
    let to_is_raw = matches!(to_p.kind(), ty::RawPtr(..));
    let from_is_mut = matches!(
        from_p.kind(),
        ty::Ref(_, _, ty::Mutability::Mut) | ty::RawPtr(_, ty::Mutability::Mut)
    );
    let to_is_mut = matches!(
        to_p.kind(),
        ty::Ref(_, _, ty::Mutability::Mut) | ty::RawPtr(_, ty::Mutability::Mut)
    );
    cast_str_with_flags(
        fx,
        from_pointee,
        to_pointee,
        from_is_raw,
        to_is_raw,
        from_is_mut,
        to_is_mut,
        value,
    )
}

/// Whether `ty` is `u8`, the element of every byte view.
pub(super) fn is_u8(ty: Ty<'_>) -> bool {
    matches!(ty.kind(), ty::Uint(ty::UintTy::U8))
}

/// A one byte element, for the slices [`bytes_to_str`] decodes.
///
/// A slice of one byte elements is the one buffer whose element count and byte count are the same
/// number, which is what lets a `len` in elements be read as a `len` in bytes. Two types qualify,
/// and both are a JavaScript number:
///
/// * `u8` or `i8`. A signed element is accepted because the byte is the same byte either way; the
///   decoder reads it through a `Uint8Array`, which is where the sign goes.
/// * a **fieldless enum with a one byte integer `repr`**, which *is* its discriminant
///   (`value::EnumRepr`). `AsciiChar` is exactly that, and `[AsciiChar]::as_str` is the cast that
///   made this arm necessary: it is on the static call graph of every `char` formatted with
///   `Debug`, and so of every `str` slicing panic.
///
/// A fieldless enum *without* an integer `repr` is a variant name rather than a byte, and is not a
/// byte element at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ByteElement;

impl ByteElement {
    /// Whether `ty` is a one byte element, in which case a buffer of them is a buffer of bytes.
    ///
    /// The type is asked in the shape its JavaScript value has, so a transparent wrapper around a
    /// `u8` and a pattern type over one both answer the way the `u8` inside them does.
    pub(crate) fn of<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<ByteElement> {
        if matches!(
            peel_pattern(peel_transparent(tcx, ty)).kind(),
            ty::Uint(ty::UintTy::U8) | ty::Int(ty::IntTy::I8)
        ) {
            return Some(ByteElement);
        }
        matches!(crate::value::direct_tag(tcx, ty), Some((8, _))).then_some(ByteElement)
    }

    /// The `__rt` decoder that reads a buffer of these elements as a string.
    pub(super) fn decoder(self) -> &'static str {
        "bytes_str"
    }
}

/// An expression a caller reads `reads` off, once each, and the assignment that makes that safe.
///
/// A place expression — a name, or a chain of fixed field and element reads over one — and a record
/// literal every one of those properties folds out of both re-read for nothing, so they come back
/// unchanged. Anything else is evaluated once into a hoisted temporary, and the caller writes the
/// returned assignment before its own expression in a sequence: a place has no statement channel to
/// put it in, and `FnCx::temp` declares the name in the prelude either way.
pub(super) fn reread<'tcx>(fx: &FnCx<'_, 'tcx>, value: Expr, reads: &[&str]) -> (Option<Expr>, Expr) {
    if duplicable(&value, reads) {
        return (None, value);
    }
    let (_, name) = fx.temp(value.clone());
    (Some(jsast::assign(name.clone(), value)), name)
}

/// Whether reading `reads` off `value` several times costs no more than reading it once and does
/// the same thing.
pub(super) fn duplicable(value: &Expr, reads: &[&str]) -> bool {
    match value {
        Expr::Ident(_) => true,
        Expr::Member(object, _) => duplicable(object, reads),
        Expr::Index(object, index) => {
            duplicable(object, reads)
                && matches!(&**index, Expr::Num(_) | Expr::Str(_) | Expr::Ident(_))
        }
        Expr::Object(entries) => {
            reads.iter().all(|name| jsast::folds_property(entries, name))
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------------------------
