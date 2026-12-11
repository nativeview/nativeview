//! Consolidated integration test suite for `nativeview-store`.

nativeview_test_support::install_counting_allocator!();

mod compile_fail_ui;
mod hardening;
mod identity_and_detach;
mod inline_flags;
mod m0_abi_v15_contracts;
mod zero_alloc;
