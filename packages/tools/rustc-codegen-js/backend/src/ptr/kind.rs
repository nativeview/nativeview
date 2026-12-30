//! Element kinds: how one value of a type is encoded when it lives in linear memory.
//!
//! A pointer or a slice into linear memory reads as `p.buf[p.off]` like any other, which works
//! because its `buf` is a view whose elements are the Rust values. The kind is what the backend
//! tells the runtime about those elements; `runtime/linear_views.js` documents the grammar and
//! turns a kind into the view. Both lowerers ask here, so that a pointer made by one is
//! dereferenceable in code emitted by the other.
//!
//! Only the types that never enter the [`ByteSet`] have a kind: scalars, pointers and scalar-like
//! enums. Everything else in linear memory is an aggregate, which is named by its address.

use crate::classify::{
    ByteSet, ScalarNicheEnum, ScalarNichePayload, is_scalar_tag_enum, peel_transparent_id,
    scalar_niche_enum,
};
use crate::ir::types::{EnumByteLayout, EnumJsRepr, Int, ScalarKind, VariantLayout};
use crate::ir::{TypeId, TypeInfo, TypeKind, TypeTable};
use crate::jsast::{self, Expr};

/// Shares a constant under a name derived from the given stem, or hands it back inline.
pub(crate) type Hoist<'a> = dyn FnMut(&str, Expr) -> Expr + 'a;

/// The kind of `ty`, or `None` for an aggregate, a zero sized type and an unsized one.
///
/// `byte_set` is absent while a crate is being compiled, when nobody knows yet which types will
/// need linear memory. A pointer to one of them is a number in either model, so what it is called
/// makes no difference; it is only cheaper to view as the `u32` it is.
pub(crate) fn elem_kind(
    types: &TypeTable,
    byte_set: Option<&ByteSet>,
    ty: TypeId,
    hoist: &mut Hoist<'_>,
) -> Option<Expr> {
    match kind_of(types, byte_set, ty, &mut Vec::new(), hoist)? {
        kind @ Expr::Array(_) => Some(hoist("elem_kind", kind)),
        kind => Some(kind),
    }
}

/// What a run operation (`__rt.copy`, `__rt.write_bytes`) is told about its elements: their kind,
/// or their size when they are aggregates. `None` for a `u8`, whose value is its byte.
pub(crate) fn elem_spec(kind: Option<Expr>, size: u64) -> Option<Expr> {
    match kind {
        Some(Expr::Str(name)) if name == "u8" => None,
        Some(kind) => Some(kind),
        None => Some(jsast::num(size as f64)),
    }
}

/// Whether the values of a kind are pointers.
pub(super) fn is_pointer_kind(kind: &Expr) -> bool {
    let head = match kind {
        Expr::Str(head) => head,
        Expr::Array(items) => match items.first() {
            Some(Expr::Str(head)) => head,
            _ => return false,
        },
        _ => return false,
    };
    matches!(head.as_str(), "ptr" | "str" | "dyn") || head.starts_with(['*', '&', '['])
}

/// `value`, a pointer to values of the kind and size `from`, as a pointer to values of the kind and
/// size `to`. Slices keep their length.
///
/// The elements stay what they are, so in the object model the new pointer reads them through a view
/// that converts (`runtime/casts.js`). Between two kinds of pointers there is nothing to convert.
///
/// `zero` makes a zero `to`, for the bytes of a heap block that turn out to be elements.
pub(crate) fn recast(
    value: Expr,
    (from, from_size): (Expr, u64),
    (to, to_size): (Expr, u64),
    zero: impl FnOnce() -> Expr,
) -> Expr {
    let is_byte = |kind: &Expr| *kind == jsast::string("u8");
    if from == to {
        value
    } else if is_pointer_kind(&from) && is_pointer_kind(&to) {
        jsast::rt_call("lin_slot", vec![value, to])
    } else if from_size == 1 && to_size > 1 {
        jsast::rt_call("unscale", vec![value, jsast::num(to_size as f64), zero(), to])
    } else if to_size == 1 && from_size > 1 {
        let mut args = vec![value, jsast::num(from_size as f64), from];
        args.extend((!is_byte(&to)).then_some(to));
        jsast::rt_call("scale", args)
    } else {
        let mut args = vec![value, from, to];
        args.extend((from_size == 1).then(zero));
        jsast::rt_call("recast", args)
    }
}

/// `outer` holds the pointers already descended through, innermost last: a transparent type may
/// contain a pointer to itself, and its kind then refers back to that pointer.
fn kind_of(
    types: &TypeTable,
    byte_set: Option<&ByteSet>,
    ty: TypeId,
    outer: &mut Vec<TypeId>,
    hoist: &mut Hoist<'_>,
) -> Option<Expr> {
    let ty = peel_transparent_id(types, ty);
    let info = types.get(ty)?;
    if info.is_zst || !info.is_sized {
        return None;
    }
    if let Some(at) = outer.iter().position(|seen| *seen == ty) {
        return Some(jsast::string(format!("^{}", outer.len() - at)));
    }
    let TypeKind::Ptr { pointee, is_raw, .. } = &info.kind else {
        return match &info.kind {
            TypeKind::Scalar(scalar) => scalar_kind(*scalar).map(jsast::string),
            TypeKind::Enum { js_repr: EnumJsRepr::Number, discr, .. } => {
                scalar_kind((*discr).into()).map(jsast::string)
            }
            TypeKind::Enum { .. } if is_scalar_tag_enum(types, ty) => {
                enum_kind(types, ty, info, hoist)
            }
            _ => None,
        };
    };
    let target = peel_transparent_id(types, *pointee);
    let target_info = types.get(target);
    let mut nested = |inner: TypeId| {
        outer.push(ty);
        let kind = kind_of(types, byte_set, inner, outer, hoist);
        outer.pop();
        kind
    };
    if info.size == 8 {
        return Some(match target_info.map(|i| &i.kind) {
            Some(TypeKind::Str) if !*is_raw => jsast::string("str"),
            // Aggregates in linear memory are indexed by address, which is a view of bytes.
            Some(TypeKind::Slice(elem)) => {
                prefixed('[', nested(*elem).unwrap_or_else(|| jsast::string("u8")))
            }
            Some(TypeKind::Str) => jsast::string("[u8"),
            _ => jsast::string("dyn"),
        });
    }
    if byte_set.is_some_and(|set| set.contains(target)) {
        return Some(jsast::string("u32"));
    }
    Some(match nested(target) {
        Some(kind) if !*is_raw && target_info.is_some_and(|i| i.is_indirect_js) => {
            prefixed('&', kind)
        }
        Some(kind) => prefixed('*', kind),
        None => jsast::string("ptr"),
    })
}

/// `kind` behind one more pointer. An enum's kind carries its prefix on the head string.
fn prefixed(prefix: char, kind: Expr) -> Expr {
    match kind {
        Expr::Str(name) => jsast::string(format!("{prefix}{name}")),
        Expr::Array(mut parts) => {
            let head = std::mem::replace(&mut parts[0], Expr::Undefined);
            parts[0] = prefixed(prefix, head);
            Expr::Array(parts)
        }
        other => other,
    }
}

fn scalar_kind(scalar: ScalarKind) -> Option<&'static str> {
    Some(match scalar {
        ScalarKind::Bool => "bool",
        ScalarKind::Char => "u32",
        ScalarKind::FnPtr => "ptr",
        ScalarKind::Float { bits: 32 } => "f32",
        ScalarKind::Float { bits: 64 } => "f64",
        ScalarKind::Int(Int { bits: 8, signed: false }) => "u8",
        ScalarKind::Int(Int { bits: 8, signed: true }) => "i8",
        ScalarKind::Int(Int { bits: 16, signed: false }) => "u16",
        ScalarKind::Int(Int { bits: 16, signed: true }) => "i16",
        ScalarKind::Int(Int { bits: 32, signed: false }) => "u32",
        ScalarKind::Int(Int { bits: 32, signed: true }) => "i32",
        ScalarKind::Int(Int { bits: 64, signed: false }) => "u64",
        ScalarKind::Int(Int { bits: 64, signed: true }) => "i64",
        ScalarKind::Int(Int { bits: 128, signed: false }) => "u128",
        ScalarKind::Int(Int { bits: 128, signed: true }) => "i128",
        _ => return None,
    })
}

/// `["#v" | "#o", size, names, tagOff, tagKind, discrs]` or `["#n", size, ...niche]`.
fn enum_kind(
    types: &TypeTable,
    ty: TypeId,
    info: &TypeInfo,
    hoist: &mut Hoist<'_>,
) -> Option<Expr> {
    let size = jsast::num(f64::from(info.size));
    if let Some(niche) = scalar_niche_enum(types, ty) {
        let mut kind = vec![jsast::string("#n"), size];
        kind.extend(scalar_niche_meta(types, &niche, hoist)?);
        return Some(jsast::array(kind));
    }
    let TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless }, byte_layout, variants, .. } =
        &info.kind
    else {
        return None;
    };
    let mut kind = vec![jsast::string(if *fieldless { "#v" } else { "#o" }), size];
    match byte_layout {
        EnumByteLayout::Single { variant } => kind.push(if crate::value::use_int_tags() {
            jsast::array(vec![jsast::num(f64::from(*variant))])
        } else {
            variant_names(variants.get(*variant as usize), hoist)
        }),
        EnumByteLayout::Direct { tag_offset, tag_size, tag_signed } => {
            kind.push(variant_names(variants, hoist));
            let int = Int { bits: u16::from(*tag_size) * 8, signed: *tag_signed };
            let tag = scalar_kind(int.into())?;
            // A tag wider than a number is a BigInt, which is never its own index.
            let is_index = !int.is_wide() && is_indexed(variants);
            if *tag_offset != 0 || tag != "u8" || !is_index {
                kind.push(jsast::num(f64::from(*tag_offset)));
                kind.push(jsast::string(tag));
            }
            if !is_index {
                kind.push(jsast::array(variants.iter().map(|v| int.literal(v.discr)).collect()));
            }
        }
        _ => return None,
    }
    Some(jsast::array(kind))
}

/// Whether every variant has its index for a discriminant.
pub(crate) fn is_indexed(variants: &[VariantLayout]) -> bool {
    variants.iter().zip(0..).all(|(variant, index)| variant.discr == index)
}

/// The table that names an enum's variants, or `null` when their tags are their indices.
pub(crate) fn variant_names<'v>(
    variants: impl IntoIterator<Item = &'v VariantLayout>,
    hoist: &mut Hoist<'_>,
) -> Expr {
    if crate::value::use_int_tags() {
        return jsast::null();
    }
    let names = variants.into_iter().map(|v| jsast::string(v.name.clone())).collect();
    hoist("tag_names", jsast::array(names))
}

/// The description of a one-byte niche enum that follows the address in `__rt.lin_load_niche` and
/// the size in its kind.
pub(crate) fn scalar_niche_meta(
    types: &TypeTable,
    niche: &ScalarNicheEnum<'_>,
    hoist: &mut Hoist<'_>,
) -> Option<Vec<Expr>> {
    let (start, end, value) = match niche.niche {
        Some((start, end, value)) => (f64::from(start), f64::from(end), f64::from(value as u32)),
        None => (-1.0, -1.0, 0.0),
    };
    let mut meta = vec![
        variant_names(niche.variants, hoist),
        jsast::num(f64::from(niche.untagged_variant)),
        jsast::num(start),
        jsast::num(end),
        jsast::num(value),
        jsast::string(niche.field_name),
    ];
    match niche.payload {
        ScalarNichePayload::Bool => meta.push(jsast::string("bool")),
        ScalarNichePayload::Int8 { signed } => {
            meta.push(jsast::string(if signed { "i8" } else { "u8" }));
        }
        ScalarNichePayload::FieldlessTag(payload) => {
            meta.push(jsast::string("tag"));
            let TypeKind::Enum { variants, byte_layout, .. } = &types.get(payload)?.kind else {
                return None;
            };
            meta.push(variant_names(variants, hoist));
            if matches!(byte_layout, EnumByteLayout::Direct { .. }) && !is_indexed(variants) {
                let bytes = variants.iter().map(|variant| jsast::num(variant.discr as u8));
                meta.push(jsast::array(bytes.collect()));
            }
        }
    }
    Some(meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::ByteSeed;
    use crate::ir::testing::Types;

    impl Types {
        fn kind_with(&self, set: Option<&ByteSet>, ty: TypeId) -> Option<String> {
            let kind = elem_kind(&self.table, set, ty, &mut |_, value| value)?;
            Some(jsast::expr_to_string(&kind).replace([' ', '\n'], "").replace(",]", "]"))
        }
        fn kind(&self, ty: TypeId) -> Option<String> {
            self.kind_with(None, ty)
        }
    }

    fn some(kind: &str) -> Option<String> {
        Some(kind.to_owned())
    }

    #[test]
    fn scalars_are_named_after_their_view() {
        let mut t = Types::default();
        for bits in [8, 16, 32, 64, 128] {
            for (signed, letter) in [(false, 'u'), (true, 'i')] {
                let ty = t.int(bits, signed);
                assert_eq!(t.kind(ty), some(&format!("\"{letter}{bits}\"")));
            }
        }
        for (size, scalar, kind) in [
            (1, ScalarKind::Bool, "\"bool\""),
            (4, ScalarKind::Char, "\"u32\""),
            (4, ScalarKind::FnPtr, "\"ptr\""),
            (4, ScalarKind::Float { bits: 32 }, "\"f32\""),
            (8, ScalarKind::Float { bits: 64 }, "\"f64\""),
        ] {
            let ty = t.scalar(size, scalar);
            assert_eq!(t.kind(ty), some(kind));
        }
        let half = t.scalar(2, ScalarKind::Float { bits: 16 });
        assert_eq!(t.kind(half), None);
    }

    #[test]
    fn pointers_nest_and_references_to_strings_are_strings() {
        let mut t = Types::default();
        let u32_ty = t.int(32, false);
        let raw = t.ptr(u32_ty, true);
        let raw_raw = t.ptr(raw, false);
        assert_eq!(t.kind(raw), some("\"*u32\""));
        assert_eq!(t.kind(raw_raw), some("\"**u32\""));

        let text = t.add(0, true, TypeKind::Str);
        let (text_ref, text_raw) = (t.ptr(text, false), t.ptr(text, true));
        assert_eq!(t.kind(text_ref), some("\"str\""));
        assert_eq!(t.kind(text_raw), some("\"[u8\""));

        let texts = t.slice(text_ref);
        let texts_ref = t.ptr(texts, false);
        let table = t.slice(texts_ref);
        let table_ref = t.ptr(table, false);
        assert_eq!(t.kind(table_ref), some("\"[[str\""));

        let object = t.add(0, true, TypeKind::DynTrait);
        let object_ref = t.ptr(object, false);
        assert_eq!(t.kind(object_ref), some("\"dyn\""));
        assert_eq!(t.kind(text), None);
        assert_eq!(t.kind(texts), None);
    }

    #[test]
    fn a_pointer_to_an_aggregate_is_a_word_only_when_the_aggregate_is_bytes() {
        let mut t = Types::default();
        let u32_ty = t.int(32, false);
        let pair = t.record(8, &[("a", u32_ty, 0), ("b", u32_ty, 4)]);
        let unit = t.unit();
        let (pair_ref, unit_raw) = (t.ptr(pair, false), t.ptr(unit, true));
        let bytes = crate::classify::classify_program(&t.table, &[ByteSeed::ByteIntrinsic {
            ty: pair,
        }]);
        assert_eq!(t.kind(pair), None);
        assert_eq!(t.kind(pair_ref), some("\"ptr\""));
        assert_eq!(t.kind_with(Some(&bytes), pair_ref), some("\"u32\""));
        assert_eq!(t.kind_with(Some(&bytes), unit_raw), some("\"ptr\""));
        let pairs = t.slice(pair);
        let pairs_ref = t.ptr(pairs, false);
        assert_eq!(t.kind_with(Some(&bytes), pairs_ref), some("\"[u8\""));
    }

    #[test]
    fn a_transparent_pointer_to_itself_refers_back() {
        let mut t = Types::default();
        // struct Node(*const Node);
        let node = TypeId(100);
        let raw = t.add(4, false, TypeKind::Ptr { pointee: node, is_raw: true, is_mut: false });
        t.transparent(node, raw);
        assert_eq!(t.kind(node), some("\"*^1\""));
        let node_ref = t.ptr(node, false);
        assert_eq!(t.kind(node_ref), some("\"**^1\""));

        // struct Tree(*const [*const Tree]);
        let tree = TypeId(101);
        let child = t.add(4, false, TypeKind::Ptr { pointee: tree, is_raw: true, is_mut: false });
        let children = t.slice(child);
        let root = t.add(8, false, TypeKind::Ptr { pointee: children, is_raw: true, is_mut: false });
        t.transparent(tree, root);
        assert_eq!(t.kind(tree), some("\"[*^2\""));
    }

    #[test]
    fn enum_kinds_describe_their_tag_and_carry_pointer_prefixes() {
        let mut t = Types::default();
        let plain = t.direct(8, false, true, &[0, 1]);
        assert_eq!(t.kind(plain), some(r##"["#v",1,["V0","V1"]]"##));
        let signed = t.direct(16, true, true, &[-3, 7]);
        assert_eq!(t.kind(signed), some(r##"["#v",2,["V0","V1"],0,"i16",[-3,7]]"##));
        // Variant 1 of a 64-bit tag is `1n`, so the table is spelled out even when it counts up.
        let wide = t.direct(64, false, true, &[0, 1]);
        assert_eq!(t.kind(wide), some(r##"["#v",8,["V0","V1"],0,"u64",[0n,1n]]"##));
        let object = t.direct(8, false, false, &[0, 1]);
        let (by_ref, by_ptr) = (t.ptr(object, false), t.ptr(object, true));
        assert_eq!(t.kind(object), some(r##"["#o",1,["V0","V1"]]"##));
        assert_eq!(t.kind(by_ref), some(r##"["&#o",1,["V0","V1"]]"##));
        assert_eq!(t.kind(by_ptr), some(r##"["*#o",1,["V0","V1"]]"##));
        let plain_ref = t.ptr(plain, false);
        assert_eq!(t.kind(plain_ref), some(r##"["*#v",1,["V0","V1"]]"##));

        let flag = t.scalar(1, ScalarKind::Bool);
        let option = t.option(flag, 2);
        assert_eq!(t.kind(option), some(r##"["#n",1,["None","Some"],1,0,0,2,"_0","bool"]"##));
    }

    #[test]
    fn a_spec_is_absent_for_bytes_and_a_size_for_aggregates() {
        assert_eq!(elem_spec(Some(jsast::string("u8")), 1), None);
        assert_eq!(elem_spec(Some(jsast::string("i8")), 1), Some(jsast::string("i8")));
        assert_eq!(elem_spec(None, 1), Some(jsast::num(1)));
        assert_eq!(elem_spec(None, 24), Some(jsast::num(24)));
    }
}
