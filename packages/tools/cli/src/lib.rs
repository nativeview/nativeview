//! Reusable library exports for `nve-cli`: remote `nve pair` host-capability [`pair_host`]
//! forwarding for integration and E2E testing, and the [`policy_registry`] of `nve_policy!`
//! families `nve codegen abi` renders (shared with `nve-arch-invariants`).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#[path = "build/app_scene_manifest.rs"]
pub mod app_scene_manifest;
pub mod pair_host;
mod pair_host_reg;
pub mod policy_registry;
