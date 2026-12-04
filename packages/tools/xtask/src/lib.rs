//! Monorepo maintainer library exports for `nativeview-xtask`: the [`policy_registry`] of
//! `nv_policy!` families rendered by `cargo xtask codegen abi` and verified by
//! `nativeview-arch-invariants`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod policy_registry;
