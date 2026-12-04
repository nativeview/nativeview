//! Reusable library exports for `nativeview-cli`: declarative `nativeview.toml` [`manifest`]
//! schema, Cargo/SDK environment helpers ([`cargo_env`]), and remote `nv pair` host-capability
//! [`pair_host`] forwarding.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod cargo_env;
pub mod codegen;
pub mod manifest;
#[path = "pair/host.rs"]
pub mod pair_host;
#[path = "pair/host_reg.rs"]
mod pair_host_reg;
pub mod rsx_diff;
pub mod view_diff;
