//! Procedural attribute macro `#[nve_hybrid_spec(namespace = "...")]` expanding inline
//! Direct-FFI / Hybrid FFI Rust specification modules directly via [`nve_hybrid_spec`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

extern crate proc_macro;

use proc_macro::{Group, LexError, Span, TokenStream, TokenTree};
use syn::{AttrStyle, Attribute, Expr, ItemMod, Lit, Meta, Visibility};

/// Expands an inline Hybrid / Direct-FFI specification module into its Rust bindings.
///
/// Example:
///
/// ```ignore
/// #[nve_hybrid_macros::nve_hybrid_spec(namespace = "clipboard")]
/// pub mod ffi {
///     #[nve_hybrid_module(name = "Clipboard", binding = "direct", impl = "host")]
///     pub trait ClipboardSpec {
///         fn read_text(&self) -> Result<Option<String>, NveModStatus>;
///     }
/// }
/// ```
#[proc_macro_attribute]
pub fn nve_hybrid_spec(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item_mod = match syn::parse::<ItemMod>(item) {
        Ok(m) => m,
        Err(err) => return err.into_compile_error().into(),
    };

    let spec = match nve_hybrid_spec::parse_hybrid_mod(attr.into(), &item_mod) {
        Ok(s) => s,
        Err(err) => {
            let span = err.span().unwrap_or_else(|| item_mod.ident.span());
            return syn::Error::new(span, err.message())
                .into_compile_error()
                .into();
        }
    };

    let body = match nve_hybrid_spec::generate_hybrid_rust_body(&spec) {
        Ok(b) => b,
        Err(err) => {
            let span = err.span().unwrap_or_else(|| item_mod.ident.span());
            return syn::Error::new(span, err.message())
                .into_compile_error()
                .into();
        }
    };

    let doc_attrs = format_outer_doc_attrs(&item_mod.attrs);
    let vis = format_visibility(&item_mod.vis);
    let ident = item_mod.ident.to_string();
    let wrapped = nve_hybrid_spec::wrap_rust_module(&doc_attrs, &vis, &ident, &body);

    match parse_at_call_site(&wrapped) {
        Ok(ts) => ts,
        Err(err) => syn::Error::new(
            item_mod.ident.span(),
            format!("nve_hybrid_spec emit lex error: {err}"),
        )
        .into_compile_error()
        .into(),
    }
}

fn format_outer_doc_attrs(attrs: &[Attribute]) -> String {
    let mut out = String::new();
    for attr in attrs {
        if !matches!(attr.style, AttrStyle::Outer) || !attr.path().is_ident("doc") {
            continue;
        }
        if let Meta::NameValue(nv) = &attr.meta
            && let Expr::Lit(syn::ExprLit {
                lit: Lit::Str(s), ..
            }) = &nv.value
        {
            out.push_str("#[doc = ");
            out.push_str(&format!("{:?}", s.value()));
            out.push_str("]\n");
        }
    }
    out
}

fn format_visibility(vis: &Visibility) -> String {
    match vis {
        Visibility::Public(_) => "pub ".to_owned(),
        Visibility::Inherited => String::new(),
        Visibility::Restricted(r) => {
            let mut path = String::new();
            if r.path.leading_colon.is_some() {
                path.push_str("::");
            }
            for (i, seg) in r.path.segments.iter().enumerate() {
                if i > 0 {
                    path.push_str("::");
                }
                path.push_str(&seg.ident.to_string());
            }
            if r.in_token.is_some() {
                format!("pub(in {path}) ")
            } else {
                format!("pub({path}) ")
            }
        }
    }
}

/// Parses emitted source and pins every token to [`Span::call_site()`] so `rust-analyzer` never
/// panics on `codeLens/resolve` (`docs/UPSTREAM.md`, `rust-analyzer#22482`).
fn parse_at_call_site(src: &str) -> Result<TokenStream, LexError> {
    let parsed: TokenStream = src.parse()?;
    Ok(pin_stream_to_call_site(parsed))
}

fn pin_stream_to_call_site(stream: TokenStream) -> TokenStream {
    let site = Span::call_site();
    let mut out = Vec::new();
    for tt in stream {
        let mut pinned = match tt {
            TokenTree::Group(g) => {
                TokenTree::Group(Group::new(g.delimiter(), pin_stream_to_call_site(g.stream())))
            }
            other => other,
        };
        pinned.set_span(site);
        out.push(pinned);
    }
    out.into_iter().collect()
}
