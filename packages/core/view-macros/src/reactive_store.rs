//! `#[derive(ReactiveStore)]` generating `nativeview_reactive::ReactiveStore` + a `Copy`
//! `<Name>Store` / `<Name>Handle` with per-field `StateSlab` slots, per-field `Trigger`s,
//! `Copy` `FieldSignal<F>` accessors, `#[ephemeral]` `LocalSignal` / `StoredValue` fields, and
//! `#[ephemeral(init = |view| ...)]` automatic cold-restore rehydration.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{Attribute, Data, DeriveInput, Expr, Fields, Token, Type, Visibility};

struct EphemeralSpec {
    stored: bool,
    use_default: bool,
    init: Option<Box<Expr>>,
}

enum FieldKind {
    Flat,
    Ephemeral(EphemeralSpec),
}

struct StoreField {
    ident: Ident,
    vis: Visibility,
    ty: Type,
    kind: FieldKind,
}

pub(crate) fn expand_reactive_store(input: TokenStream) -> TokenStream {
    let derive_input = match syn::parse2::<DeriveInput>(input) {
        Ok(di) => di,
        Err(err) => return err.to_compile_error(),
    };
    match generate_reactive_store(derive_input) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

fn parse_ephemeral_attr(attrs: &[Attribute]) -> syn::Result<Option<EphemeralSpec>> {
    let mut found: Option<EphemeralSpec> = None;
    for attr in attrs {
        if !attr.path().is_ident("ephemeral") {
            continue;
        }
        let spec = found.get_or_insert(EphemeralSpec {
            stored: false,
            use_default: false,
            init: None,
        });
        if matches!(attr.meta, syn::Meta::Path(_)) {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("stored") {
                spec.stored = true;
                Ok(())
            } else if meta.path.is_ident("default") {
                spec.use_default = true;
                Ok(())
            } else if meta.path.is_ident("init") {
                let _eq: Token![=] = meta.input.parse()?;
                spec.init = Some(Box::new(meta.input.parse()?));
                Ok(())
            } else {
                Err(meta.error(
                    "unsupported `#[ephemeral(...)]` option; expected `stored`, `default`, or `init = |view| ...`",
                ))
            }
        })?;
    }
    Ok(found)
}

fn generate_reactive_store(input: DeriveInput) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "`#[derive(ReactiveStore)]` does not currently support generic parameters",
        ));
    }

    let Data::Struct(data_struct) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`#[derive(ReactiveStore)]` can only be derived on a struct with named fields",
        ));
    };
    let Fields::Named(named) = &data_struct.fields else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`#[derive(ReactiveStore)]` requires a struct with named fields",
        ));
    };

    let name = &input.ident;
    let vis = &input.vis;
    let store_name = format_ident!("{name}Store");
    let handle_alias = format_ident!("{name}Handle");
    let flat_view_name = format_ident!("{name}FlatView");

    let mut fields = Vec::with_capacity(named.named.len());
    for f in &named.named {
        let Some(ref ident) = f.ident else {
            continue;
        };
        let kind = match parse_ephemeral_attr(&f.attrs)? {
            Some(spec) => FieldKind::Ephemeral(spec),
            None => FieldKind::Flat,
        };
        fields.push(StoreField {
            ident: ident.clone(),
            vis: f.vis.clone(),
            ty: f.ty.clone(),
            kind,
        });
    }

    let flat_fields: Vec<&StoreField> = fields
        .iter()
        .filter(|f| matches!(f.kind, FieldKind::Flat))
        .collect();

    // Generate `<Name>FlatView<'a>` (or `<Name>FlatView` when 0 flat fields).
    let (flat_view_def, flat_view_ty) = if flat_fields.is_empty() {
        (
            quote! {
                #[allow(dead_code)]
                #vis struct #flat_view_name;
            },
            quote! { #flat_view_name },
        )
    } else {
        let fv_fields = flat_fields.iter().map(|f| {
            let id = &f.ident;
            let fvis = &f.vis;
            let ty = &f.ty;
            quote! { #fvis #id: <#ty as ::nativeview_reactive::FlatState>::View<'__nv_a> }
        });
        (
            quote! {
                #[allow(dead_code)]
                #vis struct #flat_view_name<'__nv_a> {
                    #(#fv_fields,)*
                }
            },
            quote! { #flat_view_name<'__nv_a> },
        )
    };

    // Store struct fields & per-field accessors/mutators.
    let mut store_fields = Vec::new();
    let mut flat_init_plain = Vec::new();
    let mut flat_init_persisted = Vec::new();
    let mut ephemeral_inits = Vec::new();
    let mut store_ctor_fields = Vec::new();
    let mut methods = Vec::new();

    for f in &fields {
        let id = &f.ident;
        let ty = &f.ty;
        match &f.kind {
            FieldKind::Flat => {
                let sig_id = format_ident!("__nv_sig_{id}");
                let trig_id = format_ident!("__nv_trig_{id}");
                let field_id = format_ident!("__nv_field_{id}");
                let sig_getter = format_ident!("{id}_signal");
                let setter = format_ident!("set_{id}");
                let updater = format_ident!("update_{id}");
                let field_name_str = id.to_string();

                store_fields.push(quote! {
                    #sig_id: ::nativeview_reactive::Signal<#ty>,
                    #trig_id: ::nativeview_reactive::Trigger,
                    #field_id: ::nativeview_reactive::FieldSignal<#ty>,
                });

                flat_init_plain.push(quote! {
                    let #sig_id = ::nativeview_reactive::Signal::new_in_scope(scope, initial.#id);
                    let #trig_id = ::nativeview_reactive::Trigger::new_in_scope(scope);
                    let #field_id = ::nativeview_reactive::FieldSignal::new_in_scope(
                        scope,
                        #trig_id,
                        move |visit| {
                            if let ::core::result::Result::Ok(val) = #sig_id.try_peek() {
                                visit(&val);
                            }
                        },
                    );
                });

                flat_init_persisted.push(quote! {
                    let #sig_id = ::nativeview_reactive::Signal::persisted_in_scope(
                        scope,
                        &::std::format!("{prefix}.{}", #field_name_str),
                        initial.#id,
                    );
                    let #trig_id = ::nativeview_reactive::Trigger::new_in_scope(scope);
                    let #field_id = ::nativeview_reactive::FieldSignal::new_in_scope(
                        scope,
                        #trig_id,
                        move |visit| {
                            if let ::core::result::Result::Ok(val) = #sig_id.try_peek() {
                                visit(&val);
                            }
                        },
                    );
                });

                store_ctor_fields.push(quote! { #sig_id, #trig_id, #field_id, });

                methods.push(quote! {
                    #[inline]
                    pub fn #id(&self) -> ::nativeview_reactive::FieldSignal<#ty> {
                        self.#field_id
                    }

                    #[inline]
                    pub fn #sig_getter(&self) -> ::nativeview_reactive::Signal<#ty> {
                        self.#sig_id
                    }

                    #[inline]
                    pub fn #setter(&self, value: #ty) -> bool {
                        ::nativeview_reactive::batch(|| {
                            if self.#sig_id.set_if_changed(value) {
                                self.#trig_id.notify();
                                true
                            } else {
                                false
                            }
                        })
                    }

                    #[inline]
                    pub fn #updater(&self, f: impl ::core::ops::FnOnce(&mut #ty)) {
                        if let ::core::result::Result::Ok(mut val) = self.#sig_id.try_peek() {
                            f(&mut val);
                            ::nativeview_reactive::batch(|| {
                                if self.#sig_id.set_if_changed(val) {
                                    self.#trig_id.notify();
                                }
                            });
                        }
                    }
                });
            }
            FieldKind::Ephemeral(spec) => {
                let eph_id = format_ident!("__nv_eph_{id}");
                let setter = format_ident!("set_{id}");
                let updater = format_ident!("update_{id}");

                let val_expr = if let Some(ref init_expr) = spec.init {
                    let apply_call = if flat_fields.is_empty() {
                        quote! {
                            {
                                fn __nv_rehydrate<__NvR>(
                                    view: #flat_view_name,
                                    f: impl ::core::ops::FnOnce(#flat_view_name) -> __NvR,
                                ) -> __NvR {
                                    f(view)
                                }
                                __nv_rehydrate(__nv_flat_view, #init_expr)
                            }
                        }
                    } else {
                        quote! {
                            {
                                fn __nv_rehydrate<'__nv_a, __NvR>(
                                    view: #flat_view_name<'__nv_a>,
                                    f: impl ::core::ops::FnOnce(#flat_view_name<'__nv_a>) -> __NvR,
                                ) -> __NvR {
                                    f(view)
                                }
                                __nv_rehydrate(__nv_flat_view, #init_expr)
                            }
                        }
                    };
                    let call_with_view = wrap_peek_flat_view(
                        &flat_fields,
                        &flat_view_name,
                        false,
                        apply_call,
                    );
                    quote! {
                        {
                            let _ = initial.#id;
                            #call_with_view
                        }
                    }
                } else if spec.use_default {
                    quote! {
                        {
                            let _ = initial.#id;
                            ::core::default::Default::default()
                        }
                    }
                } else {
                    quote! { initial.#id }
                };

                if spec.stored {
                    store_fields.push(quote! {
                        #eph_id: ::nativeview_reactive::StoredValue<#ty>,
                    });
                    ephemeral_inits.push(quote! {
                        let #eph_id = ::nativeview_reactive::StoredValue::new_in_scope(scope, #val_expr);
                    });
                    methods.push(quote! {
                        #[inline]
                        pub fn #id(&self) -> ::nativeview_reactive::StoredValue<#ty> {
                            self.#eph_id
                        }

                        #[inline]
                        pub fn #setter(&self, value: #ty) {
                            self.#eph_id.set(value);
                        }

                        #[inline]
                        pub fn #updater(&self, f: impl ::core::ops::FnOnce(&mut #ty)) {
                            self.#eph_id.with_mut(f);
                        }
                    });
                } else {
                    store_fields.push(quote! {
                        #eph_id: ::nativeview_reactive::LocalSignal<#ty>,
                    });
                    ephemeral_inits.push(quote! {
                        let #eph_id = ::nativeview_reactive::LocalSignal::new_in_scope(scope, #val_expr);
                    });
                    methods.push(quote! {
                        #[inline]
                        pub fn #id(&self) -> ::nativeview_reactive::LocalSignal<#ty> {
                            self.#eph_id
                        }

                        #[inline]
                        pub fn #setter(&self, value: #ty) {
                            self.#eph_id.set(value);
                        }

                        #[inline]
                        pub fn #updater(&self, f: impl ::core::ops::FnOnce(&mut #ty)) {
                            self.#eph_id.with_mut(f);
                        }
                    });
                }
                store_ctor_fields.push(quote! { #eph_id, });
            }
        }
    }

    let with_flat_view_body = wrap_peek_flat_view(
        &flat_fields,
        &flat_view_name,
        true,
        quote! { f(__nv_flat_view) },
    );

    let with_flat_view_method = if flat_fields.is_empty() {
        quote! {
            #[inline]
            pub fn with_flat_view<__NvR>(
                &self,
                f: impl ::core::ops::FnOnce(#flat_view_name) -> __NvR,
            ) -> __NvR {
                f(#flat_view_name)
            }
        }
    } else {
        quote! {
            #[inline]
            pub fn with_flat_view<__NvR>(
                &self,
                f: impl for<'__nv_a> ::core::ops::FnOnce(#flat_view_ty) -> __NvR,
            ) -> __NvR {
                #with_flat_view_body
            }
        }
    };

    Ok(quote! {
        #flat_view_def

        #[derive(Clone, Copy)]
        #vis struct #store_name {
            __nv_scope: ::nativeview_reactive::ScopeId,
            #(#store_fields)*
        }

        #[allow(dead_code)]
        #vis type #handle_alias = #store_name;

        impl ::nativeview_reactive::ReactiveStore for #store_name {
            #[inline]
            fn store_scope(&self) -> ::nativeview_reactive::ScopeId {
                self.__nv_scope
            }
        }

        impl #name {
            #[inline]
            #[track_caller]
            pub fn into_store(self) -> #store_name {
                #store_name::new(self)
            }

            #[inline]
            #[track_caller]
            pub fn into_persisted_store(self, prefix: &str) -> #store_name {
                #store_name::persisted(prefix, self)
            }
        }

        impl #store_name {
            #[inline]
            #[track_caller]
            pub fn new(initial: #name) -> Self {
                Self::new_in_scope(::nativeview_reactive::current_scope_id(), initial)
            }

            #[track_caller]
            pub fn new_in_scope(scope: ::nativeview_reactive::ScopeId, initial: #name) -> Self {
                #(#flat_init_plain)*
                #(#ephemeral_inits)*
                Self {
                    __nv_scope: scope,
                    #(#store_ctor_fields)*
                }
            }

            #[inline]
            #[track_caller]
            pub fn persisted(prefix: &str, initial: #name) -> Self {
                Self::persisted_in_scope(::nativeview_reactive::current_scope_id(), prefix, initial)
            }

            #[track_caller]
            pub fn persisted_in_scope(
                scope: ::nativeview_reactive::ScopeId,
                prefix: &str,
                initial: #name,
            ) -> Self {
                #(#flat_init_persisted)*
                #(#ephemeral_inits)*
                Self {
                    __nv_scope: scope,
                    #(#store_ctor_fields)*
                }
            }

            #(#methods)*

            #with_flat_view_method
        }
    })
}

/// Builds nested `sig.peek_view(|v_i| ...)` calls binding all flat field views into
/// `__nv_flat_view` and executing `inner`.
fn wrap_peek_flat_view(
    flat_fields: &[&StoreField],
    flat_view_name: &Ident,
    use_self: bool,
    inner: TokenStream,
) -> TokenStream {
    if flat_fields.is_empty() {
        return quote! {
            let __nv_flat_view = #flat_view_name;
            #inner
        };
    }

    let view_inits = flat_fields.iter().enumerate().map(|(i, f)| {
        let id = &f.ident;
        let var = format_ident!("__nv_fv{i}");
        quote! { #id: #var }
    });
    let mut expr = quote! {
        let __nv_flat_view = #flat_view_name { #(#view_inits,)* };
        #inner
    };

    for (i, f) in flat_fields.iter().enumerate().rev() {
        let id = &f.ident;
        let sig_id = format_ident!("__nv_sig_{id}");
        let var = format_ident!("__nv_fv{i}");
        let receiver = if use_self {
            quote! { self.#sig_id }
        } else {
            quote! { #sig_id }
        };
        expr = quote! {
            #receiver.peek_view(|#var| {
                #expr
            })
        };
    }
    expr
}
