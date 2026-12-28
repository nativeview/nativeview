//! Unified dev-mode (`records == true`) live-template lowering for `view_with_origins!`.
//!
//! Driven directly by [`nativeview_view_syntax::walk_template_block`] so `built_hash`,
//! `static_count`, `slot_count`, `OpenSlotNode`, and anchor `Place` match `nativeview-edit`
//! (Slice 4C) bit-for-bit across every non-empty `ViewBlock` (top-level `view!`, nested `if` /
//! `match` / `for` arms, and component `{ ... }` `LazyChildren`, including dynamic-only and
//! `#[cfg]`-attributed blocks). Never called in release (`records == false`) builds.

#[cfg(debug_assertions)]
use nativeview_view_syntax::PlanOp;
use nativeview_view_syntax::{
    ByteSpan, ElementNode, Lex, LexTables, NodeClass, StringAnalysis, Tok, ViewBlock, ViewNode,
    analyze_string_literal, classify_node, walk_template_block,
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};

use super::args::{self, is_static_named_arg, split_args};
use super::{FlatTokens, HoistCtx, at_span, lower_node};

enum ChildSlot {
    Plain {
        expr: TokenStream,
    },
    Attributed {
        attrs: Vec<TokenStream>,
        expr: TokenStream,
    },
}

struct OpenSlot {
    shell_expr: TokenStream,
    is_static: bool,
}

struct LiveBuilder<'a> {
    flat: &'a FlatTokens,
    lex: Lex<'a>,
    ops: Vec<TokenStream>,
    texts: Vec<TokenStream>,
    styles: Vec<TokenStream>,
    places: Vec<TokenStream>,
    slot_places: Vec<TokenStream>,
    child_slots: Vec<ChildSlot>,
    open_slots: Vec<OpenSlot>,
    static_count: u16,
    slot_count: u16,
}

impl<'a> LiveBuilder<'a> {
    fn new(flat: &'a FlatTokens, lex: Lex<'a>) -> Self {
        Self {
            flat,
            lex,
            ops: Vec::new(),
            texts: Vec::new(),
            styles: Vec::new(),
            places: Vec::new(),
            slot_places: Vec::new(),
            child_slots: Vec::new(),
            open_slots: Vec::new(),
            static_count: 0,
            slot_count: 0,
        }
    }

    fn alloc_static_idx(&mut self, span: ByteSpan) -> syn::Result<u16> {
        let idx = self.static_count;
        self.static_count = idx.checked_add(1).ok_or_else(|| {
            syn::Error::new(
                self.flat.first_span(span),
                "view! live template exceeds u16::MAX static nodes",
            )
        })?;
        Ok(idx)
    }

    fn alloc_slot_idx(&mut self, span: ByteSpan) -> syn::Result<u16> {
        let idx = self.slot_count;
        self.slot_count = idx.checked_add(1).ok_or_else(|| {
            syn::Error::new(
                self.flat.first_span(span),
                "view! live template exceeds u16::MAX dynamic slots",
            )
        })?;
        let view = &self.flat.view_root;
        let slot_span = self.flat.span_at_offset(span.start);
        let place_fn = at_span(quote! { #view::origins::place_here }, slot_span);
        self.slot_places
            .push(quote_spanned! { slot_span => #place_fn() });
        Ok(idx)
    }

    fn push_place(&mut self, span: ByteSpan) -> syn::Result<u16> {
        let view = &self.flat.view_root;
        let idx = u16::try_from(self.places.len()).map_err(|_| {
            syn::Error::new(
                self.flat.first_span(span),
                "view! live template exceeds u16::MAX places",
            )
        })?;
        let tok_span = self.flat.first_span(span);
        let place_fn = at_span(quote! { #view::origins::place_here }, tok_span);
        self.places.push(quote_spanned! { tok_span => #place_fn() });
        Ok(idx)
    }

    fn push_text(&mut self, lit: syn::LitStr) -> syn::Result<u16> {
        let idx = u16::try_from(self.texts.len()).map_err(|_| {
            syn::Error::new(lit.span(), "view! live template exceeds u16::MAX texts")
        })?;
        self.texts.push(quote! { #lit });
        Ok(idx)
    }

    fn push_style(&mut self, lit: syn::LitStr) -> syn::Result<u16> {
        let view = &self.flat.view_root;
        let idx = u16::try_from(self.styles.len())
            .ok()
            .filter(|&i| i < u16::MAX)
            .ok_or_else(|| {
                syn::Error::new(
                    lit.span(),
                    "view! live template exceeds u16::MAX - 1 styles",
                )
            })?;
        self.styles.push(quote! {
            || #view::__macro_support::style::IntoStyleSpec::into_style_spec(
                #view::__macro_support::style::tw!(#lit)
            )
        });
        Ok(idx)
    }

    fn push_style_span(&mut self, class_span: Option<ByteSpan>) -> syn::Result<TokenStream> {
        let view = &self.flat.view_root;
        if let Some(cs) = class_span
            && let Ok(lit) = syn::parse2::<syn::LitStr>(self.flat.slice_tokens(cs))
        {
            let s_idx = self.push_style(lit)?;
            return Ok(quote! { #s_idx });
        }
        Ok(quote! { #view::__macro_support::NO_STYLE })
    }

    fn text_lit_from_span(&self, text_span: ByteSpan, fallback_span: ByteSpan) -> syn::LitStr {
        if text_span.is_empty() {
            return syn::LitStr::new("", self.flat.first_span(fallback_span));
        }
        let span = self.flat.first_span(text_span);
        let tok = self
            .lex
            .tokens
            .partition_point(|t| t.start < text_span.start);
        if tok < self.lex.len()
            && self.lex.is_string_lit(tok)
            && let Ok(StringAnalysis::Static(s)) =
                analyze_string_literal(self.lex.text(tok), self.lex.kind(tok) == Tok::RawStr)
        {
            return syn::LitStr::new(&s, span);
        }
        syn::LitStr::new("", span)
    }

    fn lower_open_node_shell(&self, el: &ElementNode) -> syn::Result<(TokenStream, bool)> {
        let view = &self.flat.view_root;
        let (pos_args, named_args) = split_args(el.args.as_deref(), self.flat)?;
        let at = self.flat.first_span(el.tag_span);
        let new_path = at_span(quote! { #view::Node::new }, at);
        let init_expr = if pos_args.is_empty() {
            quote_spanned! { at => #new_path() }
        } else {
            quote_spanned! { at => #new_path(#(#pos_args),*) }
        };
        let is_static = pos_args.is_empty() && named_args.iter().all(is_static_named_arg);
        let prop_chain = named_args
            .into_iter()
            .map(|a| args::call(&a.method, &a.value));
        Ok((quote! { #init_expr #(#prop_chain)* }, is_static))
    }

    fn visit_node(&mut self, node: &ViewNode, mut hoist: Option<&mut HoistCtx>) -> syn::Result<()> {
        let view = &self.flat.view_root;
        match classify_node(node, &self.lex) {
            NodeClass::StaticText {
                text_span,
                class_span,
            } => {
                let static_idx = self.alloc_static_idx(node.span())?;
                let place_span = match node {
                    ViewNode::Element(el) => el.tag_span,
                    _ => node.span(),
                };
                let text_lit = match node {
                    ViewNode::TextLit(lit) => {
                        if let StringAnalysis::Static(ref s) = lit.analysis {
                            syn::LitStr::new(s, self.flat.first_span(lit.span))
                        } else {
                            self.text_lit_from_span(text_span, place_span)
                        }
                    }
                    _ => self.text_lit_from_span(text_span, place_span),
                };
                let text_idx = self.push_text(text_lit)?;
                let style_idx = self.push_style_span(class_span)?;
                let place_idx = self.push_place(place_span)?;
                self.ops.push(quote! {
                    #view::__macro_support::BuiltOp::Text {
                        static_idx: #static_idx,
                        text_idx: #text_idx,
                        style_idx: #style_idx,
                        place_idx: #place_idx,
                    }
                });
                Ok(())
            }
            NodeClass::StaticLeaf { class_span } => {
                let static_idx = self.alloc_static_idx(node.span())?;
                let place_span = match node {
                    ViewNode::Element(el) => el.tag_span,
                    _ => node.span(),
                };
                let style_idx = self.push_style_span(class_span)?;
                let place_idx = self.push_place(place_span)?;
                self.ops.push(quote! {
                    #view::__macro_support::BuiltOp::Leaf {
                        static_idx: #static_idx,
                        style_idx: #style_idx,
                        place_idx: #place_idx,
                    }
                });
                Ok(())
            }
            NodeClass::StaticNode { class_span } => {
                let ViewNode::Element(el) = node else {
                    unreachable!("StaticNode only classifies ElementNode");
                };
                let static_idx = self.alloc_static_idx(node.span())?;
                let style_idx = self.push_style_span(class_span)?;
                let place_idx = self.push_place(el.tag_span)?;
                let children = el
                    .children
                    .as_ref()
                    .map_or(&[][..], |b| b.children.as_slice());
                if children.is_empty() {
                    self.ops.push(quote! {
                        #view::__macro_support::BuiltOp::Leaf {
                            static_idx: #static_idx,
                            style_idx: #style_idx,
                            place_idx: #place_idx,
                        }
                    });
                } else {
                    self.ops.push(quote! {
                        #view::__macro_support::BuiltOp::OpenNode {
                            static_idx: #static_idx,
                            style_idx: #style_idx,
                            place_idx: #place_idx,
                        }
                    });
                    for child in children {
                        self.visit_node(child, hoist.as_deref_mut())?;
                    }
                    self.ops
                        .push(quote! { #view::__macro_support::BuiltOp::CloseNode });
                }
                Ok(())
            }
            NodeClass::OpenSlotNode { .. } => {
                let ViewNode::Element(el) = node else {
                    unreachable!("OpenSlotNode only classifies ElementNode");
                };
                let slot_idx = self.alloc_slot_idx(node.span())?;
                let open_fn_idx = u16::try_from(self.open_slots.len()).map_err(|_| {
                    syn::Error::new(
                        self.flat.first_span(node.span()),
                        "view! live template exceeds u16::MAX open slots",
                    )
                })?;
                let (shell_expr, is_static) = self.lower_open_node_shell(el)?;
                self.open_slots.push(OpenSlot {
                    shell_expr,
                    is_static,
                });
                self.ops.push(quote! {
                    #view::__macro_support::BuiltOp::OpenSlotNode {
                        slot_idx: #slot_idx,
                        open_fn_idx: #open_fn_idx,
                    }
                });
                let children = el
                    .children
                    .as_ref()
                    .map_or(&[][..], |b| b.children.as_slice());
                for child in children {
                    self.visit_node(child, hoist.as_deref_mut())?;
                }
                self.ops
                    .push(quote! { #view::__macro_support::BuiltOp::CloseNode });
                Ok(())
            }
            NodeClass::DynamicSlot => {
                let slot_idx = self.alloc_slot_idx(node.span())?;
                let slot_fn_idx = u16::try_from(self.child_slots.len()).map_err(|_| {
                    syn::Error::new(
                        self.flat.first_span(node.span()),
                        "view! live template exceeds u16::MAX slots",
                    )
                })?;
                if node.attrs().is_empty() {
                    let expr = lower_node(node, self.flat, hoist)?;
                    self.child_slots.push(ChildSlot::Plain { expr });
                } else {
                    let attrs = self.flat.attr_tokens(node.attrs());
                    let expr = lower_node(node, self.flat, None)?;
                    self.child_slots.push(ChildSlot::Attributed { attrs, expr });
                }
                self.ops.push(quote! {
                    #view::__macro_support::BuiltOp::Slot {
                        slot_idx: #slot_idx,
                        slot_fn_idx: #slot_fn_idx,
                    }
                });
                Ok(())
            }
        }
    }
}

/// Lowers any non-empty `ViewBlock` under `records == true` into the unified live-template shape
/// matching `nativeview_view_syntax::walk_template_block` 1:1.
pub(crate) fn lower_live_block(
    block: &ViewBlock,
    flat: &FlatTokens,
    mut hoist: Option<&mut HoistCtx>,
) -> syn::Result<TokenStream> {
    if block.children.is_empty() {
        return Ok(quote! { () });
    }
    let view = &flat.view_root;
    let anchor_offset = block
        .children
        .first()
        .map_or(block.span.start, |c| c.span().start);
    let anchor_span = flat.span_at_offset(anchor_offset);
    let anchor_fn = at_span(quote! { #view::origins::place_here }, anchor_span);
    let site_place = quote_spanned! { anchor_span => #anchor_fn() };

    let tables = LexTables::tokenize(&flat.src)
        .map_err(|e| syn::Error::new(proc_macro2::Span::call_site(), format!("{e:?}")))?;
    let lex = tables.lex(&flat.src);
    let plan = walk_template_block(block, &lex)
        .map_err(|e| syn::Error::new(anchor_span, e.to_string()))?;

    let mut builder = LiveBuilder::new(flat, lex);
    for child in &block.children {
        builder.visit_node(child, hoist.as_deref_mut())?;
    }

    debug_assert_eq!(builder.static_count, plan.static_count);
    debug_assert_eq!(builder.slot_count, plan.slot_count);
    debug_assert_eq!(builder.ops.len(), plan.ops.len());
    #[cfg(debug_assertions)]
    for (op_ts, plan_op) in builder.ops.iter().zip(&plan.ops) {
        let s = op_ts.to_string();
        match plan_op {
            PlanOp::OpenNode { .. } => debug_assert!(s.contains("BuiltOp :: OpenNode")),
            PlanOp::OpenSlotNode { .. } => debug_assert!(s.contains("BuiltOp :: OpenSlotNode")),
            PlanOp::CloseNode => debug_assert!(s.contains("BuiltOp :: CloseNode")),
            PlanOp::Leaf { .. } => debug_assert!(s.contains("BuiltOp :: Leaf")),
            PlanOp::Text { .. } => debug_assert!(s.contains("BuiltOp :: Text")),
            PlanOp::Slot { .. } => debug_assert!(s.contains("BuiltOp :: Slot")),
        }
    }

    let built_hash = plan.built_hash;
    let static_count = plan.static_count;
    let slot_count = plan.slot_count;
    let ops = builder.ops;
    let texts = builder.texts;
    let styles = builder.styles;
    let places = builder.places;
    let slot_places = builder.slot_places;

    let mut slot_bindings = Vec::with_capacity(builder.child_slots.len());
    let mut slot_closures = Vec::with_capacity(builder.child_slots.len());
    for (i, slot) in builder.child_slots.into_iter().enumerate() {
        let var = format_ident!("__nv_slot_{i}");
        match slot {
            ChildSlot::Plain { expr } => {
                slot_bindings.push(quote! {
                    let __nv_slot_val = #expr;
                    let __nv_w = #view::__macro_support::and_witness(
                        __nv_w,
                        #view::__macro_support::view_witness(&__nv_slot_val),
                    );
                    let mut #var = ::core::option::Option::Some(__nv_slot_val);
                });
                slot_closures.push(quote! {
                    &mut |__nv_cx: &mut #view::MountCx<'_>, __nv_target: &mut #view::ChildTarget<'_>| {
                        if let ::core::option::Option::Some(__nv_v) = #var.take() {
                            #view::View::mount(__nv_v, __nv_cx, __nv_target);
                        }
                    }
                });
            }
            ChildSlot::Attributed { attrs, expr } => {
                slot_bindings.push(quote! {
                    #[allow(unused_mut)]
                    let mut #var: ::core::option::Option<#view::AnyView> =
                        ::core::option::Option::None;
                    #(#attrs)*
                    {
                        #var = ::core::option::Option::Some(
                            #view::origins::template::wrap_dev_view(#expr)
                        );
                    }
                    let __nv_w = #view::__macro_support::and_witness(
                        __nv_w,
                        #view::__macro_support::StaticFalse,
                    );
                });
                slot_closures.push(quote! {
                    &mut |__nv_cx: &mut #view::MountCx<'_>, __nv_target: &mut #view::ChildTarget<'_>| {
                        if let ::core::option::Option::Some(__nv_v) = #var.take() {
                            #view::View::mount(__nv_v, __nv_cx, __nv_target);
                        }
                    }
                });
            }
        }
    }

    let mut open_bindings = Vec::with_capacity(builder.open_slots.len());
    let mut open_closures = Vec::with_capacity(builder.open_slots.len());
    for (i, open) in builder.open_slots.into_iter().enumerate() {
        let var = format_ident!("__nv_open_{i}");
        let shell_expr = open.shell_expr;
        let witness_stmt = if open.is_static {
            quote! {}
        } else {
            quote! {
                let __nv_w = #view::__macro_support::and_witness(
                    __nv_w,
                    #view::__macro_support::StaticFalse,
                );
            }
        };
        open_bindings.push(quote! {
            let mut #var = ::core::option::Option::Some(#shell_expr);
            #witness_stmt
        });
        open_closures.push(quote! {
            &mut |__nv_cx: &mut #view::MountCx<'_>,
                  __nv_target: &mut #view::ChildTarget<'_>|
                  -> #view::__macro_support::NodeId {
                if let ::core::option::Option::Some(__nv_node) = #var.take() {
                    #view::Node::mount_open(__nv_node, __nv_cx, __nv_target)
                } else {
                    #view::__macro_support::NodeId::NULL
                }
            }
        });
    }

    Ok(quote! {
        {
            const __NV_BUILT: #view::__macro_support::BuiltTemplate =
                #view::__macro_support::BuiltTemplate {
                    built_hash: #built_hash,
                    static_count: #static_count,
                    slot_count: #slot_count,
                    ops: &[#(#ops),*],
                    texts: &[#(#texts),*],
                    styles: &[#(#styles),*],
                    places: &[#(#places),*],
                    slot_places: &[#(#slot_places),*],
                };
            let __nv_w = #view::__macro_support::StaticTrue;
            #(#slot_bindings)*
            #(#open_bindings)*
            #view::__macro_support::tag_static(
                #view::ViewFn::new(
                    move |__nv_cx: &mut #view::MountCx<'_>,
                          __nv_target: &mut #view::ChildTarget<'_>| {
                        #view::__macro_support::mount_live_template(
                            __nv_cx,
                            __nv_target,
                            #site_place,
                            &__NV_BUILT,
                            &mut [#(#slot_closures),*],
                            &mut [#(#open_closures),*],
                        );
                    },
                ),
                __nv_w,
            )
        }
    })
}
