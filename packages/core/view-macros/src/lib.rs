//! Thin proc-macro crate providing `view!`, `#[component]`, `#[derive(FlatState)]`, and
//! `#[derive(ReactiveStore)]` for `nativeview-view` and `nativeview-reactive`.
//!
//! Single-sources `view!` parsing and deterministic `XXH64` `AnchorKey` computation directly from
//! `nativeview-view-syntax` with zero `dioxus-*` dependencies.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

extern crate proc_macro;

mod anchors;
mod component;
mod flat_state;
mod reactive_store;
mod view_macro;

use proc_macro::TokenStream;

/// 1:1 typed Rust builder sugar for `nativeview-view` with debug-only `AnchoredView` hot-patch
/// anchors bit-exact identical to `nativeview-cli`'s `view_diff`.
#[proc_macro]
pub fn view(input: TokenStream) -> TokenStream {
    let call_span = proc_macro::Span::call_site();
    view_macro::expand_view(input.into(), call_span).into()
}

/// Transforms a component function into a lazy concrete `View` struct executing its single
/// monomorphization-firewall `mount_body` in a fresh child `ScopeId`, with positional `::new(...)`
/// for required props, chainable setters, and a required-props typestate `::builder()`.
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    component::expand_component(attr.into(), item.into()).into()
}

/// Derives `nativeview_reactive::FlatState` (and `FlatStateOwned`) with deterministic `XXH64`
/// `TYPE_TAG`s, fixed-width fast paths, bounds-checked variable-width validation, and zero-copy
/// `View<'a>` projections.
#[proc_macro_derive(FlatState, attributes(flat))]
pub fn derive_flat_state(input: TokenStream) -> TokenStream {
    flat_state::expand_flat_state(input.into()).into()
}

/// Derives `nativeview_reactive::ReactiveStore` and a `Copy` `<Name>Store` / `<Name>Handle` with
/// per-field `StateSlab` slots, per-field `Trigger`s, `Copy` `FieldSignal<F>` accessors,
/// `#[ephemeral]` `LocalSignal` / `StoredValue` fields, and `#[ephemeral(init = ...)]`
/// cold-restore rehydration.
#[proc_macro_derive(ReactiveStore, attributes(ephemeral))]
pub fn derive_reactive_store(input: TokenStream) -> TokenStream {
    reactive_store::expand_reactive_store(input.into()).into()
}
