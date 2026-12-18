//! Parsing for `#[nv_hybrid_tagged_enum]` algebraic tagged unions (EXT-5).

use syn::Attribute;
use syn::spanned::Spanned;

use super::attrs::{self, Args, keys};
use super::items::reject_generics;
use super::types::{convert_type, error_at, ident};
use crate::error::SpecError;
use crate::schema::{
    HybridFieldSpec, HybridTaggedEnumSpec, HybridTaggedVariantFields, HybridTaggedVariantSpec,
};

pub(super) fn parse_tagged_enum(
    e: &syn::ItemEnum,
    marker: &Attribute,
) -> Result<HybridTaggedEnumSpec, SpecError> {
    reject_generics(&e.generics)?;
    Args::parse(marker, keys::NONE)?;
    let repr = attrs::repr(&e.attrs)?;
    if repr.int.is_some() || repr.align.is_some() {
        return Err(error_at(
            e.ident.span(),
            "`#[repr(...)]` is not valid on `#[nv_hybrid_tagged_enum]` (wire tag is always `u8`)",
        ));
    }
    let name = ident(&e.ident)?;
    let mut variants = Vec::with_capacity(e.variants.len());
    let mut next_tag: Option<u8> = Some(0);
    for v in &e.variants {
        attrs::check_member_attrs(
            &v.attrs,
            &["tag"],
            &[(
                "batchable",
                "#[batchable] is only valid on #[nv_hybrid_module] traits and methods",
            )],
            "a tagged enum variant",
        )?;
        if let Some((eq, _)) = &v.discriminant {
            return Err(error_at(
                eq.span(),
                "use `#[tag(N)]` instead of `= N` on `#[nv_hybrid_tagged_enum]` variants",
            ));
        }
        let tag = match attrs::variant_tag(&v.attrs)? {
            Some(explicit) => explicit,
            None => next_tag.ok_or_else(|| {
                error_at(
                    v.ident.span(),
                    format!("tagged enum '{name}' exceeds maximum u8 wire tag 255"),
                )
            })?,
        };
        next_tag = tag.checked_add(1);
        let fields = match &v.fields {
            syn::Fields::Unit => HybridTaggedVariantFields::Unit,
            syn::Fields::Unnamed(unnamed) => {
                if unnamed.unnamed.is_empty() {
                    return Err(error_at(
                        unnamed.span(),
                        "empty tuple variant is not supported; use a unit variant instead",
                    ));
                }
                let mut tys = Vec::with_capacity(unnamed.unnamed.len());
                for f in &unnamed.unnamed {
                    attrs::check_member_attrs(&f.attrs, &[], &[], "a tagged enum tuple field")?;
                    tys.push(convert_type(&f.ty)?);
                }
                HybridTaggedVariantFields::Tuple(tys)
            }
            syn::Fields::Named(named) => {
                if named.named.is_empty() {
                    return Err(error_at(
                        named.span(),
                        "empty struct variant is not supported; use a unit variant instead",
                    ));
                }
                let mut out = Vec::with_capacity(named.named.len());
                for f in &named.named {
                    attrs::check_member_attrs(&f.attrs, &[], &[], "a tagged enum variant field")?;
                    let Some(field_name) = &f.ident else {
                        return Err(error_at(f.span(), "named variant field missing identifier"));
                    };
                    out.push(HybridFieldSpec {
                        name: ident(field_name)?,
                        ty: convert_type(&f.ty)?,
                        doc: attrs::docs(&f.attrs),
                        offset: None,
                        offset_64: None,
                    });
                }
                HybridTaggedVariantFields::Struct(out)
            }
        };
        variants.push(HybridTaggedVariantSpec {
            name: ident(&v.ident)?,
            tag,
            fields,
            doc: attrs::docs(&v.attrs),
        });
    }
    Ok(HybridTaggedEnumSpec {
        name,
        variants,
        doc: attrs::docs(&e.attrs),
    })
}
