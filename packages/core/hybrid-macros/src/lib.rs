//! Procedural attribute macro `#[nativeview_hybrid_spec(namespace = "...")]` expanding inline
//! Direct-FFI / Hybrid FFI Rust specification modules directly via [`nativeview_hybrid_spec`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

extern crate proc_macro;

use proc_macro::{Group, LexError, Span, TokenStream, TokenTree};
use syn::{AttrStyle, Attribute, Expr, ItemMod, Lit, MacroDelimiter, Meta, Visibility};

/// Expands an inline Hybrid / Direct-FFI specification module into its Rust bindings.
///
/// Example:
///
/// ```ignore
/// #[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "clipboard")]
/// pub mod ffi {
///     #[nv_hybrid_module(name = "Clipboard", binding = "direct", impl = "host")]
///     pub trait ClipboardSpec {
///         fn read_text(&self) -> Result<Option<String>, NvModStatus>;
///     }
/// }
/// ```
#[proc_macro_attribute]
pub fn nativeview_hybrid_spec(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item_mod = match syn::parse::<ItemMod>(item) {
        Ok(m) => m,
        Err(err) => return err.into_compile_error().into(),
    };

    let spec = match nativeview_hybrid_spec::parse_hybrid_mod(attr.into(), &item_mod) {
        Ok(s) => s,
        Err(err) => {
            let span = err.span().unwrap_or_else(|| item_mod.ident.span());
            return syn::Error::new(span, err.message())
                .into_compile_error()
                .into();
        }
    };

    let body = match nativeview_hybrid_spec::generate_hybrid_rust_body_validated(&spec) {
        Ok(b) => b,
        Err(err) => {
            let span = err.span().unwrap_or_else(|| item_mod.ident.span());
            return syn::Error::new(span, err.message())
                .into_compile_error()
                .into();
        }
    };

    let (outer_attrs, inner_attrs) = format_module_attrs(&item_mod.attrs);
    let vis = format_visibility(&item_mod.vis);
    let ident = item_mod.ident.to_string();
    let full_body = if inner_attrs.is_empty() {
        body
    } else {
        format!("{inner_attrs}{body}")
    };
    let wrapped = nativeview_hybrid_spec::wrap_rust_module(&outer_attrs, &vis, &ident, &full_body);

    match parse_at_call_site(&wrapped) {
        Ok(ts) => ts,
        Err(err) => syn::Error::new(
            item_mod.ident.span(),
            format!("nativeview_hybrid_spec emit lex error: {err}"),
        )
        .into_compile_error()
        .into(),
    }
}

fn format_module_attrs(attrs: &[Attribute]) -> (String, String) {
    let mut outer = String::new();
    let mut inner = String::new();
    for attr in attrs {
        let Some(ident) = attr.path().get_ident() else {
            continue;
        };
        if !nativeview_hybrid_spec::SAFE_MODULE_ATTRS
            .iter()
            .any(|allowed| ident == *allowed)
        {
            continue;
        }
        let (target, prefix) = match attr.style {
            AttrStyle::Outer => (&mut outer, "#["),
            AttrStyle::Inner(_) => (&mut inner, "#!["),
        };
        let name = ident.to_string();
        match &attr.meta {
            Meta::Path(_) => {
                target.push_str(prefix);
                target.push_str(&name);
                target.push_str("]\n");
            }
            Meta::List(list) => {
                let (open, close) = match list.delimiter {
                    MacroDelimiter::Paren(_) => ("(", ")"),
                    MacroDelimiter::Bracket(_) => ("[", "]"),
                    MacroDelimiter::Brace(_) => ("{", "}"),
                };
                target.push_str(prefix);
                target.push_str(&name);
                target.push_str(open);
                target.push_str(&list.tokens.to_string());
                target.push_str(close);
                target.push_str("]\n");
            }
            Meta::NameValue(nv) => {
                if let Expr::Lit(syn::ExprLit {
                    lit: Lit::Str(s), ..
                }) = &nv.value
                {
                    target.push_str(prefix);
                    target.push_str(&name);
                    target.push_str(" = ");
                    target.push_str(&format!("{:?}", s.value()));
                    target.push_str("]\n");
                }
            }
        }
    }
    (outer, inner)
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
    stream
        .into_iter()
        .map(|tt| {
            let mut pinned = match tt {
                TokenTree::Group(g) => TokenTree::Group(Group::new(
                    g.delimiter(),
                    pin_stream_to_call_site(g.stream()),
                )),
                other => other,
            };
            pinned.set_span(site);
            pinned
        })
        .collect()
}
