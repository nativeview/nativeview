//! Cryptographic 128-bit `OriginId`, explicit Direct-FFI policy matrix,
//! [`PermissionStore`], and [`OriginPolicyProxy`].

pub mod camera;
pub mod events;
mod http_streams;
pub mod media;
pub mod notifications;
pub mod rewrite;
pub mod store;
mod types;
pub mod web_net;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{InterfaceId, NvModStatus, SurfaceId};
use nativeview_storage::DirectStorageEngine;
use nv_runtime::direct::wire_dispatch::DirectCallPolicy;

use crate::sanitize::normalize_asset_base;

use http_streams::HttpStreamLedger;
pub use store::{Capability, ClearOriginReport, PermissionDecision, PermissionStore};
pub use types::{OriginId, OriginPolicyConfig, PostReplyAction, ProxyAction};

/// Default per-origin `storage` disk/memory quota (32 MiB).
pub const DEFAULT_ORIGIN_STORAGE_QUOTA_BYTES: usize = 32 * 1024 * 1024;

/// Maximum per-origin polled notification events buffered for `notifications::poll_events`.
const MAX_POLLED_NOTIFICATION_EVENTS: usize = 128;

/// Generated Direct-FFI module interface ID for `clipboard`.
pub const SVC_CLIPBOARD: u32 = nativeview_clipboard::NV_MOD_CLIPBOARD_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `filesystem`.
pub const SVC_FILESYSTEM: u32 = nativeview_filesystem::NV_MOD_FILESYSTEM_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `secure-store`.
pub const SVC_SECURE_STORE: u32 = nativeview_secure_store::NV_MOD_SECURE_STORE_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `linking`.
pub const SVC_LINKING: u32 = nativeview_linking::NV_MOD_LINKING_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `system-env`.
pub const SVC_SYSTEM_ENV: u32 = nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `notifications`.
pub const SVC_NOTIFICATIONS: u32 = nativeview_notifications::NV_MOD_NOTIFICATIONS_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `haptics`.
pub const SVC_HAPTICS: u32 = nativeview_haptics::NV_MOD_HAPTICS_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `desktop-menu`.
pub const SVC_DESKTOP_MENU: u32 = nativeview_desktop_menu::NV_MOD_DESKTOP_MENU_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `storage`.
pub const SVC_STORAGE: u32 = nativeview_storage::NV_MOD_STORAGE_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `camera`.
pub const SVC_CAMERA: u32 = nativeview_camera::NV_MOD_CAMERA_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `app-scene`.
pub const SVC_APP_SCENE: u32 = nativeview_app_scene::NV_MOD_APP_SCENE_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `webview`.
pub const SVC_WEBVIEW: u32 = nativeview_webview::NV_MOD_WEB_VIEW_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `video`.
pub const SVC_VIDEO: u32 = nativeview_video::NV_MOD_VIDEO_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `widgets`.
pub const SVC_WIDGETS: u32 = nativeview_widgets::NV_MOD_WIDGETS_HOST_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `share`.
pub const SVC_SHARE: u32 = nativeview_share::NV_MOD_SHARE_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `web-auth`.
pub const SVC_WEB_AUTH: u32 = nativeview_web_auth::NV_MOD_WEB_AUTH_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `gpu-canvas`.
pub const SVC_GPU_CANVAS: u32 = nativeview_gpu_canvas::NV_MOD_GPU_SURFACE_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `splash`.
pub const SVC_SPLASH: u32 = nativeview_splash::NV_MOD_SPLASH_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `media-picker`.
pub const SVC_MEDIA_PICKER: u32 = nativeview_media_picker::NV_MOD_MEDIA_PICKER_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `http`.
pub const SVC_HTTP: u32 = nativeview_http::NV_MOD_HTTP_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `ai`.
pub const SVC_AI: u32 = nativeview_ai::NV_MOD_AI_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `assets`.
pub const SVC_ASSETS: u32 = nativeview_assets::spec::NV_MOD_ASSETS_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `charts`.
pub const SVC_CHARTS: u32 = nativeview_charts::spec::NV_MOD_CHARTS_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `document-extract`.
pub const SVC_DOCUMENT_EXTRACT: u32 =
    nativeview_document_extract::spec::NV_MOD_DOCUMENT_EXTRACT_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `gestures`.
pub const SVC_GESTURES: u32 = nativeview_gestures::spec::NV_MOD_GESTURES_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `graph-layout`.
pub const SVC_GRAPH_LAYOUT: u32 = nativeview_graph_layout::spec::NV_MOD_GRAPH_LAYOUT_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `icons`.
pub const SVC_ICONS: u32 = nativeview_icons::spec::NV_MOD_ICONS_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `media-fit`.
pub const SVC_MEDIA_FIT: u32 = nativeview_media_fit::spec::NV_MOD_MEDIA_FIT_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `motion`.
pub const SVC_MOTION: u32 = nativeview_motion::spec::NV_MOD_MOTION_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `shortcuts`.
pub const SVC_SHORTCUTS: u32 = nativeview_shortcuts::spec::NV_MOD_SHORTCUTS_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `tv`.
pub const SVC_TV: u32 = nativeview_tv::spec::NV_MOD_TV_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `i18n`.
pub const SVC_I18N: u32 = nativeview_i18n::spec::NV_MOD_I18N_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `lottie`.
pub const SVC_LOTTIE: u32 = nativeview_lottie::spec::NV_MOD_LOTTIE_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `svg`.
pub const SVC_SVG: u32 = nativeview_svg::spec::NV_MOD_SVG_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `math`.
pub const SVC_MATH: u32 = nativeview_math::spec::NV_MOD_MATH_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `mdx`.
pub const SVC_MDX: u32 = nativeview_mdx::spec::NV_MOD_MDX_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `query`.
pub const SVC_QUERY: u32 = nativeview_query::spec::NV_MOD_QUERY_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `router`.
pub const SVC_ROUTER: u32 = nativeview_router::spec::NV_MOD_ROUTER_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `sync`.
pub const SVC_SYNC: u32 = nativeview_sync::spec::NV_MOD_SYNC_SERVICE_ID.raw();
/// Generated Direct-FFI module interface ID for `vault`.
pub const SVC_VAULT: u32 = nativeview_vault::spec::NV_MOD_VAULT_SERVICE_ID.raw();

/// High-level sandbox policy tier assigned to each Direct-FFI capability module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyTier {
    /// Safe presentation or read-only environment module; auto-granted.
    AutoGranted,
    /// Auto-granted with per-origin isolated storage / key namespace.
    AutoIsolated,
    /// Auto-granted with URL / origin filtering.
    AutoUrlFiltered,
    /// Unsupported in WASM guests v1 (`NvModStatus::Unsupported`).
    Unsupported,
    /// Requires explicit per-origin consent prompt (and session/ID scoping).
    PromptScoped,
    /// Requires explicit per-origin consent plus OS-level or ID-table isolation.
    PromptIsolated,
    /// Requires active user gesture (and foreground where applicable).
    GestureGated,
    /// Gesture-gated write + consent-gated read + file-op block.
    GestureAndPrompt,
    /// Foreground-only with forced ephemeral session.
    ForegroundEphemeral,
    /// Scheme/URL filtered + per-origin event queue.
    Filtered,
    /// Same-origin auto + allowlisted cross-origin HTTP.
    HttpOriginFiltered,
    /// Read-only / safe subset only (host-global mutations or raw handles denied).
    Restricted,
    /// Denied for untrusted guests (`NvModStatus::PermissionDenied`).
    Denied,
}

/// One explicit Direct-FFI module classification entry enforced by
/// `[INV:origin-proxy-covers-all-direct-modules]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModulePolicyEntry {
    /// Generated Direct-FFI `interface_id` (automatic deterministic XXH64 `>= 0x1000_0000`).
    pub interface_id: u32,
    /// Directory name under `packages/modules/<module_dir>`.
    pub module_dir: &'static str,
    /// Assigned sandbox policy tier.
    pub tier: PolicyTier,
}

/// Exhaustive sandbox policy matrix covering every Direct-FFI module under `packages/modules/*`.
///
/// Any `interface_id` absent from this table is denied by default. Checked mechanically by
/// `[INV:origin-proxy-covers-all-direct-modules]` in `packages/tools/arch-invariants`.
pub const ORIGIN_POLICY_TABLE: &[ModulePolicyEntry] = &[
    ModulePolicyEntry { interface_id: SVC_CLIPBOARD, module_dir: "clipboard", tier: PolicyTier::GestureAndPrompt },
    ModulePolicyEntry { interface_id: SVC_FILESYSTEM, module_dir: "filesystem", tier: PolicyTier::Unsupported },
    ModulePolicyEntry { interface_id: SVC_SECURE_STORE, module_dir: "secure-store", tier: PolicyTier::AutoIsolated },
    ModulePolicyEntry { interface_id: SVC_LINKING, module_dir: "linking", tier: PolicyTier::Filtered },
    ModulePolicyEntry { interface_id: SVC_SYSTEM_ENV, module_dir: "system-env", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_NOTIFICATIONS, module_dir: "notifications", tier: PolicyTier::PromptIsolated },
    ModulePolicyEntry { interface_id: SVC_HAPTICS, module_dir: "haptics", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_DESKTOP_MENU, module_dir: "desktop-menu", tier: PolicyTier::Denied },
    ModulePolicyEntry { interface_id: SVC_STORAGE, module_dir: "storage", tier: PolicyTier::AutoIsolated },
    ModulePolicyEntry { interface_id: SVC_CAMERA, module_dir: "camera", tier: PolicyTier::PromptScoped },
    ModulePolicyEntry { interface_id: SVC_APP_SCENE, module_dir: "app-scene", tier: PolicyTier::Restricted },
    ModulePolicyEntry { interface_id: SVC_WEBVIEW, module_dir: "webview", tier: PolicyTier::PromptIsolated },
    ModulePolicyEntry { interface_id: SVC_VIDEO, module_dir: "video", tier: PolicyTier::AutoUrlFiltered },
    ModulePolicyEntry { interface_id: SVC_WIDGETS, module_dir: "widgets", tier: PolicyTier::Denied },
    ModulePolicyEntry { interface_id: SVC_SHARE, module_dir: "share", tier: PolicyTier::GestureGated },
    ModulePolicyEntry { interface_id: SVC_WEB_AUTH, module_dir: "web-auth", tier: PolicyTier::ForegroundEphemeral },
    ModulePolicyEntry { interface_id: SVC_GPU_CANVAS, module_dir: "gpu-canvas", tier: PolicyTier::Restricted },
    ModulePolicyEntry { interface_id: SVC_SPLASH, module_dir: "splash", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_MEDIA_PICKER, module_dir: "media-picker", tier: PolicyTier::GestureGated },
    ModulePolicyEntry { interface_id: SVC_HTTP, module_dir: "http", tier: PolicyTier::HttpOriginFiltered },
    // Auto-granted like the browser Prompt API (`LanguageModel`), which any page may call.
    ModulePolicyEntry { interface_id: SVC_AI, module_dir: "ai", tier: PolicyTier::AutoGranted },
    // Arbitrary local-directory / remote-URL asset sources require per-origin isolation first.
    ModulePolicyEntry { interface_id: SVC_ASSETS, module_dir: "assets", tier: PolicyTier::Denied },
    // Pure in-memory byte extraction is allowed; host-filesystem `extract_file_async` is denied.
    ModulePolicyEntry { interface_id: SVC_DOCUMENT_EXTRACT, module_dir: "document-extract", tier: PolicyTier::Restricted },
    // Pure in-memory computation / UI-helper Rust modules.
    ModulePolicyEntry { interface_id: SVC_CHARTS, module_dir: "charts", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_GESTURES, module_dir: "gestures", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_GRAPH_LAYOUT, module_dir: "graph-layout", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_ICONS, module_dir: "icons", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_MEDIA_FIT, module_dir: "media-fit", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_MOTION, module_dir: "motion", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_SHORTCUTS, module_dir: "shortcuts", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_TV, module_dir: "tv", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_I18N, module_dir: "i18n", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_LOTTIE, module_dir: "lottie", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_SVG, module_dir: "svg", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_MATH, module_dir: "math", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_MDX, module_dir: "mdx", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_QUERY, module_dir: "query", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_ROUTER, module_dir: "router", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: SVC_SYNC, module_dir: "sync", tier: PolicyTier::AutoGranted },
    // Keychain-backed vault lacks per-origin isolation; guests use origin-isolated `secure-store`.
    ModulePolicyEntry { interface_id: SVC_VAULT, module_dir: "vault", tier: PolicyTier::Denied },
];

/// Looks up the explicit [`ModulePolicyEntry`] for `interface_id` (`None` => deny-by-default).
#[must_use]
pub fn lookup_module_policy(interface_id: u32) -> Option<&'static ModulePolicyEntry> {
    ORIGIN_POLICY_TABLE
        .iter()
        .find(|e| e.interface_id == interface_id)
}

#[derive(Default)]
struct NotificationMaps {
    next_seq: u64,
    guest_to_os_id: HashMap<String, String>,
    os_to_guest_id: HashMap<String, String>,
    guest_to_os_ch: HashMap<String, String>,
    os_to_guest_ch: HashMap<String, String>,
    polled_events: VecDeque<Vec<u8>>,
}

/// Per-origin Direct-FFI security proxy mediating calls, isolation, quotas, and `DirectEventHub`
/// events for one guest origin.
pub struct OriginPolicyProxy {
    pub(crate) canonical_origin: String,
    pub(crate) origin_id: OriginId,
    pub(crate) surface_id: Option<SurfaceId>,
    pub(crate) normalized_asset_base: Option<String>,
    pub(crate) allow_local_dev: bool,
    pub(crate) allowed_http_origins: Vec<String>,
    pub(crate) permissions: Arc<PermissionStore>,
    pub(crate) storage_engine: Mutex<DirectStorageEngine>,
    pub(crate) storage_quota_bytes: usize,
    pub(crate) storage_bytes_used: Mutex<usize>,
    pub(crate) pending_urls: Mutex<VecDeque<String>>,
    foreground: AtomicBool,
    user_gesture: AtomicBool,
    reload_gen: AtomicU64,
    camera_sessions: Mutex<HashSet<u32>>,
    webview_sessions: Mutex<HashMap<u32, String>>,
    video_sessions: Mutex<HashSet<u32>>,
    media_pickers: Mutex<HashSet<u32>>,
    http_streams: HttpStreamLedger,
    notifications: Mutex<NotificationMaps>,
}

impl OriginPolicyProxy {
    /// Constructs an [`OriginPolicyProxy`] bound to `config` and shared `permissions`.
    #[must_use]
    pub fn new(config: OriginPolicyConfig, permissions: Arc<PermissionStore>) -> Self {
        let origin_id = OriginId::from_canonical_origin(&config.canonical_origin);
        let (storage_engine, initial_bytes) = match permissions.origin_storage_dir(&origin_id) {
            Some(dir) => {
                let used = scan_dir_bytes(&dir);
                (DirectStorageEngine::with_root_dir(dir), used)
            }
            None => (DirectStorageEngine::in_memory(), 0),
        };
        let normalized_asset_base = config
            .asset_base
            .as_deref()
            .and_then(|raw| normalize_asset_base(raw, config.allow_local_dev).ok());
        Self {
            canonical_origin: config.canonical_origin,
            origin_id,
            surface_id: config.surface_id,
            normalized_asset_base,
            allow_local_dev: config.allow_local_dev,
            allowed_http_origins: config.allowed_http_origins,
            permissions,
            storage_engine: Mutex::new(storage_engine),
            storage_quota_bytes: config.storage_quota_bytes,
            storage_bytes_used: Mutex::new(initial_bytes),
            pending_urls: Mutex::new(VecDeque::new()),
            foreground: AtomicBool::new(true),
            user_gesture: AtomicBool::new(false),
            reload_gen: AtomicU64::new(1),
            camera_sessions: Mutex::new(HashSet::new()),
            webview_sessions: Mutex::new(HashMap::new()),
            video_sessions: Mutex::new(HashSet::new()),
            media_pickers: Mutex::new(HashSet::new()),
            http_streams: HttpStreamLedger::default(),
            notifications: Mutex::new(NotificationMaps::default()),
        }
    }

    /// Returns this proxy's 128-bit cryptographic [`OriginId`].
    #[must_use]
    pub fn origin_id(&self) -> &OriginId {
        &self.origin_id
    }

    /// Returns the canonical origin string.
    #[must_use]
    pub fn canonical_origin(&self) -> &str {
        &self.canonical_origin
    }

    /// Returns the [`SurfaceId`] bound to this guest, if configured.
    #[must_use]
    pub fn surface_id(&self) -> Option<SurfaceId> {
        self.surface_id
    }

    /// Returns `true` iff `raw_surface_id` is non-zero and matches this guest's bound [`SurfaceId`].
    #[must_use]
    pub fn owns_surface_id(&self, raw_surface_id: u32) -> bool {
        raw_surface_id != 0
            && self
                .surface_id
                .is_some_and(|own| own.raw() == raw_surface_id)
    }

    /// Returns whether explicit local developer mode is enabled for this proxy.
    #[must_use]
    pub fn allow_local_dev(&self) -> bool {
        self.allow_local_dev
    }

    /// Borrows the backing [`PermissionStore`].
    #[must_use]
    pub fn permission_store(&self) -> &Arc<PermissionStore> {
        &self.permissions
    }

    /// Updates whether this guest is currently foregrounded.
    pub fn set_foreground(&self, active: bool) {
        self.foreground.store(active, Ordering::Release);
    }

    /// Returns whether this guest is foregrounded.
    #[must_use]
    pub fn is_foreground(&self) -> bool {
        self.foreground.load(Ordering::Acquire)
    }

    /// Marks whether an active user interaction gesture is in scope.
    pub fn set_user_gesture(&self, active: bool) {
        self.user_gesture.store(active, Ordering::Release);
    }

    /// Returns whether a user gesture is currently active.
    #[must_use]
    pub fn has_active_user_gesture(&self) -> bool {
        self.user_gesture.load(Ordering::Acquire)
    }

    /// Current reload generation fence for `(origin_id, reload_gen)` async completion filtering.
    #[must_use]
    pub fn reload_gen(&self) -> u64 {
        self.reload_gen.load(Ordering::Acquire)
    }

    /// Advances the `(origin_id, reload_gen)` fence and clears tracked volatile session state.
    pub fn advance_reload_gen(&self) -> u64 {
        let next = self.reload_gen.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.camera_sessions.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.webview_sessions.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.video_sessions.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.media_pickers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.http_streams.clear();
        next
    }

    /// Enqueues an inbound deep-link URL into this origin's isolated `linking` queue.
    pub fn push_pending_url(&self, url: impl Into<String>) {
        let mut q = self.pending_urls.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= 32 {
            let _ = q.pop_front();
        }
        q.push_back(url.into());
    }

    /// Current tracked byte footprint in this origin's isolated `storage` engine.
    #[must_use]
    pub fn storage_bytes_used(&self) -> usize {
        *self.storage_bytes_used.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn require_capability(&self, cap: Capability) -> Result<(), NvModStatus> {
        match self.permissions.decision(&self.origin_id, cap) {
            PermissionDecision::Granted => Ok(()),
            PermissionDecision::Denied | PermissionDecision::Prompt => {
                Err(NvModStatus::PermissionDenied)
            }
        }
    }

    pub(crate) fn require_gesture(&self) -> Result<(), NvModStatus> {
        if self.has_active_user_gesture() {
            Ok(())
        } else {
            Err(NvModStatus::PermissionDenied)
        }
    }

    pub(crate) fn require_foreground(&self) -> Result<(), NvModStatus> {
        if self.is_foreground() {
            Ok(())
        } else {
            Err(NvModStatus::PermissionDenied)
        }
    }

    pub(crate) fn record_camera_session(&self, sid: u32) {
        self.camera_sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(sid);
    }

    pub(crate) fn owns_camera_session(&self, sid: u32) -> bool {
        self.camera_sessions.lock().unwrap_or_else(|e| e.into_inner()).contains(&sid)
    }

    pub(crate) fn remove_camera_session(&self, sid: u32) {
        self.camera_sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&sid);
    }

    pub(crate) fn record_webview_session(&self, sid: u32, initial_url: String) {
        self.webview_sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(sid, initial_url);
    }

    pub(crate) fn owns_webview_session(&self, sid: u32) -> bool {
        self.webview_sessions.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&sid)
    }

    pub(crate) fn remove_webview_session(&self, sid: u32) {
        self.webview_sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&sid);
    }

    pub(crate) fn update_webview_url(&self, sid: u32, url: &str) {
        if let Some(slot) = self
            .webview_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&sid)
        {
            *slot = url.to_owned();
        }
    }

    pub(crate) fn record_video_session(&self, sid: u32) {
        self.video_sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(sid);
    }

    pub(crate) fn owns_video_session(&self, sid: u32) -> bool {
        self.video_sessions.lock().unwrap_or_else(|e| e.into_inner()).contains(&sid)
    }

    pub(crate) fn remove_video_session(&self, sid: u32) {
        self.video_sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&sid);
    }

    pub(crate) fn record_media_picker(&self, pid: u32) {
        self.media_pickers.lock().unwrap_or_else(|e| e.into_inner()).insert(pid);
    }

    pub(crate) fn owns_media_picker(&self, pid: u32) -> bool {
        self.media_pickers.lock().unwrap_or_else(|e| e.into_inner()).contains(&pid)
    }

    pub(crate) fn remove_media_picker(&self, pid: u32) {
        self.media_pickers.lock().unwrap_or_else(|e| e.into_inner()).remove(&pid);
    }

    pub(crate) fn get_or_create_os_notification_id(&self, guest_id: &str) -> String {
        let mut guard = self.notifications.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.guest_to_os_id.get(guest_id) {
            return existing.clone();
        }
        guard.next_seq = guard.next_seq.saturating_add(1);
        let os_id = format!("nvg-{}-{:x}", &self.origin_id.as_hex()[..16], guard.next_seq);
        guard.guest_to_os_id.insert(guest_id.to_owned(), os_id.clone());
        guard.os_to_guest_id.insert(os_id.clone(), guest_id.to_owned());
        os_id
    }

    pub(crate) fn lookup_os_notification_id(&self, guest_id: &str) -> Option<String> {
        self.notifications
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .guest_to_os_id
            .get(guest_id)
            .cloned()
    }

    pub(crate) fn lookup_guest_notification_id(&self, os_id: &str) -> Option<String> {
        self.notifications
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .os_to_guest_id
            .get(os_id)
            .cloned()
    }

    pub(crate) fn take_all_os_notification_ids(&self) -> Vec<String> {
        let mut guard = self.notifications.lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<String> = guard.os_to_guest_id.keys().cloned().collect();
        guard.guest_to_os_id.clear();
        guard.os_to_guest_id.clear();
        ids
    }

    pub(crate) fn get_or_create_os_channel_id(&self, guest_ch: &str) -> String {
        let mut guard = self.notifications.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.guest_to_os_ch.get(guest_ch) {
            return existing.clone();
        }
        guard.next_seq = guard.next_seq.saturating_add(1);
        let os_ch = format!("nvc-{}-{:x}", &self.origin_id.as_hex()[..16], guard.next_seq);
        guard.guest_to_os_ch.insert(guest_ch.to_owned(), os_ch.clone());
        guard.os_to_guest_ch.insert(os_ch.clone(), guest_ch.to_owned());
        os_ch
    }

    pub(crate) fn lookup_os_channel_id(&self, guest_ch: &str) -> Option<String> {
        self.notifications
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .guest_to_os_ch
            .get(guest_ch)
            .cloned()
    }

    pub(crate) fn lookup_guest_channel_id(&self, os_ch: &str) -> Option<String> {
        self.notifications
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .os_to_guest_ch
            .get(os_ch)
            .cloned()
    }

    pub(crate) fn push_polled_notification_event(&self, encoded_record: Vec<u8>) {
        let mut guard = self.notifications.lock().unwrap_or_else(|e| e.into_inner());
        if guard.polled_events.len() >= MAX_POLLED_NOTIFICATION_EVENTS {
            let _ = guard.polled_events.pop_front();
        }
        guard.polled_events.push_back(encoded_record);
    }

    pub(crate) fn drain_polled_notification_events(&self) -> Vec<Vec<u8>> {
        let mut guard = self.notifications.lock().unwrap_or_else(|e| e.into_inner());
        guard.polled_events.drain(..).collect()
    }
}

/// Pure, read-only, idempotent [`DirectCallPolicy`] admission check.
///
/// Never mutates session sets, `PermissionStore` indexes, notification ID maps, or storage quotas.
impl DirectCallPolicy for OriginPolicyProxy {
    fn admit(
        &self,
        interface_id: InterfaceId,
        method_id: u32,
        _req: &[u8],
    ) -> Result<(), NvModStatus> {
        let Some(entry) = lookup_module_policy(interface_id.raw()) else {
            return Err(NvModStatus::PermissionDenied);
        };
        match entry.tier {
            PolicyTier::Unsupported => return Err(NvModStatus::Unsupported),
            PolicyTier::Denied => return Err(NvModStatus::PermissionDenied),
            _ => {}
        }
        match interface_id.raw() {
            SVC_GPU_CANVAS if method_id == 2 => Err(NvModStatus::PermissionDenied),
            SVC_WEBVIEW if method_id == 14 => Err(NvModStatus::PermissionDenied),
            SVC_APP_SCENE if matches!(method_id, 2..=8 | 10..=13) => {
                Err(NvModStatus::PermissionDenied)
            }
            SVC_CLIPBOARD if matches!(method_id, 16..=19) => Err(NvModStatus::PermissionDenied),
            SVC_NOTIFICATIONS if matches!(method_id, 11..=17) => {
                Err(NvModStatus::PermissionDenied)
            }
            SVC_DOCUMENT_EXTRACT
                if method_id
                    == nativeview_document_extract::spec::NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_FILE_ASYNC =>
            {
                Err(NvModStatus::PermissionDenied)
            }
            _ => Ok(()),
        }
    }
}

fn scan_dir_bytes(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0usize;
    for entry in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            total = total.saturating_add(usize::try_from(meta.len()).unwrap_or(usize::MAX));
        } else if meta.is_dir() {
            total = total.saturating_add(scan_dir_bytes(&entry.path()));
        }
    }
    total
}
