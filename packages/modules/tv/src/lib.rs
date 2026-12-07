//! Spatial D-Pad / Gamepad focus navigation, TV remote key normalization, and title-safe
//! overscan geometry for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-tv` brings 10-foot living-room ergonomics to NativeView apps across Apple tvOS,
//! Android TV / Fire TV, Tizen, webOS, HbbTV, Xbox, PlayStation, and desktop hosts. Its
//! zero-allocation [`SpatialFocusEngine`] pairs geometric directional scoring with explicit
//! neighbor overrides, bounded per-group focus memory, modal focus traps, and auto-repeat
//! throttling.
//!
//! ![Native View Engine Platform Host Integration](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Navigate focus across a 2D shelf, compute title-safe overscan insets, and normalize a TV
//! browser `KeyboardEvent`:
//!
//! ```rust
//! use nativeview_store::NodeId;
//! use nativeview_tv::{
//!     map_web_tv_key, FocusDirection, RemoteAction, SpatialFocusEngine, SpatialFocusNode,
//!     SpatialRect, TvOverscanInsets, WebKeyInput, WebTvPlatform,
//! };
//!
//! let mut engine = SpatialFocusEngine::new();
//! let left = NodeId::from_raw(1).unwrap();
//! let right = NodeId::from_raw(2).unwrap();
//! engine.register_all([
//!     SpatialFocusNode::new(left, SpatialRect::new(0.0, 0.0, 200.0, 120.0)),
//!     SpatialFocusNode::new(right, SpatialRect::new(240.0, 0.0, 200.0, 120.0)),
//! ]);
//! assert!(engine.set_focus(left));
//! assert_eq!(engine.move_focus(FocusDirection::Right), Some(right));
//!
//! let safe = TvOverscanInsets::STANDARD_1080P_DP.safe_rect(960.0, 540.0);
//! assert_eq!((safe.width, safe.height), (864.0, 486.0));
//!
//! let ev = WebKeyInput { key: "Unidentified", key_code: 10009, ..WebKeyInput::default() };
//! assert_eq!(map_web_tv_key(WebTvPlatform::Tizen, &ev), Some(RemoteAction::Back));
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables |
//! | :--- | :--- |
//! | `runtime` *(default)* | `runtime_input::TvRuntimeInput` and `TvBackCallback` adapters for `SurfaceRuntime`. |
//!
//! ## Key Types & Modules
//!
//! - [`spatial_focus`] ([`SpatialFocusEngine`], [`SpatialFocusNode`], [`FocusOutcome`]) —
//!   deterministic 2D spatial focus engine with group LRU memory and modal focus traps.
//! - [`spatial_policy`] ([`SpatialFocusPolicy`], [`SpatialFocusOverrides`]) — `FocusTraversalPolicy`
//!   decorator plugging spatial navigation into `nativeview-layout`.
//! - [`action`] ([`RemoteAction`], [`FocusDirection`], [`DecimalDigit`]) — dense `u8` remote action vocabulary.
//! - [`web_keys`] ([`map_web_tv_key`], [`WebTvPlatform`]) — zero-allocation TV browser key normalizer.
//! - [`gamepad`] ([`GamepadRepeater`], [`GamepadFrame`]) — W3C standard-gamepad edge/repeat mapper.
//! - [`overscan`] ([`TvOverscanInsets`]) & [`geometry`] ([`SpatialRect`], [`ScrollRegion`]) —
//!   title-safe area and scroll-into-view geometry.
//! - [`throttle`] ([`RepeatThrottle`]) — fixed-table per-action auto-repeat rate limiter.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod action;
pub mod gamepad;
pub mod geometry;
pub mod overscan;
#[cfg(feature = "runtime")]
pub mod runtime_input;
pub mod spatial_focus;
pub mod spatial_policy;
pub mod throttle;
pub mod web_keys;

pub use action::{DecimalDigit, FocusDirection, RemoteAction};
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
