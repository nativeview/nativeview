//! Monorepo maintainer library exports for `nativeview-xtask`: re-exports [`policy_registry`] and
//! [`module`] from `nativeview-abi-codegen` (rendered by `cargo xtask codegen abi` and
//! verified by `nativeview-arch-invariants`) plus [`docs_sync`].
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod docs_sync;
pub use nativeview_abi_codegen::{module, policy_registry};
