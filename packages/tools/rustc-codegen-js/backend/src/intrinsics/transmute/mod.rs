//! Representation aware `transmute`: between scalars, byte arrays, niches and wrappers.

mod bytes;
mod fat;

pub(crate) use fat::is_same_size_transmute_copy;

use bytes::{
    byte_array_len, bytes_to_int, int_to_bytes, niche_from_scalar, type_id_words_to_u128,
    u128_to_type_id_words,
};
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
/// * a float and its bit pattern, through a `DataView` of the runtime.
///
/// Anything else is a zombie: reinterpreting one struct as another has no meaning here, and
/// guessing would be a silent miscompilation.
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

    let (from_class, to_class) = (ReprClass::of(tcx, inner_from), ReprClass::of(tcx, inner_to));
    if let (ReprClass::Scalar(from), ReprClass::Scalar(to)) = (from_class, to_class)
        && let Some(value) = numeric::transmute(from, to, value.clone())
    {
        return value;
    }
    match (from_class, to_class) {
        // Two pointers: the same question `CastKind::PtrToPtr` asks, and the same answer, once
        // the references among them are raw pointers.
        (ReprClass::Pointer(_), ReprClass::Pointer(_)) => transmute_pointer(fx, inner_from, inner_to, value),
        // A thin pointer and a pointer sized integer. The pointer direction makes a pointer *without
        // provenance*, that must never be dereferenceable, only compared or turned back into an integer.
        (ReprClass::Pointer(true), ReprClass::Scalar(ScalarKind::Int(to))) if to.bits == pointer_bits(tcx) => {
            // A function has no pointee, and any size will do for it.
            let pointee = value::peel_pattern(inner_from).builtin_deref(true).unwrap_or(tcx.types.unit);
            let is_address = crate::ptr::is_mere_address(tcx, fx.instance, fx.mir, fx.source(), inner_to);
            let address = if is_address { crate::ptr::addr } else { crate::ptr::expose };
            to.wrap(address(fx, pointee, value))
        }
        (ReprClass::Scalar(ScalarKind::Int(from)), ReprClass::Pointer(true)) if from.bits == pointer_bits(tcx) => {
            if is_function(tcx, inner_to) { jsast::rt_call("from_handle", vec![value]) } else { value }
        }
        // `[u8; N]` and `uN`, little endian: `u32::from_le_bytes`, `u16::to_le_bytes`,
        // `u128::to_le_bytes`, and `core::fmt`'s integer formatting.
        (ReprClass::Other, ReprClass::Scalar(ScalarKind::Int(to)))
            if matches!(to.bits, 16 | 32 | 64 | 128)
                && byte_array_len(tcx, inner_from) == Some(u64::from(to.bits / 8)) =>
        {
            bytes_to_int(fx, to, value)
        }
        (ReprClass::Scalar(ScalarKind::Int(from)), ReprClass::Other)
            if matches!(from.bits, 16 | 32 | 64 | 128)
                && byte_array_len(tcx, inner_to) == Some(u64::from(from.bits / 8)) =>
        {
            int_to_bytes(fx, from, value)
        }
        // `[u8; 4]` <-> `f32` and `[u8; 8]` <-> `f64`, little endian (`f32::from_le_bytes`,
        // `f32::to_le_bytes`, etc.).
        (ReprClass::Other, ReprClass::Scalar(ScalarKind::Float { bits }))
            if matches!(bits, 32 | 64)
                && byte_array_len(tcx, inner_from) == Some(u64::from(bits / 8)) =>
        {
            let bytes = bytes_to_int(fx, Int { bits, signed: false }, value);
            jsast::rt_call(format!("u{bits}_f{bits}"), vec![bytes])
        }
        (ReprClass::Scalar(ScalarKind::Float { bits }), ReprClass::Other)
            if matches!(bits, 32 | 64)
                && byte_array_len(tcx, inner_to) == Some(u64::from(bits / 8)) =>
        {
            let pattern = jsast::rt_call(format!("f{bits}_u{bits}"), vec![value]);
            int_to_bytes(fx, Int { bits, signed: false }, pattern)
        }
        // `core::any::TypeId` <-> `u128`/`i128`: `TypeId` wraps `data: [*const (); 4]` (four
        // little-endian `u32` words on `wasm32`), which `unwrap_wrappers` / `target_wrappers`
        // peel and rebuild around the 4-word array.
        (ReprClass::Other, ReprClass::Scalar(ScalarKind::Int(to)))
            if to.bits == 128 && is_type_id(tcx, value::peel_transparent(tcx, from_ty)) =>
        {
            type_id_words_to_u128(fx, to, value)
        }
        (ReprClass::Scalar(ScalarKind::Int(from)), ReprClass::Other)
            if from.bits == 128 && is_type_id(tcx, value::peel_transparent(tcx, to_ty)) =>
        {
            u128_to_type_id_words(fx, value)
        }
        // A **fieldless enum with an integer `repr`** and the integer of its own width.
        (ReprClass::Other, ReprClass::Scalar(ScalarKind::Int(to)))
            if value::direct_tag(tcx, inner_from) == Some((u64::from(to.bits), to.signed)) =>
        {
            value
        }
        (ReprClass::Scalar(ScalarKind::Int(from)), ReprClass::Other)
            if value::direct_tag(tcx, inner_to) == Some((u64::from(from.bits), from.signed)) =>
        {
            value
        }
        // The same value seen as a *pointer* rather than as an integer (`NonNull::dangling()`).
        (ReprClass::Other, ReprClass::Pointer(true))
            if value::direct_tag(tcx, inner_from)
                == Some((u64::from(pointer_bits(tcx)), false)) =>
        {
            value
        }
        // Two-word integer pair `(usize, usize)` / `[usize; 2]` / 2-word struct <-> fat `&dyn` /
        // `Box<dyn>` pointer (`wasm_bindgen::convert::closures::_::invoke` and `IntoWasmAbi`).
        (ReprClass::Other, ReprClass::Pointer(false)) if fat::is_dyn_fat_ptr(inner_to) => {
            fat::transmute_pair_to_dyn(tcx, inner_from, value)
                .unwrap_or_else(|| record_unsupported_transmute(fx, from_ty, to_ty))
        }
        (ReprClass::Pointer(false), ReprClass::Other) if fat::is_dyn_fat_ptr(inner_from) => {
            fat::transmute_dyn_to_pair(tcx, inner_to, value)
                .unwrap_or_else(|| record_unsupported_transmute(fx, from_ty, to_ty))
        }
        _ => match niche_from_scalar(fx, inner_from, inner_to, value.clone())
            .or_else(|| pun(fx, inner_from, inner_to, value))
        {
            Some(decoded) => decoded,
            None => record_unsupported_transmute(fx, from_ty, to_ty),
        },
    }
}

/// Whether a `ty` is a pointer to a function, which is that function.
fn is_function<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    value::scalar_kind(tcx, value::peel_pattern(ty)) == Some(ScalarKind::FnPtr)
}

/// A pointer as one of another type, either of which may be a reference or a function.
///
/// A reference to an aggregate is that object, and what `ptr::cast_pointer` casts is a place, so it goes
/// there and back. An erased pointer (`*const ()`) is a reference already.
fn transmute_pointer<'tcx>(fx: &FnCx<'_, 'tcx>, from: Ty<'tcx>, to: Ty<'tcx>, value: Expr) -> Expr {
    let tcx = fx.tcx;
    let (from, to) = (value::peel_pattern(from), value::peel_pattern(to));
    let (Some(from_pointee), Some(to_pointee)) = (from.builtin_deref(true), to.builtin_deref(true)) else {
        // A function is a function whatever its type says, but its address may be a number by now.
        let is_address = is_function(tcx, to) && !is_function(tcx, from);
        return if is_address { jsast::rt_call("from_handle", vec![value]) } else { value };
    };
    if is_zst(tcx, from_pointee) || is_zst(tcx, to_pointee) {
        return crate::ptr::cast_pointer(fx, from_pointee, to_pointee, value);
    }
    let raw = match from.is_ref() {
        true => crate::ptr::ref_to_raw(fx, from_pointee, value.clone()),
        false => value.clone(),
    };
    let cast = crate::ptr::cast_pointer(fx, from_pointee, to_pointee, raw.clone());
    if !to.is_ref() {
        cast
    } else if from.is_ref() && cast == raw {
        value
    } else {
        crate::ptr::raw_to_ref(fx, to_pointee, cast)
    }
}

/// A transmute between numbers, or arrays of them however deep: `[u32; 2]` to `u64`, which is what
/// the optimizer makes of `==` on such arrays, or `[f32; 4]` to `[u8; 16]`. Their bytes follow from
/// their values, so neither type has to live in linear memory for it.
fn pun<'tcx>(fx: &FnCx<'_, 'tcx>, from: Ty<'tcx>, to: Ty<'tcx>, value: Expr) -> Option<Expr> {
    let ((from_elem, _), (to_elem, dims)) = (numbers(fx.tcx, from)?, numbers(fx.tcx, to)?);
    if crate::ptr::size_of(fx.tcx, from)? != crate::ptr::size_of(fx.tcx, to)? {
        return None;
    }
    let mut args = vec![value, fx.cgu.elem_kind(from_elem)?, fx.cgu.elem_kind(to_elem)?];
    if !dims.is_empty() {
        args.push(jsast::array(dims.into_iter().map(|len| jsast::num(len as f64)).collect()));
    }
    Some(jsast::rt_call("pun", args))
}

/// The number type that `ty` is made of, and the lengths of the arrays around it.
fn numbers<'tcx>(tcx: TyCtxt<'tcx>, mut ty: Ty<'tcx>) -> Option<(Ty<'tcx>, Vec<u64>)> {
    let mut dims = Vec::new();
    loop {
        ty = value::peel_pattern(value::peel_transparent(tcx, ty));
        match (ty.kind(), ReprClass::of(tcx, ty)) {
            (ty::Array(elem, len), _) => {
                dims.push(len.try_to_target_usize(tcx)?);
                ty = elem;
            }
            (_, ReprClass::Scalar(_)) => return Some((ty, dims)),
            _ => return None,
        }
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
    crate::ptr::record_pointees(fx, from_ty, to_ty);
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

/// Binds `value` once using `fx`'s temporary allocator.
pub(super) fn bind_once<'tcx>(
    fx: &FnCx<'_, 'tcx>,
    value: Expr,
    build: impl FnOnce(Expr) -> Expr,
) -> Expr {
    jsast::bind_once(value, || fx.temp_name(), build)
}

/// The parameter name used by `transmute::fat` helpers.
pub(super) const BYTES_PARAM: &str = "$b";

/// How a value is represented, at the granularity a transmute cares about.
#[derive(Clone, Copy)]
pub(super) enum ReprClass {
    /// Anything but a function pointer.
    Scalar(ScalarKind),
    /// A pointer, with whether it is thin.
    Pointer(bool),
    Other,
}

/// The target's pointer width in bits, which `wasm32-unknown-unknown` makes 32.
pub(super) fn pointer_bits(tcx: TyCtxt<'_>) -> u16 {
    tcx.data_layout.pointer_size().bits() as u16
}

impl ReprClass {
    pub(super) fn of<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> ReprClass {
        // A pattern type is represented exactly like its base: `NonNull<T>` wraps
        // `pattern_type!(*const T is !null)`, and that is a pointer.
        let ty = value::peel_pattern(ty);
        match (value::scalar_kind(tcx, ty), ty.builtin_deref(true)) {
            (Some(ScalarKind::FnPtr), _) => ReprClass::Pointer(true),
            (Some(scalar), _) => ReprClass::Scalar(scalar),
            (None, Some(pointee)) if ty.is_ref() || ty.is_raw_ptr() => {
                ReprClass::Pointer(pointee.is_sized(tcx, typing_env()))
            }
            _ => ReprClass::Other,
        }
    }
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
