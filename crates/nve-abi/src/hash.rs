//! Deterministic, non-cryptographic `FxHash` maps shared by every engine crate.
//!
//! `std`'s default `RandomState` drags SipHash-1-3, the per-thread random key cache and its
//! lazy init into every binary (~14 KB of wasm code across monomorphizations). Engine maps are
//! keyed by trusted dense ids (`NodeId`, `ElementId`, `u32`), so HashDoS resistance buys nothing.
pub type FxBuildHasher = core::hash::BuildHasherDefault<rustc_hash::FxHasher>;
pub type HashMap<K, V> = std::collections::HashMap<K, V, FxBuildHasher>;
pub type HashSet<K> = std::collections::HashSet<K, FxBuildHasher>;
