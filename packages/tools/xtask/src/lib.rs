//! Monorepo maintainer library exports for `nativeview-xtask`: the [`policy_registry`] of
//! `nv_policy!` families and the [`module_codegen`] registry of module-owned outputs rendered by
//! `cargo xtask codegen abi` and verified by `nativeview-arch-invariants`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod docs_sync;
pub mod module_codegen;
pub mod policy_registry;
