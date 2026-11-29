//! Reusable library exports for `nve-cli` (currently exposing remote `nve pair` host-capability
//! [`pair_host`] forwarding for integration and E2E testing).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod pair_host;
