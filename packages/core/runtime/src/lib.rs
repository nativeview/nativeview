//! Framework-agnostic host runtime for Native View Engine (`nv_runtime`).
//!
//! `nativeview-runtime` owns the per-surface scene lifecycle on native hosts: coordinating
//! `NodeStore`, `LaidOutScene<DynLayoutEngine>`, coalesced [`WakeBridge`] notifications,
//! [`FrameTickHook`] scheduling, input interception, zero-copy [`nativeview_abi::NvSceneView`]
//! publication, optional `nativeview-wire` live pairing, and the single versioned C ABI entry
//! point [`nv_runtime_get_interface`]. Most applications depend on the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`features = ["desktop"]`);
//! embedders and native host shells use `nv_runtime` directly.
//!
//! ![Native View Engine Architecture](https://nativeview.org/assets/docs/arch-overview.svg)
//!
//! ## Quick Start
//!
//! Create a [`SurfaceRuntime`], submit an `NV02` frame, run a tick, and inspect the published
//! zero-copy [`nativeview_abi::NvSceneView`] through [`SceneReadGuard`]:
//!
//! ```rust
//! use nativeview_abi::SurfaceId;
//! use nativeview_engine::Viewport;
//! use nativeview_store::wire::WireEncoder;
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_tables::tables::{register_core_tables, TextContent};
//! use nv_runtime::SurfaceRuntime;
//!
//! # register_core_tables();
//! let mut runtime = SurfaceRuntime::new(
//!     SurfaceId::ROOT,
//!     Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
//! );
//!
//! // Encode a minimal NV02 frame and submit it into the runtime.
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! {
//!     let mut tx = store.tx();
//!     let text = tx.create();
//!     tx.set_children(NodeId::ROOT, &[text]);
//!     tx.edit::<TextContent>(text).text("Hello from nv_runtime");
//!     tx.commit_into(&mut changes);
//! }
//! let mut wire_bytes = Vec::new();
//! WireEncoder::default().encode(&store, &changes, &mut wire_bytes);
//!
//! runtime.submit_nv02(&wire_bytes).expect("submit frame");
//! let outcome = runtime.tick_ex(0.016, 16).expect("tick");
//! assert!(outcome.changed || runtime.acquire_scene().is_ok());
//!
//! let guard = runtime.acquire_scene().expect("acquire scene");
//! assert!(guard.view().node_capacity >= 2);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :--- | :--- |
//! | `wire` | Yes | Enables remote `nv pair` thin-client pairing over `nativeview-wire` (non-`wasm32`) |
//!
//! ## Key Types & Modules
//!
//! - [`SurfaceRuntime`] & [`RuntimeBuilder`] — per-surface owner-thread runtime facade and builder.
//! - [`SceneReadGuard`] — cross-thread RAII read guard over published [`nativeview_abi::NvSceneView`].
//! - [`RuntimeApp`], [`NvAppAdapter`], & [`CAbiAppAdapter`] — in-process and C ABI guest adapters.
//! - [`TickOutcome`], [`FrameTickHook`], & [`WakeBridge`] — frame pacing and coalesced wakeups.
//! - [`RuntimeInputInterceptor`], [`RuntimeDefaultAction`], & [`InputDispatchOutcome`] — input pipeline hooks.
//! - [`RuntimeModule`] & [`RuntimeHostRouter`] — hot-reloadable module lifecycle and host-service routing.
//! - [`nv_runtime_get_interface`] — versioned single-entry C ABI table (`NvRuntimeApi`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(target_os = "macos")]
extern crate nativeview_macos_dmg_installer;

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
mod memory_pressure;
pub mod module;
mod pair;
mod publish;
pub mod retained;
mod scene_fact_reader;
mod scene_facts;
mod state;
pub mod surface;
mod control_block;
mod tick;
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
    DirectCallId, DirectCallPolicy, DirectCallTag, DirectDrainScratch, DirectEventHub,
    DirectSurfaceBinding,
    DirectSurfaceQueue, DirectWireDispatchConfig, DirectWireDispatcher, DirectWireSink, SmallBytes,
};
pub use hooks::IntrinsicSizeCallback;
pub use host_router::RuntimeHostRouter;
pub use input::{
    clear_default_gesture_engine, disposition_to_abi, register_default_gesture_engine,
    DefaultGestureEngine, DefaultGestureEngineFactory, InputDispatchOutcome, RuntimeDefaultAction,
    RuntimeInputCtx, RuntimeInputInterceptor,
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
pub use retained::InProcessApp;
pub use retained::{
    classify_unconsumed_key, dispatch_with_close_request, new_direct_surface_binding,
    with_mount_prop_entries, CoreHostServices, HostBindingState, RetainedFrameClock,
    RetainedKeyDirective, RetainedSession, SlotHostBinding,
};
#[cfg(not(target_arch = "wasm32"))]
pub use retained::ManagedHotApp;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub use retained::{resolve_dylib_path, HotReloadClient, PendingReloadAckTracker};
pub use nativeview_layout::{FocusTraversalOutcome, FocusTraverseFlags};
pub use scene_fact_reader::{SceneFactError, SceneFacts};
pub use control_block::SurfaceRuntimeRef;
pub use surface::{SceneReadGuard, SurfaceRuntime};
pub use tick::TickOutcome;
pub use wake::{WakeBridge, WakeCallback, WakeToken};
