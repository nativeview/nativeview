//! Consolidated integration test binary for `nativeview-motion`.

nativeview_test_support::install_counting_allocator!();

mod common;

mod anchor_glide;
mod anchor_glide_edge_cases;
mod c_abi_declarative_runtime;
mod declarative_edge_cases;
mod declarative_runtime;
mod hit_test;
mod keyframes_runtime;
mod motion_value;
#[cfg(feature = "view")]
mod motion_value_runtime;
#[cfg(feature = "view")]
mod presence_view;
mod projection_runtime;
mod runtime_waker;
mod scroll_driven;
mod scroll_driven_parity;
#[cfg(feature = "style")]
mod style_ext;
#[cfg(feature = "view")]
mod view_ext;
mod zero_alloc;
