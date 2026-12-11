//! Hybrid spec items: enums, structs / unions, traits (modules and views), and C functions.
//! Every Rust form the IR cannot represent is rejected with its location, never dropped.

use syn::spanned::Spanned;
use syn::{Abi, Attribute, Field, FnArg, Generics, Ident, Pat, ReturnType, Signature, TraitItem};

use super::attrs::{self, Args, keys, parse_event_retained};
use super::types::{convert_type, default_value, error_at, ident, signed_i32, unsigned_u32};
use crate::error::SpecError;
use crate::schema::{
    HybridBinding, HybridEnumSpec, HybridEnumVariant, HybridEventSpec, HybridFieldSpec, HybridImpl,
    HybridMethodSpec, HybridModuleSpec, HybridParamSpec, HybridPropSpec, HybridStructSpec,
    HybridType, HybridViewSpec, InterfaceId,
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

/// A trait is a module or a view; it declares only signatures, with no generics or supertraits.
pub(super) enum TraitSpec {
    Module(HybridModuleSpec),
    View(HybridViewSpec),
}

pub(super) fn parse_trait(t: &syn::ItemTrait) -> Result<TraitSpec, SpecError> {
    let (module, view) = (
        attrs::find(&t.attrs, "nv_hybrid_module"),
        attrs::find(&t.attrs, "nv_hybrid_view"),
    );
    let trait_batchable = attrs::find(&t.attrs, "batchable");
    if view.is_some()
        && let Some(a) = trait_batchable
    {
        return Err(error_at(
            attrs::span(a),
            "#[batchable] is only valid on #[nv_hybrid_module] traits and methods",
        ));
    }
    let (marker, allowed) = match (module, view) {
        (Some(a), Some(_)) => {
            return Err(error_at(
                attrs::span(a),
                "trait cannot carry both #[nv_hybrid_module] and #[nv_hybrid_view]",
            ));
        }
        (Some(a), None) => (a, keys::MODULE),
        (None, Some(a)) => (a, keys::VIEW),
        (None, None) => {
            return Err(error_at(
                t.ident.span(),
                "trait in hybrid spec must be annotated with #[nv_hybrid_module] or #[nv_hybrid_view]",
            ));
        }
    };
    reject_generics(&t.generics)?;
    if !t.supertraits.is_empty() {
        return Err(error_at(
            t.supertraits.span(),
            "supertraits are not supported in hybrid specs",
        ));
    }
    let args = Args::parse(marker, allowed)?;
    let trait_name = ident(&t.ident)?;
    let name = args
        .string("name")?
        .unwrap_or_else(|| strip_spec_suffix(&trait_name));
    let explicit_interface_id = args.u32("interface_id")?.map(InterfaceId);
    let binding = match args.string("binding")?.as_deref() {
        None | Some("direct") => HybridBinding::Direct,
        Some("vtable") => HybridBinding::Vtable,
        Some(other) => {
            return Err(error_at(
                attrs::span(marker),
                format!("unknown binding `{other}` (expected \"direct\" or \"vtable\")"),
            ));
        }
    };
    let doc = attrs::docs(&t.attrs);
    // This trait kind's member attributes, and the other kind's with the message naming the mix-up.
    const PROP_ONLY_VIEW: &str =
        "#[prop] is only valid inside #[nv_hybrid_view], not #[nv_hybrid_module]";
    const METHOD: &str = "#[method] is only valid inside #[nv_hybrid_view]";
    const OPTIONAL: &str = "#[optional] is only valid inside #[nv_hybrid_module]";
    const BATCHABLE: &str =
        "#[batchable] is only valid on #[nv_hybrid_module] traits and methods";
    let (member_attrs, misplaced, what): (&[&str], &[(&str, &str)], _) = if module.is_some() {
        (
            &["optional", "event", "batchable"],
            &[("prop", PROP_ONLY_VIEW), ("method", METHOD)],
            "a module member",
        )
    } else {
        (
            &["prop", "event", "method"],
            &[("optional", OPTIONAL), ("batchable", BATCHABLE)],
            "a view member",
        )
    };
    let mut methods = Vec::new();
    let (mut props, mut events) = (Vec::new(), Vec::new());
    for item in &t.items {
        let TraitItem::Fn(f) = item else {
            match item {
                TraitItem::Const(c) => attrs::reject_cfg_attrs(&c.attrs)?,
                TraitItem::Type(ty) => attrs::reject_cfg_attrs(&ty.attrs)?,
                TraitItem::Macro(m) => {
                    attrs::reject_cfg_attrs(&m.attrs)?;
                    return Err(error_at(
                        m.span(),
                        "macro invocations are not allowed inside hybrid traits",
                    ));
                }
                _ => {}
            }
            return Err(error_at(
                item.span(),
                "hybrid traits may only declare `fn` members",
            ));
        };
        if let Some(body) = &f.default {
            return Err(error_at(
                body.span(),
                "hybrid trait methods are declarations only (no default body)",
            ));
        }
        attrs::check_member_attrs(&f.attrs, member_attrs, misplaced, what)?;
        for flag in ["method", "optional", "batchable"] {
            if let Some(a) = attrs::find_member(&f.attrs, flag) {
                Args::parse(a, keys::NONE)?;
            }
        }
        if let Some(t) = f.sig.unsafety {
            return Err(error_at(
                t.span,
                "hybrid trait members cannot be `unsafe fn`",
            ));
        }
        let sig = signature(&f.sig, attrs::docs(&f.attrs), Receiver::Allowed)?;
        let prop = attrs::find_member(&f.attrs, "prop");
        let event = attrs::find_member(&f.attrs, "event");
        let optional = attrs::find_member(&f.attrs, "optional");
        let method_batchable = attrs::find_member(&f.attrs, "batchable");
        let roles = [
            prop.is_some(),
            event.is_some(),
            attrs::has_member(&f.attrs, "method"),
            optional.is_some(),
        ];
        if roles.iter().filter(|r| **r).count() > 1 {
            return Err(error_at(
                f.sig.ident.span(),
                "member cannot combine #[prop], #[event], #[method], and #[optional]",
            ));
        }
        if event.is_some()
            && let Some(b) = method_batchable
        {
            return Err(error_at(
                attrs::span(b),
                "#[batchable] cannot be combined with #[event]",
            ));
        }
        if let Some(a) = event {
            if sig.is_async {
                return Err(error_at(
                    attrs::span(a),
                    format!("#[event] '{}' cannot be `async fn`", sig.name),
                ));
            }
            if sig.return_type != HybridType::Void {
                return Err(error_at(
                    attrs::span(a),
                    format!("#[event] '{}' must have void return type", sig.name),
                ));
            }
            let retained = parse_event_retained(a)?;
            events.push(HybridEventSpec {
                name: sig.name,
                params: sig.params,
                doc: sig.doc,
                retained,
            });
        } else if module.is_some() {
            if trait_batchable.is_some()
                && let Some(b) = method_batchable
            {
                return Err(error_at(
                    attrs::span(b),
                    format!(
                        "redundant #[batchable] on method '{}': module '{}' is already #[batchable]",
                        sig.name, name
                    ),
                ));
            }
            methods.push(HybridMethodSpec {
                optional: optional.is_some(),
                batchable: trait_batchable.is_some() || method_batchable.is_some(),
                ..sig
            });
        } else if let Some(a) = prop {
            if sig.is_async {
                return Err(error_at(
                    attrs::span(a),
                    format!("#[prop] '{}' cannot be `async fn`", sig.name),
                ));
            }
            if !sig.params.is_empty() {
                return Err(error_at(
                    attrs::span(a),
                    format!(
                        "#[prop] '{}' must take only &self (no parameters)",
                        sig.name
                    ),
                ));
            }
            let default_value = Args::parse(a, keys::PROP)?
                .default()
                .map(default_value)
                .transpose()?;
            props.push(HybridPropSpec {
                name: sig.name,
                ty: sig.return_type,
                default_value,
                doc: sig.doc,
            });
        } else {
            methods.push(sig);
        }
    }
    Ok(match module {
        Some(_) => {
            if let Some(tb) = trait_batchable
                && methods.is_empty()
            {
                return Err(error_at(
                    attrs::span(tb),
                    format!("module '{name}': #[batchable] requires at least one synchronous method"),
                ));
            }
            let implementation = match args.string("impl")?.as_deref() {
                None | Some("rust") => HybridImpl::Rust,
                Some("host") => HybridImpl::Host,
                Some(other) => {
                    return Err(error_at(
                        attrs::span(marker),
                        format!("unknown impl `{other}` (expected \"rust\" or \"host\")"),
                    ));
                }
            };
            let emit_wire = args.bool("wire")?.unwrap_or(true);
            let explicit_stateless = args.bool("stateless")?;
            let stateless = match explicit_stateless {
                Some(v) => v,
                None => {
                    binding == HybridBinding::Direct
                        && implementation == HybridImpl::Rust
                        && !methods.is_empty()
                        && methods.iter().all(|m| !m.has_self)
                }
            };
            let surface_scoped = args.bool("surface_scoped")?.unwrap_or(false);
            if surface_scoped
                && (binding != HybridBinding::Direct || implementation != HybridImpl::Host)
            {
                return Err(error_at(
                    attrs::span(marker),
                    "`surface_scoped = true` is only valid on `binding = \"direct\", impl = \"host\"` modules",
                ));
            }
            let c_name = args.string("c_name")?;
            let web_config = args.string("web_config")?;
            if web_config.is_some() && implementation != HybridImpl::Host {
                return Err(error_at(
                    attrs::span(marker),
                    "`web_config` names the struct handed to a browser host and is only valid on `impl = \"host\"` modules",
                ));
            }
            let contract = args.string("contract")?;
            if contract.is_some() && implementation != HybridImpl::Host {
                return Err(error_at(
                    attrs::span(marker),
                    "`contract` names the module's `<Name>Contract` impl and is only valid on `impl = \"host\"` modules",
                ));
            }
            TraitSpec::Module(HybridModuleSpec {
                name,
                trait_name,
                binding,
                implementation,
                emit_wire,
                stateless,
                surface_scoped,
                web_config,
                contract,
                methods,
                events,
                doc,
                explicit_interface_id,
                c_name,
            })
        }
        None => {
            let symbol = args.string("symbol")?;
            TraitSpec::View(HybridViewSpec {
                name,
                trait_name,
                binding,
                props,
                events,
                methods,
                doc,
                explicit_interface_id,
                symbol,
            })
        }
    })
}

fn strip_spec_suffix(trait_name: &str) -> String {
    trait_name
        .strip_suffix("Spec")
        .filter(|s| !s.is_empty())
        .unwrap_or(trait_name)
        .to_owned()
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
