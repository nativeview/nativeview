//! `view! { ... }` proc-macro lowering powered by `nativeview-view-syntax`.

mod args;
mod control;
pub(crate) mod flat_tokens;
mod interp;
mod template;

use nativeview_view_syntax::{
    assign_anchors, parse_view_body, AnchorKey, ElementNode, TextLitNode, ViewArg, ViewBlock,
    ViewNode,
};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};

use self::args::{
    apply_named_args, build_element_path, is_static_named_arg, lower_named_arg_value, split_args,
    LoweredNamedArg,
};
use crate::anchors::resolve_view_site;
pub(crate) use flat_tokens::{make_ident, FlatTokens};

/// Accumulator for eager/reactive interpolation captures hoisted just outside a `LazyChildren`
/// closure so local non-`Copy` strings (`String`, `&str`) are borrowed instead of moved.
#[derive(Default)]
pub(crate) struct HoistCtx {
    pub(crate) captures: Vec<TokenStream>,
    pub(crate) next_slot: usize,
}

/// Expands `view!`. With `records` everything it makes keeps its place in the source.
pub(crate) fn expand_view(input: TokenStream, call_span: proc_macro::Span, records: bool) -> TokenStream {
    if input.is_empty() {
        return quote! { () };
    }
    let flat = FlatTokens::new(input, records);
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

    // `view! { {expr} }` is the expression, with its type.
    if let [ViewNode::Expr(e)] = block.children.as_slice()
        && e.attrs.is_empty()
    {
        let ts = flat.expr_tokens(&e.expr);
        return quote! { { #ts } };
    }
    match lower_block(&block, &flat, None) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

/// Lowers a `ViewBlock` into a single `View` expression: pure-static runs lower into a
/// `const StaticTemplate` + `ViewFn`, multi-child dynamic blocks lower into a direct `ViewFn`
/// (zero `Vec<AnyView>` or per-child `AnyView::new` boxing), and `#[cfg]`-attributed blocks fall
/// back to `AnyView::from_vec`.
pub(crate) fn lower_block(
    block: &ViewBlock,
    flat: &FlatTokens,
    mut hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    if let Some(ts) = template::try_lower_block_template(block, flat, hoist.as_deref_mut())? {
        return Ok(ts);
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
            if flat.records {
                let view = &flat.view_root;
                let span = flat.first_span(e.expr.span);
                let place = quote_spanned! { span => ::core::panic::Location::caller() };
                quote! { #view::origins::placed({ #ts }, #place) }
            } else {
                quote! { { #ts } }
            }
        }
        ViewNode::If(if_node) => control::lower_if(if_node, flat)?,
        ViewNode::Match(match_node) => control::lower_match(match_node, flat)?,
        ViewNode::For(for_node) => control::lower_for(for_node, flat)?,
    };

    Ok(maybe_wrap_anchor(node, expr, &flat.view_root))
}

pub(crate) fn maybe_wrap_anchor(node: &ViewNode, expr: TokenStream, view: &TokenStream) -> TokenStream {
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

/// Gives every token of a path the span of the element, so the recorded caller is the element and
/// not the `view!` around it.
fn at_span(path: TokenStream, span: proc_macro2::Span) -> TokenStream {
    path.into_iter()
        .map(|mut t| {
            t.set_span(span);
            t
        })
        .collect()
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
    let text = at_span(quote! { #view::Text }, span);
    let text = quote_spanned! { span => #text(#prop_expr) };
    if is_static {
        Ok(quote! {
            #view::__macro_support::tag_static(
                #text,
                #view::__macro_support::StaticTrue,
            )
        })
    } else {
        Ok(text)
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
    let at = flat.first_span(el.tag_span);
    let init_expr = if pos_args.is_empty() {
        quote_spanned! { at => #ctor_path::builder() }
    } else {
        quote_spanned! { at => #ctor_path::new(#(#pos_args),*) }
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
            let call = args::call(&arg.method, &arg.value);
            if attrs.is_empty() {
                stmts.push(quote! { let __nv_el = __nv_el #call; });
            } else {
                stmts.push(quote! {
                    #[allow(unused_mut)]
                    let mut __nv_el = __nv_el;
                    #(#attrs)*
                    { __nv_el = __nv_el #call; }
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
            args::call(&m, &v)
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
    let at = flat.first_span(el.tag_span);
    let text_fn = at_span(quote! { #view::Text }, at);
    let all_named_static = named_args.iter().all(is_static_named_arg);
    let can_witness = all_named_static
        && lowered_pos.len() <= 1
        && lowered_pos.iter().all(|(a, _)| a.is_empty());

    if can_witness {
        let Some((_, val)) = lowered_pos.into_iter().next() else {
            let applied = apply_named_args(quote_spanned! { at => #text_fn("") }, named_args)?;
            return Ok(quote! {
                #view::__macro_support::tag_static(#applied, #view::__macro_support::StaticTrue)
            });
        };
        let text = at_span(quote! { #view::__macro_support::text_with_witness }, at);
        let text = quote_spanned! { at => #text(#val) };
        let applied = apply_named_args(quote! { __nv_el }, named_args)?;
        return Ok(quote! {
            {
                let (__nv_el, __nv_tw) = #text;
                let __nv_el = #applied;
                #view::__macro_support::tag_static(__nv_el, __nv_tw)
            }
        });
    }

    let init_expr = if lowered_pos.is_empty() {
        quote_spanned! { at => #text_fn("") }
    } else {
        let args = lowered_pos.into_iter().map(|(attrs, val)| {
            quote! { #(#attrs)* #val }
        });
        quote_spanned! { at => #text_fn(#(#args),*) }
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
    let at = flat.first_span(el.tag_span);
    let init_expr = if pos_args.is_empty() {
        { let new = at_span(quote! { #view::LeafNode::new }, at); quote_spanned! { at => #new() } }
    } else {
        { let new = at_span(quote! { #view::LeafNode::new }, at); quote_spanned! { at => #new(#(#pos_args),*) } }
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
    let at = flat.first_span(el.tag_span);
    let init_expr = if pos_args.is_empty() {
        { let new = at_span(quote! { #view::Node::new }, at); quote_spanned! { at => #new() } }
    } else {
        { let new = at_span(quote! { #view::Node::new }, at); quote_spanned! { at => #new(#(#pos_args),*) } }
    };

    let children = el.children.as_ref().map_or(&[][..], |b| b.children.as_slice());
    let has_any_attrs = named_args.iter().any(|a| !a.attrs.is_empty())
        || children.iter().any(|c| !c.attrs().is_empty());

    if has_any_attrs {
        let mut stmts = Vec::with_capacity(named_args.len() + children.len());
        for arg in named_args {
            let attrs = arg.attrs;
            let call = args::call(&arg.method, &arg.value);
            stmts.push(quote! {
                #(#attrs)*
                { __nv_el = __nv_el #call; }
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
            args::call(&m, &v)
        });
        if children.is_empty() {
            Ok(quote! {
                #view::__macro_support::tag_static(
                    #init_expr #(#prop_chain)*,
                    #view::__macro_support::StaticTrue,
                )
            })
        } else {
            let children_view = template::lower_children_direct(children, flat, hoist)?;
            Ok(quote! {
                {
                    let __nv_node = #init_expr #(#prop_chain)*;
                    let __nv_children = #children_view;
                    let __nv_w = #view::__macro_support::view_witness(&__nv_children);
                    #view::__macro_support::tag_static(
                        #view::ViewFn::new(
                            move |__nv_cx: &mut #view::MountCx<'_>,
                                  __nv_target: &mut #view::ChildTarget<'_>| {
                                #view::__macro_support::mount_node_with_children(
                                    __nv_cx,
                                    __nv_target,
                                    __nv_node,
                                    move |__nv_cx, __nv_target| {
                                        #view::View::mount(__nv_children, __nv_cx, __nv_target);
                                    },
                                );
                            },
                        ),
                        __nv_w,
                    )
                }
            })
        }
    } else {
        let prop_chain = named_args.into_iter().map(|a| {
            let m = a.method;
            let v = a.value;
            args::call(&m, &v)
        });
        if children.is_empty() {
            Ok(quote! { #init_expr #(#prop_chain)* })
        } else {
            let children_view = template::lower_children_direct(children, flat, hoist)?;
            Ok(quote! {
                {
                    let __nv_node = #init_expr #(#prop_chain)*;
                    let __nv_children = #children_view;
                    #view::ViewFn::new(
                        move |__nv_cx: &mut #view::MountCx<'_>,
                              __nv_target: &mut #view::ChildTarget<'_>| {
                            #view::__macro_support::mount_node_with_children(
                                __nv_cx,
                                __nv_target,
                                __nv_node,
                                move |__nv_cx, __nv_target| {
                                    #view::View::mount(__nv_children, __nv_cx, __nv_target);
                                },
                            );
                        },
                    )
                }
            })
        }
    }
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
        for (ts, records) in cases.iter().flat_map(|ts| [(ts.clone(), false), (ts.clone(), true)]) {
            let flat = FlatTokens::new(ts, records);
            let block = parse_view_body(&flat.src).expect("valid view!");
            let lowered = lower_block(&block, &flat, None).expect("lowered").to_string();
            assert!(
                lowered.contains("__macro_support :: style :: tw !"),
                "expected `__macro_support::style::tw!` in: {lowered}"
            );
        }

        // Dynamic `class: expr` is NOT wrapped in `tw!`.
        let dyn_ts = quote! { Node(class: my_style_spec) };
        let flat = FlatTokens::new(dyn_ts, false);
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
            let flat = FlatTokens::new(ts, false);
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
