//! Declarative NVE Hybrid FFI `.rs` specifications, parsed with `syn` 2.
//!
//! Supports two entrypoints producing identical [`HybridFileSpec`] IRs:
//! - [`parse_hybrid_mod`]: direct `proc_macro2::TokenStream` + `&syn::ItemMod` parsing for
//!   `#[nve_hybrid_spec(namespace = "...")] pub mod <name> { ... }` (zero worker-thread spawn,
//!   exact `proc_macro2::Span` diagnostics).
//! - [`parse_hybrid_rust_spec`] / [`parse_hybrid_rust_spec_file`]: bounded-stack worker-thread
//!   parsing for CLI / foreign-host codegen and fuzz inputs, accepting both the inline
//!   `#[nve_hybrid_spec(namespace = "...")] pub mod <name> { ... }` format and (temporarily until
//!   Milestone 4) the legacy `#![nve_hybrid_namespace(name = "...")]` top-level format.

mod attrs;
mod items;
mod stack;
mod types;

use std::path::Path;

use proc_macro2::TokenStream;
use syn::spanned::Spanned;
use syn::{Attribute, ForeignItem, ForeignItemFn, Item, ItemMod, Meta};

use crate::error::SpecError;
use crate::schema::{HybridAliasSpec, HybridConstSpec, HybridFileSpec};
use attrs::{Args, keys};
use items::{TraitSpec, parse_enum, parse_record, parse_trait, reject_generics};
use types::{convert_type, error_at, ident, is_hex, syn_error, unsigned};

const NAMESPACE: &str = "nve_hybrid_namespace";
const SPEC_ATTR: &str = "nve_hybrid_spec";

/// Parses an inline `#[nve_hybrid_spec(namespace = "...")] pub mod <name> { ... }` item directly
/// from `proc_macro2::TokenStream` + `&syn::ItemMod` without spawning a worker thread, preserving
/// exact `proc_macro2::Span`s on parse and validation errors.
pub fn parse_hybrid_mod(
    attr_tokens: TokenStream,
    item_mod: &ItemMod,
) -> Result<HybridFileSpec, SpecError> {
    parse_hybrid_mod_inner(attr_tokens, item_mod, false)
}

/// Parses a declarative Rust `.rs` hybrid specification source string into a validated
/// [`HybridFileSpec`]. Accepts both `#[nve_hybrid_spec(namespace = "...")] pub mod <name> { ... }`
/// and legacy `#![nve_hybrid_namespace(name = "...")]` files.
pub fn parse_hybrid_rust_spec(source: &str) -> Result<HybridFileSpec, SpecError> {
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    stack::parse_on_stack(body, |tokens| parse_tokens(tokens, body))
}

/// Reads and parses a `.rs` hybrid specification file on disk.
pub fn parse_hybrid_rust_spec_file(path: &Path) -> Result<HybridFileSpec, SpecError> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| SpecError::io(path.display().to_string(), e))?;
    parse_hybrid_rust_spec(&source)
}

fn parse_hybrid_mod_inner(
    attr_tokens: TokenStream,
    item_mod: &ItemMod,
    allow_spec_attr: bool,
) -> Result<HybridFileSpec, SpecError> {
    if let Some(unsafety) = item_mod.unsafety {
        return Err(error_at(
            unsafety.span,
            "`unsafe mod` is not supported in hybrid specs",
        ));
    }
    let allowed_mod_markers: &[&str] = if allow_spec_attr { &[SPEC_ATTR] } else { &[] };
    attrs::check_markers(&item_mod.attrs, allowed_mod_markers, "a hybrid spec module")?;

    let args = Args::parse_tokens(attr_tokens, keys::SPEC)?;
    let ns_span = args.expr_span("namespace");
    let namespace = args.string("namespace")?;

    let Some((_, items)) = &item_mod.content else {
        let span = item_mod
            .semi
            .map_or_else(|| item_mod.ident.span(), |s| s.span);
        return Err(error_at(
            span,
            "out-of-line `mod foo;` is not supported by `#[nve_hybrid_spec]`; define the module inline as `mod foo { ... }`",
        ));
    };

    let mut file = HybridFileSpec {
        namespace,
        ..Default::default()
    };
    for item in items {
        parse_item(item, &mut file, false)?;
    }
    file.resolve_named_types();
    let fallback_span = ns_span.unwrap_or_else(|| item_mod.ident.span());
    file.validate()
        .map_err(|e| e.with_fallback_span(fallback_span))?;
    Ok(file)
}

/// Parses and lowers the lexed `body` (on the [`stack::parse_on_stack`] thread: `syn` recurses).
fn parse_tokens(tokens: TokenStream, body: &str) -> Result<HybridFileSpec, SpecError> {
    let ast: syn::File = syn::parse2(tokens).map_err(|e| syn_error(&e, body))?;

    let spec_mods: Vec<&ItemMod> = ast
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Mod(m) if attrs::find(&m.attrs, SPEC_ATTR).is_some() => Some(m),
            _ => None,
        })
        .collect();

    if let Some(&spec_mod) = spec_mods.first() {
        if let Some(&second) = spec_mods.get(1) {
            return Err(error_at(
                second.ident.span(),
                "only one `#[nve_hybrid_spec]` module is allowed per spec file",
            ));
        }
        attrs::check_markers(
            &ast.attrs,
            &[],
            "a file containing `#[nve_hybrid_spec]` (pass `namespace = \"...\"` to `#[nve_hybrid_spec]` instead)",
        )?;
        for item in &ast.items {
            match item {
                Item::Mod(m) if std::ptr::eq(m, spec_mod) => {}
                Item::Use(u) => {
                    attrs::check_markers(&u.attrs, &[], "a use item")?;
                }
                other => {
                    attrs::reject_cfg_attrs(all_item_attrs(other))?;
                    return Err(error_at(
                        other.span(),
                        "unexpected item outside `#[nve_hybrid_spec]` module (only `use` / `pub use` re-exports are allowed alongside it)",
                    ));
                }
            }
        }
        let attr_tokens = extract_spec_attr_tokens(spec_mod)?;
        return parse_hybrid_mod_inner(attr_tokens, spec_mod, true);
    }

    let mut file = HybridFileSpec::default();
    attrs::check_markers(
        &ast.attrs,
        &[NAMESPACE],
        "the file (only `#![nve_hybrid_namespace]`)",
    )?;
    apply_namespace(&ast.attrs, &mut file)?;
    for item in &ast.items {
        parse_item(item, &mut file, true)?;
    }
    file.resolve_named_types();
    file.validate()?;
    Ok(file)
}

fn extract_spec_attr_tokens(item_mod: &ItemMod) -> Result<TokenStream, SpecError> {
    let Some(attr) = attrs::find(&item_mod.attrs, SPEC_ATTR) else {
        return Ok(TokenStream::new());
    };
    match &attr.meta {
        Meta::Path(_) => Ok(TokenStream::new()),
        Meta::List(list) => Ok(list.tokens.clone()),
        Meta::NameValue(nv) => Err(error_at(
            nv.eq_token.span,
            "use `#[nve_hybrid_spec(namespace = \"...\")]`, not `#[nve_hybrid_spec = ...]`",
        )),
    }
}

/// `#[nve_hybrid_namespace(name = "...")]` (inner or outer) sets the file namespace; a second,
/// different namespace anywhere in the file is an error.
fn apply_namespace(attrs: &[Attribute], file: &mut HybridFileSpec) -> Result<(), SpecError> {
    for attr in attrs.iter().filter(|a| attrs::is_named(a, NAMESPACE)) {
        match Args::parse(attr, keys::NAMESPACE)?.string("name")? {
            Some(name) => match &file.namespace {
                Some(prev) if *prev != name => {
                    return Err(error_at(
                        attr.span(),
                        format!("namespace `{name}` conflicts with `{prev}`"),
                    ));
                }
                _ => file.namespace = Some(name),
            },
            None => {
                return Err(error_at(
                    attr.span(),
                    "#[nve_hybrid_namespace] needs `name = \"...\"`",
                ));
            }
        }
    }
    Ok(())
}

/// Outer/inner attributes of any `syn::Item` (used to reject `#[cfg]` / bogus markers everywhere).
fn all_item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

/// The markers valid on each item kind (when `allow_namespace` is true, legacy
/// `#[nve_hybrid_namespace]` is also allowed on items).
fn markers_for(item: &Item, allow_namespace: bool) -> (&'static [&'static str], &'static str) {
    match (item, allow_namespace) {
        (Item::Const(_), true) => (&[NAMESPACE, "nve_hybrid_const"], "a const"),
        (Item::Const(_), false) => (&["nve_hybrid_const"], "a const"),
        (Item::Type(_), true) => (&[NAMESPACE, "nve_hybrid_alias"], "a type alias"),
        (Item::Type(_), false) => (&["nve_hybrid_alias"], "a type alias"),
        (Item::Enum(_), true) => (&[NAMESPACE, "nve_hybrid_enum"], "an enum"),
        (Item::Enum(_), false) => (&["nve_hybrid_enum"], "an enum"),
        (Item::Struct(_), true) => (&[NAMESPACE, "nve_hybrid_struct"], "a struct"),
        (Item::Struct(_), false) => (&["nve_hybrid_struct"], "a struct"),
        (Item::Union(_), true) => (&[NAMESPACE, "nve_hybrid_union"], "a union"),
        (Item::Union(_), false) => (&["nve_hybrid_union"], "a union"),
        (Item::Trait(_), true) => (
            &[NAMESPACE, "nve_hybrid_module", "nve_hybrid_view", "batchable"],
            "a trait",
        ),
        (Item::Trait(_), false) => (
            &["nve_hybrid_module", "nve_hybrid_view", "batchable"],
            "a trait",
        ),
        (_, true) => (&[NAMESPACE], "this item"),
        (_, false) => (&[], "this item"),
    }
}

fn parse_item(
    item: &Item,
    file: &mut HybridFileSpec,
    allow_namespace: bool,
) -> Result<(), SpecError> {
    let item_attrs = all_item_attrs(item);
    let (allowed, what) = markers_for(item, allow_namespace);
    attrs::check_markers(item_attrs, allowed, what)?;
    if allow_namespace {
        apply_namespace(item_attrs, file)?;
    }
    match item {
        Item::Use(_) => {}
        Item::Const(c) => {
            if let Some(marker) = attrs::find(&c.attrs, "nve_hybrid_const") {
                Args::parse(marker, keys::NONE)?;
                file.consts.push(HybridConstSpec {
                    name: ident(&c.ident)?,
                    ty: convert_type(&c.ty)?,
                    value: unsigned(&c.expr, "const value")?,
                    hex: is_hex(&c.expr),
                    doc: attrs::docs(&c.attrs),
                });
            }
        }
        Item::Type(t) => {
            if let Some(marker) = attrs::find(&t.attrs, "nve_hybrid_alias") {
                Args::parse(marker, keys::NONE)?;
                reject_generics(&t.generics)?;
                file.aliases.push(HybridAliasSpec {
                    name: ident(&t.ident)?,
                    target: convert_type(&t.ty)?,
                    doc: attrs::docs(&t.attrs),
                });
            }
        }
        Item::Enum(e) => {
            if let Some(marker) = attrs::find(&e.attrs, "nve_hybrid_enum") {
                file.enums.push(parse_enum(e, marker)?);
            }
        }
        Item::Struct(s) => {
            if let Some(marker) = attrs::find(&s.attrs, "nve_hybrid_struct") {
                reject_generics(&s.generics)?;
                let syn::Fields::Named(fields) = &s.fields else {
                    return Err(error_at(
                        s.fields.span(),
                        "hybrid structs need named fields",
                    ));
                };
                file.structs.push(parse_record(
                    &s.ident,
                    &s.attrs,
                    marker,
                    fields.named.iter(),
                    false,
                )?);
            }
        }
        Item::Union(u) => {
            if let Some(marker) = attrs::find(&u.attrs, "nve_hybrid_union") {
                reject_generics(&u.generics)?;
                file.structs.push(parse_record(
                    &u.ident,
                    &u.attrs,
                    marker,
                    u.fields.named.iter(),
                    true,
                )?);
            }
        }
        Item::Trait(t) => match parse_trait(t)? {
            TraitSpec::Module(m) => file.modules.push(m),
            TraitSpec::View(v) => file.views.push(v),
        },
        // A body-less `extern "C" fn f(..);` is not valid Rust, so `syn` keeps it verbatim.
        Item::Verbatim(tokens) => {
            let f: ForeignItemFn = syn::parse2(tokens.clone()).map_err(|_| {
                error_at(
                    tokens.span(),
                    "unsupported item (expected a body-less `extern \"C\" fn`)",
                )
            })?;
            foreign_fn(&f, f.sig.abi.as_ref(), file, allow_namespace)?;
        }
        Item::ForeignMod(m) => {
            items::check_c_abi(&m.abi)?;
            for foreign in &m.items {
                let ForeignItem::Fn(f) = foreign else {
                    return Err(error_at(
                        foreign.span(),
                        "`extern \"C\" { ... }` blocks may only declare functions",
                    ));
                };
                foreign_fn(f, Some(&m.abi), file, allow_namespace)?;
            }
        }
        Item::Macro(m) => {
            let msg = if m.mac.path.is_ident("macro_rules") {
                "`macro_rules!` is not supported in hybrid specs (Rust and foreign hosts must see identical items)"
            } else {
                "macro invocations are not supported in hybrid specs (Rust and foreign hosts must see identical items)"
            };
            return Err(error_at(m.span(), msg));
        }
        other => {
            return Err(error_at(
                other.span(),
                "unexpected item at top level (expected enum, struct, union, trait, const, type, extern fn, or use)",
            ));
        }
    }
    Ok(())
}

/// One `#[nve_hybrid_c_fn]` declaration; any other body-less function is an error.
fn foreign_fn(
    f: &ForeignItemFn,
    abi: Option<&syn::Abi>,
    file: &mut HybridFileSpec,
    allow_namespace: bool,
) -> Result<(), SpecError> {
    let allowed: &[&str] = if allow_namespace {
        &[NAMESPACE, "nve_hybrid_c_fn"]
    } else {
        &["nve_hybrid_c_fn"]
    };
    attrs::check_markers(&f.attrs, allowed, "a function")?;
    if allow_namespace {
        apply_namespace(&f.attrs, file)?;
    }
    let Some(marker) = attrs::find(&f.attrs, "nve_hybrid_c_fn") else {
        return Err(error_at(
            f.sig.ident.span(),
            "body-less function without #[nve_hybrid_c_fn]",
        ));
    };
    Args::parse(marker, keys::NONE)?;
    file.c_functions
        .push(items::c_function(&f.sig, attrs::docs(&f.attrs), abi)?);
    Ok(())
}
