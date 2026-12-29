//! `#[story]` attribute macro emitting a zero-linker [`StorySpec`] descriptor and
//! release-zero-overhead lazy registration for zero-argument `fn() -> impl View` examples.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, ExprArray, Ident, ItemFn, Lit, LitStr, Meta, ReturnType, Token};

/// Parsed arguments of `#[story(...)]`.
#[derive(Default)]
struct StoryArgs {
    name: Option<LitStr>,
    group: Option<LitStr>,
    widths: Option<Vec<u32>>,
    contexts: Option<Vec<Expr>>,
}

impl Parse for StoryArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;
            match key.to_string().as_str() {
                "name" => {
                    if args.name.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `#[story]` argument `name`",
                        ));
                    }
                    let lit: LitStr = input.parse().map_err(|_| {
                        syn::Error::new(
                            key.span(),
                            "`#[story(name = ...)]` expects a string literal",
                        )
                    })?;
                    if lit.value().trim().is_empty() {
                        return Err(syn::Error::new(
                            lit.span(),
                            "`#[story(name = ...)]` cannot be empty",
                        ));
                    }
                    args.name = Some(lit);
                }
                "group" => {
                    if args.group.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `#[story]` argument `group`",
                        ));
                    }
                    let lit: LitStr = input.parse().map_err(|_| {
                        syn::Error::new(
                            key.span(),
                            "`#[story(group = ...)]` expects a string literal",
                        )
                    })?;
                    if lit.value().trim().is_empty() {
                        return Err(syn::Error::new(
                            lit.span(),
                            "`#[story(group = ...)]` cannot be empty",
                        ));
                    }
                    args.group = Some(lit);
                }
                "widths" => {
                    if args.widths.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `#[story]` argument `widths`",
                        ));
                    }
                    let arr: ExprArray = input.parse().map_err(|_| {
                        syn::Error::new(
                            key.span(),
                            "`#[story(widths = [...])]` expects an array of positive pixel widths (e.g. `[320, 390, 768, 1280]`)",
                        )
                    })?;
                    let mut parsed = Vec::with_capacity(arr.elems.len());
                    for elem in &arr.elems {
                        let Expr::Lit(expr_lit) = elem else {
                            return Err(syn::Error::new_spanned(
                                elem,
                                "`#[story(widths = [...])]` entries must be positive integer literals",
                            ));
                        };
                        let Lit::Int(int_lit) = &expr_lit.lit else {
                            return Err(syn::Error::new_spanned(
                                elem,
                                "`#[story(widths = [...])]` entries must be positive integer literals",
                            ));
                        };
                        let val: u32 = int_lit.base10_parse().map_err(|_| {
                            syn::Error::new(
                                int_lit.span(),
                                "`#[story(widths = [...])]` entries must fit in `u32`",
                            )
                        })?;
                        if val == 0 || val > 16384 {
                            return Err(syn::Error::new(
                                int_lit.span(),
                                "`#[story(widths = [...])]` width must be in `1..=16384`",
                            ));
                        }
                        parsed.push(val);
                    }
                    args.widths = Some(parsed);
                }
                "contexts" => {
                    if args.contexts.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `#[story]` argument `contexts`",
                        ));
                    }
                    let content;
                    syn::bracketed!(content in input);
                    let exprs: Punctuated<Expr, Token![,]> =
                        content.parse_terminated(Expr::parse, Token![,])?;
                    args.contexts = Some(exprs.into_iter().collect());
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown `#[story]` argument `{other}`; expected one of `name`, `group`, `widths`, `contexts`"
                        ),
                    ));
                }
            }
            if input.peek(Token![,]) {
                let _comma: Token![,] = input.parse()?;
            } else if !input.is_empty() {
                return Err(syn::Error::new(
                    input.span(),
                    "expected `,` between `#[story]` arguments",
                ));
            }
        }
        Ok(args)
    }
}

/// Expands `#[story]` or `#[story(name = "...", group = "...", widths = [...], contexts = [...])]`.
pub(crate) fn expand_story(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = match syn::parse2::<StoryArgs>(attr) {
        Ok(a) => a,
        Err(err) => return err.to_compile_error(),
    };
    let func = match syn::parse2::<ItemFn>(item) {
        Ok(f) => f,
        Err(err) => return err.to_compile_error(),
    };
    match generate_story(args, func) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

fn is_lint_attr(attr: &Attribute) -> bool {
    let p = attr.path();
    p.is_ident("allow")
        || p.is_ident("expect")
        || p.is_ident("warn")
        || p.is_ident("deny")
        || p.is_ident("forbid")
}

fn is_doc_hidden_attr(attr: &Attribute) -> bool {
    if !attr.path().is_ident("doc") {
        return false;
    }
    let Meta::List(list) = &attr.meta else {
        return false;
    };
    let mut hidden = false;
    let _ = list.parse_nested_meta(|meta| {
        if meta.path.is_ident("hidden") {
            hidden = true;
        }
        Ok(())
    });
    hidden
}

fn spec_replicated_attrs(attrs: &[Attribute]) -> Vec<Attribute> {
    attrs
        .iter()
        .filter(|attr| {
            let p = attr.path();
            p.is_ident("cfg")
                || p.is_ident("cfg_attr")
                || p.is_ident("deprecated")
                || is_lint_attr(attr)
                || is_doc_hidden_attr(attr)
        })
        .cloned()
        .collect()
}

fn generate_story(args: StoryArgs, func: ItemFn) -> syn::Result<TokenStream> {
    if let Some(async_kw) = func.sig.asyncness {
        return Err(syn::Error::new_spanned(
            async_kw,
            "`#[story]` functions cannot be `async`",
        ));
    }
    if let Some(const_kw) = func.sig.constness {
        return Err(syn::Error::new_spanned(
            const_kw,
            "`#[story]` functions cannot be `const`",
        ));
    }
    if let Some(unsafe_kw) = func.sig.unsafety {
        return Err(syn::Error::new_spanned(
            unsafe_kw,
            "`#[story]` functions cannot be `unsafe`",
        ));
    }
    if let Some(abi) = &func.sig.abi {
        return Err(syn::Error::new_spanned(
            abi,
            "`#[story]` functions cannot declare an `extern` ABI",
        ));
    }
    if !func.sig.generics.params.is_empty() || func.sig.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &func.sig.generics,
            "`#[story]` functions cannot have generic parameters or `where` clauses",
        ));
    }
    if let Some(first_arg) = func.sig.inputs.first() {
        return Err(syn::Error::new_spanned(
            first_arg,
            "`#[story]` functions must take zero arguments (`fn name() -> impl View`)",
        ));
    }
    if matches!(func.sig.output, ReturnType::Default) {
        return Err(syn::Error::new(
            func.sig.ident.span(),
            "`#[story]` functions must return a view (`-> impl View`)",
        ));
    }

    let view = crate::crate_root::view_crate();
    let vis = &func.vis;
    let attrs = &func.attrs;
    let spec_attrs = spec_replicated_attrs(attrs);
    let fn_ident = &func.sig.ident;
    let ret_ty = &func.sig.output;
    let body = &func.block;
    let spec_fn_ident = format_ident!("{}_story", fn_ident);

    let fn_name_str = fn_ident.to_string();
    let name_lit = args
        .name
        .unwrap_or_else(|| LitStr::new(&fn_name_str, fn_ident.span()));
    let group_lit = args
        .group
        .unwrap_or_else(|| LitStr::new("", fn_ident.span()));
    let widths = args.widths.unwrap_or_default();
    let contexts = args.contexts.unwrap_or_default();

    let fn_span = fn_ident.span();
    let line_expr = quote_spanned! { fn_span => ::core::line!() };
    let col_expr = quote_spanned! { fn_span => ::core::column!() };
    let file_expr = quote_spanned! { fn_span => ::core::file!() };
    let mod_expr = quote_spanned! { fn_span => ::core::module_path!() };

    let contexts_body = if contexts.is_empty() {
        quote! { ::std::vec::Vec::new() }
    } else {
        quote! {
            let __nv_ctxs: ::std::vec::Vec<#view::story::StoryContext> = ::std::vec![#(#contexts),*];
            __nv_ctxs
        }
    };

    Ok(quote! {
        #(#attrs)*
        #[allow(dead_code)]
        #vis fn #fn_ident() #ret_ty {
            if ::core::cfg!(any(debug_assertions, test)) || #view::DEVTOOLS_ENABLED {
                static __NV_STORY_REGISTERED: ::core::sync::atomic::AtomicBool =
                    ::core::sync::atomic::AtomicBool::new(false);
                if !__NV_STORY_REGISTERED.load(::core::sync::atomic::Ordering::Relaxed)
                    && !__NV_STORY_REGISTERED.swap(true, ::core::sync::atomic::Ordering::AcqRel)
                {
                    #[allow(deprecated)]
                    {
                        #view::story::register_story(#spec_fn_ident());
                    }
                }
            }
            #body
        }

        /// Returns the static `StorySpec` descriptor for this `#[story]`.
        #(#spec_attrs)*
        #[allow(dead_code)]
        #vis fn #spec_fn_ident() -> #view::story::StorySpec {
            const __NV_STORY_ID: #view::story::StoryId = #view::story::StoryId::from_location(
                #mod_expr,
                #fn_name_str,
                #file_expr,
                #line_expr,
                #col_expr,
            );
            const __NV_STORY_WIDTHS: &[u32] = &[#(#widths),*];
            fn __nv_story_contexts() -> ::std::vec::Vec<#view::story::StoryContext> {
                #contexts_body
            }
            #[allow(deprecated)]
            fn __nv_story_build() -> #view::AnyView {
                #view::IntoAnyView::into_any_view(#fn_ident())
            }
            #view::story::StorySpec {
                id: __NV_STORY_ID,
                name: #name_lit,
                fn_name: #fn_name_str,
                group: #group_lit,
                module_path: #mod_expr,
                file: #file_expr,
                line: #line_expr,
                column: #col_expr,
                widths: __NV_STORY_WIDTHS,
                contexts: __nv_story_contexts,
                build: __nv_story_build,
            }
        }
    })
}
