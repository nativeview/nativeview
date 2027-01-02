//! What `#[component]` adds in builds that record places: every use of a component keeps where it
//! stands, where each of its inputs was given, a dev-only repeatable input capture for the
//! Component Page, Tier-1 lazy zero-linker dev constructor registration, and Layer-B per-component
//! literal prop remounting (zero code emitted when `records == false`).

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::Generics;

use super::dev_registry::emit_dev_registry_methods;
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
    /// Extra inherent methods (`__nv_register_dev_component`, `__nv_check_live_prop`).
    pub(super) dev_methods: Option<TokenStream>,
    /// Complete `mount_body` implementation for `records == true` (`None` in release builds).
    pub(super) custom_mount_body: Option<TokenStream>,
}

impl OriginTokens {
    pub(super) fn new(
        records: bool,
        view: &TokenStream,
        name: &Ident,
        generics: &Generics,
        props: &[ComponentProp],
        provides_context: bool,
    ) -> Self {
        if !records {
            return Self::default();
        }
        let count = props.len();
        let origin = quote! { #view::origins::ComponentOrigin::<#count> };
        let required = props
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.is_optional)
            .map(|(i, _)| i);
        let defined_fn =
            crate::view_macro::at_span(quote! { #view::origins::place_here }, name.span());
        let defined = quote_spanned! { name.span() => #defined_fn() };
        let dev_methods = emit_dev_registry_methods(records, view, name, generics, props, &defined);
        let custom_mount_body = Some(emit_origins_mount_body(
            view,
            name,
            generics,
            props,
            &defined,
            provides_context,
        ));
        Self {
            track_caller: Some(quote! { #[track_caller] }),
            field: Some(quote! { #[doc(hidden)] __nv_origin: #origin, }),
            init: Some(quote! { __nv_origin: #origin::here(&[#(#required),*]), }),
            builder_init: Some(quote! { __nv_origin: #origin::here(&[]), }),
            moved: Some(quote! { __nv_origin: self.__nv_origin, }),
            pattern: Some(quote! { __nv_origin, }),
            dev_methods,
            custom_mount_body,
        }
    }

    /// Notes in a setter that its caller gives the input at `prop_idx`.
    pub(super) fn give(&self, prop_idx: usize) -> Option<TokenStream> {
        self.field
            .as_ref()
            .map(|_| quote! { self.__nv_origin.give(#prop_idx); })
    }
}

fn emit_origins_mount_body(
    view: &TokenStream,
    struct_name: &Ident,
    generics: &Generics,
    props: &[ComponentProp],
    defined: &TokenStream,
    provides_context: bool,
) -> TokenStream {
    let field_idents: Vec<&Ident> = props.iter().map(|p| &p.field_ident).collect();

    // Generic or lifetime-parameterized components cannot register concrete constructors or box
    // non-`'static` views, so they mount directly while recording non-repeatable input guards.
    if !generics.params.is_empty() || generics.where_clause.is_some() {
        let missing = if field_idents.is_empty() {
            quote! { ::std::vec!["<generic>"] }
        } else {
            quote! { ::std::vec![#(stringify!(#field_idents)),*] }
        };
        return quote! {
            let __nv_parent = __nv_target.parent(__nv_cx);
            if !#view::origins::capture::in_component_page_mount() {
                #view::origins::template::register_non_repeatable_inputs(
                    stringify!(#struct_name),
                    __nv_origin,
                );
            }
            __nv_cx.in_component_scope_at(
                stringify!(#struct_name),
                __nv_parent,
                __nv_place,
                move |__nv_cx| {
                    let __nv_component = __nv_cx.note_component(
                        #defined,
                        __nv_origin,
                        [#(stringify!(#field_idents)),*],
                    );
                    if !#view::origins::capture::in_component_page_mount() {
                        __nv_cx.note_component_capture(
                            #view::origins::capture::CapturedComponentUse {
                                name: stringify!(#struct_name),
                                defined: #defined,
                                used: __nv_origin.used(),
                                axes: ::std::vec::Vec::new(),
                                missing_inputs: #missing,
                                factory: ::core::option::Option::None,
                            },
                        );
                    }
                    let __nv_view = Self::__nv_render(#(#field_idents),*);
                    #view::View::mount(__nv_view, __nv_cx, __nv_target);
                },
            );
        };
    }

    let tier1_reg = quote! {
        {
            static __NV_DEV_REGISTERED: ::core::sync::atomic::AtomicBool =
                ::core::sync::atomic::AtomicBool::new(false);
            if !__NV_DEV_REGISTERED.load(::core::sync::atomic::Ordering::Relaxed)
                && !__NV_DEV_REGISTERED.swap(true, ::core::sync::atomic::Ordering::AcqRel)
            {
                Self::__nv_register_dev_component();
            }
        }
    };

    if field_idents.is_empty() {
        return quote! {
            #tier1_reg
            if #view::origins::capture::in_component_page_mount() {
                __nv_cx.in_child_scope_at(__nv_place, move |__nv_cx| {
                    let __nv_component = __nv_cx.note_component(#defined, __nv_origin, []);
                    let __nv_view = Self::__nv_render();
                    #view::View::mount(__nv_view, __nv_cx, __nv_target);
                });
                return;
            }
            let __nv_factory: #view::origins::capture::RepeatableComponentFactory =
                ::std::rc::Rc::new(move |__nv_ov: &[(usize, usize)]| -> #view::AnyView {
                    let _ = __nv_ov;
                    #view::origins::capture::wrap_rendered_view(Self::__nv_render())
                });
            let __nv_captured = #view::origins::capture::CapturedComponentUse {
                name: stringify!(#struct_name),
                defined: #defined,
                used: __nv_origin.used(),
                axes: ::std::vec::Vec::new(),
                missing_inputs: ::std::vec::Vec::new(),
                factory: ::core::option::Option::Some(__nv_factory),
            };
            #view::origins::template::mount_remountable_component(
                __nv_cx,
                __nv_target,
                #view::origins::template::RemountableMountSpec {
                    name: stringify!(#struct_name),
                    defined: #defined,
                    call_place: __nv_place,
                    origin: __nv_origin,
                    prop_names: [],
                    captured: ::core::option::Option::Some(__nv_captured),
                    remount: ::core::option::Option::None,
                    check_prop: ::core::option::Option::Some(Self::__nv_check_live_prop),
                    live_view_slots: ::std::vec::Vec::new(),
                    missing_inputs: ::std::vec::Vec::new(),
                },
                move || #view::origins::capture::wrap_rendered_view(Self::__nv_render()),
            );
        };
    }

    let indices: Vec<usize> = (0..props.len()).collect();
    let prop_tys: Vec<&syn::Type> = props.iter().map(|p| &p.ty).collect();
    let cap_vars: Vec<Ident> = indices
        .iter()
        .map(|i| format_ident!("__nv_cap_{}", i))
        .collect();
    let mk_vars: Vec<Ident> = indices
        .iter()
        .map(|i| format_ident!("__nv_mk_{}", i))
        .collect();
    let mk_remount_vars: Vec<Ident> = indices
        .iter()
        .map(|i| format_ident!("__nv_mk_rm_{}", i))
        .collect();
    let live_slot_vars: Vec<Ident> = indices
        .iter()
        .map(|i| format_ident!("__nv_lslot_{}", i))
        .collect();
    let combined_remount_vars: Vec<Ident> = indices
        .iter()
        .map(|i| format_ident!("__nv_rm_src_{}", i))
        .collect();
    let ov_vars: Vec<Ident> = indices
        .iter()
        .map(|i| format_ident!("__nv_ov_arg_{}", i))
        .collect();
    let rm_vars: Vec<Ident> = indices
        .iter()
        .map(|i| format_ident!("__nv_rm_arg_{}", i))
        .collect();

    quote! {
        #tier1_reg
        if #view::origins::capture::in_component_page_mount() {
            __nv_cx.in_child_scope_at(__nv_place, move |__nv_cx| {
                let __nv_component = __nv_cx.note_component(
                    #defined,
                    __nv_origin,
                    [#(stringify!(#field_idents)),*],
                );
                let __nv_view = Self::__nv_render(#(#field_idents),*);
                #view::View::mount(__nv_view, __nv_cx, __nv_target);
            });
            return;
        }

        let __nv_parent_scope = __nv_cx.current_scope();
        let __nv_used = __nv_origin.used();
        let __nv_input_places = __nv_origin.inputs();
        let mut __nv_live_slots: ::std::vec::Vec<#view::origins::template::LiveViewSlot> =
            ::std::vec::Vec::new();
        let __nv_has_any_input = __nv_input_places.iter().any(::core::option::Option::is_some);

        // Preserve live `AnyView` / `Option<AnyView>` children across parent literal-prop remounts
        // ONLY for non-provider components (context providers must mount children in their own
        // scope so `use_context` / `use_theme` / `use_recipe_theme` inherit identically to release).
        let __nv_allow_live_slots = __nv_has_any_input && !#provides_context;
        #(
            let (#field_idents, #live_slot_vars) = if __nv_allow_live_slots {
                #[allow(unused_imports)]
                use #view::origins::template::{LiveSlotL1Fallback, LiveSlotL2View, LiveSlotWrap};
                let __nv_sp = __nv_input_places[#indices].unwrap_or(__nv_place);
                (&&LiveSlotWrap::new(#field_idents))
                    .nv_live_slot(__nv_parent_scope, __nv_sp, &mut __nv_live_slots)
            } else {
                (#field_idents, ::core::option::Option::None)
            };
        )*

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
            let #mk_remount_vars = #mk_vars.as_ref().map(::std::rc::Rc::clone);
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

        #(
            let #combined_remount_vars: ::core::option::Option<
                ::std::rc::Rc<dyn Fn() -> #prop_tys>,
            > = if let ::core::option::Option::Some(__nv_live_mk) = #live_slot_vars {
                ::core::option::Option::Some(__nv_live_mk)
            } else if let ::core::option::Option::Some(__nv_cap_mk) = #mk_remount_vars {
                ::core::option::Option::Some(::std::rc::Rc::new(move || {
                    (__nv_cap_mk)(::core::option::Option::None)
                }))
            } else {
                ::core::option::Option::None
            };
        )*

        let __nv_remount: ::core::option::Option<
            ::std::rc::Rc<
                dyn Fn(
                    &[::core::option::Option<#view::__macro_support::LiveCode>],
                ) -> ::core::result::Result<#view::AnyView, ::std::string::String>,
            >,
        > = if !#provides_context {
            if let (#(::core::option::Option::Some(#combined_remount_vars),)*) =
                (#(#combined_remount_vars,)*)
            {
                ::core::option::Option::Some(::std::rc::Rc::new(
                    move |__nv_codes: &[::core::option::Option<#view::__macro_support::LiveCode>]|
                          -> ::core::result::Result<#view::AnyView, ::std::string::String> {
                        #(
                            let #rm_vars: #prop_tys = if let ::core::option::Option::Some(
                                ::core::option::Option::Some(__nv_code),
                            ) = __nv_codes.get(#indices)
                            {
                                #[allow(unused_imports)]
                                use #view::origins::template::{
                                    LiveProp, LivePropL1Fallback, LivePropL2Scalar,
                                    LivePropL3OptScalar, LivePropL4PropScalar, LivePropL5Children,
                                    LivePropL6Style, LivePropL7TextProp, LivePropL8OptVariant,
                                    LivePropL9PropVariant, LivePropL10Variant,
                                };
                                (&&&&&&&&&&LiveProp::<#prop_tys>::new()).nv_parse_code(__nv_code)?
                            } else {
                                (#combined_remount_vars)()
                            };
                        )*
                        ::core::result::Result::Ok(
                            #view::origins::capture::wrap_rendered_view(Self::__nv_render(#(#rm_vars),*))
                        )
                    },
                ))
            } else {
                ::core::option::Option::None
            }
        } else {
            ::core::option::Option::None
        };

        let __nv_check_prop = if __nv_remount.is_some() {
            ::core::option::Option::Some(
                Self::__nv_check_live_prop
                    as fn(usize, &#view::__macro_support::LiveCode) -> ::core::result::Result<(), ::std::string::String>,
            )
        } else {
            ::core::option::Option::None
        };
        let __nv_captured = #view::origins::capture::CapturedComponentUse {
            name: stringify!(#struct_name),
            defined: #defined,
            used: __nv_used,
            axes: __nv_axes,
            missing_inputs: __nv_missing.clone(),
            factory: __nv_factory,
        };
        #view::origins::template::mount_remountable_component(
            __nv_cx,
            __nv_target,
            #view::origins::template::RemountableMountSpec {
                name: stringify!(#struct_name),
                defined: #defined,
                call_place: __nv_place,
                origin: __nv_origin,
                prop_names: [#(stringify!(#field_idents)),*],
                captured: ::core::option::Option::Some(__nv_captured),
                remount: __nv_remount,
                check_prop: __nv_check_prop,
                live_view_slots: __nv_live_slots,
                missing_inputs: __nv_missing,
            },
            move || #view::origins::capture::wrap_rendered_view(Self::__nv_render(#(#field_idents),*)),
        );
    }
}
