//! `wasm32` runtime shared by every generated `export_<module>_web_host!` binding (ADR-018): an
//! `impl = "host"` hybrid module whose browser implementation is a JS object (`Hybrid<Cap>Host`,
//! `packages/modules/<cap>/web/js/host.js`) reached through `wasm-bindgen` structural
//! externs.
//!
//! **Rust-only crate:** `nativeview-hybrid-web` is internal `wasm32` FFI glue called by generated
//! macro expansions and does not expose a standalone app SDK in Swift, Kotlin, Dart, C++, or
//! TypeScript. App developers use the generated per-module clients documented in
//! [Language SDKs](https://nativeview.org/docs/sdks) and
//! [Bi-Directional Codegen](https://nativeview.org/docs/reference/codegen).
//!
//! - **Errors**: a JS host signals failure by throwing an object whose numeric `code` is a
//!   negative `NvModStatus` ([`status_of`]); anything else maps to `InternalError`.
//! - **Async**: one token table and one completion closure for every module ([`settle`],
//!   [`cancel`]): a method's result (a value or a thenable) settles through a single JS
//!   `Promise.resolve(..).then(..)`; the Rust callback runs outside any table borrow.
//! - **Events**: one JS host per module emits into its [`EventSinks`], which fans each event out
//!   to every live [`EventSubscription`] (one per mounted surface / app host).
//! - **Marshaling**: scalars, strings and bytes cross as `wasm-bindgen` natives; structs, `Vec`s
//!   and optional scalars as plain JS values built and read by generated code over [`marshal`].

#[cfg(target_arch = "wasm32")]
mod async_table;
#[cfg(target_arch = "wasm32")]
pub mod marshal;
mod sinks;
pub mod table;

#[cfg(target_arch = "wasm32")]
pub use async_table::{cancel, cancel_owner, next_request_id, pending_count, settle};
pub use sinks::{EventSinks, EventSubscription};
/// Re-exported so generated bindings need no direct dependency (`#[wasm_bindgen(wasm_bindgen = …)]`).
pub use nativeview_abi;
#[cfg(target_arch = "wasm32")]
pub use wasm_bindgen;
#[cfg(target_arch = "wasm32")]
pub use marshal::{host_runtime, message_of, status_of};
