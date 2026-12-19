//! Direct-FFI host environment state and wasm32 event drain guards.

pub mod direct;
#[cfg(target_arch = "wasm32")]
pub mod drain;
pub mod scratch;
