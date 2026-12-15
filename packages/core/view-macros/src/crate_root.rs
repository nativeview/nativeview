//! Resolves the single macro expansion root for `view!`, `#[component]`, `#[derive(FlatState)]`,
//! and `#[derive(ReactiveStore)]` from the invoking crate's `Cargo.toml`.
//!
//! Supports direct `nativeview-view` / `nativeview-reactive` dependencies (including Cargo
//! renames), the `nativeview` umbrella facade (including Cargo renames such as
//! `nv = { package = "nativeview", ... }`), and self-invocations inside the crates themselves
//! (libraries, integration tests, examples, and doctests).

use proc_macro2::{Ident, Span, TokenStream};
use proc_macro_crate::{crate_name, FoundCrate};
use quote::quote;

fn ident_for(name: &str) -> Ident {
    Ident::new(name, Span::call_site())
}

/// Resolves the root path to `nativeview_view` for the invoking crate.
///
/// Order:
/// 1. Inside `nativeview` itself (`FoundCrate::Itself`) -> `::nativeview::__macro_support::view`
/// 2. Direct `nativeview-view` dependency (including Cargo renames & self) -> `::<name>`
/// 3. `nativeview` umbrella dependency (including Cargo renames) -> `::<name>::__macro_support::view`
/// 4. Fallback -> `::nativeview_view`
pub(crate) fn view_crate() -> TokenStream {
    if let Ok(FoundCrate::Itself) = crate_name("nativeview") {
        return quote! { ::nativeview::__macro_support::view };
    }
    if let Ok(found) = crate_name("nativeview-view") {
        return match found {
            FoundCrate::Itself => quote! { ::nativeview_view },
            FoundCrate::Name(name) => {
                let ident = ident_for(&name);
                quote! { ::#ident }
            }
        };
    }
    if let Ok(FoundCrate::Name(name)) = crate_name("nativeview") {
        let ident = ident_for(&name);
        return quote! { ::#ident::__macro_support::view };
    }
    quote! { ::nativeview_view }
}

/// Resolves the root path to `nativeview_reactive` for `#[derive(FlatState)]` and
/// `#[derive(ReactiveStore)]`.
///
/// Order:
/// 1. Inside `nativeview` itself -> `::nativeview::__macro_support::reactive`
/// 2. Direct `nativeview-reactive` dependency (including Cargo renames & self) -> `::<name>`
/// 3. Direct `nativeview-view` dependency (including Cargo renames & self) ->
///    `::<name>::__macro_support::reactive`
/// 4. `nativeview` umbrella dependency (including Cargo renames) ->
///    `::<name>::__macro_support::reactive`
/// 5. Fallback -> `::nativeview_reactive`
pub(crate) fn reactive_crate() -> TokenStream {
    if let Ok(FoundCrate::Itself) = crate_name("nativeview") {
        return quote! { ::nativeview::__macro_support::reactive };
    }
    if let Ok(found) = crate_name("nativeview-reactive") {
        return match found {
            FoundCrate::Itself => quote! { ::nativeview_reactive },
            FoundCrate::Name(name) => {
                let ident = ident_for(&name);
                quote! { ::#ident }
            }
        };
    }
    if let Ok(found) = crate_name("nativeview-view") {
        return match found {
            FoundCrate::Itself => quote! { ::nativeview_view::__macro_support::reactive },
            FoundCrate::Name(name) => {
                let ident = ident_for(&name);
                quote! { ::#ident::__macro_support::reactive }
            }
        };
    }
    if let Ok(FoundCrate::Name(name)) = crate_name("nativeview") {
        let ident = ident_for(&name);
        return quote! { ::#ident::__macro_support::reactive };
    }
    quote! { ::nativeview_reactive }
}
