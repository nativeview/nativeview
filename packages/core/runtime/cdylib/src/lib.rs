//! Re-exports every `#[no_mangle]` C ABI symbol of `nativeview-runtime` from a loadable library; see `Cargo.toml`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

extern crate runtime;
