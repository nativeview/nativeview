//! `view! { ... }` proc-macro lowering powered by `nativeview-view-syntax`.

mod control;
pub(crate) mod flat_tokens;
mod interp;

use nativeview_view_syntax::{
    assign_anchors, parse_view_body, AnchorKey, ElementNode, TextLitNode, ViewArg, ViewBlock,
    ViewNode,
};
use proc_macro2::{Ident, TokenStream};
use quote::quote;

use crate::anchors::resolve_view_site;
pub(crate) use flat_tokens::{make_ident, FlatTokens};

/// Accumulator for eager/reactive interpolation captures hoisted just outside a `LazyChildren`
/// closure so local non-`Copy` strings (`String`, `&str`) are borrowed instead of moved.
#[derive(Default)]
pub(crate) struct HoistCtx {
    pub(crate) captures: Vec<TokenStream>,
    pub(crate) next_slot: usize,
}

pub(crate) fn expand_view(input: TokenStream, call_span: proc_macro::Span) -> TokenStream {
    if input.is_empty() {
        return quote! { () };
    }
    let flat = FlatTokens::from_stream(input);
    let mut block = match parse_view_body(&flat.src) {
        Ok(b) => b,
        Err(err) => {
            let span = flat.span_at_offset(err.offset);
            return syn::Error::new(span, err.to_string()).to_compile_error();
        }
    };

    if let Some(site) = resolve_view_site(call_span) {
        assign_anchors(&mut block, &site.rel_file, site.ordinal);
    }

    match lower_block(&block, &flat, None) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

/// Lowers a `ViewBlock` into a single `View` expression (0 children -> `()`, 1 child without
/// attributes -> child directly, >1 children or attributed children -> flat `AnyView::from_vec`
/// so multi-child blocks never monomorphize per-call-site `(T0, ..., Tn)` tuple vtables).
pub(crate) fn lower_block(
    block: &ViewBlock,
    flat: &FlatTokens,
    mut hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    if block.children.is_empty() {
        return Ok(quote! { () });
    }
    if block.children.len() == 1 && block.children[0].attrs().is_empty() {
        return lower_node(&block.children[0], flat, hoist);
    }
    let view = &flat.view_root;
    let count = block.children.len();
    let has_child_attrs = block.children.iter().any(|c| !c.attrs().is_empty());
    let mut pushes = Vec::with_capacity(count);
    for child in &block.children {
        let attrs = flat.attr_tokens(child.attrs());
        let child_hoist = if child.attrs().is_empty() {
            hoist.as_deref_mut()
        } else {
            None
        };
        let expr = lower_node(child, flat, child_hoist)?;
        if has_child_attrs {
            pushes.push(quote! {
                #(#attrs)*
                __nv_children.push(#view::AnyView::new(#expr));
            });
        } else {
            pushes.push(quote! {
                let __nv_child = #expr;
                let __nv_w = #view::__macro_support::and_witness(
                    __nv_w,
                    #view::__macro_support::view_witness(&__nv_child),
                );
                __nv_children.push(#view::AnyView::new(__nv_child));
            });
        }
    }
    if has_child_attrs {
        Ok(quote! {
            {
                let mut __nv_children = ::std::vec::Vec::with_capacity(#count);
                #(#pushes)*
                #view::AnyView::from_vec(__nv_children)
            }
        })
    } else {
        Ok(quote! {
            {
                let mut __nv_children = ::std::vec::Vec::with_capacity(#count);
                let __nv_w = #view::__macro_support::StaticTrue;
                #(#pushes)*
                #view::__macro_support::tag_static(#view::AnyView::from_vec(__nv_children), __nv_w)
            }
        })
    }
}

pub(crate) fn lower_node(
    node: &ViewNode,
    flat: &FlatTokens,
    hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    let hoist = if node.attrs().is_empty() { hoist } else { None };
    let expr = match node {
        ViewNode::Element(el) => lower_element(el, flat, hoist)?,
        ViewNode::TextLit(lit) => lower_text_lit(lit, flat, hoist)?,
        ViewNode::Expr(e) => {
            let ts = flat.expr_tokens(&e.expr);
            quote! { { #ts } }
        }
        ViewNode::If(if_node) => control::lower_if(if_node, flat)?,
        ViewNode::Match(match_node) => control::lower_match(match_node, flat)?,
        ViewNode::For(for_node) => control::lower_for(for_node, flat)?,
    };

    Ok(maybe_wrap_anchor(node, expr, &flat.view_root))
}

fn maybe_wrap_anchor(node: &ViewNode, expr: TokenStream, view: &TokenStream) -> TokenStream {
    if !node.is_direct_root_patchable() {
        return expr;
    }
    let anchor = node.anchor();
    if anchor == AnchorKey::NONE {
        return expr;
    }
    let raw = anchor.raw();
    quote! {
        {
            let __nv_view = #expr;
            #[cfg(debug_assertions)]
            {
                #view::AnchoredView::new(#raw, __nv_view)
            }
            #[cfg(not(debug_assertions))]
            {
                __nv_view
            }
        }
    }
}

fn lower_text_lit(
    lit: &TextLitNode,
    flat: &FlatTokens,
    hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    let view = &flat.view_root;
    let span = flat.first_span(lit.span);
    let is_static = matches!(lit.analysis, nativeview_view_syntax::StringAnalysis::Static(_));
    let prop_expr = interp::lower_string_analysis(&lit.analysis, span, hoist, view)?;
    if is_static {
        Ok(quote! {
            #view::__macro_support::tag_static(
                #view::Text(#prop_expr),
                #view::__macro_support::StaticTrue,
            )
        })
    } else {
        Ok(quote! { #view::Text(#prop_expr) })
    }
}

fn lower_element(
    el: &ElementNode,
    flat: &FlatTokens,
    hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    let is_unqualified = !el.is_path_qualified();
    let tag = el.tag_name();

    if is_unqualified && tag == "Text" {
        return lower_text_element(el, flat, hoist);
    }
    if is_unqualified && tag == "LeafNode" {
        return lower_leaf_element(el, flat);
    }
    if is_unqualified && tag == "Node" {
        return lower_node_element(el, flat, hoist);
    }

    // Component or path-qualified element:
    // - With positional args: `Path::<Generics>::new(pos...).named(val)...`
    // - Without positional args: `Path::<Generics>::builder().named(val)...` (supports required
    //   props via named arguments on `#[component]` typestate builders!).
    let ctor_path = build_element_path(el, flat);
    let (pos_args, named_args) = split_args(el.args.as_deref(), flat)?;
    let init_expr = if pos_args.is_empty() {
        quote! { #ctor_path::builder() }
    } else {
        quote! { #ctor_path::new(#(#pos_args),*) }
    };

    let view = &flat.view_root;
    let has_named_attrs = named_args.iter().any(|a| !a.attrs.is_empty());
    let children_call = match el.children.as_ref() {
        Some(block) => {
            if let Some(outer_hoist) = hoist {
                let body = lower_block(block, flat, Some(outer_hoist))?;
                Some(quote! {
                    #view::LazyChildren::new(move || #body)
                })
            } else {
                let mut local_hoist = HoistCtx::default();
                let body = lower_block(block, flat, Some(&mut local_hoist))?;
                if local_hoist.captures.is_empty() {
                    Some(quote! {
                        #view::LazyChildren::new(move || #body)
                    })
                } else {
                    let captures = local_hoist.captures;
                    Some(quote! {
                        {
                            #[allow(unused_imports)]
                            use #view::__macro_support::EagerInterpCapture as _;
                            #(#captures)*
                            #view::LazyChildren::new(move || #body)
                        }
                    })
                }
            }
        }
        None => None,
    };

    if has_named_attrs {
        let mut stmts = Vec::with_capacity(named_args.len() + 1);
        for arg in named_args {
            let attrs = arg.attrs;
            let method = arg.method;
            let value = arg.value;
            if attrs.is_empty() {
                stmts.push(quote! { let __nv_el = __nv_el.#method(#value); });
            } else {
                stmts.push(quote! {
                    #[allow(unused_mut)]
                    let mut __nv_el = __nv_el;
                    #(#attrs)*
                    { __nv_el = __nv_el.#method(#value); }
                });
            }
        }
        if let Some(children) = children_call {
            stmts.push(quote! { let __nv_el = __nv_el.children(#children); });
        }
        Ok(quote! {
            {
                let __nv_el = #init_expr;
                #(#stmts)*
                __nv_el
            }
        })
    } else {
        let chain = named_args.into_iter().map(|a| {
            let m = a.method;
            let v = a.value;
            quote! { .#m(#v) }
        });
        let children_chain = children_call.map(|c| quote! { .children(#c) });
        Ok(quote! { #init_expr #(#chain)* #children_chain })
    }
}

fn lower_text_element(
    el: &ElementNode,
    flat: &FlatTokens,
    mut hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    if let Some(ref ch) = el.children
        && !ch.children.is_empty()
    {
        return Err(syn::Error::new(
            flat.first_span(ch.span),
            "`Text` is a leaf element and cannot have `{ ... }` children",
        ));
    }

    let raw_args = el.args.as_deref().unwrap_or(&[]);
    let pos_count = raw_args
        .iter()
        .filter(|a| matches!(a, ViewArg::Positional { .. }))
        .count();

    let mut lowered_pos: Vec<(Vec<TokenStream>, TokenStream)> = Vec::with_capacity(pos_count);
    let mut named_args: Vec<LoweredNamedArg> = Vec::new();
    let mut saw_unattributed_pos = false;

    for (idx, arg) in raw_args.iter().enumerate() {
        match arg {
            ViewArg::Positional { attrs, value } => {
                let attr_ts = flat.attr_tokens(attrs);
                if attr_ts.is_empty() {
                    saw_unattributed_pos = true;
                }
                let span = flat.first_span(value.span);
                let allow_hoist = attr_ts.is_empty() && pos_count == 1;
                let expr_hoist = if allow_hoist {
                    hoist.as_deref_mut()
                } else {
                    None
                };
                let val_ts = if idx == 0
                    && let Some(ref analysis) = el.text_arg
                {
                    interp::lower_string_analysis(analysis, span, expr_hoist, &flat.view_root)?
                } else if let Some(analysis) = arg
                    .analyze_string_literal()
                    .map_err(|e| syn::Error::new(span, e.to_string()))?
                {
                    interp::lower_string_analysis(&analysis, span, expr_hoist, &flat.view_root)?
                } else {
                    flat.expr_tokens(value)
                };
                lowered_pos.push((attr_ts, val_ts));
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
                named_args.push(LoweredNamedArg {
                    attrs: attr_ts,
                    method,
                    value: val_ts,
                });
            }
        }
    }

    if lowered_pos.len() > 1 && saw_unattributed_pos {
        return Err(syn::Error::new(
            flat.first_span(el.span),
            "`Text(...)` accepts at most one positional content argument",
        ));
    }

    let view = &flat.view_root;
    let all_named_static = named_args.iter().all(is_static_named_arg);
    let can_witness = all_named_static
        && lowered_pos.len() <= 1
        && lowered_pos.iter().all(|(a, _)| a.is_empty());

    if can_witness {
        if lowered_pos.is_empty() {
            let applied = apply_named_args(quote! { #view::Text("") }, named_args)?;
            return Ok(quote! {
                #view::__macro_support::tag_static(#applied, #view::__macro_support::StaticTrue)
            });
        }
        let (_, val) = lowered_pos.into_iter().next().unwrap();
        let applied = apply_named_args(quote! { __nv_el }, named_args)?;
        return Ok(quote! {
            {
                let (__nv_el, __nv_tw) = #view::__macro_support::text_with_witness(#val);
                let __nv_el = #applied;
                #view::__macro_support::tag_static(__nv_el, __nv_tw)
            }
        });
    }

    let init_expr = if lowered_pos.is_empty() {
        quote! { #view::Text("") }
    } else {
        let args = lowered_pos.into_iter().map(|(attrs, val)| {
            quote! { #(#attrs)* #val }
        });
        quote! { #view::Text(#(#args),*) }
    };
    apply_named_args(init_expr, named_args)
}

fn lower_leaf_element(el: &ElementNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    if let Some(ref ch) = el.children
        && !ch.children.is_empty()
    {
        return Err(syn::Error::new(
            flat.first_span(ch.span),
            "`LeafNode` cannot have `{ ... }` children",
        ));
    }
    let view = &flat.view_root;
    let (pos_args, named_args) = split_args(el.args.as_deref(), flat)?;
    let is_static = pos_args.is_empty() && named_args.iter().all(is_static_named_arg);
    let init_expr = if pos_args.is_empty() {
        quote! { #view::LeafNode::new() }
    } else {
        quote! { #view::LeafNode::new(#(#pos_args),*) }
    };
    let applied = apply_named_args(init_expr, named_args)?;
    if is_static {
        Ok(quote! {
            #view::__macro_support::tag_static(#applied, #view::__macro_support::StaticTrue)
        })
    } else {
        Ok(applied)
    }
}

fn lower_node_element(
    el: &ElementNode,
    flat: &FlatTokens,
    mut hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    let view = &flat.view_root;
    let (pos_args, named_args) = split_args(el.args.as_deref(), flat)?;
    let init_expr = if pos_args.is_empty() {
        quote! { #view::Node::new() }
    } else {
        quote! { #view::Node::new(#(#pos_args),*) }
    };

    let children = el.children.as_ref().map_or(&[][..], |b| b.children.as_slice());
    let has_any_attrs = named_args.iter().any(|a| !a.attrs.is_empty())
        || children.iter().any(|c| !c.attrs().is_empty());

    if has_any_attrs {
        let mut stmts = Vec::with_capacity(named_args.len() + children.len());
        for arg in named_args {
            let attrs = arg.attrs;
            let method = arg.method;
            let value = arg.value;
            stmts.push(quote! {
                #(#attrs)*
                { __nv_el = __nv_el.#method(#value); }
            });
        }
        for child in children {
            let attrs = flat.attr_tokens(child.attrs());
            let child_hoist = if child.attrs().is_empty() {
                hoist.as_deref_mut()
            } else {
                None
            };
            let child_expr = lower_node(child, flat, child_hoist)?;
            stmts.push(quote! {
                #(#attrs)*
                { __nv_el = __nv_el.child(#child_expr); }
            });
        }
        Ok(quote! {
            {
                #[allow(unused_mut)]
                let mut __nv_el = #init_expr;
                #(#stmts)*
                __nv_el
            }
        })
    } else if pos_args.is_empty() && named_args.iter().all(is_static_named_arg) {
        let prop_chain = named_args.into_iter().map(|a| {
            let m = a.method;
            let v = a.value;
            quote! { .#m(#v) }
        });
        if children.is_empty() {
            Ok(quote! {
                #view::__macro_support::tag_static(
                    #init_expr #(#prop_chain)*,
                    #view::__macro_support::StaticTrue,
                )
            })
        } else {
            let mut child_stmts = Vec::with_capacity(children.len());
            let mut child_calls = Vec::with_capacity(children.len());
            for (idx, child) in children.iter().enumerate() {
                let child_expr = lower_node(child, flat, hoist.as_deref_mut())?;
                let child_ident = quote::format_ident!("__nv_c{}", idx);
                child_stmts.push(quote! {
                    let #child_ident = #child_expr;
                    let __nv_w = #view::__macro_support::and_witness(
                        __nv_w,
                        #view::__macro_support::view_witness(&#child_ident),
                    );
                });
                child_calls.push(quote! { .child(#child_ident) });
            }
            Ok(quote! {
                {
                    let __nv_w = #view::__macro_support::StaticTrue;
                    #(#child_stmts)*
                    #view::__macro_support::tag_static(
                        #init_expr #(#prop_chain)* #(#child_calls)*,
                        __nv_w,
                    )
                }
            })
        }
    } else {
        let prop_chain = named_args.into_iter().map(|a| {
            let m = a.method;
            let v = a.value;
            quote! { .#m(#v) }
        });
        let mut child_chain = Vec::with_capacity(children.len());
        for child in children {
            let child_expr = lower_node(child, flat, hoist.as_deref_mut())?;
            child_chain.push(quote! { .child(#child_expr) });
        }
        Ok(quote! { #init_expr #(#prop_chain)* #(#child_chain)* })
    }
}

struct LoweredNamedArg {
    attrs: Vec<TokenStream>,
    method: Ident,
    value: TokenStream,
}

/// Returns `true` iff `arg` is a statically pure property setter on `Node` / `LeafNode` / `Text`
/// (never an event listener `on_*`, ref, conditional modifier, or reactive expression).
fn is_static_named_arg(arg: &LoweredNamedArg) -> bool {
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

fn split_args(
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
fn lower_named_arg_value(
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

fn apply_named_args(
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
            quote! {
                #(#attrs)*
                { __nv_el = __nv_el.#m(#v); }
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
            quote! { .#m(#v) }
        });
        Ok(quote! { #init_expr #(#chain)* })
    }
}

fn build_element_path(el: &ElementNode, flat: &FlatTokens) -> TokenStream {
    let span = flat.first_span(el.tag_span);
    let leading = el.leading_colon.then(|| quote! { :: });
    let segments: Vec<Ident> = el
        .path_segments
        .iter()
        .map(|seg| make_ident(seg, span))
        .collect();
    let generics = el.generics.as_ref().map(|g| {
        let g_ts = flat.expr_tokens(g);
        quote! { :: #g_ts }
    });
    quote! { #leading #(#segments)::* #generics }
}

#[cfg(test)]
mod class_sugar_tests {
    use super::*;

    #[test]
    fn lowers_class_literal_to_tw_on_node_leaf_text_and_components() {
        let cases = [
            quote! { Node(class: "flex-row p-4") { Text("hi", class: "text-sm") } },
            quote! { LeafNode(class: "w-full h-[32px]") },
            quote! { MyComp(class: "bg-primary") },
        ];
        for ts in cases {
            let flat = FlatTokens::from_stream(ts);
            let block = parse_view_body(&flat.src).expect("valid view!");
            let lowered = lower_block(&block, &flat, None).expect("lowered").to_string();
            assert!(
                lowered.contains("__macro_support :: style :: tw !"),
                "expected `__macro_support::style::tw!` in: {lowered}"
            );
        }

        // Dynamic `class: expr` is NOT wrapped in `tw!`.
        let dyn_ts = quote! { Node(class: my_style_spec) };
        let flat = FlatTokens::from_stream(dyn_ts);
        let block = parse_view_body(&flat.src).expect("valid view!");
        let lowered = lower_block(&block, &flat, None).expect("lowered").to_string();
        assert!(
            lowered.contains(". class (my_style_spec)") && !lowered.contains("tw !"),
            "dynamic class expr must pass through untouched: {lowered}"
        );

        // Interpolated `class: "p-4 {dynamic}"` MUST produce a compile error instead of passing
        // raw `{dynamic}` to `tw!`.
        let interp_cases = [
            quote! { Node(class: "p-4 {dynamic}") },
            quote! { Text("hi", class: "text-sm {extra}") },
            quote! { Button(class: "w-full {extra}") },
            quote! { Node(class: "p-4 {unclosed") },
        ];
        for ts in interp_cases {
            let flat = FlatTokens::from_stream(ts);
            let block = parse_view_body(&flat.src).expect("valid view! syntax");
            let err = lower_block(&block, &flat, None)
                .expect_err("interpolated class string must error")
                .to_string();
            assert!(
                err.contains("do not support `{expr}` interpolation")
                    || err.contains("cannot contain `{` or `}`"),
                "unexpected error message: {err}"
            );
        }
    }
}
