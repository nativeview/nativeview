//! What `#[component]` adds in builds that record places: every use of a component keeps where it
//! stands, where each of its inputs was given, and a dev-only repeatable input capture for the
//! Component Page (zero code emitted when `records == false`).

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::Generics;

use super::props::ComponentProp;

/// Parts of the generated component. All are empty in builds that record nothing.
#[derive(Default)]
pub(super) struct OriginTokens {
    /// Attribute of functions that pass their caller on.
    pub(super) track_caller: Option<TokenStream>,
    /// Field of the component, and of its builder, that holds the record.
    pub(super) field: Option<TokenStream>,
    /// Start of the record in `new`, which gives every required input.
    pub(super) init: Option<TokenStream>,
    /// Start of the record in a builder, which gives nothing.
    pub(super) builder_init: Option<TokenStream>,
    /// Takes the record along from one state of the builder to the next.
    pub(super) moved: Option<TokenStream>,
    /// Takes the record out of the component.
    pub(super) pattern: Option<TokenStream>,
    /// Hands the record over and captures repeatable inputs when the component mounts.
    pub(super) note: Option<TokenStream>,
}

impl OriginTokens {
    pub(super) fn new(
        records: bool,
        view: &TokenStream,
        name: &Ident,
        generics: &Generics,
        props: &[ComponentProp],
    ) -> Self {
        if !records {
            return Self::default();
        }
        let count = props.len();
        let origin = quote! { #view::origins::ComponentOrigin::<#count> };
        let required = props.iter().enumerate().filter(|(_, p)| !p.is_optional).map(|(i, _)| i);
        let names: Vec<&Ident> = props.iter().map(|p| &p.field_ident).collect();
        let defined = quote_spanned! { name.span() => ::core::panic::Location::caller() };
        let capture = emit_capture_stmt(view, name, generics, &names, &defined);
        Self {
            track_caller: Some(quote! { #[track_caller] }),
            field: Some(quote! { #[doc(hidden)] __nv_origin: #origin, }),
            init: Some(quote! { __nv_origin: #origin::here(&[#(#required),*]), }),
            builder_init: Some(quote! { __nv_origin: #origin::here(&[]), }),
            moved: Some(quote! { __nv_origin: self.__nv_origin, }),
            pattern: Some(quote! { __nv_origin, }),
            note: Some(quote! {
                let __nv_component = __nv_cx.note_component(#defined, __nv_origin, [#(stringify!(#names)),*]);
                #capture
            }),
        }
    }

    /// Notes in a setter that its caller gives the input at `prop_idx`.
    pub(super) fn give(&self, prop_idx: usize) -> Option<TokenStream> {
        self.field.as_ref().map(|_| quote! { self.__nv_origin.give(#prop_idx); })
    }
}

/// Emits first-mount / live-use repeatable input capture strictly for `origins` builds.
///
/// For concrete (non-generic, lifetime-free) components, uses autoref specialization on `Cap<T>`
/// so no `Clone` or `'static` bounds are ever added to user signatures. For generic or lifetime
/// components, registers a data-only entry without imposing any bounds on type/lifetime params.
fn emit_capture_stmt(
    view: &TokenStream,
    struct_name: &Ident,
    generics: &Generics,
    field_idents: &[&Ident],
    defined: &TokenStream,
) -> TokenStream {
    if !generics.params.is_empty() || generics.where_clause.is_some() {
        let missing = if field_idents.is_empty() {
            quote! { ::std::vec!["<generic>"] }
        } else {
            quote! { ::std::vec![#(stringify!(#field_idents)),*] }
        };
        return quote! {
            if !#view::origins::capture::in_component_page_mount()
                && __nv_cx.should_capture_component(#defined, __nv_origin.used())
            {
                __nv_cx.note_component_capture(#view::origins::capture::CapturedComponentUse {
                    name: stringify!(#struct_name),
                    defined: #defined,
                    used: __nv_origin.used(),
                    axes: ::std::vec::Vec::new(),
                    missing_inputs: #missing,
                    factory: ::core::option::Option::None,
                });
            }
        };
    }

    if field_idents.is_empty() {
        return quote! {
            if !#view::origins::capture::in_component_page_mount()
                && __nv_cx.should_capture_component(#defined, __nv_origin.used())
            {
                let __nv_factory: #view::origins::capture::RepeatableComponentFactory =
                    ::std::rc::Rc::new(move |__nv_ov: &[(usize, usize)]| -> #view::AnyView {
                        let _ = __nv_ov;
                        #view::origins::capture::wrap_rendered_view(Self::__nv_render())
                    });
                __nv_cx.note_component_capture(#view::origins::capture::CapturedComponentUse {
                    name: stringify!(#struct_name),
                    defined: #defined,
                    used: __nv_origin.used(),
                    axes: ::std::vec::Vec::new(),
                    missing_inputs: ::std::vec::Vec::new(),
                    factory: ::core::option::Option::Some(__nv_factory),
                });
            }
        };
    }

    let indices: Vec<usize> = (0..field_idents.len()).collect();
    let cap_vars: Vec<Ident> = indices.iter().map(|i| format_ident!("__nv_cap_{i}")).collect();
    let mk_vars: Vec<Ident> = indices.iter().map(|i| format_ident!("__nv_mk_{i}")).collect();
    let ov_vars: Vec<Ident> = indices.iter().map(|i| format_ident!("__nv_ov_arg_{i}")).collect();

    quote! {
        let (#(#field_idents,)*) = if !#view::origins::capture::in_component_page_mount()
            && __nv_cx.should_capture_component(#defined, __nv_origin.used())
        {
            let __nv_used = __nv_origin.used();
            #(
                let (#field_idents, #cap_vars) = {
                    #[allow(unused_imports)]
                    use #view::origins::capture::{
                        Cap, CapL1Fallback, CapL2OptNone, CapL3Copy, CapL4PropCopy,
                        CapL5Repeatable, CapL6RepeatableProp, CapL7Special, CapL8PropVariant,
                        CapL9Variant,
                    };
                    (&&&&&&&&Cap::new(#field_idents))
                        .nv_capture(#indices, stringify!(#field_idents))
                };
            )*
            let mut __nv_missing: ::std::vec::Vec<&'static str> = ::std::vec::Vec::new();
            let mut __nv_axes: ::std::vec::Vec<#view::origins::capture::CapturedAxis> =
                ::std::vec::Vec::new();
            #(
                let #mk_vars = match #cap_vars {
                    #view::origins::capture::FieldCapture::Repeatable { axis, make } => {
                        if let ::core::option::Option::Some(__nv_ax) = axis {
                            __nv_axes.push(__nv_ax);
                        }
                        ::core::option::Option::Some(make)
                    }
                    #view::origins::capture::FieldCapture::Missing(__nv_name) => {
                        __nv_missing.push(__nv_name);
                        ::core::option::Option::None
                    }
                };
            )*
            let __nv_factory: ::core::option::Option<
                #view::origins::capture::RepeatableComponentFactory,
            > = if let (#(::core::option::Option::Some(#mk_vars),)*) = (#(#mk_vars,)*) {
                ::core::option::Option::Some(::std::rc::Rc::new(
                    move |__nv_ov: &[(usize, usize)]| -> #view::AnyView {
                        #(
                            let #ov_vars = (#mk_vars)(
                                __nv_ov
                                    .iter()
                                    .find(|&&(__nv_i, _)| __nv_i == #indices)
                                    .map(|&(_, __nv_c)| __nv_c),
                            );
                        )*
                        #view::origins::capture::wrap_rendered_view(Self::__nv_render(#(#ov_vars),*))
                    },
                ))
            } else {
                ::core::option::Option::None
            };
            __nv_cx.note_component_capture(#view::origins::capture::CapturedComponentUse {
                name: stringify!(#struct_name),
                defined: #defined,
                used: __nv_used,
                axes: __nv_axes,
                missing_inputs: __nv_missing,
                factory: __nv_factory,
            });
            (#(#field_idents,)*)
        } else {
            (#(#field_idents,)*)
        };
    }
}
