//! A document workspace whose whole shareable state is in its address.
//!
//! Two panes side by side, tabs and a selection, inside of a frame per project. `routes.rs` says
//! what the address holds; the views read and write exactly the part they show.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
pub mod routes;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

pub use app::workspace;
