//! Thin C ABI and host-bridge application adapter over `nativeview-reactive`, `nativeview-view`,
//! and `nativeview-engine`.
//!
//! `nativeview-app` bridges a reactive [`nativeview_view::ReactiveSurface`] to Native View
//! Engine's host runtime traits ([`nativeview_engine::RuntimeApp`] and
//! [`nativeview_engine::NvApp`]), wiring coalesced async wakeups, typed host props, outbound host
//! events, imperative commands, direct host services, multi-surface routing, and atomic
//! `StateSlab` persistence. Most applications access these types via the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate (`nativeview::app` /
//! `nativeview::prelude::*`).
//!
//! ![Native View Engine Architecture](https://nativeview.org/assets/docs/arch-overview.svg)
//!
//! ## Quick Start
//!
//! Wrap any declarative `view!` root in [`ReactiveRuntimeApp`] to drive layout, events, and
//! reactive updates through [`nativeview_engine::RuntimeApp`]:
//!
//! ```rust
//! use nativeview_abi::{FrameId, SurfaceId};
//! use nativeview_app::prelude::*;
//! use nativeview_engine::RuntimeApp;
//! use nativeview_tables::tables::TextContent;
//!
//! let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
//!     let props = use_host_props();
//!     view! {
//!         Node(test_id: "root") {
//!             Text(move || props.get_str("title").unwrap_or_else(|| "Untitled".into()))
//!         }
//!     }
//! });
//!
//! let _frame = app.render_frame(FrameId(1));
//! assert!(app.surface().store().live_nodes().count() >= 2);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :--- | :--- |
//!
//! ## Key Types & Modules
//!
//! - [`ReactiveRuntimeApp`] — zero-serialization in-process [`nativeview_engine::RuntimeApp`]
//!   adapter with coalesced [`nativeview_engine::WakeBridge`] wakeups and state snapshots.
//! - [`ReactiveSurfaceApp`] & [`ReactiveAppSpec`] — reusable [`nativeview_engine::NvApp`]
//!   wrapper for `export_nv_app!` / `cdylib` and embedded hosts.
//! - [`MultiSurface`], [`ReactiveMultiSurfaceApp`], & [`create_multi_surface`] — multi-window and
//!   route-keyed surface coordination.
//! - [`HostProps`], [`HostEventEmitter`], & [`HostCommands`] — reactive host-to-guest props,
//!   outbound custom events, and imperative command queues.
//! - [`DirectHostHandle`] & [`DirectEventBus`] — zero-copy `NV_IFACE_DIRECT_HOST` service calls
//!   and retained host event subscriptions.
//! - [`ReactiveStateFile`] — crash-atomic `StateSlab` snapshot persistence.
//! - [`WakeScheduler`] — target-independent coalesced microtask/macrotask pump state machine.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod direct_host;
pub mod host_bridge;
pub mod multi_surface;
pub mod pwa;
pub mod runtime_app;
pub mod state_file;
pub mod surface;
pub mod wake_sched;

pub use direct_host::{
    try_use_direct_event_bus, try_use_direct_host, use_direct_event, use_direct_event_bus,
    use_direct_host, use_direct_session_event, DirectClientRef, DirectEventBus,
    DirectEventSubscription, DirectHostHandle,
};
pub use host_bridge::{
    try_use_host_commands, try_use_host_events, try_use_host_props, use_host_commands,
    use_host_events, use_host_props, HostCommands, HostEventEmitter, HostProps,
    MAX_QUEUED_COMMANDS,
};
pub use multi_surface::{
    create_multi_surface, MultiSurface, ReactiveMultiSurfaceApp, ReactiveMultiSurfaceNvApp,
    SurfaceMountCtx, INITIAL_PROPS_PROP, SURFACE_KEY_PROP,
};
pub use pwa::{
    can_prompt_install, install_pwa_prompt_listener, install_sw_controller_change_listener,
    notify_install_state_change, notify_sw_controller_changed, prompt_install, pwa_install_state,
    register_pwa_host_bridge, register_service_worker, request_sw_skip_waiting,
    validate_pwa_sw_path, InstallPromptOutcome, PwaHostBridge, PwaInstallGuard, PwaInstallState,
    PwaUrlError, SwControllerChangeGuard,
};
pub use runtime_app::ReactiveRuntimeApp;
#[cfg(not(target_arch = "wasm32"))]
pub use state_file::{load_persisted_state, save_persisted_state};
pub use state_file::{
    PersistenceError, ReactiveStateFile, StateFile, StateRecoveryStats, StateSaveOutcome,
    DEFAULT_STATE_FILE_NAME,
};
pub use surface::{ReactiveAppSpec, ReactiveSurfaceApp};
pub use wake_sched::{DirectPumpBlocked, PumpNext, ScheduleKind, WakeScheduler};

/// Convenient prelude re-exporting everyday application, host-bridge, and multi-surface APIs.
pub mod prelude {
    pub use crate::direct_host::{
        try_use_direct_event_bus, try_use_direct_host, use_direct_event, use_direct_event_bus,
        use_direct_host, use_direct_session_event, DirectClientRef, DirectEventBus,
        DirectEventSubscription, DirectHostHandle,
    };
    pub use crate::host_bridge::{
        try_use_host_commands, try_use_host_events, try_use_host_props, use_host_commands,
        use_host_events, use_host_props, HostCommands, HostEventEmitter, HostProps,
    };
    pub use crate::multi_surface::{
        create_multi_surface, MultiSurface, ReactiveMultiSurfaceApp, ReactiveMultiSurfaceNvApp,
        SurfaceMountCtx, INITIAL_PROPS_PROP, SURFACE_KEY_PROP,
    };
    pub use crate::runtime_app::ReactiveRuntimeApp;
    pub use crate::state_file::ReactiveStateFile;
    pub use crate::surface::{ReactiveAppSpec, ReactiveSurfaceApp};
    pub use nativeview_reactive::{
        batch, create_effect, on_cleanup, spawn, untrack, use_shared_atom, use_shared_signal,
        FlatStr, LocalSignal, Memo, ReadSignal, ScopeId, SharedAtom, SharedSignal,
        SlabConflictPolicy,
        Signal, Trigger, WriteSignal,
    };
    pub use nativeview_view::prelude::*;
}
