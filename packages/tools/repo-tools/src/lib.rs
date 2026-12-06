//! `nativeview-repo-tools` (`cargo repo`, binary `nv-repo`): the repository's scripting in Rust.
//!
//! - `release` — version parity / bumps, Homebrew formula, SwiftPM mirror and SDK staging.
//! - `npm` / `pub` / `crates` — registry helpers for `scripts/publish-*.sh`.
//! - `json` — read one value from JSON on stdin (shell glue).
//! - `seed` / `wasm` / `wasip2-e2e` / `lock-fd` — developer-loop helpers (`dev`).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod dev;
pub mod release;
pub mod util;
