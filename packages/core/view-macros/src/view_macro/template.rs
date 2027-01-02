//! Direct-to-`NodeStore` `StaticTemplate` and `ViewFn` lowering for `view!`.
//!
//! Pure-static `Node`, `LeafNode`, `Text`, and `TextLit` runs (zero args or literal `class: "..."`)
//! lower into a `const StaticTemplate` table in `.rodata` executed by a single non-generic
//! `mount_template` interpreter.
//!
//! Per-node syntactic classification is single-sourced in [`nativeview_view_syntax::classify_node`].
//! In Slice 4A, `TemplateBuilder` drives release `StaticTemplate` lowering (where configured
//! `Node(...) { children... }` lowers as a single outer `StaticOp::Slot` whose body lowers via
//! `lower_children_direct`, and dynamic-only or top-level `#[cfg]` blocks bypass `StaticTemplate`);
//! `nativeview_view_syntax::walk_template_block` defines the canonical Slice 4B/4C live-template
//! plan (`OpenSlotNode` + full-block coverage) that `records == true` mode will unify onto in
//! Slice 4B.

use nativeview_view_syntax::{
    ByteSpan, Lex, LexTables, NodeClass, StringAnalysis, Tok, ViewBlock, ViewNode,
    analyze_string_literal, classify_node,
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};

use super::{FlatTokens, HoistCtx, lower_node};

/// Shared static text and style-thunk table accumulator used by both release [`TemplateBuilder`]
/// and dev-mode `LiveBuilder`.
#[derive(Default)]
pub(super) struct TemplatePool {
    pub(super) texts: Vec<TokenStream>,
    pub(super) styles: Vec<TokenStream>,
}

impl TemplatePool {
    pub(super) fn push_text(&mut self, lit: syn::LitStr) -> syn::Result<u16> {
        let idx = u16::try_from(self.texts.len())
            .map_err(|_| syn::Error::new(lit.span(), "view! template exceeds u16::MAX texts"))?;
        self.texts.push(quote! { #lit });
        Ok(idx)
    }

    pub(super) fn push_style(&mut self, view: &TokenStream, lit: syn::LitStr) -> syn::Result<u16> {
        let idx = u16::try_from(self.styles.len())
            .ok()
            .filter(|&i| i < u16::MAX)
            .ok_or_else(|| {
                syn::Error::new(lit.span(), "view! template exceeds u16::MAX - 1 styles")
            })?;
        self.styles.push(quote! {
            || #view::__macro_support::style::IntoStyleSpec::into_style_spec(
                #view::__macro_support::style::tw!(#lit)
            )
        });
        Ok(idx)
    }

    pub(super) fn push_style_span(
        &mut self,
        flat: &FlatTokens,
        class_span: Option<ByteSpan>,
    ) -> syn::Result<TokenStream> {
        let view = &flat.view_root;
        if let Some(cs) = class_span
            && let Ok(lit) = syn::parse2::<syn::LitStr>(flat.slice_tokens(cs))
        {
            let s_idx = self.push_style(view, lit)?;
            return Ok(quote! { #s_idx });
        }
        Ok(quote! { #view::__macro_support::NO_STYLE })
    }
}

/// Decodes a static string literal at `text_span` into a `syn::LitStr` carrying the source span.
pub(super) fn text_lit_from_span(
    flat: &FlatTokens,
    lex: &Lex<'_>,
    text_span: ByteSpan,
    fallback_span: ByteSpan,
) -> syn::LitStr {
    if text_span.is_empty() {
        return syn::LitStr::new("", flat.first_span(fallback_span));
    }
    let span = flat.first_span(text_span);
    let tok = lex.tokens.partition_point(|t| t.start < text_span.start);
    if tok < lex.len()
        && lex.is_string_lit(tok)
        && let Ok(StringAnalysis::Static(s)) =
            analyze_string_literal(lex.text(tok), lex.kind(tok) == Tok::RawStr)
    {
        return syn::LitStr::new(&s, span);
    }
    syn::LitStr::new("", span)
}

/// Accumulator building one `const StaticTemplate` + its eagerly-evaluated dynamic slot expressions.
struct TemplateBuilder<'a> {
    flat: &'a FlatTokens,
    lex: Lex<'a>,
    ops: Vec<TokenStream>,
    pool: TemplatePool,
    places: Vec<TokenStream>,
    slots: Vec<TokenStream>,
    has_static_op: bool,
}

impl<'a> TemplateBuilder<'a> {
    fn new(flat: &'a FlatTokens, lex: Lex<'a>) -> Self {
        Self {
            flat,
            lex,
            ops: Vec::new(),
            pool: TemplatePool::default(),
            places: Vec::new(),
            slots: Vec::new(),
            has_static_op: false,
        }
    }

    /// Emits the place of the static node that comes next.
    fn place(&mut self, span: ByteSpan) -> syn::Result<()> {
        if self.flat.records {
            let view = &self.flat.view_root;
            let idx = u16::try_from(self.places.len()).map_err(|_| {
                syn::Error::new(
                    self.flat.first_span(span),
                    "view! static template exceeds u16::MAX places",
                )
            })?;
            let span = self.flat.first_span(span);
            self.places
                .push(quote_spanned! { span => ::core::panic::Location::caller() });
            self.ops
                .push(quote! { #view::__macro_support::StaticOp::Place(#idx) });
        }
        Ok(())
    }

    fn push_slot(&mut self, expr: TokenStream, span: ByteSpan) -> syn::Result<()> {
        let view = &self.flat.view_root;
        let idx = u16::try_from(self.slots.len()).map_err(|_| {
            syn::Error::new(
                self.flat.first_span(span),
                "view! static template exceeds u16::MAX slots",
            )
        })?;
        self.slots.push(expr);
        self.ops
            .push(quote! { #view::__macro_support::StaticOp::Slot(#idx) });
        Ok(())
    }

    fn visit_node(&mut self, node: &ViewNode, hoist: Option<&mut HoistCtx>) -> syn::Result<()> {
        let view = &self.flat.view_root;

        match classify_node(node, &self.lex) {
            NodeClass::StaticText {
                text_span,
                class_span,
            } => {
                let place_span = match node {
                    ViewNode::Element(el) => el.tag_span,
                    _ => node.span(),
                };
                let text_lit = match node {
                    ViewNode::TextLit(lit) => {
                        if let StringAnalysis::Static(ref s) = lit.analysis {
                            syn::LitStr::new(s, self.flat.first_span(lit.span))
                        } else {
                            text_lit_from_span(self.flat, &self.lex, text_span, place_span)
                        }
                    }
                    _ => text_lit_from_span(self.flat, &self.lex, text_span, place_span),
                };
                let t_idx = self.pool.push_text(text_lit)?;
                let s_expr = self.pool.push_style_span(self.flat, class_span)?;
                self.place(place_span)?;
                self.ops
                    .push(quote! { #view::__macro_support::StaticOp::Text(#t_idx, #s_expr) });
                self.has_static_op = true;
                return Ok(());
            }
            NodeClass::StaticLeaf { class_span } => {
                let place_span = match node {
                    ViewNode::Element(el) => el.tag_span,
                    _ => node.span(),
                };
                let s_expr = self.pool.push_style_span(self.flat, class_span)?;
                self.place(place_span)?;
                self.ops
                    .push(quote! { #view::__macro_support::StaticOp::Leaf(#s_expr) });
                self.has_static_op = true;
                return Ok(());
            }
            NodeClass::StaticNode { class_span } => {
                let ViewNode::Element(el) = node else {
                    unreachable!("StaticNode only classifies ElementNode");
                };
                let s_expr = self.pool.push_style_span(self.flat, class_span)?;
                let children = el
                    .children
                    .as_ref()
                    .map_or(&[][..], |b| b.children.as_slice());
                if children.is_empty() {
                    self.place(el.tag_span)?;
                    self.ops
                        .push(quote! { #view::__macro_support::StaticOp::Leaf(#s_expr) });
                    self.has_static_op = true;
                } else {
                    self.place(el.tag_span)?;
                    self.ops
                        .push(quote! { #view::__macro_support::StaticOp::OpenNode(#s_expr) });
                    self.has_static_op = true;
                    let mut hoist = hoist;
                    for child in children {
                        self.visit_node(child, hoist.as_deref_mut())?;
                    }
                    self.ops
                        .push(quote! { #view::__macro_support::StaticOp::CloseNode });
                }
                return Ok(());
            }
            NodeClass::OpenSlotNode { .. } | NodeClass::DynamicSlot => {}
        }

        // Dynamic node (component, configured Node, reactive Text, if/match/for, {expr}).
        let expr = lower_node(node, self.flat, hoist)?;
        self.push_slot(expr, node.span())?;
        Ok(())
    }

    fn finish(self) -> TokenStream {
        let view = &self.flat.view_root;
        let ops = self.ops;
        let texts = self.pool.texts;
        let styles = self.pool.styles;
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

    let tables = LexTables::tokenize(&flat.src)
        .map_err(|e| syn::Error::new(proc_macro2::Span::call_site(), format!("{e:?}")))?;
    let is_single = block.children.len() == 1;
    let mut builder = TemplateBuilder::new(flat, tables.lex(&flat.src));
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
    Ok(Some(emit_direct_slots(flat, builder.slots)))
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
    let tables = LexTables::tokenize(&flat.src)
        .map_err(|e| syn::Error::new(proc_macro2::Span::call_site(), format!("{e:?}")))?;
    let mut builder = TemplateBuilder::new(flat, tables.lex(&flat.src));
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
    Ok(emit_direct_slots(flat, builder.slots))
}

fn emit_direct_slots(flat: &FlatTokens, slots: Vec<TokenStream>) -> TokenStream {
    let view = &flat.view_root;
    let mut bindings = Vec::with_capacity(slots.len());
    let mut mounts = Vec::with_capacity(slots.len());
    for (i, expr) in slots.into_iter().enumerate() {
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
    quote! {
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
    }
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod parity_tests;
