//! Reusable library exports for `nativeview-cli`: remote `nv pair` host-capability [`pair_host`]
//! forwarding for integration and E2E testing, and the [`policy_registry`] of `nv_policy!`
//! families `nv codegen abi` renders (shared with `nativeview-arch-invariants`).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod manifest;
#[path = "pair/host.rs"]
pub mod pair_host;
#[path = "pair/host_reg.rs"]
mod pair_host_reg;
pub mod policy_registry;
