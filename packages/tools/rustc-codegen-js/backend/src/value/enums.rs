//! Enums: the representations a Rust enum takes, its tag and its discriminant.

use super::*;

/// The key an enum object carries its variant tag under in readable builds.
///
/// Out of reach of a Rust field of the same name: [`Namer::field_name`] escapes a field literally
/// called `TAG`, so a struct variant can never collide with it.
pub(crate) const TAG: &str = "TAG";

/// The key an enum object carries its variant tag under in the active build mode: `"$"` under
/// `js-minify=on` (never a valid Rust field name, saving 2 bytes per read/literal) or `"TAG"` in
/// readable builds.
pub(crate) fn tag_key() -> &'static str {
    if crate::opts::get().minify { "$" } else { TAG }
}

/// Whether tagged enums encode variants as small integer indices (`0, 1, 2, ...`) instead of variant
/// name strings (`"None"`, `"Some"`). Enabled under `js-minify=on`.
pub(crate) fn use_int_tags() -> bool {
    crate::opts::get().minify
}

/// How the variants of an enum are told apart in JavaScript.
///
/// The shape follows from the enum's own declaration, never from how a value of it is used, so
/// every part of the backend can ask this question of a type and get the same answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EnumRepr {
    /// **The discriminant, as a plain JavaScript number.** A fieldless enum with an integer `repr`
    /// is nothing but its discriminant, and the `repr` is the promise that the number is the
    /// discriminant itself rather than a spelling the backend chose. That is what makes a
    /// `transmute` between such an enum and that integer a move with no shape change at all, and
    /// what lets a buffer of one-byte ones be read as text. `Ordering`, `AsciiChar` and the enum
    /// inside `mem::Alignment` are all this shape.
    Number,
    /// **The variant's name, as a JavaScript string.** `fieldless` says where that string sits: a
    /// value of an enum whose every variant carries nothing *is* the string, and a value of one
    /// with a payload-carrying variant is an object holding it under [`TAG`], beside the fields of
    /// the active variant.
    ///
    /// A mixed enum keeps the object form for its *fieldless* variants too, and deliberately:
    /// `Option<T>` is `{ TAG: "None" }` rather than `"None"`. An enum with a payload is
    /// [indirect](is_indirect), so a reference to one is the object itself and `*p = v` overwrites
    /// that object in place; a bare string has no identity to overwrite, and `Option::take` --
    /// every `&mut Option<T>` in `core` -- writes exactly that value through exactly such a
    /// reference. The encoding stays **total** either way: the empty variant is a value, never an
    /// absent one.
    Tag {
        /// Whether every variant of the enum carries no fields.
        fieldless: bool,
    },
    /// **The state's index, as a plain JavaScript number under [`TAG`].** A coroutine after
    /// `StateTransform` is an enum in everything but [`ty::TyKind`]: its layout is
    /// [`Variants::Multiple`], its states are variants and its saved locals are per-variant fields.
    /// What it does not have is variant *names*, so its tag is the state's index.
    ///
    /// Always an object, never the bare number: a coroutine holds its upvars beside the tag from
    /// the moment it is built, and it is only ever reached through a `&mut` (`Future::poll` takes
    /// `Pin<&mut Self>`), so a value with no identity to write through would be wrong.
    State,
}

/// The width in bits and the signedness of an [`EnumRepr::Number`] enum's discriminant.
///
/// `None` unless `ty` is a fieldless enum with an integer `repr` whose layout stores the
/// discriminant as itself.
///
/// A **niche** encoding is excluded on purpose. It spells a variant as a spare bit pattern of some
/// other type, and the number that stands for a variant is then not the variant's discriminant;
/// nothing here may guess which.
///
/// The type is asked in the shape its JavaScript value has, so a transparent wrapper around such an
/// enum answers the way the enum does. `core::mem::Alignment` is exactly that wrapper.
pub(crate) fn direct_tag<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<(u64, bool)> {
    let ty = peel_pattern(peel_transparent(tcx, ty));
    let ty::Adt(def, _) = ty.kind() else { return None };
    if !def.is_enum() || def.variants().iter().any(|variant| !variant.fields.is_empty()) {
        return None;
    }
    // Without an integer `repr` the discriminants are the compiler's own numbering, and a variant
    // is spelled by name instead.
    def.repr().int?;
    let layout = tcx.layout_of(typing_env().as_query_input(ty)).ok()?;
    match layout.variants {
        Variants::Multiple { tag, tag_encoding: TagEncoding::Direct, .. } => {
            let rustc_abi::Primitive::Int(integer, signed) = tag.primitive() else { return None };
            Some((integer.size().bits(), signed.is_signed()))
        }
        _ => None,
    }
}

/// How `ty`'s variants are told apart, or `None` when `ty` is not an enum.
///
/// The type is asked in the shape its JavaScript value has, so a transparent wrapper around an enum
/// answers the way the enum does.
pub(crate) fn enum_repr<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<EnumRepr> {
    let peeled = peel_pattern(peel_transparent(tcx, ty));
    // A coroutine is an enum over its states; see [`EnumRepr::State`].
    if let ty::Coroutine(..) = peeled.kind() {
        return Some(EnumRepr::State);
    }
    let ty::Adt(def, _) = peeled.kind() else { return None };
    if !def.is_enum() {
        return None;
    }
    if direct_tag(tcx, peeled).is_some() {
        return Some(EnumRepr::Number);
    }
    let fieldless = def.variants().iter().all(|variant| variant.fields.is_empty());
    Some(EnumRepr::Tag { fieldless })
}

/// Whether values of `ty` are an enum whose JavaScript value is a **primitive**: a number or a
/// string, with no object and so no identity.
///
/// Zero sized enums are excluded: their value is `undefined`, which every part of this model
/// already treats as an aggregate with nothing in it.
pub(crate) fn is_primitive_enum<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    matches!(enum_repr(tcx, ty), Some(EnumRepr::Number | EnumRepr::Tag { fieldless: true }))
        && !is_zst(tcx, ty)
}

/// The JavaScript literal standing for one variant of a [tagged](EnumRepr::Tag) enum:
/// a small integer index (`0, 1, 2, ...`) under `js-minify=on`, or the variant's name string.
pub(crate) fn tag_literal(variant: &ty::VariantDef, index: VariantIdx) -> Expr {
    if use_int_tags() {
        jsast::num(index.as_u32() as f64)
    } else {
        jsast::string(variant.name.as_str())
    }
}

/// The discriminant of one variant, as the literal the value model spells it with.
///
/// Re-signed through [`int_literal`], so a `repr(i8)` enum's first variant is `-1` rather than
/// `255`: the same spelling `SwitchInt`'s case values get, which is what lets the two be compared.
pub(crate) fn discriminant_literal<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    index: VariantIdx,
) -> Expr {
    match ty.discriminant_for_variant(tcx, index) {
        Some(discr) => int_literal(tcx, discr.ty, discr.val)
            .unwrap_or_else(|| jsast::num(discr.val as f64)),
        None => jsast::num(0),
    }
}

/// The JavaScript value of one variant of an enum, built out of that variant's already lowered
/// fields.
///
/// The one place that knows what an enum value looks like. `None` when `ty` is not an enum.
pub(crate) fn enum_value<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    index: VariantIdx,
    fields: Vec<(String, Expr)>,
) -> Option<Expr> {
    let peeled = peel_pattern(peel_transparent(tcx, ty));
    Some(match enum_repr(tcx, peeled)? {
        // The value IS the tag, so the fields (there are none) have nowhere to go.
        EnumRepr::Number | EnumRepr::Tag { fieldless: true } => variant_tag(tcx, peeled, index)?,
        EnumRepr::Tag { fieldless: false } | EnumRepr::State => {
            let mut entries = Vec::with_capacity(fields.len() + 1);
            entries.push((tag_key().to_string(), variant_tag(tcx, peeled, index)?));
            entries.extend(fields);
            jsast::object(entries)
        }
    })
}

/// The tag of one variant: the JavaScript value that distinguishes it from the enum's others.
///
/// A name for a [tagged](EnumRepr::Tag) enum and the discriminant number for a
/// [numeric](EnumRepr::Number) one. This is what [`tag_expr`] reads back, so a `SwitchInt` case and
/// a `SetDiscriminant` both spell a variant with it. `None` when `ty` is not an enum.
pub(crate) fn variant_tag<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, index: VariantIdx) -> Option<Expr> {
    let peeled = peel_pattern(peel_transparent(tcx, ty));
    // A coroutine's states have no names, so the index is the tag. It is also the discriminant
    // `SwitchInt` compares against, which is what makes the numeric decision tree work unchanged.
    if let ty::Coroutine(..) = peeled.kind() {
        return Some(jsast::num(index.as_u32() as f64));
    }
    let ty::Adt(def, _) = peeled.kind() else { return None };
    Some(match enum_repr(tcx, peeled)? {
        EnumRepr::Number => discriminant_literal(tcx, peeled, index),
        EnumRepr::Tag { .. } | EnumRepr::State => tag_literal(def.variant(index), index),
    })
}

/// How an enum value's tag is reached: the value itself where it *is* the tag, its [`TAG`]
/// otherwise.
pub(crate) fn tag_expr(repr: EnumRepr, value: Expr) -> Expr {
    match repr {
        EnumRepr::Number | EnumRepr::Tag { fieldless: true } => value,
        EnumRepr::Tag { fieldless: false } | EnumRepr::State => jsast::member(value, tag_key()),
    }
}

/// The **number** an enum value's discriminant is, whatever shape the value has.
///
/// A [number](EnumRepr::Number) enum is already that number. A tagged one carries a name instead,
/// so the number is recovered by a chain over the variants: `t === "A" ? 0 : t === "B" ? 1 : 2`,
/// with the last variant as the fallback that needs no test. `tag` is read once per variant, so the
/// caller passes an expression that costs nothing to repeat.
///
/// This is what a discriminant that is *not* immediately matched on comes out as: `E::A as i32`,
/// `mem::discriminant`, anything that asked for the integer. `None` when `ty` is not an enum.
pub(crate) fn discriminant_number<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    value: Expr,
) -> Option<Expr> {
    let peeled = peel_pattern(peel_transparent(tcx, ty));
    let repr = enum_repr(tcx, peeled)?;
    if repr == EnumRepr::Number {
        return Some(value);
    }
    // A coroutine's tag is already the number: its states have no names to compare against, and
    // the index under `TAG` is the discriminant the resume switches on.
    if repr == EnumRepr::State {
        return Some(tag_expr(repr, value));
    }
    let ty::Adt(def, _) = peeled.kind() else { return None };
    let tag = tag_expr(repr, value);
    // Under integer tags, when every variant's discriminant equals its variant index as a JS
    // number (the common case for Rust enums without custom discriminants or 64-bit reprs),
    // the tag already IS the discriminant number.
    if use_int_tags()
        && def.variants().indices().all(|idx| {
            discriminant_literal(tcx, peeled, idx) == jsast::num(idx.as_u32() as f64)
        })
    {
        return Some(tag);
    }
    let mut indices = def.variants().indices();
    let last = indices.next_back()?;
    let mut number = discriminant_literal(tcx, peeled, last);
    for index in indices.rev() {
        number = jsast::cond(
            jsast::binary(
                jsast::BinOp::StrictEq,
                tag.clone(),
                tag_literal(def.variant(index), index),
            ),
            discriminant_literal(tcx, peeled, index),
            number,
        );
    }
    Some(number)
}

/// The variant of `ty` whose discriminant is `discriminant`, if it has one.
///
/// A `SwitchInt` over a discriminant carries the discriminant *values*, and a tagged enum switches
/// over variant tags, so every case value has to be looked back up here.
pub(crate) fn variant_with_discriminant<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    discriminant: u128,
) -> Option<(VariantIdx, &'tcx ty::VariantDef)> {
    let peeled = peel_pattern(peel_transparent(tcx, ty));
    let ty::Adt(def, _) = peeled.kind() else { return None };
    def.variants()
        .iter_enumerated()
        .find(|(index, _)| {
            peeled
                .discriminant_for_variant(tcx, *index)
                .is_some_and(|discr| discr.val == discriminant)
        })
}
