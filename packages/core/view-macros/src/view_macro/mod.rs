//! `view! { ... }` proc-macro lowering powered by `nativeview-view-syntax`.

mod control;
mod interp;

use nativeview_view_syntax::{
    assign_anchors, parse_view_body, AnchorKey, ByteSpan, ElementNode, ExprSpan, TextLitNode,
    ViewArg, ViewBlock, ViewNode,
};
use proc_macro2::{Delimiter, Ident, Spacing, Span, TokenStream, TokenTree};
use quote::quote;

use crate::anchors::resolve_view_site;

/// Span-preserving mapping between flattened source bytes (fed to `nativeview-view-syntax`) and
/// the original `proc_macro2::TokenTree`s so Rust expressions, patterns, attributes, and nested
/// `view!` invocations preserve their exact source spans and hygiene.
pub(crate) struct FlatTokens {
    pub(crate) src: String,
    entries: Vec<FlatEntry>,
}

struct FlatEntry {
    start: usize,
    end: usize,
    /// For `TokenTree::Group`, index of the next sibling entry after all inner children.
    skip_to: usize,
    tree: TokenTree,
}

impl FlatTokens {
    fn from_stream(stream: TokenStream) -> Self {
        let mut flat = Self {
            src: String::new(),
            entries: Vec::new(),
        };
        flat.push_stream(stream);
        flat
    }

    fn push_stream(&mut self, stream: TokenStream) {
        let mut prev_joint = true;
        for tt in stream {
            if !prev_joint && !self.src.is_empty() && !self.src.ends_with(['(', '[', '{', ' ']) {
                self.src.push(' ');
            }
            match tt {
                TokenTree::Group(g) => {
                    let delim = g.delimiter();
                    let (open, close) = match delim {
                        Delimiter::Parenthesis => (Some('('), Some(')')),
                        Delimiter::Bracket => (Some('['), Some(']')),
                        Delimiter::Brace => (Some('{'), Some('}')),
                        Delimiter::None => (None, None),
                    };
                    let start = self.src.len();
                    let entry_idx = self.entries.len();
                    self.entries.push(FlatEntry {
                        start,
                        end: start,
                        skip_to: entry_idx + 1,
                        tree: TokenTree::Group(g.clone()),
                    });
                    if let Some(ch) = open {
                        self.src.push(ch);
                    }
                    self.push_stream(g.stream());
                    if let Some(ch) = close {
                        self.src.push(ch);
                    }
                    let end = self.src.len();
                    let skip_to = self.entries.len();
                    self.entries[entry_idx].end = end;
                    self.entries[entry_idx].skip_to = skip_to;
                    prev_joint = false;
                }
                TokenTree::Punct(p) => {
                    let start = self.src.len();
                    let ch = p.as_char();
                    let joint = p.spacing() == Spacing::Joint;
                    self.src.push(ch);
                    let end = self.src.len();
                    let next = self.entries.len() + 1;
                    self.entries.push(FlatEntry {
                        start,
                        end,
                        skip_to: next,
                        tree: TokenTree::Punct(p),
                    });
                    prev_joint = joint;
                }
                TokenTree::Ident(id) => {
                    let start = self.src.len();
                    self.src.push_str(&id.to_string());
                    let end = self.src.len();
                    let next = self.entries.len() + 1;
                    self.entries.push(FlatEntry {
                        start,
                        end,
                        skip_to: next,
                        tree: TokenTree::Ident(id),
                    });
                    prev_joint = false;
                }
                TokenTree::Literal(lit) => {
                    let start = self.src.len();
                    self.src.push_str(&lit.to_string());
                    let end = self.src.len();
                    let next = self.entries.len() + 1;
                    self.entries.push(FlatEntry {
                        start,
                        end,
                        skip_to: next,
                        tree: TokenTree::Literal(lit),
                    });
                    prev_joint = false;
                }
            }
        }
    }

    /// Reconstructs the exact original `TokenStream` (preserving spans and hygiene) covering
    /// `span`.
    pub(crate) fn slice_tokens(&self, span: ByteSpan) -> TokenStream {
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < self.entries.len() {
            let e = &self.entries[i];
            if e.end <= span.start {
                i = e.skip_to;
                continue;
            }
            if e.start >= span.end {
                break;
            }
            if e.start >= span.start && e.end <= span.end {
                out.push(e.tree.clone());
                i = e.skip_to;
            } else {
                // Partially overlapping group: descend into its children.
                i += 1;
            }
        }
        out.into_iter().collect()
    }

    /// Returns the original `Span` of the first token inside `span`, or `Span::call_site()`.
    pub(crate) fn first_span(&self, span: ByteSpan) -> Span {
        for e in &self.entries {
            if e.start >= span.start && e.end <= span.end {
                return e.tree.span();
            }
        }
        Span::call_site()
    }

    pub(crate) fn expr_tokens(&self, expr: &ExprSpan) -> TokenStream {
        let ts = self.slice_tokens(expr.span);
        if !ts.is_empty() {
            return ts;
        }
        expr.raw
            .parse::<TokenStream>()
            .unwrap_or_else(|_| TokenStream::new())
    }

    pub(crate) fn attr_tokens(&self, attrs: &[ByteSpan]) -> Vec<TokenStream> {
        attrs.iter().map(|s| self.slice_tokens(*s)).collect()
    }
}

pub(crate) fn expand_view(input: TokenStream, call_span: proc_macro::Span) -> TokenStream {
    if input.is_empty() {
        return quote! { () };
    }
    let flat = FlatTokens::from_stream(input);
    let mut block = match parse_view_body(&flat.src) {
        Ok(b) => b,
        Err(err) => {
            let msg = err.to_string();
            return syn::Error::new(Span::call_site(), msg).to_compile_error();
        }
    };

    if let Some(site) = resolve_view_site(call_span) {
        assign_anchors(&mut block, &site.rel_file, site.ordinal);
    }

    match lower_block(&block, &flat) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

/// Lowers a `ViewBlock` into a single `View` expression (0 children -> `()`, 1 child without
/// attributes -> child directly, >1 children or attributed children -> tuple chunked by <= 16).
pub(crate) fn lower_block(block: &ViewBlock, flat: &FlatTokens) -> syn::Result<TokenStream> {
    if block.children.is_empty() {
        return Ok(quote! { () });
    }
    if block.children.len() == 1 && block.children[0].attrs().is_empty() {
        return lower_node(&block.children[0], flat);
    }
    let mut items = Vec::with_capacity(block.children.len());
    for child in &block.children {
        let attrs = flat.attr_tokens(child.attrs());
        let expr = lower_node(child, flat)?;
        items.push(quote! { #(#attrs)* #expr });
    }
    Ok(pack_view_tuple(items))
}

fn pack_view_tuple(items: Vec<TokenStream>) -> TokenStream {
    if items.is_empty() {
        return quote! { () };
    }
    if items.len() <= 16 {
        return quote! { (#(#items,)*) };
    }
    // Chunk into nested <= 16-tuples so arbitrarily large blocks never hit the 16-tuple View limit.
    let chunks: Vec<TokenStream> = items
        .chunks(16)
        .map(|chunk| quote! { (#(#chunk,)*) })
        .collect();
    pack_view_tuple(chunks)
}

pub(crate) fn lower_node(node: &ViewNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let expr = match node {
        ViewNode::Element(el) => lower_element(el, flat)?,
        ViewNode::TextLit(lit) => lower_text_lit(lit, flat)?,
        ViewNode::Expr(e) => {
            let ts = flat.expr_tokens(&e.expr);
            quote! { { #ts } }
        }
        ViewNode::If(if_node) => control::lower_if(if_node, flat)?,
        ViewNode::Match(match_node) => control::lower_match(match_node, flat)?,
        ViewNode::For(for_node) => control::lower_for(for_node, flat)?,
    };

    Ok(maybe_wrap_anchor(node, expr))
}

fn maybe_wrap_anchor(node: &ViewNode, expr: TokenStream) -> TokenStream {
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
                ::nativeview_view::AnchoredView::new(#raw, __nv_view)
            }
            #[cfg(not(debug_assertions))]
            {
                __nv_view
            }
        }
    }
}

fn lower_text_lit(lit: &TextLitNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let span = flat.first_span(lit.span);
    let prop_expr = interp::lower_string_analysis(&lit.analysis, span)?;
    Ok(quote! { ::nativeview_view::Text(#prop_expr) })
}

fn lower_element(el: &ElementNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let is_unqualified = !el.is_path_qualified();
    let tag = el.tag_name();

    if is_unqualified && tag == "Text" {
        return lower_text_element(el, flat);
    }
    if is_unqualified && tag == "LeafNode" {
        return lower_leaf_element(el, flat);
    }
    if is_unqualified && tag == "Node" {
        return lower_node_element(el, flat);
    }

    // Generic component or path-qualified element: `Path::<Generics>::new(pos...).named(val)...`
    let ctor_path = build_element_path(el, flat);
    let (pos_args, named_args) = split_args(el.args.as_deref(), flat)?;
    let init_expr = quote! { #ctor_path::new(#(#pos_args),*) };

    let has_named_attrs = named_args.iter().any(|a| !a.attrs.is_empty());
    let children_call = match el.children.as_ref() {
        Some(block) => {
            let body = lower_block(block, flat)?;
            Some(quote! {
                ::nativeview_view::LazyChildren::new(move || #body)
            })
        }
        None => None,
    };

    if has_named_attrs {
        let mut stmts = Vec::with_capacity(named_args.len() + 1);
        for arg in named_args {
            let attrs = arg.attrs;
            let method = arg.method;
            let value = arg.value;
            stmts.push(quote! {
                #(#attrs)*
                { __nv_el = __nv_el.#method(#value); }
            });
        }
        if let Some(children) = children_call {
            stmts.push(quote! { __nv_el = __nv_el.children(#children); });
        }
        Ok(quote! {
            {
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
        let children_chain = children_call.map(|c| quote! { .children(#c) });
        Ok(quote! { #init_expr #(#chain)* #children_chain })
    }
}

fn lower_text_element(el: &ElementNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    if let Some(ref ch) = el.children
        && !ch.children.is_empty()
    {
        return Err(syn::Error::new(
            flat.first_span(ch.span),
            "`Text` is a leaf element and cannot have `{ ... }` children",
        ));
    }

    let (mut pos_args, named_args) = split_args(el.args.as_deref(), flat)?;
    let content_expr = if let Some(ref analysis) = el.text_arg {
        // First positional arg is a string literal analyzed by `view-syntax`.
        if !pos_args.is_empty() {
            pos_args.remove(0);
        }
        let span = el
            .args
            .as_ref()
            .and_then(|a| a.first())
            .map_or_else(|| flat.first_span(el.span), |a| flat.first_span(a.value().span));
        interp::lower_string_analysis(analysis, span)?
    } else if !pos_args.is_empty() {
        pos_args.remove(0)
    } else {
        quote! { "" }
    };

    if !pos_args.is_empty() {
        return Err(syn::Error::new(
            flat.first_span(el.span),
            "`Text(...)` accepts at most one positional content argument",
        ));
    }

    let init_expr = quote! { ::nativeview_view::Text(#content_expr) };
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
    let (pos_args, named_args) = split_args(el.args.as_deref(), flat)?;
    let init_expr = if pos_args.is_empty() {
        quote! { ::nativeview_view::LeafNode::new() }
    } else {
        quote! { ::nativeview_view::LeafNode::new(#(#pos_args),*) }
    };
    apply_named_args(init_expr, named_args)
}

fn lower_node_element(el: &ElementNode, flat: &FlatTokens) -> syn::Result<TokenStream> {
    let (pos_args, named_args) = split_args(el.args.as_deref(), flat)?;
    let init_expr = if pos_args.is_empty() {
        quote! { ::nativeview_view::Node::new() }
    } else {
        quote! { ::nativeview_view::Node::new(#(#pos_args),*) }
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
            let child_expr = lower_node(child, flat)?;
            stmts.push(quote! {
                #(#attrs)*
                { __nv_el = __nv_el.child(#child_expr); }
            });
        }
        Ok(quote! {
            {
                let mut __nv_el = #init_expr;
                #(#stmts)*
                __nv_el
            }
        })
    } else {
        let prop_chain = named_args.into_iter().map(|a| {
            let m = a.method;
            let v = a.value;
            quote! { .#m(#v) }
        });
        let mut child_chain = Vec::with_capacity(children.len());
        for child in children {
            let child_expr = lower_node(child, flat)?;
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
                let method = Ident::new(name, flat.first_span(*name_span));
                let val_ts = flat.expr_tokens(value);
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
        .map(|seg| Ident::new(seg, span))
        .collect();
    let generics = el.generics.as_ref().map(|g| {
        let g_ts = flat.expr_tokens(g);
        quote! { :: #g_ts }
    });
    quote! { #leading #(#segments)::* #generics }
}
