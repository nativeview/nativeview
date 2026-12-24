//! What `#[component]` adds in builds that record places: every use of a component keeps where it
//! stands and where each of its inputs was given.

use proc_macro2::{Ident, TokenStream};
use quote::{quote, quote_spanned};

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
    /// Hands the record over when the component mounts.
    pub(super) note: Option<TokenStream>,
}

impl OriginTokens {
    pub(super) fn new(records: bool, view: &TokenStream, name: &Ident, props: &[ComponentProp]) -> Self {
        if !records {
            return Self::default();
        }
        let count = props.len();
        let origin = quote! { #view::origins::ComponentOrigin::<#count> };
        let required = props.iter().enumerate().filter(|(_, p)| !p.is_optional).map(|(i, _)| i);
        let names = props.iter().map(|p| &p.field_ident);
        let defined = quote_spanned! { name.span() => ::core::panic::Location::caller() };
        Self {
            track_caller: Some(quote! { #[track_caller] }),
            field: Some(quote! { #[doc(hidden)] __nv_origin: #origin, }),
            init: Some(quote! { __nv_origin: #origin::here(&[#(#required),*]), }),
            builder_init: Some(quote! { __nv_origin: #origin::here(&[]), }),
            moved: Some(quote! { __nv_origin: self.__nv_origin, }),
            pattern: Some(quote! { __nv_origin, }),
            note: Some(quote! {
                let __nv_component = __nv_cx.note_component(#defined, __nv_origin, [#(stringify!(#names)),*]);
            }),
        }
    }

    /// Notes in a setter that its caller gives the input at `prop_idx`.
    pub(super) fn give(&self, prop_idx: usize) -> Option<TokenStream> {
        self.field.as_ref().map(|_| quote! { self.__nv_origin.give(#prop_idx); })
    }
}
