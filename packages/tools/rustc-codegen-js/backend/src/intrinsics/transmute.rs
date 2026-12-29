//! Representation aware `transmute`: between scalars, byte arrays, niches and wrappers.

use super::*;

/// `transmute::<From, To>(value)`, for the shapes a value based model can honour.
///
/// A transmute reinterprets bytes, and this backend has no bytes. What it does have is a small set
/// of cases where the *value* is unchanged, or is related to the target by a computation:
///
/// * the same representation class on both sides — two integers of the same width, `char` and
///   `u32`, `bool` and `u8`, two pointers of the same fatness — where the value is carried across
///   and re-masked;
/// * a wrapper with exactly one non-zero-sized field, unwrapped on the way in and rebuilt on the
///   way out, which is what makes `MaybeUninit<T>`, `ManuallyDrop<T>`, `NonNull<T>` and newtypes
///   work in both directions;
/// * a float and its bit pattern, through a pair of typed array views.
///
/// Anything else is a zombie: reinterpreting one struct as another has no meaning here, and
/// guessing would be a silent miscompilation.
///
/// The `transmute` intrinsic arm above comes here — but rustc's `LowerIntrinsics` pass rewrites
/// every `transmute` into a `CastKind::Transmute` cast long before codegen, so in practice the
/// live entry point is `rvalue/`'s cast arm, which still zombies. Pointing it here is one line:
///
/// ```ignore
/// CastKind::Transmute => crate::intrinsics::codegen_transmute(self, from_ty, to_ty, value),
/// ```
pub(crate) fn codegen_transmute<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from_ty: Ty<'tcx>,
    to_ty: Ty<'tcx>,
    value: Expr,
) -> Expr {
    if from_ty == to_ty {
        return value;
    }
    // Peel the single field wrappers off the source, then rebuild the ones the destination has.
    // Doing it in that order keeps the two sides independent, so `MaybeUninit<u32>` to a newtype
    // over `u32` needs no case of its own.
    let (inner_from, inner_value) = unwrap_wrappers(fx, from_ty, value);
    let (inner_to, rebuild) = target_wrappers(fx, to_ty);
    rebuild(transmute_scalar(fx, inner_from, inner_to, inner_value, from_ty, to_ty))
}

/// The scalar half of a transmute, once both sides have had their wrappers removed. `from_ty` and
/// `to_ty` are the original types, for the diagnostic.
pub(super) fn transmute_scalar<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    inner_from: Ty<'tcx>,
    inner_to: Ty<'tcx>,
    value: Expr,
    from_ty: Ty<'tcx>,
    to_ty: Ty<'tcx>,
) -> Expr {
    let tcx = fx.tcx;
    if inner_from == inner_to {
        return value;
    }
    // Two arrays of the same length whose elements have the same JavaScript representation *are*
    // the same array. `[T; N]` to `[MaybeUninit<T>; N]` is the shape `array::IntoIter` is written
    // as, and with the transparent wrappers peeled (`value/`) both are an array of the same
    // values; the wrapper peeling above cannot see it, because an array of more than one element
    // is not a wrapper around anything.
    if let (ty::Array(from_element, from_len), ty::Array(to_element, to_len)) =
        (inner_from.kind(), inner_to.kind())
    {
        let peel = |ty| value::peel_pattern(value::peel_transparent(tcx, ty));
        if from_len == to_len && peel(from_element) == peel(to_element) {
            return value;
        }
    }
    // A zero sized value carries no bits, and is `undefined`.
    if is_zst(tcx, inner_to) {
        return jsast::undefined();
    }
    // `str::as_bytes` and `str::from_utf8_unchecked` are both written as a `transmute` between two
    // pointers, and neither is one here: a `str` is a JavaScript string, so its byte view is
    // encoded and decoded rather than reinterpreted. `ptr::cast_str_ptr` answers `None` unless one
    // of the two pointees is a `str`, which leaves every other pointer pair to the arms below.
    if let Some(converted) = crate::ptr::cast_str_ptr(fx, inner_from, inner_to, value.clone()) {
        return converted;
    }

    match (ReprClass::of(tcx, inner_from), ReprClass::of(tcx, inner_to)) {
        // Two integers of the same width: the same bits, read with the destination's signedness.
        (ReprClass::Int(from), ReprClass::Int(to)) if from.bits == to.bits => {
            mask(to.repr, to.signed, to.bits, value)
        }
        (ReprClass::Bool, ReprClass::Int(to)) => {
            mask(to.repr, to.signed, to.bits, jsast::cond(value, jsast::num(1), jsast::num(0)))
        }
        (ReprClass::Int(_), ReprClass::Bool) => {
            jsast::binary(JsBinOp::StrictNe, value, jsast::num(0))
        }
        // A `char` is its scalar value, which is exactly what a `u32` holds.
        (ReprClass::Char, ReprClass::Int(to)) => mask(to.repr, to.signed, to.bits, value),
        (ReprClass::Int(_), ReprClass::Char) => value,
        (ReprClass::Float(from_bits), ReprClass::Int(to)) if from_bits == to.bits => {
            bit_cast_float_to_int(from_bits, to.signed, value)
        }
        (ReprClass::Int(from), ReprClass::Float(to_bits)) if from.bits == to_bits => {
            bit_cast_int_to_float(to_bits, value)
        }
        // Two pointers: the same question `CastKind::PtrToPtr` asks, and the same answer, so it
        // is the same function — `ptr::cast_pointer` owns the whole matrix. A fn pointer has no
        // pointee to ask about and is a JavaScript function whichever pointer type it is spelled
        // as, so it is carried across as it is.
        (ReprClass::Pointer(_), ReprClass::Pointer(_)) => {
            match (
                value::peel_pattern(inner_from).builtin_deref(true),
                value::peel_pattern(inner_to).builtin_deref(true),
            ) {
                (Some(from_pointee), Some(to_pointee)) => {
                    crate::ptr::cast_pointer(fx, from_pointee, to_pointee, value)
                }
                _ => value,
            }
        }
        // A thin pointer and a pointer sized integer. Rust itself calls the integer direction
        // "exposing an address" and the pointer direction a pointer *without provenance*: the
        // result is a pointer that must never be dereferenced, only compared or turned back into
        // an integer. An integer-born pointer (`without_provenance`, `dangling`) is a number and
        // `__rt.addr` passes it through, so that round trip stays exact — which is what
        // tagged-pointer code such as `fmt::Arguments` relies on. A real pointer gets a synthetic
        // base per buffer (see `ptr::addr`'s guarantees), so `is_null()` is false for it and
        // alignment predicates answer correctly.
        (ReprClass::Pointer(true), ReprClass::Int(to)) if to.bits == pointer_bits(tcx) => {
            let address = match value::peel_pattern(inner_from).builtin_deref(true) {
                Some(pointee) => crate::ptr::addr(fx, pointee, value),
                None => value,
            };
            mask(to.repr, to.signed, to.bits, address)
        }
        (ReprClass::Int(from), ReprClass::Pointer(true)) if from.bits == pointer_bits(tcx) => value,
        // `[u8; N]` and `uN`, little endian: `u32::from_le_bytes`, `u16::to_le_bytes`,
        // `u128::to_le_bytes`, and `core::fmt`'s integer formatting.
        (ReprClass::Other, ReprClass::Int(to))
            if matches!(to.bits, 16 | 32 | 64 | 128)
                && byte_array_len(tcx, inner_from) == Some(u64::from(to.bits / 8)) =>
        {
            bytes_to_int(fx, to, value)
        }
        (ReprClass::Int(from), ReprClass::Other)
            if matches!(from.bits, 16 | 32 | 64 | 128)
                && byte_array_len(tcx, inner_to) == Some(u64::from(from.bits / 8)) =>
        {
            int_to_bytes(fx, from, value)
        }
        // `[u8; 4]` <-> `f32` and `[u8; 8]` <-> `f64`, little endian (`f32::from_le_bytes`,
        // `f32::to_le_bytes`, etc.).
        (ReprClass::Other, ReprClass::Float(bits))
            if matches!(bits, 32 | 64)
                && byte_array_len(tcx, inner_from) == Some(u64::from(bits / 8)) =>
        {
            let int = Int {
                repr: if bits == 32 { IntRepr::Number } else { IntRepr::BigInt },
                signed: false,
                bits,
            };
            bit_cast_int_to_float(bits, bytes_to_int(fx, int, value))
        }
        (ReprClass::Float(bits), ReprClass::Other)
            if matches!(bits, 32 | 64)
                && byte_array_len(tcx, inner_to) == Some(u64::from(bits / 8)) =>
        {
            let int = Int {
                repr: if bits == 32 { IntRepr::Number } else { IntRepr::BigInt },
                signed: false,
                bits,
            };
            int_to_bytes(fx, int, bit_cast_float_to_int(bits, false, value))
        }
        // `core::any::TypeId` <-> `u128`/`i128`: `TypeId` wraps `data: [*const (); 4]` (four
        // little-endian `u32` words on `wasm32`), which `unwrap_wrappers` / `target_wrappers`
        // peel and rebuild around the 4-word array.
        (ReprClass::Other, ReprClass::Int(to))
            if to.bits == 128 && is_type_id(tcx, value::peel_transparent(tcx, from_ty)) =>
        {
            type_id_words_to_u128(fx, to, value)
        }
        (ReprClass::Int(from), ReprClass::Other)
            if from.bits == 128 && is_type_id(tcx, value::peel_transparent(tcx, to_ty)) =>
        {
            u128_to_type_id_words(fx, value)
        }
        // A **fieldless enum with an integer `repr`** and the integer of its own width. Such a
        // value *is* its discriminant, in this model as on a real machine (`value::EnumRepr`), so
        // moving between the two moves nothing at all. `core` transmutes both ways: `u8` to
        // `AsciiChar` on the ASCII escaping path, and `Alignment` to `usize` under
        // `NonNull::dangling`.
        //
        // The widths and the signedness have to agree exactly. Where they do, the number is already
        // in range for the destination and needs no mask; where they do not, this says nothing and
        // the rows below report. A fieldless enum *without* an integer `repr` is a variant name
        // rather than a number, and no row here claims it: the discriminant such a transmute would
        // be observing is not part of the value, so the zombie at the end reports instead.
        (ReprClass::Other, ReprClass::Int(to))
            if value::direct_tag(tcx, inner_from) == Some((u64::from(to.bits), to.signed)) =>
        {
            value
        }
        (ReprClass::Int(from), ReprClass::Other)
            if value::direct_tag(tcx, inner_to) == Some((u64::from(from.bits), from.signed)) =>
        {
            value
        }
        // The same value seen as a *pointer* rather than as an integer. `NonNull::dangling()` is
        // `without_provenance(align)` and is written as a transmute of an `Alignment` straight to a
        // pointer, with no `usize` in between. An address is a JavaScript number here and such an
        // enum is that number, so the two meet: the result is an address, never dereferenceable,
        // which is exactly what a dangling pointer is. Every allocation goes through one, because
        // an empty `Vec` *is* one.
        (ReprClass::Other, ReprClass::Pointer(true))
            if value::direct_tag(tcx, inner_from)
                == Some((u64::from(pointer_bits(tcx)), false)) =>
        {
            value
        }
        // Two-word integer pair `(usize, usize)` / `[usize; 2]` / 2-word struct <-> fat `&dyn` /
        // `Box<dyn>` pointer (`wasm_bindgen::convert::closures::_::invoke` and `IntoWasmAbi`).
        (ReprClass::Other, ReprClass::Pointer(false))
            if super::transmute_fat::is_dyn_fat_ptr(inner_to) =>
        {
            super::transmute_fat::transmute_pair_to_dyn(tcx, inner_from, value)
                .unwrap_or_else(|| record_unsupported_transmute(fx, from_ty, to_ty))
        }
        (ReprClass::Pointer(false), ReprClass::Other)
            if super::transmute_fat::is_dyn_fat_ptr(inner_from) =>
        {
            super::transmute_fat::transmute_dyn_to_pair(tcx, inner_to, value)
                .unwrap_or_else(|| record_unsupported_transmute(fx, from_ty, to_ty))
        }
        _ => match niche_from_scalar(fx, inner_from, inner_to, value) {
            Some(decoded) => decoded,
            None => record_unsupported_transmute(fx, from_ty, to_ty),
        },
    }
}

fn record_unsupported_transmute<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from_ty: Ty<'tcx>,
    to_ty: Ty<'tcx>,
) -> Expr {
    let from_id = fx.cgu.intern_type(from_ty);
    let to_id = fx.cgu.intern_type(to_ty);
    fx.record_seed(crate::ir::ByteSeed::Transmute { from: from_id, to: to_id });
    fx.zombie(format!(
        "`transmute` from `{from_ty}` to `{to_ty}` is not supported by rustc_codegen_js"
    ))
}

/// Whether `ty` is `core::any::TypeId` (`#[lang = "type_id"]`).
pub(crate) fn is_type_id<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    matches!(
        value::peel_pattern(ty).kind(),
        ty::Adt(def, _) if tcx.lang_items().type_id() == Some(def.did())
    )
}

/// Binds `value` once without allocating a closure: reuses cheap atomic expressions directly
/// and hoists compound expressions into a function temporary comma sequence.
fn bind_once<'tcx>(fx: &FnCx<'_, 'tcx>, value: Expr, build: impl FnOnce(Expr) -> Expr) -> Expr {
    if matches!(value, Expr::Ident(_) | Expr::Num(_) | Expr::BigInt(_) | Expr::Bool(_)) {
        return build(value);
    }
    let tmp = jsast::id(fx.temp_name());
    jsast::seq(vec![jsast::assign(tmp.clone(), value), build(tmp)])
}

/// Packs a `TypeId`'s 4 little-endian 32-bit words (`[*const (); 4]`) into a 128-bit `BigInt`.
fn type_id_words_to_u128<'tcx>(fx: &FnCx<'_, 'tcx>, to: Int, value: Expr) -> Expr {
    bind_once(fx, value, |words| {
        let word = |index: u32| {
            let w = jsast::binary(
                JsBinOp::UShr,
                jsast::index(words.clone(), jsast::num(index)),
                jsast::num(0),
            );
            jsast::call(jsast::id("BigInt"), vec![w])
        };
        let mut combined = word(0);
        for index in 1..4 {
            let shifted = jsast::binary(JsBinOp::Shl, word(index), jsast::bigint(index * 32));
            combined = jsast::binary(JsBinOp::BitOr, combined, shifted);
        }
        mask(to.repr, to.signed, to.bits, combined)
    })
}

/// Unpacks a 128-bit `BigInt` into a `TypeId`'s 4 little-endian 32-bit words (`[*const (); 4]`).
fn u128_to_type_id_words<'tcx>(fx: &FnCx<'_, 'tcx>, value: Expr) -> Expr {
    bind_once(fx, value, |bound| {
        let mask32 = jsast::bigint(0xffff_ffffu32);
        let words = (0..4u32)
            .map(|index| {
                let shifted = if index == 0 {
                    bound.clone()
                } else {
                    jsast::binary(JsBinOp::Shr, bound.clone(), jsast::bigint(index * 32))
                };
                jsast::call(
                    jsast::id("Number"),
                    vec![jsast::binary(JsBinOp::BitAnd, shifted, mask32.clone())],
                )
            })
            .collect();
        jsast::array(words)
    })
}

/// The parameter name used by `transmute_fat` helpers.
pub(super) const BYTES_PARAM: &str = "$b";

/// The length of `ty` if it is an array of bytes, and `None` otherwise.
///
/// A transparent union element counts: `[MaybeUninit<u8>; N]` holds the same JavaScript numbers
/// `[u8; N]` does (`value/`).
pub(super) fn byte_array_len<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<u64> {
    let ty::Array(element, count) = value::peel_pattern(ty).kind() else { return None };
    let element = value::peel_pattern(value::peel_transparent(tcx, element));
    matches!(element.kind(), ty::Uint(ty::UintTy::U8)).then(|| count.try_to_target_usize(tcx))?
}

/// `[u8; N]` to the integer those bytes spell, little endian: `b[0] | b[1] << 8 | ...`.
///
/// The shifted bytes are combined with `|`, which is an int32 operation, and the destination's
/// mask then reads the result at its own width and signedness — so `u32` comes out `>>> 0` and
/// `i32` comes out `| 0`.
///
/// A **64 bit** destination is a `BigInt` (`value/`), and the int32 operators would silently
/// throw the top four bytes away, so each byte is widened first and the shifts are `BigInt` ones.
/// That is what `str::parse::<f64>()` reaches: `dec2flt` reads its digits eight at a time through
/// `ByteSlice::read_u64`, which is exactly this transmute.
pub(super) fn bytes_to_int<'tcx>(fx: &FnCx<'_, 'tcx>, int: Int, value: Expr) -> Expr {
    bind_once(fx, value, |bytes| {
        let big = int.repr == crate::value::IntRepr::BigInt;
        let byte = |index: u32| {
            let read = jsast::index(bytes.clone(), jsast::num(index));
            if big { jsast::call(jsast::id("BigInt"), vec![read]) } else { read }
        };
        let shift = |amount: u32| if big { jsast::bigint(amount) } else { jsast::num(amount) };
        let mut combined = byte(0);
        for index in 1..int.bits / 8 {
            let shifted = jsast::binary(JsBinOp::Shl, byte(index), shift(index * 8));
            combined = jsast::binary(JsBinOp::BitOr, combined, shifted);
        }
        mask(int.repr, int.signed, int.bits, combined)
    })
}

/// The other direction: the `N` bytes of an integer, least significant first.
///
/// `>>>` reads its operand as a `u32` first, so a negative source needs no separate arm — the
/// shift already sees the bit pattern, and `& 255` takes the byte out of it.
///
/// A `BigInt` source shifts with `>>`, which is the only shift `BigInt` has and is arithmetic; that
/// is the same answer, because a `BigInt` behaves as an infinitely sign extended two's complement
/// number and `& 255n` reads the byte out of it either way. Each byte then comes back through
/// `Number`, because the elements of a `[u8; N]` are JavaScript numbers.
pub(super) fn int_to_bytes<'tcx>(fx: &FnCx<'_, 'tcx>, int: Int, value: Expr) -> Expr {
    bind_once(fx, value, |bound| {
        let big = int.repr == crate::value::IntRepr::BigInt;
        let bytes = (0..int.bits / 8)
            .map(|index| {
                let shifted = if index == 0 {
                    bound.clone()
                } else if big {
                    jsast::binary(JsBinOp::Shr, bound.clone(), jsast::bigint(index * 8))
                } else {
                    jsast::binary(JsBinOp::UShr, bound.clone(), jsast::num(index * 8))
                };
                let mask = if big { jsast::bigint(255u32) } else { jsast::num(255) };
                let byte = jsast::binary(JsBinOp::BitAnd, shifted, mask);
                if big { jsast::call(jsast::id("Number"), vec![byte]) } else { byte }
            })
            .collect();
        jsast::array(bytes)
    })
}

/// A `transmute` from an integer into a niche encoded two variant enum, decoded at run time.
///
/// This is how `NonZero::<T>::new` is written — `transmute::<u32, Option<NonZero<u32>>>(n)` — and
/// through it how `i32::pow`, `next_power_of_two` and a good deal of `core::num` are written. The
/// bit pattern is the payload for every value except one, the *niche*, which stands for the empty
/// variant; the two are told apart by a comparison and rebuilt into the ordinary shape `value/`
/// gives that enum.
///
/// Deliberately narrow. It applies only when
///
/// * the destination is an enum whose tag is niche encoded and as wide as the source integer;
/// * exactly **one** variant is niche encoded, so the comparison has a single answer (with several,
///   the discriminant would be a function of the value rather than a constant, and this would have
///   to build an arithmetic expression instead);
/// * that variant carries no data, and the other carries exactly one non-zero-sized field, which
///   the payload is transmuted into recursively.
///
/// `Option<NonZero<T>>`, `Option<&T>` and `Option<char>` all satisfy that; anything else stays a
/// zombie rather than a guess.
pub(super) fn niche_from_scalar<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    from_ty: Ty<'tcx>,
    to_ty: Ty<'tcx>,
    value: Expr,
) -> Option<Expr> {
    use rustc_abi::{TagEncoding, Variants};

    let tcx = fx.tcx;
    let (signed, bits) = int_info(tcx, from_ty)?;
    let int = Int { repr: int_repr(from_ty), signed, bits };

    let ty::Adt(def, args) = to_ty.kind() else { return None };
    if !def.is_enum() {
        return None;
    }
    let layout = tcx.layout_of(typing_env().as_query_input(to_ty)).ok()?;
    let Variants::Multiple {
        tag,
        tag_encoding: TagEncoding::Niche { untagged_variant, niche_variants, niche_start },
        ..
    } = &layout.variants
    else {
        return None;
    };
    if tag.size(&tcx).bits() as u32 != bits || niche_variants.start != niche_variants.last {
        return None;
    }

    let empty_index = niche_variants.start;
    let empty = def.variant(empty_index);
    let normalize = |ty| tcx.normalize_erasing_regions(typing_env(), ty);
    let live = |ty| !is_zst(tcx, normalize(ty));
    if empty.fields.iter().any(|field| live(field.ty(tcx, args))) {
        return None;
    }

    let payload = def.variant(*untagged_variant);
    let mut fields =
        payload.fields.iter_enumerated().filter(|(_, field)| live(field.ty(tcx, args)));
    let (field_index, field) = fields.next()?;
    if fields.next().is_some() {
        return None;
    }
    let field_ty = normalize(field.ty(tcx, args));

    // The niche is the one value that is not a payload. With a single niche variant the tag *is*
    // `niche_start`, so the test is an equality rather than the range check the general encoding
    // would need.
    let niche = int.literal(i128::try_from(*niche_start).ok()?);
    let empty_value = value::enum_value(tcx, to_ty, empty_index, Vec::new())?;
    let field_name = Namer::field_name(payload, field_index);
    let build_filled = |bound: Expr| {
        value::enum_value(
            tcx,
            to_ty,
            *untagged_variant,
            vec![(field_name.clone(), codegen_transmute(fx, from_ty, field_ty, bound))],
        )
    };
    if matches!(value, Expr::Ident(_) | Expr::Num(_) | Expr::BigInt(_) | Expr::Bool(_)) {
        let filled = build_filled(value.clone())?;
        return Some(jsast::cond(
            jsast::binary(JsBinOp::StrictEq, value, niche),
            empty_value,
            filled,
        ));
    }
    let tmp = jsast::id(fx.temp_name());
    let filled = build_filled(tmp.clone())?;
    let decoded = jsast::cond(jsast::binary(JsBinOp::StrictEq, tmp.clone(), niche), empty_value, filled);
    Some(jsast::seq(vec![jsast::assign(tmp, value), decoded]))
}

/// How a value is represented, at the granularity a transmute cares about.
#[derive(Clone, Copy)]
pub(super) enum ReprClass {
    Int(Int),
    Float(u32),
    Bool,
    Char,
    /// A pointer, with whether it is thin.
    Pointer(bool),
    Other,
}

/// The target's pointer width in bits, which `wasm32-unknown-unknown` makes 32.
pub(super) fn pointer_bits(tcx: TyCtxt<'_>) -> u32 {
    tcx.data_layout.pointer_size().bits() as u32
}

impl ReprClass {
    pub(super) fn of<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> ReprClass {
        // A pattern type is represented exactly like its base: `NonNull<T>` wraps
        // `pattern_type!(*const T is !null)`, and that is a pointer.
        let ty = value::peel_pattern(ty);
        match ty.kind() {
            ty::Bool => ReprClass::Bool,
            ty::Char => ReprClass::Char,
            ty::Float(ty::FloatTy::F32) => ReprClass::Float(32),
            ty::Float(ty::FloatTy::F64) => ReprClass::Float(64),
            ty::Int(_) | ty::Uint(_) => match int_info(tcx, ty) {
                Some((signed, bits)) => ReprClass::Int(Int { repr: int_repr(ty), signed, bits }),
                None => ReprClass::Other,
            },
            ty::FnPtr(..) => ReprClass::Pointer(true),
            ty::Ref(..) | ty::RawPtr(..) => match ty.builtin_deref(true) {
                Some(pointee) => ReprClass::Pointer(pointee.is_sized(tcx, typing_env())),
                None => ReprClass::Other,
            },
            _ => ReprClass::Other,
        }
    }
}

/// Reinterprets a float's IEEE-754 bit pattern as a same-width integer via the runtime's
/// shared scratch `DataView` (zero per-call typed-array/buffer allocation).
pub(super) fn bit_cast_float_to_int(bits: u32, signed: bool, value: Expr) -> Expr {
    let helper = match (bits, signed) {
        (32, false) => "f32_u32",
        (32, true) => "f32_i32",
        (_, false) => "f64_u64",
        (_, true) => "f64_i64",
    };
    jsast::rt_call(helper, vec![value])
}

/// Reinterprets a 32/64-bit integer's bit pattern as an IEEE-754 float via the runtime's
/// shared scratch `DataView` (zero per-call typed-array/buffer allocation).
pub(super) fn bit_cast_int_to_float(bits: u32, value: Expr) -> Expr {
    let helper = if bits == 32 { "u32_f32" } else { "u64_f64" };
    jsast::rt_call(helper, vec![value])
}

/// Strips every single-non-ZST-field wrapper off a value.
pub(super) fn unwrap_wrappers<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    mut ty: Ty<'tcx>,
    mut value: Expr,
) -> (Ty<'tcx>, Expr) {
    // A wrapper chain is as deep as the type nests, which is finite; the bound is belt and braces
    // against a shape this loop has not been taught about.
    for _ in 0..16 {
        let Some((inner_ty, key)) = sole_field(fx, ty) else { break };
        value = value::field_expr(value, key);
        ty = inner_ty;
    }
    (ty, value)
}

/// The destination's wrappers: the innermost type, and the closure that puts the wrappers back
/// around a value of it.
pub(super) fn target_wrappers<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    mut ty: Ty<'tcx>,
) -> (Ty<'tcx>, impl Fn(Expr) -> Expr) {
    let mut wrappers = Vec::new();
    for _ in 0..16 {
        let Some((inner_ty, key)) = sole_field(fx, ty) else { break };
        wrappers.push(key);
        ty = inner_ty;
    }
    let rebuild = move |mut value: Expr| {
        for key in wrappers.iter().rev() {
            value = match key {
                // A struct is an object keyed by field name; the zero sized fields that were
                // skipped are `undefined`, which is what reading a missing key gives anyway.
                value::FieldKey::Name(name) => jsast::object(vec![(name.clone(), value)]),
                value::FieldKey::Index(_) => jsast::array(vec![value]),
                // A transparent union is its field: there is no wrapper to put back.
                value::FieldKey::Transparent => value,
            };
        }
        value
    };
    (ty, rebuild)
}

/// The one field of a wrapper type that carries its bits, if there is exactly one.
///
/// A struct or union with a single non-zero-sized field, a one element tuple or a one element
/// array: `MaybeUninit<T>`, `ManuallyDrop<T>`, `NonNull<T>`, a newtype.
///
/// `ptr/`'s cast matrix walks the same chain to decide whether a pointer to a wrapper can be
/// reprojected into a pointer to what it wraps.
pub(crate) fn sole_field<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    ty: Ty<'tcx>,
) -> Option<(Ty<'tcx>, value::FieldKey)> {
    let tcx = fx.tcx;
    if is_zst(tcx, ty) {
        return None;
    }
    // A transparent union is represented as its field, so the field is reached by doing nothing:
    // peeling it off a value is the identity, and putting it back around one is too.
    if let Some(field_ty) = value::transparent_field(tcx, ty) {
        return Some((field_ty, value::FieldKey::Transparent));
    }
    match ty.kind() {
        ty::Adt(def, args) if def.is_struct() || def.is_union() => {
            let variant = def.non_enum_variant();
            let mut live = variant.fields.iter_enumerated().filter(|(_, field)| {
                !is_zst(tcx, tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args)))
            });
            let (index, field) = live.next()?;
            if live.next().is_some() {
                return None;
            }
            let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
            Some((field_ty, value::FieldKey::Name(Namer::field_name(variant, index))))
        }
        ty::Tuple(element_tys) => {
            let mut live =
                element_tys.iter().enumerate().filter(|(_, element)| !is_zst(tcx, *element));
            let (index, element_ty) = live.next()?;
            if live.next().is_some() {
                return None;
            }
            Some((element_ty, value::FieldKey::Index(index)))
        }
        ty::Array(element_ty, count) => (count.try_to_target_usize(tcx) == Some(1))
            .then_some((element_ty, value::FieldKey::Index(0))),
        _ => None,
    }
}
