//! Declarative NV Hybrid FFI `.rs` specifications, parsed with `syn` 2.
//!
//! Supports two entrypoints producing identical [`HybridFileSpec`] IRs:
//! - [`parse_hybrid_mod`]: direct `proc_macro2::TokenStream` + `&syn::ItemMod` parsing for
//!   `#[nativeview_hybrid_spec(namespace = "...")] pub mod <name> { ... }` (zero worker-thread spawn,
//!   exact `proc_macro2::Span` diagnostics).
//! - [`parse_hybrid_rust_spec`] / [`parse_hybrid_rust_spec_file`]: bounded-stack worker-thread
//!   parsing for CLI / foreign-host codegen and fuzz inputs, accepting the single canonical
//!   `#[nativeview_hybrid_spec(namespace = "...")] pub mod <name> { ... }` format.

mod attrs;
mod detect;
mod items;
mod stack;
mod tagged_enum;
mod types;

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use proc_macro2::TokenStream;
use syn::spanned::Spanned;
use syn::{Attribute, ForeignItem, ForeignItemFn, Item, ItemMod, Meta};

use crate::error::SpecError;
use crate::schema::{HybridAliasSpec, HybridConstSpec, HybridFileSpec};
pub use attrs::SAFE_MODULE_ATTRS;
use attrs::{Args, keys};
pub use detect::source_has_hybrid_spec_attr;
use items::{TraitSpec, parse_enum, parse_record, parse_trait, reject_generics};
use tagged_enum::parse_tagged_enum;
use types::{convert_type, error_at, ident, is_hex, syn_error, unsigned};

const SPEC_ATTR: &str = "nativeview_hybrid_spec";

/// Parses an inline `#[nativeview_hybrid_spec(namespace = "...")] pub mod <name> { ... }` item directly
/// from `proc_macro2::TokenStream` + `&syn::ItemMod` without spawning a worker thread, preserving
/// exact `proc_macro2::Span`s on parse and validation errors.
pub fn parse_hybrid_mod(
    attr_tokens: TokenStream,
    item_mod: &ItemMod,
) -> Result<HybridFileSpec, SpecError> {
    parse_hybrid_mod_in(attr_tokens, item_mod, None).map(|(spec, _)| spec)
}

/// Like [`parse_hybrid_mod`], resolving `include!("rel/path.rs");` items relative to `base_dir`
/// and returning the included relative paths so proc-macro callers can register rebuild deps.
pub fn parse_hybrid_mod_in(
    attr_tokens: TokenStream,
    item_mod: &ItemMod,
    base_dir: Option<&Path>,
) -> Result<(HybridFileSpec, Vec<String>), SpecError> {
    parse_hybrid_mod_inner(attr_tokens, item_mod, false, base_dir)
}

/// Parses a declarative Rust `.rs` hybrid specification source string into a validated
/// [`HybridFileSpec`]. Requires a single `#[nativeview_hybrid_spec(...)] pub mod <name> { ... }` module.
pub fn parse_hybrid_rust_spec(source: &str) -> Result<HybridFileSpec, SpecError> {
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    stack::parse_on_stack(body, |tokens| parse_tokens(tokens, body, None)).map(|(spec, _)| spec)
}

/// Reads and parses a `.rs` hybrid specification file on disk.
pub fn parse_hybrid_rust_spec_file(path: &Path) -> Result<HybridFileSpec, SpecError> {
    parse_hybrid_rust_spec_file_with_includes(path).map(|(spec, _)| spec)
}

/// Reads and parses a `.rs` hybrid specification file on disk, returning the validated
/// [`HybridFileSpec`] alongside the relative paths of every `include!(...)` file resolved relative
/// to `path`'s parent directory (for `cargo:rerun-if-changed` tracking in `build.rs`).
pub fn parse_hybrid_rust_spec_file_with_includes(
    path: &Path,
) -> Result<(HybridFileSpec, Vec<String>), SpecError> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| SpecError::io(path.display().to_string(), e))?;
    let body = source.strip_prefix('\u{feff}').unwrap_or(&source);
    let base_dir = path.parent().map(Path::to_path_buf);
    stack::parse_on_stack(body, |tokens| {
        parse_tokens(tokens, body, base_dir.as_deref())
    })
}

fn parse_hybrid_mod_inner(
    attr_tokens: TokenStream,
    item_mod: &ItemMod,
    allow_spec_attr: bool,
    base_dir: Option<&Path>,
) -> Result<(HybridFileSpec, Vec<String>), SpecError> {
    if let Some(unsafety) = item_mod.unsafety {
        return Err(error_at(
            unsafety.span,
            "`unsafe mod` is not supported in hybrid specs",
        ));
    }
    check_module_attrs(&item_mod.attrs, allow_spec_attr)?;

    let args = Args::parse_tokens(attr_tokens, keys::SPEC)?;
    let ns_span = args.expr_span("namespace");
    let namespace = args.string("namespace")?;

    let Some((_, items)) = &item_mod.content else {
        let span = item_mod
            .semi
            .map_or_else(|| item_mod.ident.span(), |s| s.span);
        return Err(error_at(
            span,
            "out-of-line `mod foo;` is not supported by `#[nativeview_hybrid_spec]`; define the module inline as `mod foo { ... }`",
        ));
    };

    let mut file = HybridFileSpec {
        namespace,
        ..Default::default()
    };
    let mut ctx = IncludeCtx {
        base_dir,
        included: Vec::new(),
        visited: BTreeSet::new(),
    };
    for item in items {
        parse_item(item, &mut file, &mut ctx)?;
    }
    file.resolve_named_types();
    if let Some(ns) = &file.namespace {
        let ns_anchor = ns_span.unwrap_or_else(|| item_mod.ident.span());
        crate::schema::validate_namespace(ns).map_err(|e| e.with_fallback_span(ns_anchor))?;
    }
    file.validate()
        .map_err(|e| e.with_fallback_span(item_mod.ident.span()))?;
    Ok((file, ctx.included))
}

struct IncludeCtx<'a> {
    base_dir: Option<&'a Path>,
    included: Vec<String>,
    visited: BTreeSet<PathBuf>,
}

/// Validates attributes on a `#[nativeview_hybrid_spec] mod <name> { ... }` module.
fn check_module_attrs(attrs: &[Attribute], allow_spec_attr: bool) -> Result<(), SpecError> {
    let mut seen_spec = false;
    for a in attrs {
        attrs::reject_cfg(a)?;
        if attrs::is_named(a, SPEC_ATTR) {
            if matches!(a.style, syn::AttrStyle::Inner(_)) {
                return Err(error_at(
                    a.span(),
                    "`#![nativeview_hybrid_spec]` must be an outer attribute: `#[nativeview_hybrid_spec]`",
                ));
            }
            if !allow_spec_attr || seen_spec {
                return Err(error_at(
                    a.span(),
                    "duplicate `#[nativeview_hybrid_spec]` attribute on the same module",
                ));
            }
            seen_spec = true;
            continue;
        }
        attrs::check_markers(std::slice::from_ref(a), &[], "a hybrid spec module")?;
        if let Some(id) = a.path().get_ident()
            && SAFE_MODULE_ATTRS.iter().any(|s| id == *s)
        {
            if let Meta::NameValue(nv) = &a.meta {
                types::reject_expr_attrs(&nv.value)?;
                let valid_str_nv = (id == "doc" || id == "deprecated")
                    && matches!(
                        &nv.value,
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(_),
                            ..
                        })
                    );
                if !valid_str_nv {
                    return Err(error_at(
                        a.span(),
                        format!(
                            "expected a string literal in `#[{id} = ...]` on `#[nativeview_hybrid_spec]` module"
                        ),
                    ));
                }
            }
            continue;
        }
        let name = attrs::attr_name(a);
        return Err(error_at(
            a.span(),
            format!(
                "unsupported attribute `#[{name}]` on `#[nativeview_hybrid_spec]` module (only `doc`, `allow`, `warn`, `deny`, `forbid`, `expect`, and `deprecated` are supported)"
            ),
        ));
    }
    Ok(())
}

/// Parses and lowers the lexed `body` (on the [`stack::parse_on_stack`] thread: `syn` recurses).
fn parse_tokens(
    tokens: TokenStream,
    body: &str,
    base_dir: Option<&Path>,
) -> Result<(HybridFileSpec, Vec<String>), SpecError> {
    let ast: syn::File = syn::parse2(tokens).map_err(|e| syn_error(&e, body))?;

    let spec_mods: Vec<&ItemMod> = ast
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Mod(m) if attrs::find(&m.attrs, SPEC_ATTR).is_some() => Some(m),
            _ => None,
        })
        .collect();

    attrs::check_markers(
        &ast.attrs,
        &[],
        "the file (pass `namespace = \"...\"` to `#[nativeview_hybrid_spec]` instead)",
    )?;

    let Some(&spec_mod) = spec_mods.first() else {
        for item in &ast.items {
            let (allowed, what) = markers_for(item);
            attrs::check_markers(all_item_attrs(item), allowed, what)?;
        }
        let span = ast
            .items
            .first()
            .map_or_else(proc_macro2::Span::call_site, Spanned::span);
        return Err(error_at(
            span,
            "expected a `#[nativeview_hybrid_spec]` module (e.g. `#[nativeview_hybrid_spec(namespace = \"...\")] pub mod ffi { ... }`)",
        ));
    };

    if let Some(&second) = spec_mods.get(1) {
        return Err(error_at(
            second.ident.span(),
            "only one `#[nativeview_hybrid_spec]` module is allowed per spec file",
        ));
    }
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
                    "unexpected item outside `#[nativeview_hybrid_spec]` module (only `use` / `pub use` re-exports are allowed alongside it)",
                ));
            }
        }
    }
    let attr_tokens = extract_spec_attr_tokens(spec_mod)?;
    parse_hybrid_mod_inner(attr_tokens, spec_mod, true, base_dir)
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
            "use `#[nativeview_hybrid_spec(namespace = \"...\")]`, not `#[nativeview_hybrid_spec = ...]`",
        )),
    }
}

/// Outer/inner attributes of any `syn::Item` (used to reject `#[cfg]` / bogus markers everywhere).
pub(super) fn all_item_attrs(item: &Item) -> &[Attribute] {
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

/// The markers valid on each item kind inside a `#[nativeview_hybrid_spec]` module.
fn markers_for(item: &Item) -> (&'static [&'static str], &'static str) {
    match item {
        Item::Const(_) => (&["nv_hybrid_const"], "a const"),
        Item::Type(_) => (&["nv_hybrid_alias", "nv_hybrid_handle"], "a type alias"),
        Item::Enum(_) => (&["nv_hybrid_enum", "nv_hybrid_tagged_enum"], "an enum"),
        Item::Struct(_) => (&["nv_hybrid_struct", "nv_hybrid_handle"], "a struct"),
        Item::Union(_) => (&["nv_hybrid_union"], "a union"),
        Item::Trait(_) => (
            &["nv_hybrid_module", "nv_hybrid_view", "batchable"],
            "a trait",
        ),
        _ => (&[], "this item"),
    }
}

fn unannotated_item_error(span: proc_macro2::Span) -> SpecError {
    error_at(
        span,
        "unannotated item inside `#[nativeview_hybrid_spec]` would be discarded; annotate with `#[nv_hybrid_*]` or move outside the spec module",
    )
}

fn parse_item(
    item: &Item,
    file: &mut HybridFileSpec,
    ctx: &mut IncludeCtx<'_>,
) -> Result<(), SpecError> {
    let item_attrs = all_item_attrs(item);
    let (allowed, what) = markers_for(item);
    attrs::check_markers(item_attrs, allowed, what)?;
    match item {
        Item::Use(_) => {}
        Item::Const(c) => {
            let Some(marker) = attrs::find(&c.attrs, "nv_hybrid_const") else {
                return Err(unannotated_item_error(c.ident.span()));
            };
            Args::parse(marker, keys::NONE)?;
            file.consts.push(HybridConstSpec {
                name: ident(&c.ident)?,
                ty: convert_type(&c.ty)?,
                value: unsigned(&c.expr, "const value")?,
                hex: is_hex(&c.expr),
                doc: attrs::docs(&c.attrs),
            });
        }
        Item::Type(t) => {
            let alias_marker = attrs::find(&t.attrs, "nv_hybrid_alias");
            let handle_marker = attrs::find(&t.attrs, "nv_hybrid_handle");
            let (marker, is_handle_attr) = match (alias_marker, handle_marker) {
                (Some(a), Some(_)) => {
                    return Err(error_at(
                        attrs::span(a),
                        "type alias cannot carry both `#[nv_hybrid_alias]` and `#[nv_hybrid_handle]`",
                    ));
                }
                (Some(a), None) => (a, false),
                (None, Some(h)) => (h, true),
                (None, None) => return Err(unannotated_item_error(t.ident.span())),
            };
            let args = Args::parse(marker, if is_handle_attr { keys::HANDLE } else { keys::ALIAS })?;
            reject_generics(&t.generics)?;
            let target = convert_type(&t.ty)?;
            if is_handle_attr && target != crate::schema::HybridType::U64 {
                return Err(error_at(
                    t.ty.span(),
                    "`#[nv_hybrid_handle]` type aliases must target `u64`",
                ));
            }
            file.aliases.push(HybridAliasSpec {
                name: ident(&t.ident)?,
                target,
                close_method: args.string("close")?,
                doc: attrs::docs(&t.attrs),
            });
        }
        Item::Enum(e) => {
            let plain = attrs::find(&e.attrs, "nv_hybrid_enum");
            let tagged = attrs::find(&e.attrs, "nv_hybrid_tagged_enum");
            match (plain, tagged) {
                (Some(a), Some(_)) => {
                    return Err(error_at(
                        attrs::span(a),
                        "enum cannot carry both `#[nv_hybrid_enum]` and `#[nv_hybrid_tagged_enum]`",
                    ));
                }
                (Some(marker), None) => file.enums.push(parse_enum(e, marker)?),
                (None, Some(marker)) => file.tagged_enums.push(parse_tagged_enum(e, marker)?),
                (None, None) => return Err(unannotated_item_error(e.ident.span())),
            }
        }
        Item::Struct(s) => {
            let struct_marker = attrs::find(&s.attrs, "nv_hybrid_struct");
            let handle_marker = attrs::find(&s.attrs, "nv_hybrid_handle");
            match (struct_marker, handle_marker) {
                (Some(a), Some(_)) => {
                    return Err(error_at(
                        attrs::span(a),
                        "struct cannot carry both `#[nv_hybrid_struct]` and `#[nv_hybrid_handle]`",
                    ));
                }
                (None, Some(marker)) => {
                    reject_generics(&s.generics)?;
                    if !matches!(s.fields, syn::Fields::Unit) {
                        return Err(error_at(
                            s.fields.span(),
                            "`#[nv_hybrid_handle]` structs must be unit structs (e.g. `pub struct DbHandle;`)",
                        ));
                    }
                    let args = Args::parse(marker, keys::HANDLE)?;
                    file.aliases.push(HybridAliasSpec {
                        name: ident(&s.ident)?,
                        target: crate::schema::HybridType::U64,
                        close_method: args.string("close")?,
                        doc: attrs::docs(&s.attrs),
                    });
                }
                (Some(marker), None) => {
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
                (None, None) => return Err(unannotated_item_error(s.ident.span())),
            }
        }
        Item::Union(u) => {
            let Some(marker) = attrs::find(&u.attrs, "nv_hybrid_union") else {
                return Err(unannotated_item_error(u.ident.span()));
            };
            reject_generics(&u.generics)?;
            file.structs.push(parse_record(
                &u.ident,
                &u.attrs,
                marker,
                u.fields.named.iter(),
                true,
            )?);
        }
        Item::Fn(f) => {
            return Err(unannotated_item_error(f.sig.ident.span()));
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
            foreign_fn(&f, f.sig.abi.as_ref(), file)?;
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
                foreign_fn(f, Some(&m.abi), file)?;
            }
        }
        Item::Macro(m) if m.mac.path.is_ident("include") => {
            parse_include_item(m, file, ctx)?;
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

/// One `#[nv_hybrid_c_fn]` declaration; any other body-less function is an error.
fn foreign_fn(
    f: &ForeignItemFn,
    abi: Option<&syn::Abi>,
    file: &mut HybridFileSpec,
) -> Result<(), SpecError> {
    attrs::check_markers(&f.attrs, &["nv_hybrid_c_fn"], "a function")?;
    let Some(marker) = attrs::find(&f.attrs, "nv_hybrid_c_fn") else {
        return Err(error_at(
            f.sig.ident.span(),
            "body-less function without #[nv_hybrid_c_fn]",
        ));
    };
    Args::parse(marker, keys::NONE)?;
    file.c_functions
        .push(items::c_function(&f.sig, attrs::docs(&f.attrs), abi)?);
    Ok(())
}

/// Resolves `include!("relative/part.rs");` inside a `#[nativeview_hybrid_spec]` module.
fn parse_include_item(
    m: &syn::ItemMacro,
    file: &mut HybridFileSpec,
    ctx: &mut IncludeCtx<'_>,
) -> Result<(), SpecError> {
    let lit: syn::LitStr = syn::parse2(m.mac.tokens.clone()).map_err(|_| {
        error_at(
            m.span(),
            "`include!` in hybrid specs expects a single relative string literal path (e.g. `include!(\"schema/enums.rs\");`)",
        )
    })?;
    let rel = lit.value();
    let rel_path = Path::new(&rel);
    if rel.is_empty()
        || !rel.ends_with(".rs")
        || rel_path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(error_at(
            lit.span(),
            "hybrid spec `include!` path must be a relative `.rs` path within the spec directory without `..`",
        ));
    }
    let Some(base_dir) = ctx.base_dir else {
        return Err(error_at(
            lit.span(),
            "hybrid spec `include!` requires a file-backed spec parser (`parse_hybrid_rust_spec_file` or `parse_hybrid_mod_in`)",
        ));
    };
    let full_path = base_dir.join(rel_path);
    if !ctx.visited.insert(full_path.clone()) {
        return Err(error_at(
            lit.span(),
            format!("duplicate or cyclic hybrid spec `include!(\"{rel}\")`"),
        ));
    }
    let src = std::fs::read_to_string(&full_path)
        .map_err(|e| error_at(lit.span(), format!("failed to read `{rel}`: {e}")))?;
    let body = src.strip_prefix('\u{feff}').unwrap_or(&src);
    let ast: syn::File = syn::parse_str(body).map_err(|e| syn_error(&e, body))?;
    attrs::check_markers(&ast.attrs, &[], "an included hybrid spec file")?;
    ctx.included.push(rel);
    for item in &ast.items {
        parse_item(item, file, ctx)?;
    }
    Ok(())
}
