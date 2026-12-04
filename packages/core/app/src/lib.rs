//! Thin C ABI and host-bridge application adapter (`nativeview-app`) over `nativeview-reactive`,
//! `nativeview-view`, and `nativeview-engine` (`default-features = false`).
//!
//! Bridges [`nativeview_view::ReactiveSurface`] to:
//! - [`nativeview_engine::RuntimeApp`] via [`ReactiveRuntimeApp`] (zero-serialization in-process
//!   direct mode with coalesced [`nativeview_engine::WakeBridge`] wakeups, `StateSlab`
//!   snapshots/hot-reload 3-way merge, and `SERVICE_WINDOW` inset trait dispatch).
//! - [`nativeview_engine::NvApp`] via [`ReactiveSurfaceApp`] and [`ReactiveMultiSurfaceNvApp`]
//!   for `export_nv_app!` / `cdylib` / embedded host integration.
//! - [`HostProps`], [`HostEventEmitter`], [`HostCommands`], [`DirectHostHandle`],
//!   [`DirectEventBus`], [`MultiSurface`], and [`ReactiveStateFile`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod direct_host;
pub mod host_bridge;
pub mod multi_surface;
pub mod runtime_app;
pub mod state_file;
pub mod surface_app;
pub mod wake_sched;

pub use direct_host::{
    try_use_direct_event_bus, try_use_direct_host, use_direct_event, use_direct_event_bus,
    use_direct_host, use_direct_session_event, DirectEventBus, DirectEventSubscription,
    DirectHostHandle,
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
pub use runtime_app::ReactiveRuntimeApp;
#[cfg(not(target_arch = "wasm32"))]
pub use state_file::{load_persisted_state, save_persisted_state};
pub use state_file::{
    PersistenceError, ReactiveStateFile, StateFile, StateRecoveryStats, StateSaveOutcome,
    DEFAULT_STATE_FILE_NAME,
};
pub use surface_app::{ReactiveAppSpec, ReactiveSurfaceApp};
pub use wake_sched::{DirectPumpBlocked, PumpNext, ScheduleKind, WakeScheduler};

/// Convenient prelude re-exporting everyday application, host-bridge, and multi-surface APIs.
pub mod prelude {
    pub use crate::direct_host::{
        try_use_direct_event_bus, try_use_direct_host, use_direct_event, use_direct_event_bus,
        use_direct_host, use_direct_session_event, DirectEventBus, DirectEventSubscription,
        DirectHostHandle,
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
    pub use crate::surface_app::{ReactiveAppSpec, ReactiveSurfaceApp};
    pub use nativeview_reactive::{
        batch, create_effect, on_cleanup, spawn, untrack, use_shared_atom, use_shared_signal,
        FlatStr, LocalSignal, Memo, ReadSignal, ScopeId, SharedAtom, SharedSignal,
        SlabConflictPolicy,
        Signal, Trigger, WriteSignal,
    };
    pub use nativeview_view::prelude::*;
}
