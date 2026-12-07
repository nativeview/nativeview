//! Framework-agnostic host runtime for `native-view-engine`.
//!
//! Coordinates `NodeStore`, `LaidOutScene<DynLayoutEngine>`, `WakeBridge`, generic
//! [`FrameTickHook`]s, zero-copy [`nativeview_abi::NvSceneView`] publication, and the single
//! versioned C ABI entry point [`nv_runtime_get_interface`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
mod app_files;
pub mod builder;
pub mod c_api;
mod delta;
pub mod direct;
mod hooks;
pub mod host_router;
pub mod input;
mod lock;
pub mod module;
mod pair;
pub mod linking_c_api;
mod publish;
mod publish_overrides;
mod scene_fact_reader;
mod scene_facts;
mod state;
pub mod scrollbar_c_api;
pub mod surface;
mod control_block;
mod tick;
pub mod wm_c_api;
pub use nativeview_engine::wake;

pub use app::{AppFrame, CAbiAppAdapter, FrameTickHook, NvAppAdapter, RuntimeApp};
pub use nativeview_abi::destroy_boxed_handle;
#[cfg(not(target_arch = "wasm32"))]
pub use app_files::MODULE_STAGING_DIR;
pub use builder::{RuntimeBuilder, RuntimeError};
pub use c_api::nv_runtime_get_interface;
pub use direct::{
    next_global_reload_gen, nv_runtime_direct_async_done, nv_runtime_direct_event_emit,
    nv_runtime_direct_event_sink, nv_runtime_get_host_ops, nv_runtime_register_host_ops,
    nv_runtime_register_wire_bridge, nv_runtime_unregister_host_ops, DirectAsyncSlab,
    DirectDrainScratch, DirectEventHub, DirectSurfaceBinding, DirectSurfaceQueue, SmallBytes,
};
pub use hooks::IntrinsicSizeCallback;
pub use host_router::RuntimeHostRouter;
pub use input::{
    disposition_to_abi, InputDispatchOutcome, RuntimeDefaultAction, RuntimeInputCtx,
    RuntimeInputInterceptor,
};
pub use nativeview_engine::ext::frame::{
    FrameWaker, SlotWaker, TickDemand, TickHookId, TickPriority,
};
pub use nativeview_resources::{MemoryPressureHub, MemoryPressureLevel, MemoryTrimReport};
pub use nativeview_engine::ext::input::{
    DefaultAction, Disposition, InputHookId, InputInterceptor, InputKinds, InputPriority, KEY_DOWN,
};
pub use module::{RuntimeModule, INITIAL_PROPS_PROP, SURFACE_KEY_PROP};
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub use pair::replica::PairReplicaClient;
pub use scene_fact_reader::{SceneFactError, SceneFacts};
pub use surface::{SceneReadGuard, SurfaceRuntime};
pub use tick::TickOutcome;
pub use wake::{WakeBridge, WakeCallback, WakeToken};
