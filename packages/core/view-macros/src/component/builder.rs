//! Required-props typestate `::builder()` generator for `#[component]`.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{Attribute, GenericParam};

use super::ComponentProp;

#[allow(clippy::too_many_arguments)]
pub(super) fn generate_typestate_builder(
    vis: &syn::Visibility,
    struct_name: &Ident,
    builder_name: &Ident,
    generics: &syn::Generics,
    shared_attrs: &[Attribute],
    has_struct_phantom: bool,
    all_props: &[ComponentProp],
    required_props: &[(usize, &ComponentProp)],
    optional_props: &[(usize, &ComponentProp)],
) -> TokenStream {
    let where_clause = &generics.where_clause;
    let (orig_impl_generics, orig_ty_generics, _) = generics.split_for_impl();

    let mut lifetimes_def: Vec<TokenStream> = Vec::new();
    let mut lifetimes_arg: Vec<TokenStream> = Vec::new();
    let mut types_def: Vec<TokenStream> = Vec::new();
    let mut types_arg: Vec<TokenStream> = Vec::new();
    let mut consts_def: Vec<TokenStream> = Vec::new();
    let mut consts_arg: Vec<TokenStream> = Vec::new();

    for param in &generics.params {
        match param {
            GenericParam::Lifetime(lt) => {
                lifetimes_def.push(quote! { #lt });
                let l = &lt.lifetime;
                lifetimes_arg.push(quote! { #l });
            }
            GenericParam::Type(tp) => {
                let mut stripped = tp.clone();
                stripped.eq_token = None;
                stripped.default = None;
                types_def.push(quote! { #stripped });
                let id = &tp.ident;
                types_arg.push(quote! { #id });
            }
            GenericParam::Const(cp) => {
                let mut stripped = cp.clone();
                stripped.eq_token = None;
                stripped.default = None;
                consts_def.push(quote! { #stripped });
                let id = &cp.ident;
                consts_arg.push(quote! { #id });
            }
        }
    }

    let req_params: Vec<Ident> = (0..required_props.len())
        .map(|i| format_ident!("__NvReq{i}"))
        .collect();
    let unset_ty = quote! { ::nativeview_view::__macro_support::Unset };
    let unset_args: Vec<TokenStream> = (0..required_props.len()).map(|_| unset_ty.clone()).collect();
    let set_args: Vec<TokenStream> = required_props
        .iter()
        .map(|(_, p)| {
            let ty = &p.ty;
            quote! { ::nativeview_view::__macro_support::Set<#ty> }
        })
        .collect();

    let mut builder_fields: Vec<TokenStream> = Vec::new();
    let mut builder_init_fields: Vec<TokenStream> = Vec::new();
    let mut build_fields: Vec<TokenStream> = Vec::new();
    let mut req_slot = 0usize;
    for prop in all_props {
        let doc_attrs = &prop.doc_attrs;
        let ident = &prop.field_ident;
        if prop.is_optional {
            let ty = &prop.ty;
            let init = prop.default_init_expr();
            builder_fields.push(quote! { #(#doc_attrs)* #ident: #ty });
            builder_init_fields.push(quote! { #ident: #init });
            build_fields.push(quote! { #ident: self.#ident });
        } else {
            let r_param = &req_params[req_slot];
            req_slot += 1;
            builder_fields.push(quote! { #(#doc_attrs)* #ident: #r_param });
            builder_init_fields.push(quote! { #ident: ::nativeview_view::__macro_support::Unset });
            build_fields.push(quote! { #ident: self.#ident.0 });
        }
    }

    let has_phantom = !lifetimes_arg.is_empty() || !types_arg.is_empty();
    let phantom_field_def = has_phantom.then(|| {
        quote! {
            __nv_phantom: ::core::marker::PhantomData<fn() -> (#(&#lifetimes_arg (),)* #(#types_arg,)*)>
        }
    });
    let phantom_field_init =
        has_phantom.then(|| quote! { __nv_phantom: ::core::marker::PhantomData });
    let build_phantom_init =
        has_struct_phantom.then(|| quote! { __nv_phantom: ::core::marker::PhantomData });

    let mut req_setter_impls: Vec<TokenStream> = Vec::new();
    for (req_idx, (_, prop)) in required_props.iter().enumerate() {
        let ident = &prop.field_ident;
        let ty = &prop.ty;
        let marker = format_ident!("__NvM");
        let val_ident = format_ident!("__nv_val");
        let (m_gen, arg_ty, conv) = prop.input_spec(&marker, &val_ident);
        let m_tok = m_gen.map(|m| quote! { <#m> });

        let other_req_params: Vec<&Ident> = req_params
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != req_idx)
            .map(|(_, id)| id)
            .collect();

        let src_req_args: Vec<TokenStream> = req_params
            .iter()
            .enumerate()
            .map(|(i, id)| {
                if i == req_idx {
                    unset_ty.clone()
                } else {
                    quote! { #id }
                }
            })
            .collect();

        let dst_req_args: Vec<TokenStream> = req_params
            .iter()
            .enumerate()
            .map(|(i, id)| {
                if i == req_idx {
                    quote! { ::nativeview_view::__macro_support::Set<#ty> }
                } else {
                    quote! { #id }
                }
            })
            .collect();

        let mut move_fields: Vec<TokenStream> = all_props
            .iter()
            .map(|p| {
                let f = &p.field_ident;
                if f == ident {
                    quote! { #f: ::nativeview_view::__macro_support::Set(#conv) }
                } else {
                    quote! { #f: self.#f }
                }
            })
            .collect();
        if has_phantom {
            move_fields.push(quote! { __nv_phantom: ::core::marker::PhantomData });
        }

        let doc_attrs = &prop.doc_attrs;
        req_setter_impls.push(quote! {
            #(#shared_attrs)*
            impl<#(#lifetimes_def,)* #(#types_def,)* #(#other_req_params,)* #(#consts_def,)*>
                #builder_name<#(#lifetimes_arg,)* #(#types_arg,)* #(#src_req_args,)* #(#consts_arg,)*>
                #where_clause
            {
                #(#doc_attrs)*
                #[allow(missing_docs)]
                #[inline]
                pub fn #ident #m_tok(
                    self,
                    #val_ident: #arg_ty,
                ) -> #builder_name<#(#lifetimes_arg,)* #(#types_arg,)* #(#dst_req_args,)* #(#consts_arg,)*> {
                    #builder_name {
                        #(#move_fields,)*
                    }
                }
            }
        });
    }

    let opt_setter_methods: Vec<TokenStream> = optional_props
        .iter()
        .map(|(_, prop)| {
            let doc_attrs = &prop.doc_attrs;
            let ident = &prop.field_ident;
            let marker = format_ident!("__NvM");
            let val_ident = format_ident!("__nv_val");
            let (m_gen, arg_ty, conv) = prop.input_spec(&marker, &val_ident);
            let m_tok = m_gen.map(|m| quote! { <#m> });
            quote! {
                #(#doc_attrs)*
                #[allow(missing_docs)]
                #[inline]
                pub fn #ident #m_tok(mut self, #val_ident: #arg_ty) -> Self {
                    self.#ident = #conv;
                    self
                }
            }
        })
        .collect();

    quote! {
        /// Typestate builder for this component.
        #(#shared_attrs)*
        #[allow(non_camel_case_types, missing_docs)]
        #vis struct #builder_name<#(#lifetimes_def,)* #(#types_def,)* #(#req_params,)* #(#consts_def,)*>
            #where_clause
        {
            #(#builder_fields,)*
            #phantom_field_def
        }

        #(#shared_attrs)*
        impl #orig_impl_generics #struct_name #orig_ty_generics #where_clause {
            /// Creates a typestate builder for this component.
            #[inline]
            pub fn builder(
            ) -> #builder_name<#(#lifetimes_arg,)* #(#types_arg,)* #(#unset_args,)* #(#consts_arg,)*> {
                #builder_name {
                    #(#builder_init_fields,)*
                    #phantom_field_init
                }
            }
        }

        #(#req_setter_impls)*

        #(#shared_attrs)*
        impl<#(#lifetimes_def,)* #(#types_def,)* #(#req_params,)* #(#consts_def,)*>
            #builder_name<#(#lifetimes_arg,)* #(#types_arg,)* #(#req_params,)* #(#consts_arg,)*>
            #where_clause
        {
            #(#opt_setter_methods)*
        }

        #(#shared_attrs)*
        impl #orig_impl_generics
            #builder_name<#(#lifetimes_arg,)* #(#types_arg,)* #(#set_args,)* #(#consts_arg,)*>
            #where_clause
        {
            /// Finalizes this builder into the component struct.
            #[inline]
            pub fn build(self) -> #struct_name #orig_ty_generics {
                #struct_name {
                    #(#build_fields,)*
                    #build_phantom_init
                }
            }
        }

        #(#shared_attrs)*
        impl #orig_impl_generics ::nativeview_view::View
            for #builder_name<#(#lifetimes_arg,)* #(#types_arg,)* #(#set_args,)* #(#consts_arg,)*>
            #where_clause
        {
            #[inline]
            fn mount(
                self,
                cx: &mut ::nativeview_view::MountCx<'_>,
                target: &mut ::nativeview_view::ChildTarget<'_>,
            ) {
                self.build().mount(cx, target);
            }
        }
    }
}
