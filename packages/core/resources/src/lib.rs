//! Zero-copy external-frame lease/hub primitives ([`external_frame`]), [`MemoryPressureLevel`],
//! and [`next_nonzero_u64`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod external_frame;

pub use nve_abi::MemoryPressureLevel;
pub use nve_store::next_nonzero_u64;
