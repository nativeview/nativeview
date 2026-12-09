//! Thin proc-macro token emitter over [`nativeview_style_syntax::eval::color`].

use nativeview_style_syntax::Rgba8;
use proc_macro2::TokenStream;
use quote::quote;

pub(crate) use nativeview_style_syntax::eval::color::{
    color_expr_is_dynamic, eval_color_expr, normalize_mix_weights, oklch_to_srgb, scale_alpha,
};

/// Emits `::nativeview_style::__macro_support::ColorRgba::rgba(r, g, b, a)`.
pub(crate) fn rgba_tokens(c: Rgba8) -> TokenStream {
    let (r, g, b, a) = (c.r, c.g, c.b, c.a);
    quote! { ::nativeview_style::__macro_support::ColorRgba::rgba(#r, #g, #b, #a) }
}
