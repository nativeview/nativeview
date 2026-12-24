//! Direct-to-`NodeStore` `StaticTemplate` and `ViewFn` lowering for `view!`.
//!
//! Pure-static `Node`, `LeafNode`, `Text`, and `TextLit` runs (zero args or literal `class: "..."`)
//! lower into a `const StaticTemplate` table in `.rodata` executed by a single non-generic
//! `mount_template` interpreter. Dynamic children (components, control flow, reactive text,
//! configured nodes) lower into stack-bound dynamic slots or `mount_node_with_children`,
//! eliminating intermediate `SmallVec<[AnyView; 4]>`, `Vec<AnyView>`, and per-child `AnyView::new`
//! boxing while preserving eager expression evaluation (so non-`'static` borrows like `&str` work
//! identically).

use nativeview_view_syntax::{
    analyze_unescaped_template, ByteSpan, ElementNode, StringAnalysis, ViewArg, ViewBlock, ViewNode,
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};

use super::{lower_node, FlatTokens, HoistCtx};

/// Accumulator building one `const StaticTemplate` + its eagerly-evaluated dynamic slot expressions.
struct TemplateBuilder<'a> {
    flat: &'a FlatTokens,
    ops: Vec<TokenStream>,
    texts: Vec<TokenStream>,
    styles: Vec<TokenStream>,
    anchors: Vec<u64>,
    places: Vec<TokenStream>,
    slots: Vec<TokenStream>,
    has_static_op: bool,
}

impl<'a> TemplateBuilder<'a> {
    fn new(flat: &'a FlatTokens) -> Self {
        Self {
            flat,
            ops: Vec::new(),
            texts: Vec::new(),
            styles: Vec::new(),
            anchors: Vec::new(),
            places: Vec::new(),
            slots: Vec::new(),
            has_static_op: false,
        }
    }

    /// Emits what belongs to the static node that comes next: its hot-reload anchor and its place.
    fn announce(&mut self, node: &ViewNode, span: ByteSpan) {
        if node.is_direct_root_patchable()
            && node.anchor() != nativeview_view_syntax::AnchorKey::NONE
        {
            let view = &self.flat.view_root;
            let idx = self.anchors.len() as u16;
            self.anchors.push(node.anchor().raw());
            self.ops.push(quote! {
                #[cfg(debug_assertions)]
                #view::__macro_support::StaticOp::Anchor(#idx)
            });
        }
        if self.flat.records {
            let view = &self.flat.view_root;
            let idx = self.places.len() as u16;
            let span = self.flat.first_span(span);
            self.places.push(quote_spanned! { span => ::core::panic::Location::caller() });
            self.ops.push(quote! { #view::__macro_support::StaticOp::Place(#idx) });
        }
    }

    fn push_text(&mut self, lit: syn::LitStr) -> u16 {
        let idx = self.texts.len() as u16;
        self.texts.push(quote! { #lit });
        idx
    }

    fn push_style(&mut self, lit: syn::LitStr) -> u16 {
        let view = &self.flat.view_root;
        let idx = self.styles.len() as u16;
        self.styles.push(quote! {
            || #view::__macro_support::style::IntoStyleSpec::into_style_spec(
                #view::__macro_support::style::tw!(#lit)
            )
        });
        idx
    }

    fn push_slot(&mut self, expr: TokenStream) {
        let view = &self.flat.view_root;
        let idx = self.slots.len() as u16;
        self.slots.push(expr);
        self.ops
            .push(quote! { #view::__macro_support::StaticOp::Slot(#idx) });
    }

    fn visit_node(
        &mut self,
        node: &ViewNode,
        hoist: Option<&mut HoistCtx>,
    ) -> syn::Result<()> {
        let view = &self.flat.view_root;
        let no_style = quote! { #view::__macro_support::NO_STYLE };

        // Nodes with outer attrs stay as dynamic slots.
        if !node.attrs().is_empty() {
            let expr = lower_node(node, self.flat, hoist)?;
            self.push_slot(expr);
            return Ok(());
        }

        match node {
            ViewNode::TextLit(lit) => {
                if let StringAnalysis::Static(ref s) = lit.analysis {
                    let span = self.flat.first_span(lit.span);
                    let t_idx = self.push_text(syn::LitStr::new(s, span));
                    self.announce(node, lit.span);
                    self.ops
                        .push(quote! { #view::__macro_support::StaticOp::Text(#t_idx, #no_style) });
                    self.has_static_op = true;
                    return Ok(());
                }
            }
            ViewNode::Element(el) if !el.is_path_qualified() => {
                let tag = el.tag_name();
                if tag == "Text"
                    && let Some((text_lit, class_lit)) = try_extract_static_text(el, self.flat)?
                {
                    let t_idx = self.push_text(text_lit);
                    let s_expr = match class_lit {
                        Some(c) => {
                            let s_idx = self.push_style(c);
                            quote! { #s_idx }
                        }
                        None => no_style,
                    };
                    self.announce(node, el.tag_span);
                    self.ops
                        .push(quote! { #view::__macro_support::StaticOp::Text(#t_idx, #s_expr) });
                    self.has_static_op = true;
                    return Ok(());
                }
                if tag == "LeafNode"
                    && let Some(class_lit) = try_extract_static_leaf(el, self.flat)?
                {
                    let s_expr = match class_lit {
                        Some(c) => {
                            let s_idx = self.push_style(c);
                            quote! { #s_idx }
                        }
                        None => no_style,
                    };
                    self.announce(node, el.tag_span);
                    self.ops
                        .push(quote! { #view::__macro_support::StaticOp::Leaf(#s_expr) });
                    self.has_static_op = true;
                    return Ok(());
                }
                if tag == "Node"
                    && let Some(class_lit) = try_extract_static_node(el, self.flat)?
                {
                    let s_expr = match class_lit {
                        Some(c) => {
                            let s_idx = self.push_style(c);
                            quote! { #s_idx }
                        }
                        None => no_style,
                    };
                    let children = el.children.as_ref().map_or(&[][..], |b| b.children.as_slice());
                    if children.is_empty() {
                        self.announce(node, el.tag_span);
                        self.ops
                            .push(quote! { #view::__macro_support::StaticOp::Leaf(#s_expr) });
                        self.has_static_op = true;
                    } else if children.iter().all(|c| c.attrs().is_empty()) {
                        self.announce(node, el.tag_span);
                        self.ops
                            .push(quote! { #view::__macro_support::StaticOp::OpenNode(#s_expr) });
                        self.has_static_op = true;
                        let mut hoist = hoist;
                        for child in children {
                            self.visit_node(child, hoist.as_deref_mut())?;
                        }
                        self.ops
                            .push(quote! { #view::__macro_support::StaticOp::CloseNode });
                    } else {
                        // Contains `#[cfg]`-attributed children: lower via dynamic Node path.
                        let expr = lower_node(node, self.flat, hoist)?;
                        self.push_slot(expr);
                    }
                    return Ok(());
                }
            }
            _ => {}
        }

        // Dynamic node (component, configured Node, reactive Text, if/match/for, {expr}).
        let expr = lower_node(node, self.flat, hoist)?;
        self.push_slot(expr);
        Ok(())
    }

    fn finish(self) -> TokenStream {
        let view = &self.flat.view_root;
        let ops = self.ops;
        let texts = self.texts;
        let styles = self.styles;
        let anchors = self.anchors;
        let places = self.flat.records.then(|| {
            let places = self.places;
            quote! { places: &[#(#places),*], }
        });
        if self.slots.is_empty() {
            return quote! {
                {
                    const __NV_TPL: #view::__macro_support::StaticTemplate =
                        #view::__macro_support::StaticTemplate {
                            ops: &[#(#ops),*],
                            texts: &[#(#texts),*],
                            styles: &[#(#styles),*],
                            anchors: {
                                #[cfg(debug_assertions)]
                                {
                                    &[#(#anchors),*]
                                }
                                #[cfg(not(debug_assertions))]
                                {
                                    &[]
                                }
                            },
                            #places
                        };
                    #view::__macro_support::tag_static(
                        #view::ViewFn::new(
                            move |__nv_cx: &mut #view::MountCx<'_>,
                                  __nv_target: &mut #view::ChildTarget<'_>| {
                                #view::__macro_support::mount_template(
                                    __nv_cx,
                                    __nv_target,
                                    &__NV_TPL,
                                    &mut [],
                                );
                            },
                        ),
                        #view::__macro_support::StaticTrue,
                    )
                }
            };
        }

        let mut bindings = Vec::with_capacity(self.slots.len());
        let mut closures = Vec::with_capacity(self.slots.len());
        for (i, expr) in self.slots.into_iter().enumerate() {
            let var = format_ident!("__nv_slot_{}", i);
            bindings.push(quote! {
                let __nv_slot_val = #expr;
                let __nv_w = #view::__macro_support::and_witness(
                    __nv_w,
                    #view::__macro_support::view_witness(&__nv_slot_val),
                );
                let mut #var = ::core::option::Option::Some(__nv_slot_val);
            });
            closures.push(quote! {
                &mut |__nv_cx: &mut #view::MountCx<'_>, __nv_target: &mut #view::ChildTarget<'_>| {
                    if let ::core::option::Option::Some(__nv_v) = #var.take() {
                        #view::View::mount(__nv_v, __nv_cx, __nv_target);
                    }
                }
            });
        }

        quote! {
            {
                const __NV_TPL: #view::__macro_support::StaticTemplate =
                    #view::__macro_support::StaticTemplate {
                        ops: &[#(#ops),*],
                        texts: &[#(#texts),*],
                        styles: &[#(#styles),*],
                        anchors: {
                                #[cfg(debug_assertions)]
                                {
                                    &[#(#anchors),*]
                                }
                                #[cfg(not(debug_assertions))]
                                {
                                    &[]
                                }
                            },
                        #places
                    };
                let __nv_w = #view::__macro_support::StaticTrue;
                #(#bindings)*
                #view::__macro_support::tag_static(
                    #view::ViewFn::new(
                        move |__nv_cx: &mut #view::MountCx<'_>,
                              __nv_target: &mut #view::ChildTarget<'_>| {
                            #view::__macro_support::mount_template(
                                __nv_cx,
                                __nv_target,
                                &__NV_TPL,
                                &mut [#(#closures),*],
                            );
                        },
                    ),
                    __nv_w,
                )
            }
        }
    }
}

/// Attempts to lower a `ViewBlock` into a `StaticTemplate` + `ViewFn` (or a direct `ViewFn`
/// sequence for multi-child dynamic blocks with no `#[cfg]` attrs).
///
/// Returns `Ok(Some(ts))` when lowered via the direct/template path, or `Ok(None)` when the
/// caller should use the single-node or `#[cfg]`-attributed fallback.
pub(crate) fn try_lower_block_template(
    block: &ViewBlock,
    flat: &FlatTokens,
    mut hoist: Option<&mut HoistCtx>,
) -> syn::Result<Option<TokenStream>> {
    if block.children.is_empty() {
        return Ok(Some(quote! { () }));
    }
    if block.children.iter().any(|c| !c.attrs().is_empty()) {
        return Ok(None);
    }

    let is_single = block.children.len() == 1;
    let mut builder = TemplateBuilder::new(flat);
    for child in &block.children {
        builder.visit_node(child, hoist.as_deref_mut())?;
    }

    if builder.has_static_op {
        return Ok(Some(builder.finish()));
    }

    // No static ops at all:
    // - 1 child: return that child expression directly (zero extra ViewFn wrapper).
    if is_single {
        return Ok(builder.slots.pop());
    }

    // - 2+ dynamic children: emit direct ViewFn mounting each child without Vec<AnyView> boxing!
    let view = &flat.view_root;
    let mut bindings = Vec::with_capacity(builder.slots.len());
    let mut mounts = Vec::with_capacity(builder.slots.len());
    for (i, expr) in builder.slots.into_iter().enumerate() {
        let var = format_ident!("__nv_child_{}", i);
        bindings.push(quote! {
            let #var = #expr;
            let __nv_w = #view::__macro_support::and_witness(
                __nv_w,
                #view::__macro_support::view_witness(&#var),
            );
        });
        if i == 0 {
            mounts.push(quote! {
                #view::View::mount(#var, __nv_cx, __nv_target);
            });
        } else {
            mounts.push(quote! {
                if !__nv_cx.scope_is_faulted() {
                    #view::View::mount(#var, __nv_cx, __nv_target);
                }
            });
        }
    }
    Ok(Some(quote! {
        {
            let __nv_w = #view::__macro_support::StaticTrue;
            #(#bindings)*
            #view::__macro_support::tag_static(
                #view::ViewFn::new(
                    move |__nv_cx: &mut #view::MountCx<'_>,
                          __nv_target: &mut #view::ChildTarget<'_>| {
                        #(#mounts)*
                    },
                ),
                __nv_w,
            )
        }
    }))
}

/// Lowers a slice of child nodes (for a dynamic `Node(props...) { children... }`) into a single
/// `View` expression using `StaticTemplate` / `ViewFn` without per-child `AnyView::new` boxing.
pub(crate) fn lower_children_direct(
    children: &[ViewNode],
    flat: &FlatTokens,
    mut hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    if children.is_empty() {
        return Ok(quote! { () });
    }
    let mut builder = TemplateBuilder::new(flat);
    for child in children {
        builder.visit_node(child, hoist.as_deref_mut())?;
    }
    if builder.has_static_op {
        return Ok(builder.finish());
    }
    if builder.slots.len() == 1
        && let Some(slot) = builder.slots.pop()
    {
        return Ok(slot);
    }
    let view = &flat.view_root;
    let mut bindings = Vec::with_capacity(builder.slots.len());
    let mut mounts = Vec::with_capacity(builder.slots.len());
    for (i, expr) in builder.slots.into_iter().enumerate() {
        let var = format_ident!("__nv_child_{}", i);
        bindings.push(quote! {
            let #var = #expr;
            let __nv_w = #view::__macro_support::and_witness(
                __nv_w,
                #view::__macro_support::view_witness(&#var),
            );
        });
        if i == 0 {
            mounts.push(quote! {
                #view::View::mount(#var, __nv_cx, __nv_target);
            });
        } else {
            mounts.push(quote! {
                if !__nv_cx.scope_is_faulted() {
                    #view::View::mount(#var, __nv_cx, __nv_target);
                }
            });
        }
    }
    Ok(quote! {
        {
            let __nv_w = #view::__macro_support::StaticTrue;
            #(#bindings)*
            #view::__macro_support::tag_static(
                #view::ViewFn::new(
                    move |__nv_cx: &mut #view::MountCx<'_>,
                          __nv_target: &mut #view::ChildTarget<'_>| {
                        #(#mounts)*
                    },
                ),
                __nv_w,
            )
        }
    })
}

fn try_extract_static_class(arg: &ViewArg, flat: &FlatTokens) -> syn::Result<Option<syn::LitStr>> {
    let ViewArg::Named {
        attrs,
        name,
        value,
        ..
    } = arg
    else {
        return Ok(None);
    };
    if !attrs.is_empty() || name != "class" {
        return Ok(None);
    }
    let val_ts = flat.expr_tokens(value);
    let Ok(lit) = syn::parse2::<syn::LitStr>(val_ts) else {
        return Ok(None);
    };
    match analyze_unescaped_template(&lit.value()) {
        Ok(StringAnalysis::Static(_)) => Ok(Some(lit)),
        // Let the normal `lower_named_arg_value` path produce the exact interpolation compile error.
        _ => Ok(None),
    }
}

fn try_extract_static_node(
    el: &ElementNode,
    flat: &FlatTokens,
) -> syn::Result<Option<Option<syn::LitStr>>> {
    let args = el.args.as_deref().unwrap_or(&[]);
    match args {
        [] => Ok(Some(None)),
        [single] => Ok(try_extract_static_class(single, flat)?.map(Some)),
        _ => Ok(None),
    }
}

fn try_extract_static_leaf(
    el: &ElementNode,
    flat: &FlatTokens,
) -> syn::Result<Option<Option<syn::LitStr>>> {
    if el.children.as_ref().is_some_and(|c| !c.children.is_empty()) {
        return Ok(None);
    }
    try_extract_static_node(el, flat)
}

fn try_extract_static_text(
    el: &ElementNode,
    flat: &FlatTokens,
) -> syn::Result<Option<(syn::LitStr, Option<syn::LitStr>)>> {
    if el.children.as_ref().is_some_and(|c| !c.children.is_empty()) {
        return Ok(None);
    }
    let args = el.args.as_deref().unwrap_or(&[]);
    let mut text_lit: Option<syn::LitStr> = None;
    let mut class_lit: Option<syn::LitStr> = None;

    for (idx, arg) in args.iter().enumerate() {
        match arg {
            ViewArg::Positional { attrs, value } => {
                if !attrs.is_empty() || text_lit.is_some() {
                    return Ok(None);
                }
                let span = flat.first_span(value.span);
                let analysis = if idx == 0
                    && let Some(ref a) = el.text_arg
                {
                    a.clone()
                } else if let Ok(Some(a)) = arg.analyze_string_literal() {
                    a
                } else {
                    return Ok(None);
                };
                match analysis {
                    StringAnalysis::Static(s) => text_lit = Some(syn::LitStr::new(&s, span)),
                    StringAnalysis::Dynamic(_) => return Ok(None),
                }
            }
            ViewArg::Named { .. } => {
                if class_lit.is_some() {
                    return Ok(None);
                }
                let Some(lit) = try_extract_static_class(arg, flat)? else {
                    return Ok(None);
                };
                class_lit = Some(lit);
            }
        }
    }

    let lit = text_lit.unwrap_or_else(|| syn::LitStr::new("", flat.first_span(el.tag_span)));
    Ok(Some((lit, class_lit)))
}
