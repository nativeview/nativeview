//! Hybrid spec items: enums, structs / unions, traits (modules and views), and C functions.
//! Every Rust form the IR cannot represent is rejected with its location, never dropped.

mod traits;

use syn::spanned::Spanned;
use syn::{Abi, Attribute, Field, FnArg, Generics, Ident, Pat, ReturnType, Signature};

pub(super) use traits::{TraitSpec, parse_trait};
use super::attrs::{self, Args, keys};
use super::types::{convert_type, error_at, ident, signed_i32, unsigned_u32};
use crate::error::SpecError;
use crate::schema::{
    HybridEnumSpec, HybridEnumVariant, HybridFieldSpec, HybridMethodSpec, HybridParamSpec,
    HybridStructSpec, HybridType,
};

/// Rejects `<T>` parameters and `where` clauses: the IR has no generics.
pub(super) fn reject_generics(generics: &Generics) -> Result<(), SpecError> {
    if !generics.params.is_empty() {
        return Err(error_at(
            generics.params.span(),
            "generic parameters are not supported in hybrid specs",
        ));
    }
    if let Some(w) = &generics.where_clause {
        return Err(error_at(
            w.span(),
            "`where` clauses are not supported in hybrid specs",
        ));
    }
    Ok(())
}

pub(super) fn parse_enum(
    e: &syn::ItemEnum,
    marker: &Attribute,
) -> Result<HybridEnumSpec, SpecError> {
    reject_generics(&e.generics)?;
    let args = Args::parse(marker, keys::ENUM)?;
    let name = ident(&e.ident)?;
    let repr = attrs::repr(&e.attrs)?;
    if repr.align.is_some() {
        return Err(error_at(
            e.ident.span(),
            "`#[repr(align(N))]` is not valid on an enum",
        ));
    }
    let is_i32 = repr.int.as_deref() == Some("i32");
    // Largest discriminant the integer repr can hold (u32 when unspecified).
    let max: i64 = match repr.int.as_deref() {
        Some("u8") => i64::from(u8::MAX),
        Some("u16") => i64::from(u16::MAX),
        Some("i32") => i64::from(i32::MAX),
        _ => i64::from(u32::MAX),
    };
    let mut variants = Vec::with_capacity(e.variants.len());
    // The value an implicit discriminant takes; `None` after the repr max, where only an explicit
    // discriminant may follow.
    let mut next: Option<i64> = Some(0);
    for v in &e.variants {
        attrs::check_member_attrs(
            &v.attrs,
            &[],
            &[(
                "batchable",
                "#[batchable] is only valid on #[nv_hybrid_module] traits and methods",
            )],
            "an enum variant",
        )?;
        if !matches!(v.fields, syn::Fields::Unit) {
            return Err(error_at(
                v.fields.span(),
                "hybrid enums only support unit variants",
            ));
        }
        let value: i64 = match &v.discriminant {
            Some((_, expr)) if is_i32 => signed_i32(expr, "enum discriminant")?,
            Some((_, expr)) => i64::from(unsigned_u32(expr, "enum discriminant")?),
            None => next.ok_or_else(|| {
                let repr_name = repr.int.as_deref().unwrap_or("u32");
                error_at(
                    v.ident.span(),
                    format!(
                        "enum '{name}' discriminant overflows {repr_name} after the previous variant"
                    ),
                )
            })?,
        };
        if value > max {
            let repr_name = repr.int.as_deref().unwrap_or("u32");
            return Err(error_at(
                v.ident.span(),
                format!("discriminant {value} does not fit `#[repr({repr_name})]`"),
            ));
        }
        let limit_next = if is_i32 { i64::from(i32::MAX) } else { i64::from(u32::MAX) };
        next = if value < limit_next { Some(value + 1) } else { None };
        variants.push(HybridEnumVariant {
            name: ident(&v.ident)?,
            value,
            doc: attrs::docs(&v.attrs),
        });
    }
    Ok(HybridEnumSpec {
        name,
        variants,
        doc: attrs::docs(&e.attrs),
        c_prefix: args.string("c_prefix")?,
        repr: repr.int,
        dart_fallback: args.string("dart_fallback")?,
    })
}

pub(super) fn parse_record<'a>(
    name: &Ident,
    item_attrs: &[Attribute],
    marker: &Attribute,
    fields: impl Iterator<Item = &'a Field>,
    is_union: bool,
) -> Result<HybridStructSpec, SpecError> {
    let args = Args::parse(marker, keys::RECORD)?;
    let repr = attrs::repr(item_attrs)?;
    if let Some(int) = &repr.int {
        return Err(error_at(
            name.span(),
            format!("`#[repr({int})]` is not valid on a struct or union"),
        ));
    }
    let align = match (args.usize("align")?, repr.align) {
        (Some(_), Some(_)) => {
            return Err(error_at(
                name.span(),
                "give the alignment once: `align = N` or `#[repr(align(N))]`",
            ));
        }
        (a, b) => a.or(b),
    };
    let default_opt = args.bool("default")?;
    if is_union && default_opt.is_some() {
        return Err(error_at(
            name.span(),
            "`default` is only valid on `#[nv_hybrid_struct]`, not `#[nv_hybrid_union]`",
        ));
    }
    let no_default = default_opt.is_some_and(|v| !v);
    let mut out = Vec::new();
    for f in fields {
        attrs::check_member_attrs(
            &f.attrs,
            &["offset", "offset64"],
            &[(
                "batchable",
                "#[batchable] is only valid on #[nv_hybrid_module] traits and methods",
            )],
            "a record field",
        )?;
        let Some(field_name) = &f.ident else {
            return Err(error_at(f.span(), "hybrid struct fields must be named"));
        };
        out.push(HybridFieldSpec {
            name: ident(field_name)?,
            ty: convert_type(&f.ty)?,
            doc: attrs::docs(&f.attrs),
            offset: attrs::offset(&f.attrs, "offset")?,
            offset_64: attrs::offset(&f.attrs, "offset64")?,
        });
    }
    Ok(HybridStructSpec {
        name: ident(name)?,
        fields: out,
        doc: attrs::docs(item_attrs),
        is_union,
        align,
        expected_size: args.usize("size")?,
        expected_size_64: args.usize("size_64")?,
        no_default,
    })
}

/// Whether a signature may take `self` (trait members) or must not (C functions).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Receiver {
    Allowed,
    Forbidden,
}

/// A body-less `#[nv_hybrid_c_fn] [pub] extern "C" fn f(..) [-> T];`.
pub(super) fn c_function(
    sig: &Signature,
    doc: Option<String>,
    abi: Option<&Abi>,
) -> Result<HybridMethodSpec, SpecError> {
    let Some(abi) = abi else {
        return Err(error_at(
            sig.fn_token.span,
            "C functions must be declared `extern \"C\"`",
        ));
    };
    check_c_abi(abi)?;
    signature(sig, doc, Receiver::Forbidden)
}

/// `extern` / `extern "C"`; any other ABI string is an error.
pub(super) fn check_c_abi(abi: &Abi) -> Result<(), SpecError> {
    match &abi.name {
        Some(name) if name.value() != "C" => Err(error_at(
            abi.span(),
            "only the `extern \"C\"` ABI is supported",
        )),
        _ => Ok(()),
    }
}

/// A method / C function signature. `async`, `const`, variadics, generics, and an `extern` ABI on
/// a trait member are rejected; parameters must be `name: Type`.
pub(super) fn signature(
    sig: &Signature,
    doc: Option<String>,
    receiver: Receiver,
) -> Result<HybridMethodSpec, SpecError> {
    let is_async = sig.asyncness.is_some();
    if is_async && receiver == Receiver::Forbidden {
        return Err(error_at(
            sig.asyncness.span(),
            "`async fn` is not supported on C functions",
        ));
    }
    if let Some(t) = sig.constness {
        return Err(error_at(
            t.span,
            "`const fn` is not supported in hybrid specs",
        ));
    }
    if let Some(v) = &sig.variadic {
        return Err(error_at(
            v.span(),
            "variadic functions (`...`) are not supported in hybrid specs",
        ));
    }
    if receiver == Receiver::Allowed
        && let Some(abi) = &sig.abi
    {
        return Err(error_at(
            abi.span(),
            "trait members cannot declare an `extern` ABI",
        ));
    }
    reject_generics(&sig.generics)?;
    let mut params = Vec::new();
    let mut has_self = false;
    for input in &sig.inputs {
        let input_attrs = match input {
            FnArg::Receiver(r) => &r.attrs,
            FnArg::Typed(t) => &t.attrs,
        };
        attrs::check_member_attrs(
            input_attrs,
            &[],
            &[(
                "batchable",
                "#[batchable] is only valid on #[nv_hybrid_module] traits and methods",
            )],
            "a parameter",
        )?;
        match input {
            FnArg::Receiver(r) if receiver == Receiver::Forbidden => {
                return Err(error_at(r.span(), "C functions cannot take `self`"));
            }
            FnArg::Receiver(r)
                if r.colon_token.is_some()
                    || r.reference
                        .as_ref()
                        .is_none_or(|(_, lifetime)| lifetime.is_some()) =>
            {
                return Err(error_at(
                    r.span(),
                    "members take `&self` or `&mut self` (no lifetime)",
                ));
            }
            FnArg::Receiver(_) => has_self = true,
            FnArg::Typed(t) => {
                let Pat::Ident(name) = t.pat.as_ref() else {
                    return Err(error_at(
                        t.pat.span(),
                        "parameters must be plain identifiers",
                    ));
                };
                if name.by_ref.is_some() || name.mutability.is_some() || name.subpat.is_some() {
                    return Err(error_at(
                        name.span(),
                        "parameters must be plain identifiers (no `ref`, `mut`, or `@`)",
                    ));
                }
                params.push(HybridParamSpec {
                    name: ident(&name.ident)?,
                    ty: convert_type(&t.ty)?,
                    doc: attrs::docs(&t.attrs),
                });
            }
        }
    }
    let return_type = match &sig.output {
        ReturnType::Default => HybridType::Void,
        ReturnType::Type(_, ty) => convert_type(ty)?,
    };
    Ok(HybridMethodSpec {
        name: ident(&sig.ident)?,
        params,
        return_type,
        doc,
        has_self,
        optional: false,
        is_async,
        batchable: false,
    })
}
