//! 2D spatial focus navigation, TV remote and gamepad input normalization, and title-safe
//! overscan geometry for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-tv` pairs a deterministic, zero-allocation [`SpatialFocusEngine`] (geometric
//! directional scoring, explicit neighbor overrides, bounded per-group LRU memory, modal focus
//! traps, and per-action auto-repeat throttling) with `nativeview-layout` ([`SpatialFocusPolicy`]),
//! `nv_runtime::SurfaceRuntime` ([`TvRuntimeInput`], behind the default `runtime` feature),
//! TV browser key normalization ([`map_web_tv_key`]), W3C Gamepad polling ([`GamepadRepeater`]),
//! and title-safe overscan math ([`TvOverscanInsets`]).
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_store::NodeId;
//! use nativeview_tv::{
//!     map_web_tv_key, FocusDirection, RemoteAction, SpatialFocusEngine, SpatialFocusNode,
//!     SpatialRect, TvOverscanInsets, WebKeyInput, WebTvPlatform,
//! };
//!
//! fn main() {
//!     let mut engine = SpatialFocusEngine::new();
//!     let left = NodeId::from_raw(1).expect("non-null node id");
//!     let right = NodeId::from_raw(2).expect("non-null node id");
//!     engine.register_all([
//!         SpatialFocusNode::new(left, SpatialRect::new(0.0, 0.0, 200.0, 120.0)),
//!         SpatialFocusNode::new(right, SpatialRect::new(240.0, 0.0, 200.0, 120.0)),
//!     ]);
//!     assert!(engine.set_focus(left));
//!     assert_eq!(engine.move_focus(FocusDirection::Right), Some(right));
//!
//!     let safe = TvOverscanInsets::STANDARD_1080P_DP.safe_rect(960.0, 540.0);
//!     assert_eq!((safe.width, safe.height), (864.0, 486.0));
//!
//!     let ev = WebKeyInput { key: "Unidentified", key_code: 10009, ..WebKeyInput::default() };
//!     assert_eq!(map_web_tv_key(WebTvPlatform::Tizen, &ev), Some(RemoteAction::Back));
//! }
//! ```
//!
//! ## Platforms & Guides
//!
//! - **Rust Core & Desktop (`Skia`, headless)**: Full `nativeview-tv` API with zero OS bindings.
//! - **Web / Smart TV (`wasm32`)**: Pair with `nativeview-tv-web` (`WebTvController`) for Tizen,
//!   webOS, HbbTV, Xbox Edge, PlayStation, Android TV WebView, and desktop browsers.
//! - **Android TV / Fire TV**: Pair with the pure-Kotlin `io.github.nativeview:nativeview-tv-android`
//!   bridge (`NvTvKeyMapper`, `NvTvInputBridge`, `NvTvOverscanInsets`, `NvTvEnvironmentDetector`).
//!
//! See the full guides in `docs/` (published at [nativeview.org/docs/modules/tv](https://nativeview.org/docs/modules/tv)):
//! [Overview](https://nativeview.org/docs/modules/tv),
//! [Getting Started](https://nativeview.org/docs/modules/tv/getting-started),
//! [Spatial Focus & Remote Input](https://nativeview.org/docs/modules/tv/navigation-and-input), and
//! [Platforms & Testing](https://nativeview.org/docs/modules/tv/testing-and-platforms).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod action;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
#[cfg(feature = "devtools")]
#[cfg_attr(docsrs, doc(cfg(feature = "devtools")))]
pub mod devtools;
pub mod direct;
pub mod gamepad;
pub mod geometry;
pub mod overscan;
#[cfg(feature = "runtime")]
pub mod runtime_input;
pub mod runtime_service;
pub mod spatial_focus;
pub mod spatial_policy;
pub mod throttle;
pub mod web_keys;

pub use action::{DecimalDigit, FocusDirection, RemoteAction};
#[cfg(feature = "devtools")]
pub use devtools::{
    DEFAULT_TV_LOG_CAPACITY, TvDevToolsRecorder, TvDpadAction, TvDpadOutcome, TvFocusLogEntry,
    TvFocusableNodeInfo, TvStoreFocusSummary, TvTabIndex, inspect_tv_focus_nodes,
    tv_devtools_plugin,
};
pub use gamepad::{GamepadFrame, GamepadRepeater, standard_gamepad_button};
pub use geometry::{ScrollAdjustment, ScrollRegion, SpatialRect};
pub use nativeview_store::NodeId;
pub use overscan::TvOverscanInsets;
#[cfg(feature = "runtime")]
pub use runtime_input::{TvBackCallback, TvRuntimeInput};
pub use spatial_focus::{
    FocusOutcome, GROUP_MEMORY_CAPACITY, RemoteInput, RemoteTimestampUs, SpatialFocusEngine,
    SpatialFocusGroupId, SpatialFocusNode,
};
pub use spatial_policy::{SpatialFocusOverrides, SpatialFocusPolicy};
pub use throttle::{DEFAULT_REPEAT_INTERVAL_US, RepeatThrottle};
pub use web_keys::{TextInputContext, WebKeyInput, WebTvPlatform, map_web_tv_key};

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/navigation-and-input.mdx")]
    mod navigation_and_input {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
