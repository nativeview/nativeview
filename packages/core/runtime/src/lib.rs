//! Framework-agnostic host runtime for `native-view-engine`.
//!
//! Coordinates `NodeStore`, `LaidOutScene<DynLayoutEngine>`, `WakeBridge`, generic
//! [`FrameTickHook`]s, zero-copy [`nve_abi::NveSceneView`] publication, and the single
//! versioned C ABI entry point [`nve_runtime_get_interface`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
mod app_files;
pub mod builder;
pub mod c_api;
mod close_request;
mod delta;
pub mod direct;
mod hooks;
pub mod host_router;
mod lock;
pub mod module;
mod pair;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
mod pair_replica;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
mod pair_rpc;
pub mod linking_c_api;
mod publish;
mod scene_fact_reader;
mod scene_facts;
mod state;
pub mod surface;
mod surface_core;
pub mod wm_c_api;
pub use nve_engine::wake;

pub use app::{AppFrame, CAbiAppAdapter, FrameTickHook, NveAppAdapter, RuntimeApp};
pub use nve_resources::c_api as image_cache_c_api;
pub use nve_resources::c_api::destroy_boxed_handle;
#[cfg(not(target_arch = "wasm32"))]
pub use app_files::MODULE_STAGING_DIR;
pub use builder::{RuntimeBuilder, RuntimeError};
pub use c_api::nve_runtime_get_interface;
pub use direct::{
    next_global_reload_gen, nve_runtime_direct_async_done, nve_runtime_direct_event_emit,
    nve_runtime_direct_event_sink, nve_runtime_get_host_ops, nve_runtime_register_host_ops,
    nve_runtime_register_wire_bridge, nve_runtime_unregister_host_ops, DirectAsyncSlab,
    DirectDrainScratch, DirectEventHub, DirectSurfaceBinding, DirectSurfaceQueue, SmallBytes,
};
pub use hooks::IntrinsicSizeCallback;
pub use host_router::RuntimeHostRouter;
pub use module::{RuntimeModule, INITIAL_PROPS_PROP, SURFACE_KEY_PROP};
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub use pair_replica::PairReplicaClient;
pub use scene_fact_reader::{SceneFactError, SceneFacts};
pub use surface::{SceneReadGuard, SurfaceRuntime};
pub use wake::{WakeBridge, WakeCallback, WakeToken};
