//! Dev-only (`origins` feature) zero-linker component constructor registration and Layer-B
//! prop-validation codegen emitted on concrete `#[component_with_origins]` structs.
//!
//! Zero code is emitted when `records == false`, and zero trait bounds (`Clone`, `'static`,
//! `Default`) are added to user component signatures.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::Generics;

use super::props::ComponentProp;

/// Emits `#[doc(hidden)] pub fn __nv_register_dev_component()` and
/// `fn __nv_check_live_prop(prop_idx, code)` on concrete (non-generic, lifetime-free) components.
pub(super) fn emit_dev_registry_methods(
    records: bool,
    view: &TokenStream,
    struct_name: &Ident,
    generics: &Generics,
    props: &[ComponentProp],
    defined: &TokenStream,
) -> Option<TokenStream> {
    if !records || !generics.params.is_empty() || generics.where_clause.is_some() {
        return None;
    }

    let comp_name_str = struct_name.to_string();
    let live_prop_imports = quote! {
        #[allow(unused_imports)]
        use #view::origins::template::{
            LiveProp, LivePropL1Fallback, LivePropL2Scalar, LivePropL3OptScalar,
            LivePropL4PropScalar, LivePropL5Children, LivePropL6Style, LivePropL7TextProp,
            LivePropL8OptVariant, LivePropL9PropVariant, LivePropL10Variant,
        };
    };

    let mut prop_specs = Vec::with_capacity(props.len());
    let mut check_match_arms = Vec::with_capacity(props.len());
    let mut check_required_stmts = Vec::with_capacity(props.len());
    let mut build_field_inits = Vec::with_capacity(props.len());
    let mut check_code_arms = Vec::with_capacity(props.len());
    let mut field_idents = Vec::with_capacity(props.len());
    let mut children_prop_idx: Option<(usize, &ComponentProp)> = None;

    for (idx, prop) in props.iter().enumerate() {
        let ident = &prop.field_ident;
        let name_str = ident.to_string();
        let ty = &prop.ty;
        let ty_str = quote!(#ty).to_string();
        let is_opt = prop.is_optional;
        let is_children = prop.is_children_slot();
        if is_children {
            children_prop_idx = Some((idx, prop));
        }
        field_idents.push(ident);

        prop_specs.push(quote! {
            #view::origins::template::DevPropSpec {
                name: #name_str,
                ty: #ty_str,
                optional: #is_opt,
                is_children: #is_children,
                variant_cases_fn: || {
                    #live_prop_imports
                    (&&&&&&&&&&LiveProp::<#ty>::new()).nv_variant_cases()
                },
            }
        });

        check_match_arms.push(quote! {
            #name_str => {
                if __nv_seen[#idx] {
                    return ::core::result::Result::Err(
                        ::std::format!(
                            concat!(#comp_name_str, " received duplicate prop `", #name_str, "`")
                        )
                    );
                }
                __nv_seen[#idx] = true;
                #live_prop_imports
                (&&&&&&&&&&LiveProp::<#ty>::new())
                    .nv_live_check(__nv_expr)
                    .map_err(|__nv_e| {
                        ::std::format!(
                            concat!(#comp_name_str, ".", #name_str, ": {}"),
                            __nv_e
                        )
                    })?;
            }
        });

        if !is_opt {
            if is_children {
                check_required_stmts.push(quote! {
                    if !__nv_seen[#idx] && !__nv_has_children {
                        return ::core::result::Result::Err(
                            ::std::format!(
                                concat!(#comp_name_str, " is missing required prop `", #name_str, "`")
                            )
                        );
                    }
                });
            } else {
                check_required_stmts.push(quote! {
                    if !__nv_seen[#idx] {
                        return ::core::result::Result::Err(
                            ::std::format!(
                                concat!(#comp_name_str, " is missing required prop `", #name_str, "`")
                            )
                        );
                    }
                });
            }
        }

        let default_or_missing = if is_opt {
            let def_expr = prop.default_init_expr(view);
            quote! { #def_expr }
        } else {
            quote! {
                return ::core::result::Result::Err(
                    ::std::format!(
                        concat!(#comp_name_str, " is missing required prop `", #name_str, "`")
                    )
                )
            }
        };

        let init_var = format_ident!("__nv_dev_field_{}", idx);
        if is_children {
            build_field_inits.push(quote! {
                let #init_var: #ty = if let ::core::option::Option::Some(__nv_ch) = __nv_children.take() {
                    #live_prop_imports
                    (&&&&&&&&&&LiveProp::<#ty>::new())
                        .nv_live_children(::core::option::Option::Some(__nv_ch))?
                } else if let ::core::option::Option::Some((_, __nv_expr)) =
                    __nv_props.iter().find(|(__nv_k, _)| __nv_k == #name_str)
                {
                    #live_prop_imports
                    (&&&&&&&&&&LiveProp::<#ty>::new()).nv_live_parse(__nv_expr)?
                } else {
                    #default_or_missing
                };
            });
        } else {
            build_field_inits.push(quote! {
                let #init_var: #ty = if let ::core::option::Option::Some((_, __nv_expr)) =
                    __nv_props.iter().find(|(__nv_k, _)| __nv_k == #name_str)
                {
                    #live_prop_imports
                    (&&&&&&&&&&LiveProp::<#ty>::new()).nv_live_parse(__nv_expr)?
                } else {
                    #default_or_missing
                };
            });
        }

        check_code_arms.push(quote! {
            #idx => {
                #live_prop_imports
                (&&&&&&&&&&LiveProp::<#ty>::new()).nv_check_code(__nv_code)
            }
        });
    }

    let prop_count = props.len();
    let check_children_stmt = if let Some((c_idx, c_prop)) = children_prop_idx {
        let c_ty = &c_prop.ty;
        quote! {
            if __nv_has_children {
                #live_prop_imports
                if !(&&&&&&&&&&LiveProp::<#c_ty>::new()).nv_accepts_children() {
                    return ::core::result::Result::Err(
                        ::std::string::String::from(concat!(#comp_name_str, " does not accept children"))
                    );
                }
                if __nv_seen[#c_idx] {
                    return ::core::result::Result::Err(
                        ::std::string::String::from(
                            concat!(#comp_name_str, " received both prop `children` and `{ ... }` children")
                        )
                    );
                }
            }
        }
    } else {
        quote! {
            if __nv_has_children {
                return ::core::result::Result::Err(
                    ::std::string::String::from(concat!(#comp_name_str, " does not accept children"))
                );
            }
        }
    };

    let init_vars: Vec<Ident> = (0..prop_count)
        .map(|i| format_ident!("__nv_dev_field_{}", i))
        .collect();

    Some(quote! {
        /// Registers this component's dev-mode literal-prop constructor in the portable
        /// zero-linker `nativeview-view` dev component registry (`origins` feature only).
        #[doc(hidden)]
        #[allow(
            unused_variables,
            unused_mut,
            unreachable_code,
            clippy::needless_return,
            clippy::redundant_closure_call,
            clippy::unused_unit
        )]
        pub fn __nv_register_dev_component() {
            const __NV_DEV_PROPS: &[#view::origins::template::DevPropSpec] = &[#(#prop_specs),*];

            fn __nv_check(
                __nv_props: &[(::std::string::String, #view::__macro_support::LiveExpr)],
                __nv_has_children: bool,
            ) -> ::core::result::Result<(), ::std::string::String> {
                let mut __nv_seen = [false; #prop_count];
                for (__nv_key, __nv_expr) in __nv_props {
                    match __nv_key.as_str() {
                        #(#check_match_arms)*
                        __nv_other => {
                            return ::core::result::Result::Err(::std::format!(
                                concat!(#comp_name_str, " has no prop `{}`"),
                                __nv_other
                            ));
                        }
                    }
                }
                #check_children_stmt
                #(#check_required_stmts)*
                ::core::result::Result::Ok(())
            }

            fn __nv_build(
                __nv_props: &[(::std::string::String, #view::__macro_support::LiveExpr)],
                mut __nv_children: ::core::option::Option<#view::AnyView>,
            ) -> ::core::result::Result<#view::AnyView, ::std::string::String> {
                __nv_check(__nv_props, __nv_children.is_some())?;
                #(#build_field_inits)*
                let __nv_comp = #struct_name {
                    #(#field_idents: #init_vars,)*
                    __nv_place: #view::__macro_support::CallSitePlace(#defined),
                    __nv_origin: #view::origins::ComponentOrigin::default(),
                };
                ::core::result::Result::Ok(#view::origins::template::wrap_dev_view(__nv_comp))
            }

            #view::origins::template::register_dev_component(
                #view::origins::template::DevComponentEntry {
                    name: #comp_name_str,
                    module_path: ::core::module_path!(),
                    defined: #defined,
                    build: __nv_build,
                    check: __nv_check,
                    props: __NV_DEV_PROPS,
                },
            );
        }

        #[doc(hidden)]
        #[allow(unused_variables, clippy::match_single_binding)]
        fn __nv_check_live_prop(
            __nv_prop_idx: usize,
            __nv_code: &#view::__macro_support::LiveCode,
        ) -> ::core::result::Result<(), ::std::string::String> {
            match __nv_prop_idx {
                #(#check_code_arms)*
                _ => ::core::result::Result::Err(::std::string::String::from(
                    concat!(#comp_name_str, " prop index out of bounds"),
                )),
            }
        }
    })
}
