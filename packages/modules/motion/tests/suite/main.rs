//! Consolidated integration test binary for `nativeview-motion`.

nativeview_test_support::install_counting_allocator!();

mod common;

mod anchor_glide;
mod animated_signal;
mod app_hooks;
mod c_abi_declarative_runtime;
mod choreography;
mod compositor_offload;
#[cfg(feature = "view")]
mod content;
mod resource_channels;
mod declarative_edge_cases;
mod declarative_runtime;
#[cfg(all(feature = "view", feature = "gestures"))]
mod drag;
mod hit_test;
mod keyframes_runtime;
mod motion_value;
mod presence;
mod projection;
mod runtime_waker;
mod scroll_driven;
#[cfg(feature = "style")]
mod style_ext;
mod time_scale;
#[cfg(feature = "view")]
mod view_ext;
mod zero_alloc;
