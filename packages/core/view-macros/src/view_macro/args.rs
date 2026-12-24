//! Argument splitting, `class: "..."` compile-time `tw!(...)` lowering, and static-purity
//! checks for `view!` element arguments.

use nativeview_view_syntax::{ElementNode, ViewArg};
use proc_macro2::{Ident, TokenStream};
use quote::{quote, quote_spanned};

use super::{make_ident, FlatTokens};

pub(crate) struct LoweredNamedArg {
    pub(crate) attrs: Vec<TokenStream>,
    pub(crate) method: Ident,
    pub(crate) value: TokenStream,
}

/// Returns `true` iff `arg` is a statically pure property setter on `Node` / `LeafNode` / `Text`
/// (never an event listener `on_*`, ref, conditional modifier, or reactive expression).
pub(crate) fn is_static_named_arg(arg: &LoweredNamedArg) -> bool {
    if !arg.attrs.is_empty() {
        return false;
    }
    let name = arg.method.to_string();
    if name.starts_with("on_")
        || matches!(
            name.as_str(),
            "with"
                | "with_fn"
                | "when"
                | "when_table"
                | "node_ref"
                | "ref_"
                | "global_key_target"
                | "scroll_props"
                | "drag_props"
                | "style_opt"
                | "class_opt"
        )
    {
        return false;
    }
    syn::parse2::<syn::Expr>(arg.value.clone())
        .map(|expr| is_static_value_expr(&expr))
        .unwrap_or(false)
}

fn is_static_value_expr(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Lit(_) => true,
        syn::Expr::Paren(p) => is_static_value_expr(&p.expr),
        syn::Expr::Group(g) => is_static_value_expr(&g.expr),
        syn::Expr::Unary(u) => {
            matches!(u.op, syn::UnOp::Neg(_) | syn::UnOp::Not(_)) && is_static_value_expr(&u.expr)
        }
        syn::Expr::Macro(m) => m
            .mac
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "tw"),
        syn::Expr::Path(p) => p.qself.is_none() && p.path.segments.len() >= 2,
        syn::Expr::Tuple(t) => t.elems.iter().all(is_static_value_expr),
        syn::Expr::Call(c) => {
            let callee_ok = match &*c.func {
                syn::Expr::Path(p) => p.qself.is_none() && p.path.segments.len() >= 2,
                _ => false,
            };
            callee_ok && c.args.iter().all(is_static_value_expr)
        }
        syn::Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            !matches!(
                m.as_str(),
                "get" | "try_get" | "read" | "try_read" | "with" | "with_view" | "borrow"
            ) && is_static_value_expr(&mc.receiver)
                && mc.args.iter().all(is_static_value_expr)
        }
        _ => false,
    }
}

pub(crate) fn split_args(
    args: Option<&[ViewArg]>,
    flat: &FlatTokens,
) -> syn::Result<(Vec<TokenStream>, Vec<LoweredNamedArg>)> {
    let mut pos = Vec::new();
    let mut named = Vec::new();
    let Some(args) = args else {
        return Ok((pos, named));
    };
    for arg in args {
        match arg {
            ViewArg::Positional { attrs, value } => {
                let attr_ts = flat.attr_tokens(attrs);
                let val_ts = flat.expr_tokens(value);
                pos.push(quote! { #(#attr_ts)* #val_ts });
            }
            ViewArg::Named {
                attrs,
                name,
                name_span,
                value,
            } => {
                let attr_ts = flat.attr_tokens(attrs);
                let method = make_ident(name, flat.first_span(*name_span));
                let val_ts = lower_named_arg_value(name, flat.expr_tokens(value), &flat.view_root)?;
                named.push(LoweredNamedArg {
                    attrs: attr_ts,
                    method,
                    value: val_ts,
                });
            }
        }
    }
    Ok((pos, named))
}

/// Compiles string-literal `class: "..."` named args into `#view::__macro_support::style::tw!(...)`
/// while rejecting `{expr}` string interpolation and forwarding dynamic `class: expr` arguments
/// untouched.
pub(crate) fn lower_named_arg_value(
    name: &str,
    val_ts: TokenStream,
    view: &TokenStream,
) -> syn::Result<TokenStream> {
    if name == "class"
        && let Ok(lit) = syn::parse2::<syn::LitStr>(val_ts.clone())
    {
        return match nativeview_view_syntax::analyze_unescaped_template(&lit.value()) {
            Ok(nativeview_view_syntax::StringAnalysis::Static(_)) => {
                Ok(quote! { #view::__macro_support::style::tw!(#lit) })
            }
            Ok(nativeview_view_syntax::StringAnalysis::Dynamic(_)) => Err(syn::Error::new(
                lit.span(),
                "`class: \"...\"` string literals are compiled at build time and do not support `{expr}` interpolation; compose dynamic styles with a tuple instead, e.g. `class: (tw!(\"p-4\"), dynamic)`",
            )),
            Err(_) => Err(syn::Error::new(
                lit.span(),
                "`class: \"...\"` string literals are compiled at build time and cannot contain `{` or `}` interpolation braces; compose dynamic styles with a tuple instead, e.g. `class: (tw!(\"p-4\"), dynamic)`",
            )),
        };
    }
    Ok(val_ts)
}

/// `.method(value)`, standing where the name of the argument stands.
pub(crate) fn call(method: &Ident, value: &TokenStream) -> TokenStream {
    quote_spanned! { method.span() => .#method(#value) }
}

pub(crate) fn apply_named_args(
    init_expr: TokenStream,
    named_args: Vec<LoweredNamedArg>,
) -> syn::Result<TokenStream> {
    if named_args.is_empty() {
        return Ok(init_expr);
    }
    if named_args.iter().any(|a| !a.attrs.is_empty()) {
        let stmts = named_args.into_iter().map(|a| {
            let attrs = a.attrs;
            let m = a.method;
            let v = a.value;
            let call = call(&m, &v);
            quote! {
                #(#attrs)*
                { __nv_el = __nv_el #call; }
            }
        });
        Ok(quote! {
            {
                #[allow(unused_mut)]
                let mut __nv_el = #init_expr;
                #(#stmts)*
                __nv_el
            }
        })
    } else {
        let chain = named_args.into_iter().map(|a| {
            let m = a.method;
            let v = a.value;
            call(&m, &v)
        });
        Ok(quote! { #init_expr #(#chain)* })
    }
}

pub(crate) fn build_element_path(el: &ElementNode, flat: &FlatTokens) -> TokenStream {
    let span = flat.first_span(el.tag_span);
    let leading = el.leading_colon.then(|| quote_spanned! { span => :: });
    let segments: Vec<Ident> = el
        .path_segments
        .iter()
        .map(|seg| make_ident(seg, span))
        .collect();
    let generics = el.generics.as_ref().map(|g| {
        let g_ts = flat.expr_tokens(g);
        quote_spanned! { span => :: #g_ts }
    });
    quote_spanned! { span => #leading #(#segments)::* #generics }
}
