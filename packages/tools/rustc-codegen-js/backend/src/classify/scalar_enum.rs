//! Scalar-like tagged enum detection shared by [`super`] and link-time hybrid lowering.
//!
//! Recognizes fieldless tagged enums (`Direct` / `Single`), all-ZST-field tagged enums
//! (`Direct` / `Single`), and 1-byte `EnumByteLayout::Niche` enums whose untagged variant wraps a
//! single 1-byte fieldless-enum, `bool`, `u8`/`i8`, or 1-byte `EnumJsRepr::Number` payload (such
//! as `Result<(), ReactiveError>`, `Option<FieldlessEnum>`, and `Option<bool>`).

use crate::ir::types::{EnumByteLayout, EnumJsRepr, ScalarKind, VariantLayout};
use crate::ir::{TypeId, TypeKind, TypeTable};

use super::peel_transparent_id;

/// Payload shape of a 1-byte `EnumByteLayout::Niche` enum whose non-niche variant wraps a
/// single 1-byte scalar or fieldless-enum payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScalarNichePayload {
    /// 1-byte fieldless `EnumJsRepr::Tag { fieldless: true }` enum (`Direct` or `Single`).
    FieldlessTag(TypeId),
    /// `bool`.
    Bool,
    /// 1-byte `u8`/`i8` scalar or 1-byte `EnumJsRepr::Number` enum.
    Int8 { signed: bool },
}

/// Decoded layout of a 1-byte `EnumByteLayout::Niche` or `Single` scalar-like enum (such as
/// `Result<(), ReactiveError>`, `Result<Infallible, ReactiveError>`, `Option<FieldlessEnum>`,
/// `Option<bool>`, or `Option<NonZeroU8>`).
pub(crate) struct ScalarNicheEnum<'a> {
    pub(crate) variants: &'a [VariantLayout],
    pub(crate) untagged_variant: u32,
    /// `Some((niche_start, niche_end, niche_value_start))` for `Niche`, `None` for `Single`.
    pub(crate) niche: Option<(u32, u32, u128)>,
    pub(crate) field_name: &'a str,
    pub(crate) payload: ScalarNichePayload,
}

/// If `id` (after peeling transparent wrappers) is a 1-byte `EnumByteLayout::Niche` or `Single`
/// tagged enum whose inhabited payload variant carries a single 1-byte fieldless-enum / `bool` /
/// `u8` / `i8` / `Number`-enum payload at offset 0 (and any niche variants carry only ZST fields),
/// returns its layout.
pub(crate) fn scalar_niche_enum(table: &TypeTable, id: TypeId) -> Option<ScalarNicheEnum<'_>> {
    let peeled = peel_transparent_id(table, id);
    let info = table.get(peeled)?;
    if info.is_zst || info.size != 1 {
        return None;
    }
    let TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless: false }, byte_layout, variants } =
        &info.kind
    else {
        return None;
    };
    let (untagged_variant, niche) = match byte_layout {
        EnumByteLayout::Niche {
            tag_offset: 0,
            tag_size: 1,
            untagged_variant,
            niche_start,
            niche_end,
            niche_value_start,
        } => {
            for (idx, v) in variants.iter().enumerate() {
                let idx_u32 = idx as u32;
                if idx_u32 == *untagged_variant {
                    continue;
                }
                if idx_u32 < *niche_start
                    || idx_u32 > *niche_end
                    || !v.fields.iter().all(|f| table.get(f.ty).is_some_and(|fi| fi.is_zst))
                {
                    return None;
                }
            }
            (*untagged_variant, Some((*niche_start, *niche_end, *niche_value_start)))
        }
        EnumByteLayout::Single { variant } => (*variant, None),
        _ => return None,
    };
    let untagged = variants.get(untagged_variant as usize)?;
    let mut live = untagged.fields.iter().filter(|f| !table.get(f.ty).is_some_and(|fi| fi.is_zst));
    let sole = live.next()?;
    if live.next().is_some() || sole.offset != 0 {
        return None;
    }
    let p_id = peel_transparent_id(table, sole.ty);
    let p_info = table.get(p_id)?;
    if p_info.is_zst || p_info.size != 1 {
        return None;
    }
    let payload = match &p_info.kind {
        TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: true },
            byte_layout:
                EnumByteLayout::Direct { tag_offset: 0, tag_size: 1, .. }
                | EnumByteLayout::Single { .. },
            ..
        } => ScalarNichePayload::FieldlessTag(p_id),
        TypeKind::Scalar(ScalarKind::Bool) => ScalarNichePayload::Bool,
        TypeKind::Scalar(ScalarKind::Int { bits: 8, signed }) => {
            ScalarNichePayload::Int8 { signed: *signed }
        }
        TypeKind::Enum { js_repr: EnumJsRepr::Number, byte_layout, .. } => {
            let signed = matches!(byte_layout, EnumByteLayout::Direct { tag_signed: true, .. });
            ScalarNichePayload::Int8 { signed }
        }
        _ => return None,
    };
    Some(ScalarNicheEnum {
        variants,
        untagged_variant,
        niche,
        field_name: sole.name.as_str(),
        payload,
    })
}

/// Whether `id` (after peeling transparent wrappers) is a scalar-like tagged enum that crosses
/// linear memory by value/view without entering [`super::ByteSet`]: fieldless `Direct`/`Single`,
/// all-ZST-field `Direct`/`Single`, or 1-byte [`scalar_niche_enum`].
pub(crate) fn is_scalar_tag_enum(table: &TypeTable, id: TypeId) -> bool {
    let peeled = peel_transparent_id(table, id);
    let Some(info) = table.get(peeled) else { return false };
    if info.is_zst {
        return false;
    }
    match &info.kind {
        TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: true },
            byte_layout: EnumByteLayout::Direct { .. } | EnumByteLayout::Single { .. },
            ..
        } => true,
        TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: false },
            byte_layout: EnumByteLayout::Direct { .. } | EnumByteLayout::Single { .. },
            variants,
        } => {
            variants
                .iter()
                .all(|v| v.fields.iter().all(|f| table.get(f.ty).is_some_and(|fi| fi.is_zst)))
                || scalar_niche_enum(table, peeled).is_some()
        }
        TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: false },
            byte_layout: EnumByteLayout::Niche { .. },
            ..
        } => scalar_niche_enum(table, peeled).is_some(),
        _ => false,
    }
}
