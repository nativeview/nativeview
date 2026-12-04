//! **Aether Workspace** + **NV Studio** — flagship local-first workspace, messaging, and
//! live self-editing meta-workbench built on `native-view-engine`.
//!
//! Exercises every single NV primitive (`View`, `Text`, `Pressable`, `ScrollView`, `TextInput`,
//! `Image`, `SkiaCanvas`) and exports the modular `nv_get_interface` C ABI via
//! `nativeview_engine::export_nv_app!` with zero `unsafe`, full Tier-1 hot-patching, and Tier-2 `cdylib`
//! hot-swap state preservation (preserving every task, message, theme, X-Ray setting, `<Island>`
//! sandbox state, Live Sync telemetry, and deterministic time-travel snapshot).
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod assets;
pub mod collab;
pub mod direct_host;
#[cfg(feature = "filesystem")]
mod direct_host_fs;
pub mod live_room;
pub mod menu;
mod module;
pub mod persist;
mod props;
pub mod routes;
pub mod sdk;
pub mod state;
pub mod theme;
pub mod traits;

/// Studio's web table plugins (`nativeview-web-html` + canvas), shared by every web host and prerenderer.
#[cfg(feature = "web")]
pub fn register_web_systems(registry: &mut nativeview_backend_web::WebTableRegistry) {
    nativeview_web_html_web::register_web_html_systems(registry);
    nativeview_accessibility_web::register_accessibility_web_tables(registry);
    nativeview_linking_web::register_linking_web_tables(registry);
    registry
        .register(nativeview_image_web::ImageWebSystem)
        .register(nativeview_canvas_web::CanvasWebSystem::new())
        .register(nativeview_text_input_web::TextInputWebSystem::new());
}
pub mod ui;
pub mod virtual_list;

use std::sync::{Arc, Mutex};

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;

pub use assets::{avatar_for_author, build_metrics_sparkline};
pub use collab::{
    DEFAULT_STUDIO_ROOM_NAME, DEFAULT_WORKSPACE_TITLE, LIVE_ADD_NOTE_PATH,
    LIVE_UPDATE_TITLE_PATH, SHARED_NOTES_KEY, STUDIO_ROOM_ID, SYNC_EDITS_COUNTER_KEY,
    StudioPeerMeta, StudioSyncConfig, StudioSyncController, SyncConnectionAction,
    WORKSPACE_TITLE_KEY, clear_pending_room, clear_pending_sync_config, parse_sha256_hex,
    set_pending_room, set_pending_sync_config, try_use_studio_sync,
};
pub use live_room::{StudioLiveRoomProps, make_studio_live_room_surface, studio_live_room_root};
pub use module::StudioWorkspaceModule;
pub use persist::{
    PersistConfig, PersistError, PersistOutcome, PersistRecoveryStats, STATE_FILE_NAME,
    STUDIO_PERSIST_ENV_VAR, STUDIO_SNAPSHOT_SCHEMA_VERSION, USER_FRAME0_FILE_NAME, WorkspaceStore,
};
pub use routes::{
    STUDIO_ALT_DEEP_LINK_SCHEME, STUDIO_DEEP_LINK_HOST, STUDIO_DEEP_LINK_SCHEME,
    STUDIO_UNIVERSAL_LINK_HOST, StudioRoute, StudioRouter,
};
pub use sdk::{HostEventSyncReport, StudioHostServices, StudioSystemEnv};
pub use state::{
    AccentTheme, ActiveView, BoardFilter, ChannelKind, ChatMessage, CornerRadiusMode, DensityMode,
    DocBlock, DocBlockKind, HOST_SURFACES, HostSurfaceSpec, LayoutEngineMode, MAX_HISTORY,
    MAX_TELEMETRY_SAMPLES, MOBILE_BREAKPOINT_PT, Priority, Stream100kState, StudioConfig,
    SyncTelemetryState, SyncTransportMode, TaskItem, TaskStatus, WORKSPACE_SNAPSHOT_MAGIC,
    WORKSPACE_SNAPSHOT_VERSION, WorkbenchPreset, WorkbenchState, WorkspaceDoc, WorkspaceSnapshot,
    WorkspaceState, default_seed_docs,
};
pub use traits::{
    ResolvedStudioLayout, StudioAccentTrait, StudioCompactModeTrait, StudioTraitBox,
    StudioTraitPreviewChip, apply_studio_traits, build_studio_trait_store, resolve_studio_layout,
    sdk_color_scheme_to_trait, sdk_locale_to_trait, studio_accent_override,
    studio_compact_override, studio_density_to_trait,
};
pub use ui::StudioWorkspaceApp;
pub use ui::islands::{
    GestureSimMode, IslandCardState, IslandHostKind, IslandSandboxRuntime, IslandsSnapshot,
    TOPIC_WORKSPACE_SYNC,
};
pub use ui::palette::{
    CommandPaletteAction, CommandPaletteItem, CommandPaletteState, PaletteHostEffect,
    build_palette_items, filter_palette_items, fuzzy_score,
};
pub use virtual_list::{
    DEFAULT_OVERSCAN, DEFAULT_STREAM_ROW_COUNT, RowHeights, StreamVirtualEngine, VirtualRowMeta,
    VirtualSlice, stream_row_heights, uniform_row_height,
};

/// Creates a standalone [`ReactiveRuntimeApp`] initialized with default `WorkspaceState`.
pub fn create_surface(surface_id: SurfaceId) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, || StudioWorkspaceApp::builder().build())
}

/// Creates a standalone [`ReactiveRuntimeApp`] initialized for a specific viewport size (e.g. `393x852`
/// mobile portrait or `960x640` desktop) so responsive layout activates on Frame 1.
pub fn create_surface_for_viewport(
    surface_id: SurfaceId,
    width: f32,
    height: f32,
) -> ReactiveRuntimeApp {
    let mut initial = WorkspaceState::default();
    initial.set_viewport_size(width, height);
    create_surface_with_store(surface_id, Arc::new(Mutex::new(initial)))
}

/// Creates a [`ReactiveRuntimeApp`] bound to a caller-supplied shared `WorkspaceState` store.
pub fn create_surface_with_store(
    surface_id: SurfaceId,
    store: Arc<Mutex<WorkspaceState>>,
) -> ReactiveRuntimeApp {
    create_surface_with_services(surface_id, store, Arc::new(StudioHostServices::new()))
}

/// Shared surface constructor provisioning both [`WorkspaceState`] and [`StudioHostServices`]
/// directly onto `ScopeId::ROOT` (zero thread-locals, multi-instance & restore safe).
pub(crate) fn build_surface(
    surface_id: SurfaceId,
    store: Arc<Mutex<WorkspaceState>>,
    host_services: Arc<StudioHostServices>,
) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, || StudioWorkspaceApp::builder().build())
        .with_context(store)
        .with_context(host_services)
}

/// Creates a [`ReactiveRuntimeApp`] bound to both a caller-supplied `WorkspaceState` store and
/// [`StudioHostServices`] (`nativeview-clipboard` + `nativeview-system-env` provider).
pub fn create_surface_with_services(
    surface_id: SurfaceId,
    store: Arc<Mutex<WorkspaceState>>,
    host_services: Arc<StudioHostServices>,
) -> ReactiveRuntimeApp {
    build_surface(surface_id, store, host_services)
}

// Keep the C ABI export in its own private module so `rustc` places `nv_get_interface` in a
// dedicated CGU. That prevents MSVC `link.exe` LNK2005 duplicate-symbol clashes when workspace
// crates (such as `nativeview-web-shell` tests under `cargo test --workspace`) link multiple example
// `rlib`s simultaneously while `cdylib` builds still export `nv_get_interface`.
#[cfg(all(feature = "cdylib-export", not(target_arch = "wasm32")))]
mod cdylib_export {
    nativeview_engine::export_nv_app!(super::StudioWorkspaceModule);
}
