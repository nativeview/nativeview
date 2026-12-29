//! Byte-array, `TypeId`-word, and niche-encoded enum transmute helpers.

use super::super::*;
use super::{bind_once, codegen_transmute};

/// Packs a `TypeId`'s 4 little-endian 32-bit words (`[*const (); 4]`) into a 128-bit `BigInt`.
pub(super) fn type_id_words_to_u128<'tcx>(fx: &FnCx<'_, 'tcx>, to: Int, value: Expr) -> Expr {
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
pub(super) fn u128_to_type_id_words<'tcx>(fx: &FnCx<'_, 'tcx>, value: Expr) -> Expr {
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
    let decoded =
        jsast::cond(jsast::binary(JsBinOp::StrictEq, tmp.clone(), niche), empty_value, filled);
    Some(jsast::seq(vec![jsast::assign(tmp, value), decoded]))
}
