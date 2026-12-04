//! `#[component]` attribute macro transforming a component function into a lazy concrete `View`
//! struct (monomorphization firewall) with positional `::new(...)`, chainable setters, and a
//! required-props typestate `::builder()`.

mod builder;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Attribute, Expr, FnArg, GenericArgument, ItemFn, Pat, PathArguments, ReturnType, Token, Type,
    TypePath,
};

use builder::generate_typestate_builder;

#[derive(Default)]
pub(crate) struct PropAttr {
    pub(crate) default: bool,
    pub(crate) default_expr: Option<Expr>,
    pub(crate) optional: bool,
    pub(crate) into: bool,
    pub(crate) strip_option: bool,
    pub(crate) required: bool,
}

impl PropAttr {
    fn parse_from_attrs(attrs: &mut Vec<Attribute>) -> syn::Result<Self> {
        let mut out = Self::default();
        let mut kept = Vec::with_capacity(attrs.len());
        for attr in attrs.drain(..) {
            if !attr.path().is_ident("prop") {
                kept.push(attr);
                continue;
            }
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("default") {
                    out.default = true;
                    if meta.input.peek(Token![=]) {
                        let _eq: Token![=] = meta.input.parse()?;
                        out.default_expr = Some(meta.input.parse()?);
                    }
                    Ok(())
                } else if meta.path.is_ident("optional") {
                    out.optional = true;
                    Ok(())
                } else if meta.path.is_ident("into") {
                    out.into = true;
                    Ok(())
                } else if meta.path.is_ident("strip_option") {
                    out.strip_option = true;
                    Ok(())
                } else if meta.path.is_ident("required") {
                    out.required = true;
                    Ok(())
                } else {
                    Err(meta.error(
                        "unsupported `#[prop(...)]` option; expected `default`, `default = expr`, `optional`, `into`, `strip_option`, or `required`",
                    ))
                }
            })?;
        }
        *attrs = kept;
        Ok(out)
    }
}

#[derive(Clone)]
pub(crate) enum PropKind {
    Prop(Type),
    OptProp(Type),
    TextProp,
    OptTextProp,
    AnyView,
    ChildrenFn,
    OptAnyView,
    OptChildrenFn,
    OptionInner(Type),
    Plain,
}

pub(crate) struct ComponentProp {
    pub(crate) field_ident: Ident,
    pub(crate) fn_pat: Pat,
    pub(crate) ty: Type,
    pub(crate) kind: PropKind,
    pub(crate) attr: PropAttr,
    pub(crate) is_optional: bool,
}

impl ComponentProp {
    fn is_children_slot(&self) -> bool {
        self.field_ident == "children"
            && matches!(
                self.kind,
                PropKind::AnyView
                    | PropKind::ChildrenFn
                    | PropKind::OptAnyView
                    | PropKind::OptChildrenFn
            )
    }

    /// Returns `(extra_marker_generic, arg_type, convert_expr)` for a parameter named `val_ident`.
    pub(crate) fn input_spec(
        &self,
        marker: &Ident,
        val_ident: &Ident,
    ) -> (Option<Ident>, TokenStream, TokenStream) {
        match &self.kind {
            PropKind::Prop(inner) => (
                Some(marker.clone()),
                quote! { impl ::nativeview_view::IntoProp<#inner, #marker> },
                quote! { ::nativeview_view::IntoProp::into_prop(#val_ident) },
            ),
            PropKind::OptProp(inner) => (
                Some(marker.clone()),
                quote! { impl ::nativeview_view::IntoOptProp<#inner, #marker> },
                quote! { ::nativeview_view::IntoOptProp::into_opt_prop(#val_ident) },
            ),
            PropKind::TextProp => (
                Some(marker.clone()),
                quote! { impl ::nativeview_view::IntoTextProp<#marker> },
                quote! { ::nativeview_view::IntoTextProp::into_text_prop(#val_ident) },
            ),
            PropKind::OptTextProp => (
                Some(marker.clone()),
                quote! { impl ::nativeview_view::IntoOptTextProp<#marker> },
                quote! { ::nativeview_view::IntoOptTextProp::into_opt_text_prop(#val_ident) },
            ),
            PropKind::AnyView => (
                None,
                quote! { impl ::nativeview_view::IntoAnyView },
                quote! { ::nativeview_view::IntoAnyView::into_any_view(#val_ident) },
            ),
            PropKind::ChildrenFn => (
                Some(marker.clone()),
                quote! { impl ::nativeview_view::IntoChildrenFn<#marker> },
                quote! { ::nativeview_view::IntoChildrenFn::into_children_fn(#val_ident) },
            ),
            PropKind::OptAnyView => {
                if self.attr.strip_option || self.is_children_slot() {
                    (
                        None,
                        quote! { impl ::nativeview_view::IntoAnyView },
                        quote! {
                            ::core::option::Option::Some(
                                ::nativeview_view::IntoAnyView::into_any_view(#val_ident)
                            )
                        },
                    )
                } else {
                    let ty = &self.ty;
                    (None, quote! { #ty }, quote! { #val_ident })
                }
            }
            PropKind::OptChildrenFn => {
                if self.attr.strip_option || self.is_children_slot() {
                    (
                        Some(marker.clone()),
                        quote! { impl ::nativeview_view::IntoChildrenFn<#marker> },
                        quote! {
                            ::core::option::Option::Some(
                                ::nativeview_view::IntoChildrenFn::into_children_fn(#val_ident)
                            )
                        },
                    )
                } else {
                    let ty = &self.ty;
                    (None, quote! { #ty }, quote! { #val_ident })
                }
            }
            PropKind::OptionInner(inner) => {
                if self.attr.strip_option {
                    if self.attr.into {
                        (
                            None,
                            quote! { impl ::core::convert::Into<#inner> },
                            quote! { ::core::option::Option::Some(::core::convert::Into::into(#val_ident)) },
                        )
                    } else {
                        (
                            None,
                            quote! { #inner },
                            quote! { ::core::option::Option::Some(#val_ident) },
                        )
                    }
                } else if self.attr.into {
                    let ty = &self.ty;
                    (
                        None,
                        quote! { impl ::core::convert::Into<#ty> },
                        quote! { ::core::convert::Into::into(#val_ident) },
                    )
                } else {
                    let ty = &self.ty;
                    (None, quote! { #ty }, quote! { #val_ident })
                }
            }
            PropKind::Plain => {
                let ty = &self.ty;
                if self.attr.into {
                    (
                        None,
                        quote! { impl ::core::convert::Into<#ty> },
                        quote! { ::core::convert::Into::into(#val_ident) },
                    )
                } else {
                    (None, quote! { #ty }, quote! { #val_ident })
                }
            }
        }
    }

    pub(crate) fn default_init_expr(&self) -> TokenStream {
        if let Some(ref expr) = self.attr.default_expr {
            return match &self.kind {
                PropKind::Prop(_) => quote! { ::nativeview_view::IntoProp::into_prop(#expr) },
                PropKind::OptProp(_) => quote! { ::nativeview_view::IntoOptProp::into_opt_prop(#expr) },
                PropKind::TextProp => quote! { ::nativeview_view::IntoTextProp::into_text_prop(#expr) },
                PropKind::OptTextProp => quote! { ::nativeview_view::IntoOptTextProp::into_opt_text_prop(#expr) },
                PropKind::AnyView => quote! { ::nativeview_view::IntoAnyView::into_any_view(#expr) },
                PropKind::ChildrenFn => quote! { ::nativeview_view::IntoChildrenFn::into_children_fn(#expr) },
                PropKind::OptAnyView if self.attr.strip_option => quote! {
                    ::core::option::Option::Some(::nativeview_view::IntoAnyView::into_any_view(#expr))
                },
                PropKind::OptChildrenFn if self.attr.strip_option => quote! {
                    ::core::option::Option::Some(::nativeview_view::IntoChildrenFn::into_children_fn(#expr))
                },
                PropKind::OptionInner(_) if self.attr.strip_option => {
                    if self.attr.into {
                        quote! { ::core::option::Option::Some(::core::convert::Into::into(#expr)) }
                    } else {
                        quote! { ::core::option::Option::Some(#expr) }
                    }
                }
                _ if self.attr.into => quote! { ::core::convert::Into::into(#expr) },
                _ => quote! { #expr },
            };
        }

        match &self.kind {
            PropKind::AnyView => quote! { ::nativeview_view::AnyView::empty() },
            PropKind::ChildrenFn => quote! { ::nativeview_view::ChildrenFn::new(|| ()) },
            PropKind::OptAnyView | PropKind::OptChildrenFn | PropKind::OptionInner(_) => {
                quote! { ::core::option::Option::None }
            }
            _ => quote! { ::core::default::Default::default() },
        }
    }
}

pub(crate) fn expand_component(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(
            Span::call_site(),
            "`#[component]` does not accept arguments",
        )
        .to_compile_error();
    }
    let func = match syn::parse2::<ItemFn>(item) {
        Ok(f) => f,
        Err(err) => return err.to_compile_error(),
    };
    match generate_component(func) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

fn generate_component(func: ItemFn) -> syn::Result<TokenStream> {
    if func.sig.asyncness.is_some() {
        return Err(syn::Error::new_spanned(
            func.sig.asyncness,
            "`#[component]` functions cannot be `async`",
        ));
    }

    let vis = &func.vis;
    let struct_name = &func.sig.ident;
    let builder_name = format_ident!("{struct_name}Builder");
    let fn_attrs = &func.attrs;
    let body = &func.block;
    let ret_ty = match &func.sig.output {
        ReturnType::Default => quote! { () },
        ReturnType::Type(_, ty) => quote! { #ty },
    };

    let mut props = Vec::with_capacity(func.sig.inputs.len());
    for (idx, arg) in func.sig.inputs.into_iter().enumerate() {
        match arg {
            FnArg::Receiver(r) => {
                return Err(syn::Error::new_spanned(
                    r,
                    "`#[component]` functions cannot take `self`",
                ));
            }
            FnArg::Typed(mut pat_type) => {
                let prop_attr = PropAttr::parse_from_attrs(&mut pat_type.attrs)?;
                let field_ident = extract_field_ident(&pat_type.pat, idx)?;
                let ty = (*pat_type.ty).clone();
                let kind = classify_prop_type(&ty);
                let auto_children = field_ident == "children"
                    && matches!(
                        kind,
                        PropKind::AnyView
                            | PropKind::ChildrenFn
                            | PropKind::OptAnyView
                            | PropKind::OptChildrenFn
                    );
                let is_optional = !prop_attr.required
                    && (prop_attr.default || prop_attr.optional || auto_children);
                props.push(ComponentProp {
                    field_ident,
                    fn_pat: (*pat_type.pat).clone(),
                    ty,
                    kind,
                    attr: prop_attr,
                    is_optional,
                });
            }
        }
    }

    let generics = &func.sig.generics;
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    let field_defs: Vec<TokenStream> = props
        .iter()
        .map(|p| {
            let ident = &p.field_ident;
            let ty = &p.ty;
            quote! { #ident: #ty }
        })
        .collect();

    let field_idents: Vec<&Ident> = props.iter().map(|p| &p.field_ident).collect();
    let render_params: Vec<TokenStream> = props
        .iter()
        .map(|p| {
            let pat = &p.fn_pat;
            let ty = &p.ty;
            quote! { #pat: #ty }
        })
        .collect();

    let required_props: Vec<(usize, &ComponentProp)> = props
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.is_optional)
        .collect();
    let optional_props: Vec<(usize, &ComponentProp)> = props
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_optional)
        .collect();

    let mut new_generics: Vec<Ident> = Vec::new();
    let mut new_params: Vec<TokenStream> = Vec::new();
    let mut new_field_inits: Vec<TokenStream> = Vec::new();

    for (idx, prop) in props.iter().enumerate() {
        let ident = &prop.field_ident;
        if prop.is_optional {
            let init = prop.default_init_expr();
            new_field_inits.push(quote! { #ident: #init });
        } else {
            let marker = format_ident!("__NvM{idx}");
            let (m_gen, arg_ty, conv) = prop.input_spec(&marker, ident);
            if let Some(m) = m_gen {
                new_generics.push(m);
            }
            new_params.push(quote! { #ident: #arg_ty });
            new_field_inits.push(quote! { #ident: #conv });
        }
    }

    let new_gen_tokens = if new_generics.is_empty() {
        quote! {}
    } else {
        quote! { <#(#new_generics),*> }
    };

    let direct_setters: Vec<TokenStream> = props
        .iter()
        .map(|prop| {
            let ident = &prop.field_ident;
            let marker = format_ident!("__NvM");
            let val_ident = format_ident!("__nv_val");
            let (m_gen, arg_ty, conv) = prop.input_spec(&marker, &val_ident);
            let m_tok = m_gen.map(|m| quote! { <#m> });
            quote! {
                #[inline]
                pub fn #ident #m_tok(mut self, #val_ident: #arg_ty) -> Self {
                    self.#ident = #conv;
                    self
                }
            }
        })
        .collect();

    let builder_items = if required_props.is_empty() {
        quote! {
            impl #impl_generics #struct_name #ty_generics #where_clause {
                #[inline]
                pub fn builder() -> Self {
                    Self::new()
                }

                #[inline]
                pub fn build(self) -> Self {
                    self
                }
            }
        }
    } else {
        generate_typestate_builder(
            vis,
            struct_name,
            &builder_name,
            generics,
            &props,
            &required_props,
            &optional_props,
        )
    };

    Ok(quote! {
        #(#fn_attrs)*
        #[allow(non_camel_case_types)]
        #vis struct #struct_name #generics #where_clause {
            #(#field_defs,)*
        }

        impl #impl_generics #struct_name #ty_generics #where_clause {
            #[inline]
            #[allow(clippy::too_many_arguments)]
            pub fn new #new_gen_tokens(#(#new_params),*) -> Self {
                Self {
                    #(#new_field_inits,)*
                }
            }

            #(#direct_setters)*

            #[allow(clippy::too_many_arguments, non_snake_case)]
            fn __nv_render(#(#render_params),*) -> #ret_ty {
                #body
            }

            fn mount_body(
                self,
                cx: &mut ::nativeview_view::MountCx<'_>,
                target: &mut ::nativeview_view::ChildTarget<'_>,
            ) {
                let Self { #(#field_idents),* } = self;
                cx.in_child_scope(move |cx| {
                    let __nv_view = Self::__nv_render(#(#field_idents),*);
                    ::nativeview_view::View::mount(__nv_view, cx, target);
                });
            }
        }

        impl #impl_generics ::nativeview_view::View for #struct_name #ty_generics #where_clause {
            #[inline]
            fn mount(
                self,
                cx: &mut ::nativeview_view::MountCx<'_>,
                target: &mut ::nativeview_view::ChildTarget<'_>,
            ) {
                self.mount_body(cx, target);
            }
        }

        #builder_items
    })
}

fn extract_field_ident(pat: &Pat, idx: usize) -> syn::Result<Ident> {
    match pat {
        Pat::Ident(pi) => Ok(pi.ident.clone()),
        Pat::Wild(w) => Ok(format_ident!("__nv_arg{idx}", span = w.underscore_token.span)),
        other => Err(syn::Error::new_spanned(
            other,
            "`#[component]` parameters must be simple identifiers",
        )),
    }
}

fn classify_prop_type(ty: &Type) -> PropKind {
    let Type::Path(TypePath { qself: None, path }) = ty else {
        return PropKind::Plain;
    };
    let Some(last) = path.segments.last() else {
        return PropKind::Plain;
    };
    let name = last.ident.to_string();
    match name.as_str() {
        "Prop" => first_type_arg(&last.arguments)
            .map_or(PropKind::Plain, |t| PropKind::Prop(t.clone())),
        "OptProp" => first_type_arg(&last.arguments)
            .map_or(PropKind::Plain, |t| PropKind::OptProp(t.clone())),
        "TextProp" => PropKind::TextProp,
        "OptTextProp" => PropKind::OptTextProp,
        "AnyView" => PropKind::AnyView,
        "ChildrenFn" => PropKind::ChildrenFn,
        "Option" => match first_type_arg(&last.arguments) {
            Some(inner) => match classify_prop_type(inner) {
                PropKind::AnyView => PropKind::OptAnyView,
                PropKind::ChildrenFn => PropKind::OptChildrenFn,
                _ => PropKind::OptionInner(inner.clone()),
            },
            None => PropKind::Plain,
        },
        _ => PropKind::Plain,
    }
}

fn first_type_arg(args: &PathArguments) -> Option<&Type> {
    let PathArguments::AngleBracketed(ab) = args else {
        return None;
    };
    ab.args.iter().find_map(|a| match a {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    })
}
