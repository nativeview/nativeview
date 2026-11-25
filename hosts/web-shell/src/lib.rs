//! Web WASM shell mounting NVE apps onto browser DOM with live interactive events,
//! zero-copy `NveSceneView` linear-memory exports, and 2-tier WebSocket hot-reload
//! (`HotPatchMsg::TemplatePatch` + `DylibReload` + `DevStatus`).

#[cfg(all(target_arch = "wasm32", feature = "alloc-talc"))]
#[global_allocator]
static ALLOC: talc::wasm::WasmDynamicTalc = talc::wasm::new_wasm_dynamic_allocator();

#[cfg(all(target_arch = "wasm32", feature = "alloc-lol"))]
#[global_allocator]
static ALLOC: lol_alloc::AssumeSingleThreaded<lol_alloc::FreeListAllocator> =
    unsafe { lol_alloc::AssumeSingleThreaded::new(lol_alloc::FreeListAllocator::new()) };

#[cfg(all(target_arch = "wasm32", feature = "alloc-lol-leak"))]
#[global_allocator]
static ALLOC: lol_alloc::AssumeSingleThreaded<lol_alloc::LeakingAllocator> =
    unsafe { lol_alloc::AssumeSingleThreaded::new(lol_alloc::LeakingAllocator::new()) };

#[cfg(feature = "multi-window")]
pub mod multi_window;
#[cfg(feature = "dev")]
pub mod pairing;
pub mod session;
#[cfg(target_arch = "wasm32")]
pub mod wasm_api;
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub mod wasm_pair;
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub mod wasm_popup;

#[cfg(feature = "multi-window")]
pub use multi_window::{
    PopupWindowError, PopupWindowSpec, WebMultiWindowHost, DEFAULT_WINDOW_SYNC_CHANNEL,
};
#[cfg(feature = "dev")]
pub use pairing::{
    encode_nvt1_envelope, PairClientMachine, PairClientState, PairInboundOutcome, PairedWebSession,
};
#[cfg(feature = "dev")]
pub use session::HotReloadAction;
pub use session::{
    is_preinitialized, take_preinit_frame0_command_buffer_for, wizer_initialize, PreinitApp,
    WebAppSession, PREINIT_SURFACE_ID,
};
#[cfg(all(target_arch = "wasm32", feature = "app-counter"))]
pub use wasm_api::{start_counter_app, start_counter_app_on_surface};
#[cfg(all(target_arch = "wasm32", feature = "app-studio"))]
pub use wasm_api::{start_studio_workspace_app, start_studio_workspace_app_on_surface};
#[cfg(target_arch = "wasm32")]
pub use wasm_api::{
    active_shell_count, active_surface_ids, nve_web_scene_view_ptr,
    nve_web_scene_view_ptr_for_surface, WebAppController,
};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm_pair::NveWebHost;
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub use wasm_popup::{
    broadcast_window_commands, close_popup_window, open_popup_window, WebPopupController,
};
