//! Filter and backdrop-filter utilities lowered onto the per-function builders.

use proc_macro2::TokenStream;
use quote::quote;

/// `filter-none` -> `.filter(FilterList::NONE)`; a function -> its builder (`.blur(8.0)`,
/// `.backdrop_saturate(1.5)`, …), which upserts into the list in slot order on both `TypedStyle`
/// and rule patches (where it edits the base list, like Tailwind's `--tw-*` composition).
pub(super) fn lower_filter(
    target: TokenStream,
    backdrop: bool,
    func: Option<&nativeview_style_syntax::Filter>,
) -> TokenStream {
    use nativeview_style_syntax::Filter;
    let ms = quote! { ::nativeview_style::__macro_support };
    let Some(func) = func else {
        return if backdrop {
            quote! { #target.backdrop_filter(#ms::FilterList::NONE) }
        } else {
            quote! { #target.filter(#ms::FilterList::NONE) }
        };
    };
    let (name, v) = match *func {
        Filter::Blur(v) => ("blur", v),
        Filter::Brightness(v) => ("brightness", v),
        Filter::Contrast(v) => ("contrast", v),
        Filter::Grayscale(v) => ("grayscale", v),
        Filter::HueRotate(v) => ("hue_rotate", v),
        Filter::Invert(v) => ("invert", v),
        Filter::Opacity(v) => (if backdrop { "opacity" } else { "filter_opacity" }, v),
        Filter::Saturate(v) => ("saturate", v),
        Filter::Sepia(v) => ("sepia", v),
        Filter::DropShadow { x, y, blur, color, .. } => {
            let (r, g, b, a) = (color.r(), color.g(), color.b(), color.a());
            return quote! { #target.drop_shadow(#x, #y, #blur, #ms::ColorRgba::rgba(#r, #g, #b, #a)) };
        }
        Filter::Matrix(_) | Filter::Dilate { .. } | Filter::Erode { .. } | Filter::DirectionalBlur { .. } => {
            unreachable!("no utility for non-CSS functions")
        }
    };
    let method = if backdrop { format!("backdrop_{name}") } else { name.to_owned() };
    let method = proc_macro2::Ident::new(&method, proc_macro2::Span::call_site());
    quote! { #target.#method(#v) }
}
