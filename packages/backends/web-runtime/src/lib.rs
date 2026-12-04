//! Module-free web host runtime (`nativeview-backend-web-runtime`) shared by `hosts/web-shell` and
//! custom browser/SSR/mirror-DOM hosts.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod host;
#[cfg(feature = "multi-window")]
pub mod multi_window;
#[cfg(feature = "dev")]
pub mod pairing;
pub mod session;
pub mod wake;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use host::direct as host_direct;
#[cfg(target_arch = "wasm32")]
pub use host::drain as host_drain;
pub use session::{app as session_app, host_bridge as session_host};
#[cfg(feature = "dev")]
pub use session::hot_reload as session_hot_reload;
pub use wake as wake_sched;
#[cfg(target_arch = "wasm32")]
pub use wasm::{
    api as wasm_api, controller as wasm_controller, drag as wasm_drag, snapshot as wasm_snapshot,
    ssr as wasm_ssr, wake as wasm_wake,
};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm::{hotreload as wasm_hotreload, pair as wasm_pair};
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub use wasm::popup as wasm_popup;

pub use host_direct::{
    lock_unpoisoned, next_web_surface_gen, DirectOpsEntry, WebDirectCompletion, WebDirectEvent,
    WebDirectState,
};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use host_drain::debug_drain_counts;
#[cfg(target_arch = "wasm32")]
pub use host_drain::{WebHostDrainBackend, WebHostDrainGuard};
#[cfg(feature = "multi-window")]
pub use multi_window::{
    PopupWindowError, PopupWindowSpec, WebMultiWindowHost, DEFAULT_WINDOW_SYNC_CHANNEL,
};
#[cfg(feature = "dev")]
pub use pairing::{PairClientMachine, PairClientState, PairInboundOutcome, PairedWebSession};
pub use session::{AsyncPumpOutcome, SessionCleanupHook, WebAppSession, DEFAULT_SURFACE_ID};
pub use session_app::{DioxusWebApp, ReactiveWebApp, WebSessionApp};
pub use session_host::OwnedHostBridge;
#[cfg(feature = "dev")]
pub use session_hot_reload::HotReloadAction;
pub use wake_sched::{DirectPumpBlocked, PumpNext, RafDriverHooks, RafVsyncPacer, ScheduleKind, WakeScheduler};
#[cfg(target_arch = "wasm32")]
pub use wasm_api::{
    active_shell_count_raw, active_surface_ids_raw, mount_app, mount_app_with, mount_reactive_app,
    mount_reactive_app_with, remove_active_shell, set_hud_status, start_surface_app_with_mode,
    AttachGuardsHook, BootReadyHook, MountHook, MountMode, MountedSurface, PreBootSessionHook,
    SurfaceRuntimeHooks,
};
#[cfg(target_arch = "wasm32")]
pub use wasm_controller::WebSurfaceController;
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm_pair::{PairSystemsRegistrar, PairTablesRegistrar, PairedWebHost};
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub use wasm_popup::{
    broadcast_window_commands, close_popup_window, open_popup_window, WebPopupController,
};
#[cfg(target_arch = "wasm32")]
pub use wasm_snapshot::{
    clear_persisted_snapshot, load_persisted_state, query_has_reset, query_has_ssr_demo,
    query_has_sync, window_search, SnapshotTrigger,
};
#[cfg(target_arch = "wasm32")]
pub use wasm_ssr::SsrRenderResult;
#[cfg(target_arch = "wasm32")]
pub use wasm_wake::{browser_viewport, install_resize_listener, WindowResizeListener};
