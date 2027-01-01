//! Defects that reviews found, each with the test that keeps it fixed.
#![cfg(test)]
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::panic, clippy::disallowed_methods)]

mod cache;
mod state;
mod streaming;
#[path = "../support/mod.rs"]
mod support;
