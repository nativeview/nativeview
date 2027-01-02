//! `#[component]` attribute macro transforming a component function into a lazy concrete `View`
//! struct (monomorphization firewall) with positional `::new(...)`, chainable setters, and a
//! required-props typestate `::builder()`.

pub(crate) mod attrs;
mod builder;
mod dev_registry;
mod origins;
mod props;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use syn::{FnArg, GenericParam, ItemFn, Pat, ReturnType};

use attrs::{PropAttr, extract_param_attrs, partition_fn_attrs};
use builder::generate_typestate_builder;
use origins::OriginTokens;
use props::{ComponentProp, classify_prop_type, is_children_prop};

/// Expands `#[component]`. With `records` a component keeps the places in the source it comes from.
pub(crate) fn expand_component(attr: TokenStream, item: TokenStream, records: bool) -> TokenStream {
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
    match generate_component(func, records) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

fn generate_component(func: ItemFn, records: bool) -> syn::Result<TokenStream> {
    if func.sig.asyncness.is_some() {
        return Err(syn::Error::new_spanned(
            func.sig.asyncness,
            "`#[component]` functions cannot be `async`",
        ));
    }

    let view = crate::crate_root::view_crate();
    let vis = &func.vis;
    let struct_name = &func.sig.ident;
    let builder_name = format_ident!("{}Builder", struct_name);
    let partitioned = partition_fn_attrs(&func.attrs);
    let shared_attrs = &partitioned.shared_item_attrs;
    let render_lint_attrs = &partitioned.render_lint_attrs;
    let struct_only_attrs = &partitioned.struct_only_attrs;
    let fn_only_attrs = &partitioned.fn_only_attrs;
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
                let extracted = extract_param_attrs(&pat_type.attrs)?;
                let field_ident = extract_field_ident(&pat_type.pat, idx)?;
                let ty = (*pat_type.ty).clone();
                let kind = classify_prop_type(&ty);
                prop_attr.validate(&kind)?;
                let auto_children = is_children_prop(&field_ident, &kind);
                let is_optional = !prop_attr.required
                    && (prop_attr.default
                        || prop_attr.optional
                        || prop_attr.strip_option
                        || auto_children);
                props.push(ComponentProp {
                    field_ident,
                    fn_pat: (*pat_type.pat).clone(),
                    param_attrs: extracted.lint_attrs,
                    doc_attrs: extracted.doc_attrs,
                    ty,
                    kind,
                    attr: prop_attr,
                    is_optional,
                });
            }
        }
    }

    let generics = &func.sig.generics;
    let provides_context = block_provides_context(body);
    let origin = OriginTokens::new(
        records,
        &view,
        struct_name,
        generics,
        &props,
        provides_context,
    );
    let OriginTokens {
        track_caller,
        field: origin_def,
        init: origin_init,
        pattern: origin_pat,
        dev_methods,
        custom_mount_body,
        ..
    } = &origin;

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    let mut lifetimes_arg = Vec::new();
    let mut types_arg = Vec::new();
    for param in &generics.params {
        match param {
            GenericParam::Lifetime(lt) => {
                let l = &lt.lifetime;
                lifetimes_arg.push(quote! { #l });
            }
            GenericParam::Type(tp) => {
                let id = &tp.ident;
                types_arg.push(quote! { #id });
            }
            GenericParam::Const(_) => {}
        }
    }
    let has_struct_phantom = !lifetimes_arg.is_empty() || !types_arg.is_empty();
    let struct_phantom_def = has_struct_phantom.then(|| {
        quote! {
            __nv_phantom: ::core::marker::PhantomData<fn() -> (#(&#lifetimes_arg (),)* #(#types_arg,)*)>
        }
    });
    let struct_phantom_init =
        has_struct_phantom.then(|| quote! { __nv_phantom: ::core::marker::PhantomData });
    let struct_phantom_pat = has_struct_phantom.then(|| quote! { __nv_phantom: _ });

    let field_defs: Vec<TokenStream> = props
        .iter()
        .map(|p| {
            let doc_attrs = &p.doc_attrs;
            let ident = &p.field_ident;
            let ty = &p.ty;
            quote! { #(#doc_attrs)* #ident: #ty }
        })
        .collect();

    let field_idents: Vec<&Ident> = props.iter().map(|p| &p.field_ident).collect();
    let render_params: Vec<TokenStream> = props
        .iter()
        .map(|p| {
            let pattrs = &p.param_attrs;
            let pat = &p.fn_pat;
            let ty = &p.ty;
            quote! { #(#pattrs)* #pat: #ty }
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
            let init = prop.default_init_expr(&view);
            new_field_inits.push(quote! { #ident: #init });
        } else {
            let marker = format_ident!("__NvM{}", idx);
            let (m_gen, arg_ty, conv) = prop.input_spec(&marker, ident, &view);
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
        .enumerate()
        .map(|(prop_idx, prop)| {
            let doc_attrs = &prop.doc_attrs;
            let ident = &prop.field_ident;
            let marker = format_ident!("__NvM");
            let val_ident = format_ident!("__nv_val");
            let (m_gen, arg_ty, conv) = prop.input_spec(&marker, &val_ident, &view);
            let m_tok = m_gen.map(|m| quote! { <#m> });
            let note_input = origin.give(prop_idx);
            quote! {
                #(#doc_attrs)*
                #[allow(missing_docs)]
                #[inline]
                #track_caller
                pub fn #ident #m_tok(mut self, #val_ident: #arg_ty) -> Self {
                    #note_input
                    self.#ident = #conv;
                    self
                }
            }
        })
        .collect();

    let builder_items = if required_props.is_empty() {
        quote! {
            #(#shared_attrs)*
            impl #impl_generics #struct_name #ty_generics #where_clause {
                /// Creates a component builder initialized with default prop values.
                #[inline]
                #[track_caller]
                pub fn builder() -> Self {
                    Self::new()
                }

                /// Finalizes this component builder.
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
            shared_attrs,
            has_struct_phantom,
            &props,
            &required_props,
            &optional_props,
            &view,
            &origin,
        )
    };

    let is_static_const = if !block_has_reactive_hooks(body) && props.len() <= 16 {
        quote! { #view::__macro_support::fn_view_is_static(&Self::__nv_render) }
    } else {
        quote! { false }
    };

    let mount_body_stmts = if let Some(custom) = custom_mount_body {
        quote! { #custom }
    } else {
        quote! {
            if #view::DEVTOOLS_ENABLED {
                let __nv_parent = __nv_target.parent(__nv_cx);
                __nv_cx.in_component_scope_at(stringify!(#struct_name), __nv_parent, __nv_place, move |__nv_cx| {
                    let __nv_view = Self::__nv_render(#(#field_idents),*);
                    #view::View::mount(__nv_view, __nv_cx, __nv_target);
                });
            } else {
                __nv_cx.in_child_scope_at(__nv_place, move |__nv_cx| {
                    let __nv_view = Self::__nv_render(#(#field_idents),*);
                    #view::View::mount(__nv_view, __nv_cx, __nv_target);
                });
            }
        }
    };

    Ok(quote! {
        #(#shared_attrs)*
        #(#struct_only_attrs)*
        #[allow(non_camel_case_types)]
        #vis struct #struct_name #generics #where_clause {
            #(#field_defs,)*
            #[doc(hidden)]
            __nv_place: #view::__macro_support::CallSitePlace,
            #origin_def
            #struct_phantom_def
        }

        #(#shared_attrs)*
        impl #impl_generics #struct_name #ty_generics #where_clause {
            /// Creates a new component instance.
            #[inline]
            #[allow(clippy::too_many_arguments, missing_docs)]
            #[track_caller]
            pub fn new #new_gen_tokens(#(#new_params),*) -> Self {
                Self {
                    #(#new_field_inits,)*
                    __nv_place: #view::__macro_support::CallSitePlace(::core::panic::Location::caller()),
                    #origin_init
                    #struct_phantom_init
                }
            }

            #(#direct_setters)*

            #dev_methods

            #(#render_lint_attrs)*
            #(#fn_only_attrs)*
            #[allow(clippy::too_many_arguments, non_snake_case)]
            fn __nv_render(#(#render_params),*) -> #ret_ty {
                #body
            }

            #(#fn_only_attrs)*
            fn mount_body(
                self,
                __nv_cx: &mut #view::MountCx<'_>,
                __nv_target: &mut #view::ChildTarget<'_>,
            ) {
                let Self { #(#field_idents,)* __nv_place, #origin_pat #struct_phantom_pat } = self;
                let __nv_place = __nv_place.0;
                #mount_body_stmts
            }
        }

        #(#shared_attrs)*
        impl #impl_generics #view::View for #struct_name #ty_generics #where_clause {
            const IS_STATIC: bool = #is_static_const;

            #[inline]
            fn mount(
                self,
                cx: &mut #view::MountCx<'_>,
                target: &mut #view::ChildTarget<'_>,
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
        Pat::Wild(w) => Ok(format_ident!(
            "__nv_arg{}",
            idx,
            span = w.underscore_token.span
        )),
        other => Err(syn::Error::new_spanned(
            other,
            "`#[component]` parameters must be simple identifiers",
        )),
    }
}

/// Conservatively scans a `#[component]` function body for reactive hook calls, signal/effect
/// constructors, or context/trait reads so components with side effects or ambient reactive
/// subscriptions always report `View::IS_STATIC == false`.
fn block_has_reactive_hooks(block: &syn::Block) -> bool {
    stream_has_reactive_ident(quote::ToTokens::to_token_stream(block))
}

/// Returns `true` when the component body provides reactive context or wraps children in a
/// theme/trait/boundary provider scope so `LiveViewSlot` must never hoist `AnyView` children above
/// the component's own scope.
fn block_provides_context(block: &syn::Block) -> bool {
    stream_provides_context(quote::ToTokens::to_token_stream(block))
}

fn stream_provides_context(ts: TokenStream) -> bool {
    for tt in ts {
        match tt {
            proc_macro2::TokenTree::Ident(id) => {
                let s = id.to_string();
                if s == "provide"
                    || s == "provide_in_scope"
                    || s.starts_with("provide_")
                    || s.ends_with("Provider")
                    || s.ends_with("_provider")
                    || matches!(
                        s.as_str(),
                        "ScopedTheme"
                            | "ThemeScope"
                            | "TraitScope"
                            | "TraitValueScope"
                            | "ShortcutScope"
                            | "ErrorBoundary"
                            | "SuspenseBoundary"
                    )
                {
                    return true;
                }
            }
            proc_macro2::TokenTree::Group(g) if stream_provides_context(g.stream()) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn stream_has_reactive_ident(ts: TokenStream) -> bool {
    for tt in ts {
        match tt {
            proc_macro2::TokenTree::Ident(id) => {
                if matches!(
                    id.to_string().as_str(),
                    "use_signal"
                        | "use_memo"
                        | "use_effect"
                        | "use_resource"
                        | "use_context"
                        | "try_use_context"
                        | "provide_context"
                        | "provide_context_in_scope"
                        | "use_trait"
                        | "use_trait_store"
                        | "use_theme"
                        | "use_theme_scope"
                        | "use_theme_values"
                        | "use_token"
                        | "use_length_token"
                        | "use_style_env"
                        | "use_node_ref"
                        | "use_node_rect"
                        | "use_controlled_signal"
                        | "use_shortcut"
                        | "use_safe_area_insets"
                        | "use_display_cutout"
                        | "use_display_corner_radii"
                        | "use_window_display_corner_radii"
                        | "create_signal"
                        | "create_effect"
                        | "create_effect_in_scope"
                        | "create_effect_with_payload_in_scope"
                        | "create_memo"
                        | "create_resource"
                        | "on_cleanup"
                        | "on_node_cleanup"
                        | "on_node_cleanup_in_scope"
                        | "on_mount"
                        | "on_activate"
                        | "on_activate_in_scope"
                        | "Signal"
                        | "LocalSignal"
                        | "SharedSignal"
                        | "Memo"
                        | "Effect"
                ) {
                    return true;
                }
            }
            proc_macro2::TokenTree::Group(g) if stream_has_reactive_ident(g.stream()) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::expand_component;
    use quote::quote;

    #[test]
    fn preserves_param_doc_attrs_on_struct_fields_and_builder_setters() {
        let tokens = expand_component(
            quote! {},
            quote! {
                pub fn DocCard(
                    /// Required card title.
                    title: TextProp,
                    /// Optional badge label.
                    #[prop(default)]
                    badge: OptTextProp,
                ) -> impl View {
                    Text(title)
                }
            },
            false,
        );
        let rendered = tokens.to_string();
        let title_docs = rendered.matches("Required card title.").count();
        let badge_docs = rendered.matches("Optional badge label.").count();
        assert!(
            title_docs >= 4,
            "expected required param doc on struct field, direct setter, builder field, and builder setter; got {title_docs} in:\n{rendered}"
        );
        assert!(
            badge_docs >= 4,
            "expected optional param doc on struct field, direct setter, builder field, and builder setter; got {badge_docs} in:\n{rendered}"
        );
    }

    #[test]
    fn display_corner_radii_hooks_mark_component_non_static() {
        for hook in [
            "use_display_corner_radii",
            "use_window_display_corner_radii",
        ] {
            let hook_ident = quote::format_ident!("{}", hook);
            let tokens = expand_component(
                quote! {},
                quote! {
                    pub fn CornerAware() -> impl View {
                        let _ = #hook_ident();
                        Node::new()
                    }
                },
                false,
            );
            let rendered = tokens.to_string();
            assert!(
                rendered.contains("const IS_STATIC : bool = false ;"),
                "{hook} must force IS_STATIC = false, got:\n{rendered}"
            );
        }
    }

    #[test]
    fn release_mode_emits_zero_capture_or_registration_code() {
        let release = expand_component(
            quote! {},
            quote! {
                pub fn Badge(label: TextProp, #[prop(default)] active: bool) -> impl View {
                    Text(label)
                }
            },
            false,
        )
        .to_string();
        for forbidden in [
            "nv_capture",
            "CapturedComponentUse",
            "note_component_capture",
            "in_component_page_mount",
            "__nv_origin",
            "__nv_register_dev_component",
            "mount_remountable_component",
            "LiveProp",
        ] {
            assert!(
                !release.contains(forbidden),
                "release expansion must not emit `{forbidden}`:\n{release}"
            );
        }

        let dev = expand_component(
            quote! {},
            quote! {
                pub fn Badge(label: TextProp, #[prop(default)] active: bool) -> impl View {
                    Text(label)
                }
            },
            true,
        )
        .to_string();
        assert!(dev.contains("nv_capture"));
        assert!(dev.contains("__nv_register_dev_component"));
        assert!(dev.contains("mount_remountable_component"));
    }
}
