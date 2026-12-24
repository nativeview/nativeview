//! Inputs of a component: what a parameter type means, how a value is given to it, and what it is
//! when it is not given.

use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::{Attribute, GenericArgument, Pat, PathArguments, Type, TypePath};

use super::attrs::PropAttr;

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

impl PropKind {
    pub(crate) fn is_children_kind(&self) -> bool {
        matches!(
            self,
            Self::AnyView | Self::ChildrenFn | Self::OptAnyView | Self::OptChildrenFn
        )
    }
}

pub(crate) struct ComponentProp {
    pub(crate) field_ident: Ident,
    pub(crate) fn_pat: Pat,
    pub(crate) param_attrs: Vec<Attribute>,
    pub(crate) doc_attrs: Vec<Attribute>,
    pub(crate) ty: Type,
    pub(crate) kind: PropKind,
    pub(crate) attr: PropAttr,
    pub(crate) is_optional: bool,
}

pub(super) fn is_children_prop(field_ident: &Ident, kind: &PropKind) -> bool {
    field_ident == "children" && kind.is_children_kind()
}

impl ComponentProp {
    pub(crate) fn is_children_slot(&self) -> bool {
        is_children_prop(&self.field_ident, &self.kind)
    }

    /// Returns `(extra_marker_generic, arg_type, convert_expr)` for a parameter named `val_ident`.
    pub(crate) fn input_spec(
        &self,
        marker: &Ident,
        val_ident: &Ident,
        view: &TokenStream,
    ) -> (Option<Ident>, TokenStream, TokenStream) {
        match &self.kind {
            PropKind::Prop(inner) => (
                Some(marker.clone()),
                quote! { impl #view::IntoProp<#inner, #marker> },
                quote! { #view::IntoProp::into_prop(#val_ident) },
            ),
            PropKind::OptProp(inner) => (
                Some(marker.clone()),
                quote! { impl #view::IntoOptProp<#inner, #marker> },
                quote! { #view::IntoOptProp::into_opt_prop(#val_ident) },
            ),
            PropKind::TextProp => (
                Some(marker.clone()),
                quote! { impl #view::IntoTextProp<#marker> },
                quote! { #view::IntoTextProp::into_text_prop(#val_ident) },
            ),
            PropKind::OptTextProp => (
                Some(marker.clone()),
                quote! { impl #view::IntoOptTextProp<#marker> },
                quote! { #view::IntoOptTextProp::into_opt_text_prop(#val_ident) },
            ),
            PropKind::AnyView => (
                None,
                quote! { impl #view::IntoAnyView },
                quote! { #view::IntoAnyView::into_any_view(#val_ident) },
            ),
            PropKind::ChildrenFn => (
                Some(marker.clone()),
                quote! { impl #view::IntoChildrenFn<#marker> },
                quote! { #view::IntoChildrenFn::into_children_fn(#val_ident) },
            ),
            PropKind::OptAnyView => {
                if self.attr.strip_option || self.is_children_slot() {
                    (
                        None,
                        quote! { impl #view::IntoAnyView },
                        quote! {
                            ::core::option::Option::Some(
                                #view::IntoAnyView::into_any_view(#val_ident)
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
                        quote! { impl #view::IntoChildrenFn<#marker> },
                        quote! {
                            ::core::option::Option::Some(
                                #view::IntoChildrenFn::into_children_fn(#val_ident)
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

    pub(crate) fn default_init_expr(&self, view: &TokenStream) -> TokenStream {
        if let Some(ref expr) = self.attr.default_expr {
            return match &self.kind {
                PropKind::Prop(_) => quote! { #view::IntoProp::into_prop(#expr) },
                PropKind::OptProp(_) => quote! { #view::IntoOptProp::into_opt_prop(#expr) },
                PropKind::TextProp => quote! { #view::IntoTextProp::into_text_prop(#expr) },
                PropKind::OptTextProp => quote! { #view::IntoOptTextProp::into_opt_text_prop(#expr) },
                PropKind::AnyView => quote! { #view::IntoAnyView::into_any_view(#expr) },
                PropKind::ChildrenFn => quote! { #view::IntoChildrenFn::into_children_fn(#expr) },
                PropKind::OptAnyView if self.attr.strip_option || self.is_children_slot() => {
                    quote! {
                        ::core::option::Option::Some(#view::IntoAnyView::into_any_view(#expr))
                    }
                }
                PropKind::OptChildrenFn if self.attr.strip_option || self.is_children_slot() => {
                    quote! {
                        ::core::option::Option::Some(#view::IntoChildrenFn::into_children_fn(#expr))
                    }
                }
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
            PropKind::AnyView => quote! { #view::AnyView::empty() },
            PropKind::ChildrenFn => quote! { #view::ChildrenFn::empty() },
            PropKind::OptAnyView | PropKind::OptChildrenFn | PropKind::OptionInner(_) => {
                quote! { ::core::option::Option::None }
            }
            _ => quote! { ::core::default::Default::default() },
        }
    }
}

pub(super) fn classify_prop_type(ty: &Type) -> PropKind {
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
