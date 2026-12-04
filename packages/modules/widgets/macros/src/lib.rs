//! Procedural macros (`#[widget_action]`, `#[widget_rpc]`) for `nativeview-widgets`.
//!
//! Both macros generate pure compile-time descriptors (zero `inventory`/`linkme`/`ctor`
//! static-init registration), deterministic `ACTION_ID` + `SCHEMA_HASH` constants via
//! `nativeview_hash::xxh64`, canonical `NvEncode`/`NvDecode` argument encoding, and `#[toggle_value]`
//! parameter splicing for interactive `Switch` / toggle controls.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod expand;
mod parse;

use proc_macro::TokenStream;

/// Declares a typed local widget action backed by `nv.widget.action` and `WidgetActionRouter`.
///
/// # Attributes
/// - `name = "<stable.action.name>"` (required): stable wire identifier hashed into `ACTION_ID`.
/// - `reload = "<widget_kind>"` (required): widget kind to reload after execution.
/// - `opens_app = true|false` (optional, default `false`): sets `WIDGET_ACTION_OPENS_APP`.
/// - `route = "<route>"` (optional, default `""`): deep-link route when `opens_app = true`.
///
/// At most one `bool` parameter may be annotated with `#[toggle_value]`; it is omitted from the
/// generated UI constructor and spliced from the OS toggle event at dispatch time.
#[proc_macro_attribute]
pub fn widget_action(attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand::expand_widget_action(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Declares an OS-native async `nativeview-rpc` widget action returning `RpcWidgetIntent<P, Op>`.
///
/// # Attributes
/// - `procedure = <ProcedureType>` (required): type implementing `nativeview_rpc::Procedure`.
/// - `reload = "<widget_kind>"` (required): widget kind to reload after execution.
/// - `prefix = "<http_prefix>"` (optional, default `"/rpc"`): HTTP path prefix.
///
/// At most one `bool` parameter may be annotated with `#[toggle_value]`.
#[proc_macro_attribute]
pub fn widget_rpc(attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand::expand_widget_rpc(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}
