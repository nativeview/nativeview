//! Trait (`#[nv_hybrid_module]` and `#[nv_hybrid_view]`) item parser.

use syn::TraitItem;
use syn::spanned::Spanned;

use super::{Receiver, reject_generics, signature};
use crate::error::SpecError;
use crate::frontend::attrs::{self, Args, keys, parse_event_retained};
use crate::frontend::types::{default_value, error_at, ident};
use crate::schema::{
    HybridBinding, HybridEventSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridPropSpec,
    HybridType, HybridViewSpec,
};

/// A trait is a module or a view; it declares only signatures, with no generics or supertraits.
pub(in crate::frontend) enum TraitSpec {
    Module(HybridModuleSpec),
    View(HybridViewSpec),
}

pub(in crate::frontend) fn parse_trait(t: &syn::ItemTrait) -> Result<TraitSpec, SpecError> {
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
    let binding = if module.is_some() {
        match args.string("binding")?.as_deref() {
            None | Some("direct") => HybridBinding::Direct,
            Some(other) => {
                return Err(error_at(
                    attrs::span(marker),
                    format!("unknown binding `{other}` (only \"direct\" is supported)"),
                ));
            }
        }
    } else {
        HybridBinding::Direct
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
                    implementation == HybridImpl::Rust
                        && !methods.is_empty()
                        && methods.iter().all(|m| !m.has_self)
                }
            };
            let surface_scoped = args.bool("surface_scoped")?.unwrap_or(false);
            if surface_scoped && implementation != HybridImpl::Host {
                return Err(error_at(
                    attrs::span(marker),
                    "`surface_scoped = true` is only valid on `binding = \"direct\", impl = \"host\"` modules",
                ));
            }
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
            })
        }
        None => {
            let symbol = args.string("symbol")?;
            TraitSpec::View(HybridViewSpec {
                name,
                trait_name,
                props,
                events,
                methods,
                doc,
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
