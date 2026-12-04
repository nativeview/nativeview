//! Thin proc-macro crate providing `view!`, `#[component]`, `#[derive(FlatState)]`, and
//! `#[derive(ReactiveStore)]` for `nativeview-view` and `nativeview-reactive`.
//!
//! Single-sources `view!` parsing and deterministic `XXH64` `AnchorKey` computation directly from
//! `nativeview-view-syntax` with zero frontend-framework dependencies.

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

#[cfg(test)]
mod tests {
    use nativeview_view_syntax::ByteSpan;
    use quote::quote;

    use crate::component::expand_component;
    use crate::reactive_store::expand_reactive_store;
    use crate::view_macro::FlatTokens;

    #[test]
    fn component_rejects_param_cfg_and_conflicting_prop_attrs() {
        let cases = [
            (
                quote! { fn BadCfg(#[cfg(test)] x: i32) -> impl View { () } },
                "#[cfg]",
            ),
            (
                quote! { fn BadReqOpt(#[prop(required, optional)] x: i32) -> impl View { () } },
                "mutually exclusive",
            ),
            (
                quote! { fn BadReqDef(#[prop(required, default = 1)] x: i32) -> impl View { () } },
                "mutually exclusive",
            ),
            (
                quote! { fn BadIntoProp(#[prop(into)] x: Prop<i32>) -> impl View { () } },
                "#[prop(into)]",
            ),
            (
                quote! { fn BadIntoText(#[prop(into)] x: TextProp) -> impl View { () } },
                "#[prop(into)]",
            ),
            (
                quote! { fn BadStrip(#[prop(strip_option)] x: i32) -> impl View { () } },
                "Option<T>",
            ),
        ];

        for (item, expected_substr) in cases {
            let out = expand_component(quote! {}, item).to_string();
            assert!(
                out.contains("compile_error") && out.contains(expected_substr),
                "expected compile_error containing `{expected_substr}`, got: {out}"
            );
        }
    }

    #[test]
    fn reactive_store_rejects_mutually_exclusive_default_and_init() {
        let out = expand_reactive_store(quote! {
            struct BadStore {
                a: i32,
                #[ephemeral(default, init = |_| 0)]
                b: i32,
            }
        })
        .to_string();
        assert!(
            out.contains("compile_error") && out.contains("mutually exclusive"),
            "expected mutually exclusive error, got: {out}"
        );
    }

    #[test]
    fn flat_tokens_binary_search_slices_and_maps_offsets() {
        let ts = quote! {
            Node(test_id: "root") {
                Text("hello")
                LeafNode(test_id: "leaf")
            }
        };
        let flat = FlatTokens::from_stream(ts);
        let text_pos = flat.src.find("Text").expect("Text");
        let hello_end = flat.src.find("\"hello\"").expect("hello") + "\"hello\"".len() + 1;
        let sliced = flat
            .slice_tokens(ByteSpan::new(text_pos, hello_end))
            .to_string();
        assert!(sliced.contains("Text") && sliced.contains("\"hello\""), "got: {sliced}");
        let _ = flat.first_span(ByteSpan::new(text_pos, hello_end));
        let _ = flat.span_at_offset(text_pos + 6);
        let _ = flat.span_at_offset(flat.src.len() + 5);
    }
}
