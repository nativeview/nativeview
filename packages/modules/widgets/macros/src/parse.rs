//! Attribute and signature parsing plus deterministic schema hashing for `nve-widgets-macros`.

use std::fmt::Write as _;

use proc_macro2::{Span, TokenStream};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned as _;
use syn::{
    Expr, ExprLit, FnArg, Ident, ItemFn, Lit, MetaNameValue, Pat, ReturnType, Token, Type,
    TypePath,
};

pub(crate) struct ActionAttrs {
    pub(crate) name: String,
    pub(crate) reload: String,
    pub(crate) opens_app: bool,
    pub(crate) route: String,
}

pub(crate) struct RpcAttrs {
    pub(crate) procedure: TypePath,
    pub(crate) reload: String,
    pub(crate) prefix: String,
}

pub(crate) struct ParsedParam {
    pub(crate) ident: String,
    pub(crate) ty_tokens: String,
    pub(crate) canonical_ty: String,
    pub(crate) is_toggle: bool,
}

pub(crate) struct ParsedFn {
    pub(crate) vis: String,
    pub(crate) docs: Vec<String>,
    pub(crate) ident: String,
    pub(crate) params: Vec<ParsedParam>,
    pub(crate) ret_ty: String,
    pub(crate) canonical_ret: String,
    pub(crate) body: String,
}

impl Parse for ActionAttrs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let pairs = Punctuated::<MetaNameValue, Token![,]>::parse_terminated(input)?;
        let mut name: Option<String> = None;
        let mut reload: Option<String> = None;
        let mut opens_app = false;
        let mut route = String::new();

        for nv in pairs {
            let key = nv
                .path
                .get_ident()
                .ok_or_else(|| syn::Error::new(nv.path.span(), "expected identifier key"))?
                .to_string();
            match key.as_str() {
                "name" => name = Some(expect_string_lit(&nv.value, "name")?),
                "reload" => reload = Some(expect_string_lit(&nv.value, "reload")?),
                "opens_app" => opens_app = expect_bool_lit(&nv.value, "opens_app")?,
                "route" => route = expect_string_lit(&nv.value, "route")?,
                other => {
                    return Err(syn::Error::new(
                        nv.path.span(),
                        format!("unknown #[widget_action] key `{other}`"),
                    ));
                }
            }
        }

        let name = name.ok_or_else(|| {
            syn::Error::new(Span::call_site(), "#[widget_action] requires `name = \"...\"`")
        })?;
        if name.trim().is_empty() {
            return Err(syn::Error::new(
                Span::call_site(),
                "#[widget_action] `name` must not be empty",
            ));
        }
        let reload = reload.ok_or_else(|| {
            syn::Error::new(
                Span::call_site(),
                "#[widget_action] requires `reload = \"...\"`",
            )
        })?;
        if reload.trim().is_empty() {
            return Err(syn::Error::new(
                Span::call_site(),
                "#[widget_action] `reload` must not be empty",
            ));
        }
        Ok(Self {
            name,
            reload,
            opens_app,
            route,
        })
    }
}

impl Parse for RpcAttrs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut procedure: Option<TypePath> = None;
        let mut reload: Option<String> = None;
        let mut prefix = "/rpc".to_owned();

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            match key.to_string().as_str() {
                "procedure" => {
                    procedure = Some(input.parse::<TypePath>()?);
                }
                "reload" => {
                    let expr: Expr = input.parse()?;
                    reload = Some(expect_string_lit(&expr, "reload")?);
                }
                "prefix" => {
                    let expr: Expr = input.parse()?;
                    prefix = expect_string_lit(&expr, "prefix")?;
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!("unknown #[widget_rpc] key `{other}`"),
                    ));
                }
            }
            if input.peek(Token![,]) {
                let _comma: Token![,] = input.parse()?;
            }
        }

        let procedure = procedure.ok_or_else(|| {
            syn::Error::new(
                Span::call_site(),
                "#[widget_rpc] requires `procedure = <ProcedureType>`",
            )
        })?;
        let reload = reload.ok_or_else(|| {
            syn::Error::new(Span::call_site(), "#[widget_rpc] requires `reload = \"...\"`")
        })?;
        if reload.trim().is_empty() {
            return Err(syn::Error::new(
                Span::call_site(),
                "#[widget_rpc] `reload` must not be empty",
            ));
        }
        Ok(Self {
            procedure,
            reload,
            prefix,
        })
    }
}

fn expect_string_lit(expr: &Expr, key: &str) -> syn::Result<String> {
    if let Expr::Lit(ExprLit {
        lit: Lit::Str(s), ..
    }) = expr
    {
        Ok(s.value())
    } else {
        Err(syn::Error::new(
            expr.span(),
            format!("`{key}` expects a string literal"),
        ))
    }
}

fn expect_bool_lit(expr: &Expr, key: &str) -> syn::Result<bool> {
    if let Expr::Lit(ExprLit {
        lit: Lit::Bool(b), ..
    }) = expr
    {
        Ok(b.value())
    } else {
        Err(syn::Error::new(
            expr.span(),
            format!("`{key}` expects a bool literal"),
        ))
    }
}

fn canonicalize_tokens(stream: impl std::fmt::Display) -> String {
    stream.to_string().chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_bool_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Path(TypePath { qself: None, path })
            if path.is_ident("bool")
                || (path.segments.len() == 2
                    && path.segments[0].ident == "core"
                    && path.segments[1].ident == "bool")
    )
}

pub(crate) fn parse_fn(item: TokenStream, macro_name: &str) -> syn::Result<ParsedFn> {
    let func: ItemFn = syn::parse2(item)?;
    if func.sig.asyncness.is_some() {
        return Err(syn::Error::new(
            func.sig.asyncness.span(),
            format!("{macro_name} functions must be synchronous pure constructors"),
        ));
    }
    if func.sig.unsafety.is_some() {
        return Err(syn::Error::new(
            func.sig.unsafety.span(),
            format!("{macro_name} functions cannot be unsafe"),
        ));
    }
    if !func.sig.generics.params.is_empty() || func.sig.generics.where_clause.is_some() {
        return Err(syn::Error::new(
            func.sig.generics.span(),
            format!("{macro_name} functions cannot declare generic parameters"),
        ));
    }

    let mut params = Vec::new();
    let mut toggle_count = 0usize;
    for arg in &func.sig.inputs {
        let FnArg::Typed(pat_ty) = arg else {
            return Err(syn::Error::new(
                arg.span(),
                format!("{macro_name} functions cannot take a `self` receiver"),
            ));
        };
        let mut is_toggle = false;
        for attr in &pat_ty.attrs {
            if attr.path().is_ident("toggle_value") {
                is_toggle = true;
                toggle_count += 1;
            } else {
                return Err(syn::Error::new(
                    attr.span(),
                    format!("unsupported parameter attribute in {macro_name}"),
                ));
            }
        }
        if is_toggle && !is_bool_type(&pat_ty.ty) {
            return Err(syn::Error::new(
                pat_ty.ty.span(),
                "#[toggle_value] parameter must have type `bool`",
            ));
        }
        let Pat::Ident(pat_ident) = pat_ty.pat.as_ref() else {
            return Err(syn::Error::new(
                pat_ty.pat.span(),
                format!("{macro_name} parameters must be simple identifiers"),
            ));
        };
        let ty_tokens = quote_tokens(pat_ty.ty.as_ref());
        let canonical_ty = canonicalize_tokens(&ty_tokens);
        params.push(ParsedParam {
            ident: pat_ident.ident.to_string(),
            ty_tokens,
            canonical_ty,
            is_toggle,
        });
    }
    if toggle_count > 1 {
        return Err(syn::Error::new(
            func.sig.span(),
            format!("{macro_name} allows at most one #[toggle_value] parameter"),
        ));
    }

    let ret_ty = match &func.sig.output {
        ReturnType::Default => {
            return Err(syn::Error::new(
                func.sig.span(),
                format!("{macro_name} function must return an explicit op or RpcWidgetIntent type"),
            ));
        }
        ReturnType::Type(_, ty) => quote_tokens(ty.as_ref()),
    };
    let canonical_ret = canonicalize_tokens(&ret_ty);

    let mut docs = Vec::new();
    for attr in &func.attrs {
        if attr.path().is_ident("doc") {
            docs.push(quote_tokens(attr));
        }
    }

    Ok(ParsedFn {
        vis: quote_tokens(&func.vis),
        docs,
        ident: func.sig.ident.to_string(),
        params,
        ret_ty,
        canonical_ret,
        body: quote_tokens(func.block.as_ref()),
    })
}

pub(crate) fn quote_tokens<T: syn::spanned::Spanned + ToTokensShim>(node: &T) -> String {
    node.to_token_string()
}

pub(crate) trait ToTokensShim {
    fn to_token_string(&self) -> String;
}

impl ToTokensShim for syn::Visibility {
    fn to_token_string(&self) -> String {
        match self {
            Self::Public(_) => "pub".to_owned(),
            Self::Restricted(r) => {
                let mut s = String::from("pub(");
                if r.in_token.is_some() {
                    s.push_str("in ");
                }
                s.push_str(&syn_to_string(&r.path));
                s.push(')');
                s
            }
            Self::Inherited => String::new(),
        }
    }
}

impl ToTokensShim for syn::Attribute {
    fn to_token_string(&self) -> String {
        let mut s = String::new();
        if let syn::Meta::NameValue(nv) = &self.meta
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(lit), ..
            }) = &nv.value
        {
            let _ = write!(s, "#[doc = {:?}]", lit.value());
        }
        s
    }
}

impl ToTokensShim for Type {
    fn to_token_string(&self) -> String {
        syn_to_string(self)
    }
}

impl ToTokensShim for TypePath {
    fn to_token_string(&self) -> String {
        syn_to_string(self)
    }
}

impl ToTokensShim for syn::Block {
    fn to_token_string(&self) -> String {
        syn_to_string(self)
    }
}

fn syn_to_string<T: syn::__private::ToTokens>(value: &T) -> String {
    let mut ts = TokenStream::new();
    value.to_tokens(&mut ts);
    ts.to_string()
}

/// Deterministic signature string hashed into `SCHEMA_HASH` for both `#[widget_action]` and
/// `#[widget_rpc]`. Changing parameter count, order, type, or toggle annotation flips the hash.
pub(crate) fn build_args_signature(params: &[ParsedParam], canonical_ret: &str) -> String {
    let mut sig = String::new();
    for p in params {
        sig.push(if p.is_toggle { 'T' } else { 'S' });
        sig.push(':');
        sig.push_str(&p.canonical_ty);
        sig.push(';');
    }
    sig.push_str("->");
    sig.push_str(canonical_ret);
    sig
}

pub(crate) fn compute_action_schema_hash(name: &str, args_sig: &str) -> u64 {
    let mut buf = Vec::with_capacity(32 + name.len() + args_sig.len());
    buf.extend_from_slice(b"nve.widget.action.schema.v1\0");
    buf.extend_from_slice(name.as_bytes());
    buf.push(0);
    buf.extend_from_slice(args_sig.as_bytes());
    nve_hash::xxh64(&buf, 0)
}
