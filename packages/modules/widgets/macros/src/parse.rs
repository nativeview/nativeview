//! Attribute and signature parsing plus deterministic schema hashing for `nativeview-widgets-macros`.

use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned as _;
use syn::{
    Attribute, Block, Expr, ExprLit, FnArg, Ident, ItemFn, Lit, Meta, MetaNameValue, Pat, PatIdent,
    ReturnType, Token, Type, TypePath, Visibility,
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
    pub(crate) pat_ident: PatIdent,
    pub(crate) ty: Type,
    pub(crate) canonical_ty: String,
    pub(crate) is_toggle: bool,
}

pub(crate) struct ParsedFn {
    pub(crate) vis: Visibility,
    pub(crate) attrs: Vec<Attribute>,
    pub(crate) ident: Ident,
    pub(crate) params: Vec<ParsedParam>,
    pub(crate) ret_ty: Type,
    pub(crate) canonical_ret: String,
    pub(crate) body: Box<Block>,
}

impl Parse for ActionAttrs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let pairs = Punctuated::<MetaNameValue, Token![,]>::parse_terminated(input)?;
        let mut name: Option<String> = None;
        let mut reload: Option<String> = None;
        let mut opens_app: Option<(bool, Span)> = None;
        let mut route: Option<String> = None;

        for nv in pairs {
            let key_ident = nv
                .path
                .get_ident()
                .ok_or_else(|| syn::Error::new(nv.path.span(), "expected identifier key"))?;
            let key = key_ident.to_string();
            match key.as_str() {
                "name" => {
                    if name.is_some() {
                        return Err(syn::Error::new(
                            key_ident.span(),
                            "duplicate #[widget_action] key `name`",
                        ));
                    }
                    name = Some(expect_string_lit(&nv.value, "name")?);
                }
                "reload" => {
                    if reload.is_some() {
                        return Err(syn::Error::new(
                            key_ident.span(),
                            "duplicate #[widget_action] key `reload`",
                        ));
                    }
                    reload = Some(expect_string_lit(&nv.value, "reload")?);
                }
                "opens_app" => {
                    if opens_app.is_some() {
                        return Err(syn::Error::new(
                            key_ident.span(),
                            "duplicate #[widget_action] key `opens_app`",
                        ));
                    }
                    opens_app = Some((expect_bool_lit(&nv.value, "opens_app")?, nv.value.span()));
                }
                "route" => {
                    if route.is_some() {
                        return Err(syn::Error::new(
                            key_ident.span(),
                            "duplicate #[widget_action] key `route`",
                        ));
                    }
                    route = Some(expect_string_lit(&nv.value, "route")?);
                }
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
        let (opens_app_val, opens_app_span) = opens_app.unwrap_or((false, Span::call_site()));
        let route = route.unwrap_or_default();
        if opens_app_val && route.trim().is_empty() {
            return Err(syn::Error::new(
                opens_app_span,
                "#[widget_action] with `opens_app = true` requires a non-empty `route = \"...\"`",
            ));
        }

        Ok(Self {
            name,
            reload,
            opens_app: opens_app_val,
            route,
        })
    }
}

impl Parse for RpcAttrs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut procedure: Option<TypePath> = None;
        let mut reload: Option<String> = None;
        let mut prefix: Option<String> = None;

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            match key.to_string().as_str() {
                "procedure" => {
                    if procedure.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate #[widget_rpc] key `procedure`",
                        ));
                    }
                    procedure = Some(input.parse::<TypePath>()?);
                }
                "reload" => {
                    if reload.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate #[widget_rpc] key `reload`",
                        ));
                    }
                    let expr: Expr = input.parse()?;
                    reload = Some(expect_string_lit(&expr, "reload")?);
                }
                "prefix" => {
                    if prefix.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate #[widget_rpc] key `prefix`",
                        ));
                    }
                    let expr: Expr = input.parse()?;
                    prefix = Some(expect_string_lit(&expr, "prefix")?);
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!("unknown #[widget_rpc] key `{other}`"),
                    ));
                }
            }
            if !input.is_empty() {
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
            prefix: prefix.unwrap_or_else(|| "/rpc".to_owned()),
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

fn canonicalize_tokens(node: &impl ToTokens) -> String {
    node.to_token_stream()
        .to_string()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn is_bool_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Path(TypePath { qself: None, path })
            if path.is_ident("bool")
                || (path.segments.len() == 2
                    && (path.segments[0].ident == "core" || path.segments[0].ident == "std")
                    && path.segments[1].ident == "bool")
                || (path.segments.len() == 3
                    && (path.segments[0].ident == "core" || path.segments[0].ident == "std")
                    && path.segments[1].ident == "primitive"
                    && path.segments[2].ident == "bool")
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
                if !matches!(attr.meta, Meta::Path(_)) {
                    return Err(syn::Error::new(
                        attr.span(),
                        "#[toggle_value] does not accept arguments",
                    ));
                }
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
        if pat_ident.subpat.is_some() {
            return Err(syn::Error::new(
                pat_ident.span(),
                format!("{macro_name} parameters cannot use `@` subpatterns"),
            ));
        }
        let ty = (*pat_ty.ty).clone();
        let canonical_ty = canonicalize_tokens(&ty);
        params.push(ParsedParam {
            pat_ident: pat_ident.clone(),
            ty,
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
        ReturnType::Type(_, ty) => (**ty).clone(),
    };
    let canonical_ret = canonicalize_tokens(&ret_ty);

    Ok(ParsedFn {
        vis: func.vis,
        attrs: func.attrs,
        ident: func.sig.ident,
        params,
        ret_ty,
        canonical_ret,
        body: func.block,
    })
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
    buf.extend_from_slice(b"nv.widget.action.schema.v1\0");
    buf.extend_from_slice(name.as_bytes());
    buf.push(0);
    buf.extend_from_slice(args_sig.as_bytes());
    nativeview_hash::xxh64(&buf, 0)
}
