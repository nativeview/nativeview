//! Shared Direct-First and `#[batchable]` command-buffer lowering models consumed by both
//! `nativeview-hybrid-spec`'s Rust emitter and `nativeview-codegen`'s foreign-host emitters.

pub mod batch;
pub mod client;
pub mod direct;
pub mod wire;
