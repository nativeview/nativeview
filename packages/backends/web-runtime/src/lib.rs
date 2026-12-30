//! Module-free browser and mirror-DOM web session, async wake pacing, Direct-FFI host bridge,
//! multi-window coordination, and dev pairing runtime for Native View Engine.
//!
//! `nativeview-backend-web-runtime` connects any [`WebSessionApp`] (or reactive
//! [`ReactiveWebApp`]) to [`nativeview_backend_web::WebBackend`] via [`WebAppSession`] — running
//! identically on `wasm32` browsers and native Rust test harnesses (`web-dom-mirror`) without
//! pulling in any capability module dependencies.
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate with `features = ["web"]` (re-exported as `nativeview::backends::web_runtime`).
//!
//! ![Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Mount a reactive view into a [`WebAppSession`], render Frame 0, and inspect the generated
//! HTML or SSR output on any target (native or `wasm32`):
//!
//! ```rust
//! use nativeview_abi::SurfaceId;
//! use nativeview_backend_web::WebBackend;
//! use nativeview_backend_web_runtime::{ReactiveWebApp, WebAppSession};
//! use nativeview_engine::Viewport;
//! use nativeview_view::{view, Node, ReactiveSurface, Text, View};
//!
//! fn hello_view() -> impl View {
//!     view! {
//!         Node {
//!             Text("Hello Web Runtime")
//!         }
//!     }
//! }
//!
//! let surface = ReactiveSurface::new(SurfaceId::ROOT, hello_view);
//! let app = ReactiveWebApp::from_surface(surface, |_reg| {});
//! let mut session = WebAppSession::with_app(
//!     SurfaceId::ROOT,
//!     Box::new(app),
//!     WebBackend::new(),
//!     Viewport { width: 1280.0, height: 720.0, scale_factor: 1.0 },
//! );
//!
//! session.render_initial().expect("render Frame 0");
//! assert!(session.node_count() >= 2);
//! # #[cfg(feature = "ssr")] {
//! assert!(session.render_html().contains("Hello Web Runtime"));
//! # }
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables | Key Items |
//! | :--- | :--- | :--- |
//! | *(default)* | [`WebAppSession`], [`ReactiveWebApp`], [`WebDirectState`], [`RafVsyncPacer`], [`WakeScheduler`] | `session`, `host`, `wake` (`wasm` on `wasm32`) |
//! | `hydrate` | Positional SSR DOM hydration (`hydrate_reactive_app_with`) and 0ms `WebSnapshotStore` snapshot persistence without pulling `ssr` or `base64` | `wasm::api`, `wasm::snapshot` (`wasm32` only) |
//! | `ssr` | Server/client SSR rendering (`SsrRenderResult`, `render_html`) | `wasm::ssr`, `session` |
//! | `dev` | `nv dev` v2 binary hot-reload (`HotReloadAction`) and `NvWireFrame` thin-client pairing (`PairedWebSession`, `PairClientMachine`); enables `hydrate` + `ssr` | `pairing`, `session::hot_reload` |
//! | `multi-window` | Secondary popup window coordination and `BroadcastChannel` sync (`WebMultiWindowHost`, `PopupWindowSpec`) | `multi_window` |
//! | `wasm-bindgen-exports` | Opt-in `#[wasm_bindgen]` JavaScript exports for runnable browser shells (`SsrRenderResult`, `WebPopupController`) | `wasm` (`wasm32` only) |
//!
//! ## Architecture & Key Modules
//!
//! - [`session`]: [`WebAppSession`], [`WebSessionApp`], [`ReactiveWebApp`], [`OwnedHostBridge`],
//!   and frame tick/snapshot orchestration.
//! - [`host`]: Lightweight Direct-FFI host state ([`WebDirectState`], [`DirectOpsEntry`],
//!   [`WebDirectCompletion`], [`WebDirectEvent`]) without pulling in native runtime crates.
//! - [`wake`]: Portable `requestAnimationFrame` + one-shot `setTimeout` pacing
//!   ([`RafVsyncPacer`], [`WakeScheduler`], [`RafDriverHooks`]).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod crash;
pub mod host;
#[cfg(feature = "multi-window")]
pub mod multi_window;
#[cfg(feature = "dev")]
pub mod pairing;
pub mod session;
pub mod wake;
#[cfg(target_arch = "wasm32")]
pub mod wasm;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod wasm;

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
    wake as wasm_wake,
};
#[cfg(all(target_arch = "wasm32", feature = "ssr"))]
pub use wasm::ssr as wasm_ssr;
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm::{hotreload as wasm_hotreload, pair as wasm_pair};
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub use wasm::popup as wasm_popup;

pub use host_direct::{
    lock_unpoisoned, next_web_surface_gen, DirectOpsEntry, WebDirectCompletion,
    WebDirectCompletionRef, WebDirectDispatcher, WebDirectDrainScratch, WebDirectEvent,
    WebDirectEventRef, WebDirectState,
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
pub use session_app::{ReactiveWebApp, ReactiveWebOwner, WebAppearanceOverride, WebSessionApp};
pub use session_host::OwnedHostBridge;
#[cfg(feature = "dev")]
pub use session_hot_reload::HotReloadAction;
pub use wake_sched::{
    next_pump_after, DirectPumpBlocked, PumpNext, RafDriverHooks, RafVsyncPacer, ScheduleKind,
    WakeScheduler,
};
#[cfg(target_arch = "wasm32")]
pub use wasm_api::{
    active_shell_count_raw, active_surface_ids_raw, mount_direct_reactive_app, mount_reactive_app,
    mount_reactive_app_with, remove_active_shell, set_hud_status, start_surface_app_with_mode,
    AttachGuardsHook, BootReadyHook, MountHook, MountMode, MountedSurface, PreBootSessionHook,
    SurfaceRuntimeHooks,
};
#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
pub use wasm_api::hydrate_reactive_app_with;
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
#[cfg(all(target_arch = "wasm32", feature = "ssr"))]
pub use wasm_ssr::SsrRenderResult;
pub use crash::{
    crash_report_from_panic_info, install_panic_reporter, record_crash, report_wasm_trap,
    CrashKind, CrashReport, CrashReporterGuard,
};
pub use nativeview_app::pwa;
pub use nativeview_app::pwa::{
    can_prompt_install, pwa_install_state, validate_pwa_sw_path, InstallPromptOutcome,
    PwaInstallGuard, PwaInstallState, PwaUrlError, SwControllerChangeGuard,
};
#[cfg(not(target_arch = "wasm32"))]
pub use nativeview_app::pwa::{
    install_pwa_prompt_listener, install_sw_controller_change_listener, prompt_install,
    register_service_worker, request_sw_skip_waiting,
};
#[cfg(target_arch = "wasm32")]
pub use wasm::pwa::{
    ensure_browser_pwa_bridge, install_pwa_prompt_listener, install_sw_controller_change_listener,
    prompt_install, register_service_worker, request_sw_skip_waiting,
};
#[cfg(target_arch = "wasm32")]
pub use wasm::crash::{install_crash_reporter, BrowserCrashReporterGuard};
#[cfg(target_arch = "wasm32")]
pub use wasm::device_tier::{browser_device_tier, browser_media_env};
#[cfg(target_arch = "wasm32")]
pub use wasm_wake::{browser_viewport, install_resize_listener, WindowResizeListener};
