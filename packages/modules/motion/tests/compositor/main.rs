//! Consolidated compositor integration test binary for `nativeview-motion` (`feature = "compositor"`).

#![cfg(all(feature = "compositor", not(target_arch = "wasm32")))]

nativeview_test_support::install_counting_allocator!();

mod keyframes;
mod param_overrides;
mod projection;
mod scroll_driven;
mod scroll_named;
mod tw_transitions;
mod value;
mod zero_alloc;
