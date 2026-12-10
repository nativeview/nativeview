//! Reactive `nativeview-view` layer for [`crate`], gated behind the `view` Cargo feature.
//!
//! This layer is headless and unstyled by construction: it has zero dependency on `nativeview-ui`
//! or any theme system, exposes `nv_style`, `with`, and optional [`AriaConfig`] (`SetSemantics`),
//! auto-measures viewport and items via `.on_layout(...)`, and supports both stable-keyed
//! ([`LifecycleMode::Keyed`]) and zero-node-churn recycled ([`LifecycleMode::Recycled`]) rows.

pub mod aria;
pub mod config;
pub mod controller;
pub(crate) mod engine_ops;
pub(crate) mod engine_sync;
pub(crate) mod engine_types;
pub mod lifecycle;
pub mod list;
pub(crate) mod rows;
pub mod sticky;

pub use aria::AriaConfig;
pub use config::VirtualListControllerConfig;
pub use controller::VirtualListController;
pub use lifecycle::{LifecycleMode, RecycledSlot, use_recycling_state};
pub use list::VirtualList;
pub use sticky::sticky_specs_from_indices;
