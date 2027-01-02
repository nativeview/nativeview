//! A single write sequence for all selections that use the same style builder.

use proc_macro2::TokenStream;
use quote::quote;

use super::Layer;

pub(super) fn emit(
    layers: &[Layer],
    is_static: bool,
    records: bool,
    group: u64,
    builders: &mut TokenStream,
) -> syn::Result<impl Fn(u64) -> TokenStream> {
    let mut bodies = Vec::new();
    for layer in layers {
        let mask = group & layer.mask;
        if mask == 0 {
            continue;
        }
        let body = layer.statements(is_static, records)?;
        bodies.push(if mask == group {
            body
        } else {
            quote! { if __nv_choice & #mask != 0 { #body } }
        });
    }
    let style = quote! {{
        #[allow(unused_imports)]
        use ::nativeview_style::__macro_support::StylePatchExt as _;
        #[allow(clippy::approx_constant)]
        let __nv_style = {
            let mut __nv_style = ::nativeview_style::TypedStyle::new();
            #(#bodies)*
            __nv_style
        };
        __nv_style
    }};
    let name = if is_static {
        quote! { __nv_packed }
    } else {
        quote! { __nv_themed }
    };
    let params = (!is_static).then(|| {
        quote! {
            __nv_theme: &::nativeview_style::ThemeValues,
            __nv_env: &::nativeview_style::StyleEnv,
        }
    });
    let args = (!is_static).then(|| quote! { __nv_theme, __nv_env, });
    let shared = group.count_ones() > 1;
    if shared {
        // Inlining here would put the whole base back into every function pointer.
        builders.extend(quote! {
            #[inline(never)]
            fn #name(#params __nv_choice: u64) -> ::nativeview_style::TypedStyle #style
        });
    }
    Ok(move |bit| {
        if shared {
            quote! { #name(#args #bit) }
        } else {
            style.clone()
        }
    })
}
