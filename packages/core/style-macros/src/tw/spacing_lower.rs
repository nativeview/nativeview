//! Padding and margin utilities (`p-4`, `mx-auto`, `ps-2`, …) lowered onto builder calls.

use nativeview_style_syntax::{SpacingEdge, SpacingValue};
use proc_macro2::TokenStream;
use quote::quote;

use super::grid_lower::lower_calc_expr;
use super::values::lower_spacing_px;

pub(super) fn lower_padding(
    target: TokenStream,
    edge: SpacingEdge,
    value: &SpacingValue,
    themed: bool,
) -> TokenStream {
    if matches!(value, SpacingValue::SafeArea) {
        let sa = quote! { ::nativeview_style::SafeAreaEdge };
        let ms = quote! { ::nativeview_style::__macro_support };
        return match edge {
            SpacingEdge::All => quote! {
                #target.padding_insets(#ms::EdgeInsets {
                    top: __nv_env.safe_inset(#sa::Top),
                    right: __nv_env.safe_inset(#sa::Right),
                    bottom: __nv_env.safe_inset(#sa::Bottom),
                    left: __nv_env.safe_inset(#sa::Left),
                })
            },
            SpacingEdge::X => quote! {
                #target
                    .padding_left(__nv_env.safe_inset(#sa::Left))
                    .padding_right(__nv_env.safe_inset(#sa::Right))
            },
            SpacingEdge::Y => quote! {
                #target
                    .padding_top(__nv_env.safe_inset(#sa::Top))
                    .padding_bottom(__nv_env.safe_inset(#sa::Bottom))
            },
            SpacingEdge::Top => quote! { #target.padding_top(__nv_env.safe_inset(#sa::Top)) },
            SpacingEdge::Right => quote! { #target.padding_right(__nv_env.safe_inset(#sa::Right)) },
            SpacingEdge::Bottom => {
                quote! { #target.padding_bottom(__nv_env.safe_inset(#sa::Bottom)) }
            }
            SpacingEdge::Left => quote! { #target.padding_left(__nv_env.safe_inset(#sa::Left)) },
            SpacingEdge::Start => quote! {
                #target.padding_inline_start(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Right)
                } else {
                    __nv_env.safe_inset(#sa::Left)
                })
            },
            SpacingEdge::End => quote! {
                #target.padding_inline_end(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Left)
                } else {
                    __nv_env.safe_inset(#sa::Right)
                })
            },
        };
    }

    if let SpacingValue::Calc(ops) = value {
        let expr = lower_calc_expr(ops);
        return match edge {
            SpacingEdge::All => quote! {
                {
                    let __nv_c = #expr;
                    #target
                        .padding_top_calc(__nv_c.clone())
                        .padding_right_calc(__nv_c.clone())
                        .padding_bottom_calc(__nv_c.clone())
                        .padding_left_calc(__nv_c)
                }
            },
            SpacingEdge::X => quote! {
                {
                    let __nv_c = #expr;
                    #target.padding_left_calc(__nv_c.clone()).padding_right_calc(__nv_c)
                }
            },
            SpacingEdge::Y => quote! {
                {
                    let __nv_c = #expr;
                    #target.padding_top_calc(__nv_c.clone()).padding_bottom_calc(__nv_c)
                }
            },
            SpacingEdge::Top => quote! { #target.padding_top_calc(#expr) },
            SpacingEdge::Right => quote! { #target.padding_right_calc(#expr) },
            SpacingEdge::Bottom => quote! { #target.padding_bottom_calc(#expr) },
            SpacingEdge::Left => quote! { #target.padding_left_calc(#expr) },
            SpacingEdge::Start => quote! {
                {
                    let __s = #target;
                    if __nv_env.is_rtl { __s.padding_right_calc(#expr) } else { __s.padding_left_calc(#expr) }
                }
            },
            SpacingEdge::End => quote! {
                {
                    let __s = #target;
                    if __nv_env.is_rtl { __s.padding_left_calc(#expr) } else { __s.padding_right_calc(#expr) }
                }
            },
        };
    }

    let px = lower_spacing_px(value, themed);
    apply_padding_edge(target, edge, px, false)
}

pub(super) fn apply_padding_edge(
    target: TokenStream,
    edge: SpacingEdge,
    px: TokenStream,
    expand_xy: bool,
) -> TokenStream {
    match edge {
        SpacingEdge::All => quote! { #target.padding(#px) },
        SpacingEdge::X => {
            if expand_xy {
                quote! { #target.padding_left(#px).padding_right(#px) }
            } else {
                quote! { #target.padding_x(#px) }
            }
        }
        SpacingEdge::Y => {
            if expand_xy {
                quote! { #target.padding_top(#px).padding_bottom(#px) }
            } else {
                quote! { #target.padding_y(#px) }
            }
        }
        SpacingEdge::Top => quote! { #target.padding_top(#px) },
        SpacingEdge::Right => quote! { #target.padding_right(#px) },
        SpacingEdge::Bottom => quote! { #target.padding_bottom(#px) },
        SpacingEdge::Left => quote! { #target.padding_left(#px) },
        SpacingEdge::Start => quote! { #target.padding_inline_start(#px) },
        SpacingEdge::End => quote! { #target.padding_inline_end(#px) },
    }
}

pub(super) fn lower_margin(
    target: TokenStream,
    edge: SpacingEdge,
    value: &SpacingValue,
    themed: bool,
) -> TokenStream {
    if matches!(value, SpacingValue::SafeArea) {
        let sa = quote! { ::nativeview_style::SafeAreaEdge };
        let ms = quote! { ::nativeview_style::__macro_support };
        return match edge {
            SpacingEdge::All => quote! {
                #target.margin_insets(#ms::EdgeInsets {
                    top: __nv_env.safe_inset(#sa::Top),
                    right: __nv_env.safe_inset(#sa::Right),
                    bottom: __nv_env.safe_inset(#sa::Bottom),
                    left: __nv_env.safe_inset(#sa::Left),
                })
            },
            SpacingEdge::X => quote! {
                #target
                    .margin_left(__nv_env.safe_inset(#sa::Left))
                    .margin_right(__nv_env.safe_inset(#sa::Right))
            },
            SpacingEdge::Y => quote! {
                #target
                    .margin_top(__nv_env.safe_inset(#sa::Top))
                    .margin_bottom(__nv_env.safe_inset(#sa::Bottom))
            },
            SpacingEdge::Top => quote! { #target.margin_top(__nv_env.safe_inset(#sa::Top)) },
            SpacingEdge::Right => quote! { #target.margin_right(__nv_env.safe_inset(#sa::Right)) },
            SpacingEdge::Bottom => {
                quote! { #target.margin_bottom(__nv_env.safe_inset(#sa::Bottom)) }
            }
            SpacingEdge::Left => quote! { #target.margin_left(__nv_env.safe_inset(#sa::Left)) },
            SpacingEdge::Start => quote! {
                #target.margin_inline_start(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Right)
                } else {
                    __nv_env.safe_inset(#sa::Left)
                })
            },
            SpacingEdge::End => quote! {
                #target.margin_inline_end(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Left)
                } else {
                    __nv_env.safe_inset(#sa::Right)
                })
            },
        };
    }

    if let SpacingValue::Calc(ops) = value {
        let expr = lower_calc_expr(ops);
        return match edge {
            SpacingEdge::All => quote! {
                {
                    let __nv_c = #expr;
                    #target
                        .margin_top_calc(__nv_c.clone())
                        .margin_right_calc(__nv_c.clone())
                        .margin_bottom_calc(__nv_c.clone())
                        .margin_left_calc(__nv_c)
                }
            },
            SpacingEdge::X => quote! {
                {
                    let __nv_c = #expr;
                    #target.margin_left_calc(__nv_c.clone()).margin_right_calc(__nv_c)
                }
            },
            SpacingEdge::Y => quote! {
                {
                    let __nv_c = #expr;
                    #target.margin_top_calc(__nv_c.clone()).margin_bottom_calc(__nv_c)
                }
            },
            SpacingEdge::Top => quote! { #target.margin_top_calc(#expr) },
            SpacingEdge::Right => quote! { #target.margin_right_calc(#expr) },
            SpacingEdge::Bottom => quote! { #target.margin_bottom_calc(#expr) },
            SpacingEdge::Left => quote! { #target.margin_left_calc(#expr) },
            SpacingEdge::Start => quote! {
                {
                    let __s = #target;
                    if __nv_env.is_rtl { __s.margin_right_calc(#expr) } else { __s.margin_left_calc(#expr) }
                }
            },
            SpacingEdge::End => quote! {
                {
                    let __s = #target;
                    if __nv_env.is_rtl { __s.margin_left_calc(#expr) } else { __s.margin_right_calc(#expr) }
                }
            },
        };
    }

    let px = lower_spacing_px(value, themed);
    match edge {
        SpacingEdge::All => quote! { #target.margin(#px) },
        SpacingEdge::X => quote! { #target.margin_x(#px) },
        SpacingEdge::Y => quote! { #target.margin_y(#px) },
        SpacingEdge::Top => quote! { #target.margin_top(#px) },
        SpacingEdge::Right => quote! { #target.margin_right(#px) },
        SpacingEdge::Bottom => quote! { #target.margin_bottom(#px) },
        SpacingEdge::Left => quote! { #target.margin_left(#px) },
        SpacingEdge::Start => quote! { #target.margin_inline_start(#px) },
        SpacingEdge::End => quote! { #target.margin_inline_end(#px) },
    }
}
