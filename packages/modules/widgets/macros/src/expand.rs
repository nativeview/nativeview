//! Spanned, hygienic `quote!` code generation for `#[widget_action]` and `#[widget_rpc]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Attribute, Ident};

use crate::parse::{
    build_args_signature, compute_action_schema_hash, parse_fn, ActionAttrs, ParsedFn, ParsedParam,
    RpcAttrs,
};

fn is_fn_only_attr(attr: &Attribute) -> bool {
    let path = attr.path();
    path.is_ident("inline")
        || path.is_ident("must_use")
        || path.is_ident("cold")
        || path.is_ident("track_caller")
        || path.is_ident("no_mangle")
        || path.is_ident("export_name")
        || path.is_ident("link_name")
}

fn split_attrs(attrs: &[Attribute]) -> (Vec<&Attribute>, Vec<&Attribute>, bool) {
    let mod_attrs: Vec<&Attribute> = attrs.iter().filter(|a| !is_fn_only_attr(a)).collect();
    let fn_attrs: Vec<&Attribute> = attrs.iter().collect();
    let has_inline = attrs.iter().any(|a| a.path().is_ident("inline"));
    (mod_attrs, fn_attrs, has_inline)
}

fn synthetic_arg_ident(index: usize, param: &ParsedParam) -> Ident {
    format_ident!("__nv_arg_{index}", span = param.pat_ident.ident.span())
}

fn build_shared_bodies(
    parsed: &ParsedFn,
) -> (
    Vec<TokenStream>,
    Vec<TokenStream>,
    Vec<TokenStream>,
    Vec<Ident>,
    TokenStream,
    TokenStream,
) {
    let all_invoke_params: Vec<TokenStream> = parsed
        .params
        .iter()
        .map(|p| {
            let pat = &p.pat_ident;
            let ty = &p.ty;
            quote! { #pat: #ty }
        })
        .collect();

    let mut wrapper_params = Vec::new();
    let mut wrapper_call_idents = Vec::new();
    let mut encode_params = Vec::new();
    let mut encode_stmts = Vec::new();
    let mut decode_stmts = Vec::new();
    let mut all_decode_idents = Vec::new();

    for (idx, p) in parsed.params.iter().enumerate() {
        let syn_ident = synthetic_arg_ident(idx, p);
        let ty = &p.ty;
        all_decode_idents.push(syn_ident.clone());

        if p.is_toggle {
            decode_stmts.push(quote! {
                let #syn_ident: bool = __nv_toggle_value
                    .ok_or(::nativeview_widgets::DispatchError::MissingToggleValue)?;
            });
        } else {
            let clean_ident = &p.pat_ident.ident;
            wrapper_params.push(quote! { #clean_ident: #ty });
            wrapper_call_idents.push(clean_ident.clone());
            encode_params.push(quote! { #syn_ident: #ty });
            encode_stmts.push(quote! {
                ::nativeview_widgets::codec::NvEncode::encode(&#syn_ident, &mut __nv_writer)?;
            });
            decode_stmts.push(quote! {
                let #syn_ident: #ty = <#ty as ::nativeview_widgets::codec::NvDecode>::decode(&mut __nv_reader)
                    .map_err(|__nv_err| ::nativeview_widgets::DispatchError::Codec(
                        ::std::string::ToString::to_string(&__nv_err),
                    ))?;
            });
        }
    }

    let encode_body = quote! {
        let mut __nv_writer = ::nativeview_widgets::codec::ByteWriter::new();
        #(#encode_stmts)*
        ::core::result::Result::Ok(__nv_writer.into_bytes())
    };

    let decode_body = quote! {
        let mut __nv_reader = ::nativeview_widgets::codec::ByteReader::new(__nv_payload);
        #(#decode_stmts)*
        if __nv_reader.remaining() != 0 {
            return ::core::result::Result::Err(::nativeview_widgets::DispatchError::Codec(
                ::std::string::String::from("trailing bytes in widget action payload"),
            ));
        }
        ::core::result::Result::Ok(self::invoke(#(#all_decode_idents),*))
    };

    (
        all_invoke_params,
        wrapper_params,
        encode_params,
        wrapper_call_idents,
        encode_body,
        decode_body,
    )
}

pub(crate) fn expand_widget_action(
    attr: TokenStream,
    item: TokenStream,
) -> syn::Result<TokenStream> {
    let attrs: ActionAttrs = syn::parse2(attr)?;
    let parsed = parse_fn(item, "#[widget_action]")?;

    let has_toggle = parsed.params.iter().any(|p| p.is_toggle);
    let action_id = nativeview_hash::xxh64(attrs.name.as_bytes(), 0);
    let args_sig = build_args_signature(&parsed.params, &parsed.canonical_ret);
    let schema_hash = compute_action_schema_hash(&attrs.name, &args_sig);

    let toggle_flag = if has_toggle {
        quote! { ::nativeview_widgets::WIDGET_ACTION_TAKES_TOGGLE_BOOL }
    } else {
        quote! { 0u8 }
    };
    let opens_app_flag = if attrs.opens_app {
        quote! { ::nativeview_widgets::WIDGET_ACTION_OPENS_APP }
    } else {
        quote! { 0u8 }
    };
    let flags_expr = quote! { (#toggle_flag) | (#opens_app_flag) };

    let ret_ty = &parsed.ret_ty;
    let (call_ret_ty, call_ctor) = if has_toggle {
        (
            quote! { ::nativeview_widgets::WidgetToggleActionCall<#ret_ty> },
            quote! { ::nativeview_widgets::WidgetToggleActionCall::new },
        )
    } else {
        (
            quote! { ::nativeview_widgets::WidgetActionCall<#ret_ty> },
            quote! { ::nativeview_widgets::WidgetActionCall::new },
        )
    };

    let (mod_attrs, fn_attrs, has_inline) = split_attrs(&parsed.attrs);
    let inline_attr = (!has_inline).then(|| quote! { #[inline] });
    let (
        all_invoke_params,
        wrapper_params,
        encode_params,
        wrapper_call_idents,
        encode_body,
        decode_body,
    ) = build_shared_bodies(&parsed);

    let vis = &parsed.vis;
    let ident = &parsed.ident;
    let body = &parsed.body;
    let name_lit = &attrs.name;
    let reload_lit = &attrs.reload;
    let route_lit = &attrs.route;

    Ok(quote! {
        #(#mod_attrs)*
        #[allow(non_snake_case)]
        #vis mod #ident {
            #[allow(unused_imports)]
            use super::*;

            pub const NAME: &str = #name_lit;
            pub const RELOAD_KIND: &str = #reload_lit;
            pub const ACTION_ID: u64 = #action_id;
            pub const SCHEMA_HASH: u64 = #schema_hash;
            pub const FLAGS: u8 = #flags_expr;
            pub const CODEC: ::nativeview_widgets::WidgetActionCodec =
                ::nativeview_widgets::WidgetActionCodec::NvCodec;
            pub const ROUTE: &str = #route_lit;

            pub const SPEC: ::nativeview_widgets::WidgetActionSpec = ::nativeview_widgets::WidgetActionSpec {
                name: NAME,
                action_id: ACTION_ID,
                schema_hash: SCHEMA_HASH,
                reload_kind: RELOAD_KIND,
                flags: FLAGS,
                codec: CODEC,
                route: ROUTE,
            };

            #[inline]
            pub fn invoke(#(#all_invoke_params),*) -> #ret_ty #body

            #[inline]
            #[allow(unused_mut)]
            pub fn encode_args(
                #(#encode_params),*
            ) -> ::core::result::Result<::std::vec::Vec<u8>, ::nativeview_widgets::codec::CodecError> {
                #encode_body
            }

            #[inline]
            #[allow(unused_mut, unused_variables)]
            pub fn decode_and_invoke(
                __nv_payload: &[u8],
                __nv_toggle_value: ::core::option::Option<bool>,
            ) -> ::core::result::Result<#ret_ty, ::nativeview_widgets::DispatchError> {
                #decode_body
            }

            #[inline]
            pub const fn descriptor() -> ::nativeview_widgets::WidgetActionDescriptor<#ret_ty> {
                ::nativeview_widgets::WidgetActionDescriptor::new(SPEC, self::decode_and_invoke)
            }
        }

        #(#fn_attrs)*
        #inline_attr
        #vis fn #ident(#(#wrapper_params),*) -> #call_ret_ty {
            #[allow(deprecated)]
            {
                #call_ctor(
                    self::#ident::SPEC,
                    self::#ident::encode_args(#(#wrapper_call_idents),*)
                        .expect("widget action arguments failed to encode"),
                    self::#ident::decode_and_invoke,
                )
            }
        }
    })
}

pub(crate) fn expand_widget_rpc(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let attrs: RpcAttrs = syn::parse2(attr)?;
    let parsed = parse_fn(item, "#[widget_rpc]")?;

    let has_toggle = parsed.params.iter().any(|p| p.is_toggle);
    let proc_ty = &attrs.procedure;
    let args_sig = build_args_signature(&parsed.params, &parsed.canonical_ret);

    let flags_expr = if has_toggle {
        quote! { ::nativeview_widgets::WIDGET_ACTION_TAKES_TOGGLE_BOOL }
    } else {
        quote! { 0u8 }
    };

    let ret_ty = &parsed.ret_ty;
    let (call_ret_ty, call_ctor) = if has_toggle {
        (
            quote! { ::nativeview_widgets::WidgetToggleRpcCall<#ret_ty> },
            quote! { ::nativeview_widgets::WidgetToggleRpcCall::new },
        )
    } else {
        (
            quote! { ::nativeview_widgets::WidgetRpcCall<#ret_ty> },
            quote! { ::nativeview_widgets::WidgetRpcCall::new },
        )
    };

    let (mod_attrs, fn_attrs, has_inline) = split_attrs(&parsed.attrs);
    let inline_attr = (!has_inline).then(|| quote! { #[inline] });
    let (
        all_invoke_params,
        wrapper_params,
        encode_params,
        wrapper_call_idents,
        encode_body,
        decode_body,
    ) = build_shared_bodies(&parsed);

    let vis = &parsed.vis;
    let ident = &parsed.ident;
    let body = &parsed.body;
    let reload_lit = &attrs.reload;
    let prefix_lit = &attrs.prefix;

    Ok(quote! {
        #(#mod_attrs)*
        #[allow(non_snake_case)]
        #vis mod #ident {
            #[allow(unused_imports)]
            use super::*;

            // Compile-time check: return type's `IntoRpcIntent::Proc` MUST match `procedure = ...`.
            const _: () = {
                const fn __nv_assert_rpc_intent<__NvI>()
                where
                    __NvI: ::nativeview_widgets::IntoRpcIntent<Proc = #proc_ty>,
                {
                }
                __nv_assert_rpc_intent::<#ret_ty>();
            };

            pub const NAME: &str = <#proc_ty as ::nativeview_widgets::rpc::Procedure>::NAME;
            pub const RELOAD_KIND: &str = #reload_lit;
            pub const HTTP_PREFIX: &str = #prefix_lit;
            pub const ACTION_ID: u64 = ::nativeview_widgets::action_id(NAME);
            pub const SCHEMA_HASH: u64 = ::nativeview_widgets::rpc_schema_hash(NAME, #args_sig);
            pub const FLAGS: u8 = #flags_expr;
            /// Scene payload carries `NvCodec`-encoded constructor arguments; `WidgetActionRouter`
            /// decodes them and encodes `<Proc as Procedure>::Args` as CBOR for `PerformHttp::body`.
            pub const CODEC: ::nativeview_widgets::WidgetActionCodec =
                ::nativeview_widgets::WidgetActionCodec::NvCodec;
            pub const ROUTE: &str = NAME;

            pub const SPEC: ::nativeview_widgets::WidgetActionSpec = ::nativeview_widgets::WidgetActionSpec {
                name: NAME,
                action_id: ACTION_ID,
                schema_hash: SCHEMA_HASH,
                reload_kind: RELOAD_KIND,
                flags: FLAGS,
                codec: CODEC,
                route: ROUTE,
            };

            #[inline]
            pub fn invoke(#(#all_invoke_params),*) -> #ret_ty #body

            #[inline]
            #[allow(unused_mut)]
            pub fn encode_args(
                #(#encode_params),*
            ) -> ::core::result::Result<::std::vec::Vec<u8>, ::nativeview_widgets::codec::CodecError> {
                #encode_body
            }

            #[inline]
            #[allow(unused_mut, unused_variables)]
            pub fn decode_and_invoke(
                __nv_payload: &[u8],
                __nv_toggle_value: ::core::option::Option<bool>,
            ) -> ::core::result::Result<#ret_ty, ::nativeview_widgets::DispatchError> {
                #decode_body
            }

            #[inline]
            pub const fn descriptor() -> ::nativeview_widgets::WidgetRpcDescriptor<#ret_ty> {
                ::nativeview_widgets::WidgetRpcDescriptor::new(SPEC, HTTP_PREFIX, self::decode_and_invoke)
            }
        }

        #(#fn_attrs)*
        #inline_attr
        #vis fn #ident(#(#wrapper_params),*) -> #call_ret_ty {
            #[allow(deprecated)]
            {
                #call_ctor(
                    self::#ident::SPEC,
                    self::#ident::HTTP_PREFIX,
                    self::#ident::encode_args(#(#wrapper_call_idents),*)
                        .expect("widget rpc arguments failed to encode"),
                    self::#ident::decode_and_invoke,
                )
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use crate::expand::{expand_widget_action, expand_widget_rpc};
    use crate::parse::{
        build_args_signature, compute_action_schema_hash, ActionAttrs, ParsedParam, RpcAttrs,
    };

    fn make_param(name: &str, ty_src: &str, is_toggle: bool) -> ParsedParam {
        let pat_ident = syn::PatIdent {
            attrs: Vec::new(),
            by_ref: None,
            mutability: None,
            ident: syn::Ident::new(name, proc_macro2::Span::call_site()),
            subpat: None,
        };
        let ty: syn::Type = syn::parse_str(ty_src).expect("type");
        ParsedParam {
            pat_ident,
            ty,
            canonical_ty: ty_src.replace(' ', ""),
            is_toggle,
        }
    }

    #[test]
    fn schema_hash_changes_on_arg_type_or_order() {
        let p1 = vec![make_param("a", "u64", false), make_param("b", "String", false)];
        let p_swapped = vec![make_param("a", "String", false), make_param("b", "u64", false)];
        let p_changed = vec![make_param("a", "u32", false), make_param("b", "String", false)];
        let h1 = compute_action_schema_hash("todos.v1.edit", &build_args_signature(&p1, "TodoOp"));
        let h2 = compute_action_schema_hash(
            "todos.v1.edit",
            &build_args_signature(&p_swapped, "TodoOp"),
        );
        let h3 = compute_action_schema_hash(
            "todos.v1.edit",
            &build_args_signature(&p_changed, "TodoOp"),
        );
        assert_ne!(h1, h2);
        assert_ne!(h1, h3);
        assert_ne!(h2, h3);
    }

    #[test]
    fn validates_duplicate_keys_commas_opens_app_route_and_toggle_meta() {
        assert!(syn::parse2::<ActionAttrs>(quote! {
            name = "a", name = "b", reload = "w"
        })
        .is_err());
        assert!(syn::parse2::<ActionAttrs>(quote! {
            name = "a", reload = "w", opens_app = true
        })
        .is_err());
        assert!(syn::parse2::<ActionAttrs>(quote! {
            name = "a", reload = "w", opens_app = true, route = "   "
        })
        .is_err());
        assert!(syn::parse2::<ActionAttrs>(quote! {
            name = "a", reload = "w", opens_app = true, route = "/home"
        })
        .is_ok());

        // RpcAttrs requires commas and rejects duplicate keys.
        assert!(syn::parse2::<RpcAttrs>(quote! {
            procedure = MyProc reload = "w"
        })
        .is_err());
        assert!(syn::parse2::<RpcAttrs>(quote! {
            procedure = MyProc, procedure = OtherProc, reload = "w"
        })
        .is_err());
        assert!(syn::parse2::<RpcAttrs>(quote! {
            procedure = MyProc, reload = "w", prefix = "/api",
        })
        .is_ok());

        // `#[toggle_value]` rejects non-path forms like `#[toggle_value = 1]` or `#[toggle_value(x)]`.
        let bad_toggle_nv = expand_widget_action(
            quote! { name = "a", reload = "w" },
            quote! { fn f(#[toggle_value = 1] on: bool) -> MyOp { MyOp } },
        );
        assert!(bad_toggle_nv.is_err());

        let bad_toggle_list = expand_widget_rpc(
            quote! { procedure = MyProc, reload = "w" },
            quote! { fn f(#[toggle_value(foo)] on: bool) -> RpcWidgetIntent<MyProc, MyOp> { RpcWidgetIntent::new(()) } },
        );
        assert!(bad_toggle_list.is_err());
    }
}
