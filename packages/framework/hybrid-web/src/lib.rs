//! `wasm32` runtime shared by every generated `export_<module>_web_host!` binding (ADR-018): an
//! `impl = "host"` hybrid module whose browser implementation is a JS object (`Hybrid<Cap>Host`,
//! `packages/modules/<cap>/web/js/host.js`) reached through `wasm-bindgen` structural
//! externs.
//!
//! - **Errors**: a JS host signals failure by throwing an object whose numeric `code` is a
//!   negative `NvModStatus` ([`status_of`]); anything else maps to `InternalError`.
//! - **Async**: one token table and one completion closure for every module ([`settle`],
//!   [`cancel`]): a method's result (a value or a thenable) settles through a single JS
//!   `Promise.resolve(..).then(..)`; the Rust callback runs outside any table borrow.
//! - **Marshaling**: scalars, strings and bytes cross as `wasm-bindgen` natives; structs, `Vec`s
//!   and optional scalars as plain JS values built and read by generated code over [`marshal`].
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#[cfg(target_arch = "wasm32")]
mod async_table;
#[cfg(target_arch = "wasm32")]
pub mod marshal;
pub mod table;

#[cfg(target_arch = "wasm32")]
pub use async_table::{cancel, cancel_owner, next_request_id, pending_count, settle};
/// Re-exported so generated bindings need no direct dependency (`#[wasm_bindgen(wasm_bindgen = …)]`).
pub use nativeview_abi;
#[cfg(target_arch = "wasm32")]
pub use wasm_bindgen;
#[cfg(target_arch = "wasm32")]
pub use marshal::{message_of, status_object, status_of};
