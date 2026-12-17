//! Fields: the key a struct, tuple, variant or coroutine field is stored under.

use super::*;

/// How a field of an aggregate is reached in JavaScript.
#[derive(Clone, Debug)]
pub(crate) enum FieldKey {
    /// An object property, `base.name`.
    Name(String),
    /// An array element, `base[i]`.
    Index(usize),
    /// The field *is* the aggregate: the one field of a [transparent
    /// wrapper](transparent_field_indexed), reached by doing nothing at all. Reading `mu.value` is
    /// reading `mu`, and writing it is writing `mu` — including a union's zero sized arm, whose
    /// value is `undefined`, which is exactly what `MaybeUninit::uninit()` owes.
    Transparent,
}

/// The variant a field projection reads from: the downcast one for an enum, the only one
/// otherwise.
pub(crate) fn variant_def<'tcx>(
    def: ty::AdtDef<'tcx>,
    variant: Option<VariantIdx>,
) -> &'tcx ty::VariantDef {
    if def.is_enum() { def.variant(variant.unwrap_or(FIRST_VARIANT)) } else { def.non_enum_variant() }
}

/// Where to find field `field` of a place of type `base_ty` (already downcast to `variant`).
pub(crate) fn field_key<'tcx>(
    tcx: TyCtxt<'tcx>,
    base_ty: Ty<'tcx>,
    variant: Option<VariantIdx>,
    field: FieldIdx,
) -> Option<FieldKey> {
    // A transparent wrapper is its field, whichever field is named: a union's payload arm is the
    // value itself, and its zero sized arm is the `undefined` an uninitialized value is. A
    // `repr(transparent)` struct has one field that is not a 1-ZST, and reading a 1-ZST field
    // gives `undefined` either way.
    if transparent_field(tcx, base_ty).is_some() {
        return Some(FieldKey::Transparent);
    }
    match base_ty.kind() {
        ty::Adt(def, _) => Some(FieldKey::Name(Namer::field_name(variant_def(def, variant), field))),
        ty::Tuple(_) | ty::Closure(..) => Some(FieldKey::Index(field.as_usize())),
        ty::Coroutine(def_id, args) => coroutine_field_key(tcx, def_id, args, variant, field),
        _ => None,
    }
}

/// Where a coroutine keeps field `field` of state `variant`.
///
/// A coroutine's one JavaScript object holds TWO field spaces, and they must not collide:
///
/// * with no state downcast, the field is an **upvar** -- the layout's prefix, exactly a closure's
///   captures, so an index is right and matches what [`ty::Closure`] gets;
/// * inside a state, the field is a **saved local**, and its storage is SHARED between every state
///   that holds it across a suspension. Its identity is therefore the `CoroutineSavedLocal` the
///   layout names it by, NOT the per-state field index: two states that both hold one local can
///   list it at different indices, and naming it by the index would make one local read as another
///   after a resume. That is a silent wrong answer rather than a rejection, which is why the saved
///   locals get a key space of their own.
pub(super) fn coroutine_field_key<'tcx>(
    tcx: TyCtxt<'tcx>,
    def_id: rustc_hir::def_id::DefId,
    args: ty::GenericArgs<'tcx>,
    variant: Option<VariantIdx>,
    field: FieldIdx,
) -> Option<FieldKey> {
    let Some(variant) = variant else {
        return Some(FieldKey::Index(field.as_usize()));
    };
    let layout = tcx.coroutine_layout(def_id, args).ok()?;
    let saved = layout.variant_fields.get(variant)?.get(field)?;
    Some(FieldKey::Name(format!("$s{}", saved.as_usize())))
}

/// `base.name`, `base[i]`, or `base` itself for the field of a transparent union.
pub(crate) fn field_expr(base: Expr, key: FieldKey) -> Expr {
    match key {
        FieldKey::Name(name) => jsast::member(base, name),
        FieldKey::Index(i) => jsast::index(base, jsast::num(i as f64)),
        FieldKey::Transparent => base,
    }
}
