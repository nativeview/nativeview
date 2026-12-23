//! Sizing (`w-*`, `h-*`, `size-*`, `min-*`, `max-*`, `basis-*`) and inset (`inset-*`, `top-*`, …)
//! lowering helpers for `tw!`.

use nativeview_style_syntax::{InsetEdge, SizeProperty, SizeValue};
use proc_macro2::TokenStream;
use quote::quote;

use super::grid_lower::{lower_calc_expr, lower_calc_expr_signed};
use super::values::lower_size_dim;

pub(super) fn lower_inset(
    target: TokenStream,
    edge: InsetEdge,
    value: &SizeValue,
    negative: bool,
    themed: bool,
) -> TokenStream {
    if let SizeValue::Calc(ops) = value {
        let expr = lower_calc_expr_signed(ops, negative);
        return match edge {
            InsetEdge::All => quote! {
                {
                    let __nv_c = #expr;
                    #target
                        .inset_top_calc(__nv_c.clone())
                        .inset_right_calc(__nv_c.clone())
                        .inset_bottom_calc(__nv_c.clone())
                        .inset_left_calc(__nv_c)
                }
            },
            InsetEdge::X => quote! {
                {
                    let __nv_c = #expr;
                    #target.inset_left_calc(__nv_c.clone()).inset_right_calc(__nv_c)
                }
            },
            InsetEdge::Y => quote! {
                {
                    let __nv_c = #expr;
                    #target.inset_top_calc(__nv_c.clone()).inset_bottom_calc(__nv_c)
                }
            },
            InsetEdge::Top => quote! { #target.inset_top_calc(#expr) },
            InsetEdge::Right => quote! { #target.inset_right_calc(#expr) },
            InsetEdge::Bottom => quote! { #target.inset_bottom_calc(#expr) },
            InsetEdge::Left => quote! { #target.inset_left_calc(#expr) },
            InsetEdge::Start => quote! {
                {
                    let __s = #target;
                    if __nv_env.is_rtl { __s.inset_right_calc(#expr) } else { __s.inset_left_calc(#expr) }
                }
            },
            InsetEdge::End => quote! {
                {
                    let __s = #target;
                    if __nv_env.is_rtl { __s.inset_left_calc(#expr) } else { __s.inset_right_calc(#expr) }
                }
            },
        };
    }

    let is_vert = matches!(edge, InsetEdge::Top | InsetEdge::Bottom | InsetEdge::Y);
    let dim = lower_size_dim(value, is_vert, negative, themed);
    match edge {
        InsetEdge::All => quote! {
            {
                let __nv_dim = #dim;
                #target.inset_top(__nv_dim).inset_right(__nv_dim).inset_bottom(__nv_dim).inset_left(__nv_dim)
            }
        },
        InsetEdge::X => quote! {
            {
                let __nv_dim = #dim;
                #target.inset_left(__nv_dim).inset_right(__nv_dim)
            }
        },
        InsetEdge::Y => quote! {
            {
                let __nv_dim = #dim;
                #target.inset_top(__nv_dim).inset_bottom(__nv_dim)
            }
        },
        InsetEdge::Top => quote! { #target.inset_top(#dim) },
        InsetEdge::Right => quote! { #target.inset_right(#dim) },
        InsetEdge::Bottom => quote! { #target.inset_bottom(#dim) },
        InsetEdge::Left => quote! { #target.inset_left(#dim) },
        InsetEdge::Start => quote! {
            {
                let __s = #target;
                if __nv_env.is_rtl { __s.inset_right(#dim) } else { __s.inset_left(#dim) }
            }
        },
        InsetEdge::End => quote! {
            {
                let __s = #target;
                if __nv_env.is_rtl { __s.inset_left(#dim) } else { __s.inset_right(#dim) }
            }
        },
    }
}

pub(super) fn lower_size(
    target: TokenStream,
    property: SizeProperty,
    value: &SizeValue,
    themed: bool,
) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    if let SizeValue::Calc(ops) = value {
        let expr = lower_calc_expr(ops);
        return match property {
            SizeProperty::Width => quote! { #target.width_calc(#expr) },
            SizeProperty::Height => quote! { #target.height_calc(#expr) },
            SizeProperty::Size => quote! {
                {
                    let __nv_c = #expr;
                    #target.width_calc(__nv_c.clone()).height_calc(__nv_c)
                }
            },
            SizeProperty::MinWidth => quote! { #target.min_width_calc(#expr) },
            SizeProperty::MaxWidth => quote! { #target.max_width_calc(#expr) },
            SizeProperty::MinHeight => quote! { #target.min_height_calc(#expr) },
            SizeProperty::MaxHeight => quote! { #target.max_height_calc(#expr) },
            SizeProperty::FlexBasis => quote! { #target.flex_basis_calc(#expr) },
        };
    }
    if matches!(property, SizeProperty::Size) && matches!(value, SizeValue::Screen) {
        return quote! { #target.width(#ms::Dimension::Vw(100.0)).height(#ms::Dimension::Vh(100.0)) };
    }
    let is_vert = matches!(
        property,
        SizeProperty::Height | SizeProperty::MinHeight | SizeProperty::MaxHeight
    );
    let dim = lower_size_dim(value, is_vert, false, themed);
    apply_size_property(target, property, dim, true)
}

pub(super) fn apply_size_property(
    target: TokenStream,
    property: SizeProperty,
    dim: TokenStream,
    bind_size_tmp: bool,
) -> TokenStream {
    match property {
        SizeProperty::Width => quote! { #target.width(#dim) },
        SizeProperty::Height => quote! { #target.height(#dim) },
        SizeProperty::Size => {
            if bind_size_tmp {
                quote! {
                    {
                        let __nv_dim = #dim;
                        #target.width(__nv_dim).height(__nv_dim)
                    }
                }
            } else {
                quote! { #target.width(#dim).height(#dim) }
            }
        }
        SizeProperty::MinWidth => quote! { #target.min_width(#dim) },
        SizeProperty::MaxWidth => quote! { #target.max_width(#dim) },
        SizeProperty::MinHeight => quote! { #target.min_height(#dim) },
        SizeProperty::MaxHeight => quote! { #target.max_height(#dim) },
        SizeProperty::FlexBasis => quote! { #target.flex_basis(#dim) },
    }
}
