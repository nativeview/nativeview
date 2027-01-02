//! Color, thickness and offset of text decoration lines.

use nativeview_style_syntax::{ColorSpec, ColorValue, CssLength, LengthUnit};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::color_lower::lower_color;
use super::static_check::color_is_static;
use super::values::lower_css_length_px;

pub(crate) fn lower_decoration_color(
    target: TokenStream,
    c: &ColorSpec,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    if is_current(c) {
        return Ok(quote! { #target.decoration_current() });
    }
    let color = lower_color(c, themed, span)?;
    Ok(quote! { #target.text_decoration_color(#color) })
}

/// The `Length` of a thickness or an offset. An `em` is the font size, which `%` counts from.
pub(crate) fn decoration_length(len: Option<CssLength>, themed: bool) -> TokenStream {
    let length = quote! { ::nativeview_style::__macro_support::Length };
    let Some(len) = len else {
        return quote! { #length::AUTO };
    };
    let v = len.value;
    match len.unit {
        LengthUnit::Percent => quote! { #length::percent(#v) },
        LengthUnit::Em => {
            let percent = v * 100.0;
            quote! { #length::percent(#percent) }
        }
        _ => {
            let px = lower_css_length_px(len, themed);
            quote! { #length::points(#px) }
        }
    }
}

pub(crate) fn is_current(c: &ColorSpec) -> bool {
    matches!(c.color, ColorValue::Current)
}

/// Does not depend on the theme.
pub(crate) fn decoration_color_is_static(c: &ColorSpec) -> bool {
    is_current(c) || color_is_static(c)
}

/// Does not depend on the theme.
pub(crate) fn decoration_length_is_static(len: &Option<CssLength>) -> bool {
    !len.is_some_and(|len| len.unit == LengthUnit::Rem)
}
