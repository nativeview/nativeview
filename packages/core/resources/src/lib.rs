//! Shared resource cache, bounded LRU image state machine, pure-Rust fallback decoders,
//! pluggable [`ImageDecodeHook`], and X9 inbound C ABI (`nve_image_cache_*`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod c_api;
pub mod external_frame;
pub mod image;
pub mod loader;

pub use loader::{register_image_decoder, ImageDecodeHook};
pub use nve_abi::MemoryPressureLevel;
pub use nve_store::next_nonzero_u64;
