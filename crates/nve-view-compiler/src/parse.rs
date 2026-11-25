//! `view!` syntax (rsx-compatible subset):
//!
//! ```text
//! nodes   := node*
//! node    := element | "literal {interp}" | if | for | { expr }
//! element := tag { (attr ,?)* node* }          attr := ident : expr
//! if      := if cond { nodes } (else if … | else { nodes })?
//! for     := for pat in expr { nodes }         (`(i, x) in src.enumerate()`: i is a reactive index)
//! ```

use proc_macro2::Span;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{braced, Expr, Ident, LitStr, Pat, Token};

#[allow(clippy::large_enum_variant)] // compile-time AST, a handful per invocation
pub enum Node {
    Element(Element),
    Text(LitStr),
    If(IfNode),
    For(ForNode),
    Expr(Expr),
}

pub struct Element {
    pub tag: Ident,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
}

pub struct Attr {
    pub name: Ident,
    pub value: Expr,
}

pub struct IfNode {
    pub branches: Vec<(Expr, Vec<Node>)>,
    pub otherwise: Option<Vec<Node>>,
}

pub struct ForNode {
    pub pat: Pat,
    pub src: Expr,
    pub body: Vec<Node>,
}

pub struct Nodes(pub Vec<Node>);

impl Parse for Nodes {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut out = Vec::new();
        while !input.is_empty() {
            out.push(input.parse()?);
        }
        Ok(Nodes(out))
    }
}

fn parse_block(input: ParseStream) -> syn::Result<Vec<Node>> {
    let content;
    braced!(content in input);
    Ok(content.parse::<Nodes>()?.0)
}

impl Parse for Node {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(LitStr) {
            return Ok(Node::Text(input.parse()?));
        }
        if input.peek(Token![if]) {
            return Ok(Node::If(parse_if(input)?));
        }
        if input.peek(Token![for]) {
            input.parse::<Token![for]>()?;
            let pat = Pat::parse_multi_with_leading_vert(input)?;
            input.parse::<Token![in]>()?;
            let src = Expr::parse_without_eager_brace(input)?;
            let body = parse_block(input)?;
            return Ok(Node::For(ForNode { pat, src, body }));
        }
        if input.peek(syn::token::Brace) {
            let content;
            braced!(content in input);
            return Ok(Node::Expr(content.parse()?));
        }
        let tag = Ident::parse_any(input)?;
        let content;
        braced!(content in input);
        let mut attrs = Vec::new();
        let mut children = Vec::new();
        while !content.is_empty() {
            let is_attr = (content.peek(Ident::peek_any) && content.peek2(Token![:]) && !content.peek2(Token![::]))
                && children.is_empty();
            if is_attr {
                let name = Ident::parse_any(&content)?;
                content.parse::<Token![:]>()?;
                let value = content.parse()?;
                attrs.push(Attr { name, value });
                if !content.is_empty() {
                    content.parse::<Token![,]>()?;
                }
            } else {
                children.push(content.parse()?);
                if content.peek(Token![,]) {
                    content.parse::<Token![,]>()?;
                }
            }
        }
        Ok(Node::Element(Element { tag, attrs, children }))
    }
}

fn parse_if(input: ParseStream) -> syn::Result<IfNode> {
    let mut branches = Vec::new();
    let mut otherwise = None;
    loop {
        input.parse::<Token![if]>()?;
        let cond = Expr::parse_without_eager_brace(input)?;
        branches.push((cond, parse_block(input)?));
        if !input.peek(Token![else]) {
            break;
        }
        input.parse::<Token![else]>()?;
        if !input.peek(Token![if]) {
            otherwise = Some(parse_block(input)?);
            break;
        }
    }
    Ok(IfNode { branches, otherwise })
}

/// One piece of an interpolated literal (`"Count: {count}"`).
#[allow(clippy::large_enum_variant)]
pub enum Seg {
    Lit(String),
    Expr(Expr),
}

/// Splits a literal into text and `{expr}` segments (`{{`/`}}` escape braces).
pub fn interpolate(lit: &LitStr) -> syn::Result<Vec<Seg>> {
    let s = lit.value();
    let span: Span = lit.span();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                cur.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                cur.push('}');
            }
            '{' => {
                let mut inner = String::new();
                let mut depth = 1;
                for c in chars.by_ref() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    inner.push(c);
                }
                if depth != 0 {
                    return Err(syn::Error::new(span, "unclosed `{` in interpolated literal"));
                }
                let expr: Expr = syn::parse_str(&inner).map_err(|_| {
                    syn::Error::new(span, format!("`{{{inner}}}`: only expressions are supported (no format specs; format in a memo)"))
                })?;
                if !cur.is_empty() {
                    out.push(Seg::Lit(std::mem::take(&mut cur)));
                }
                out.push(Seg::Expr(respan(expr, span)));
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(Seg::Lit(cur));
    }
    Ok(out)
}

fn respan(e: Expr, span: Span) -> Expr {
    let ts: proc_macro2::TokenStream = quote::quote!(#e)
        .into_iter()
        .map(|mut t| {
            t.set_span(span);
            t
        })
        .collect();
    syn::parse2(ts).unwrap()
}

/// `true` when the literal contains no `{expr}`.
pub fn is_static(lit: &LitStr) -> bool {
    let s = lit.value();
    !s.replace("{{", "").replace("}}", "").contains('{')
}
