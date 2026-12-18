//! Cryptographic 128-bit `OriginId`, explicit 21-module Direct-FFI policy matrix,
//! [`PermissionStore`], and [`OriginPolicyProxy`].

pub mod camera;
pub mod events;
pub mod media;
pub mod notifications;
pub mod rewrite;
pub mod store;
pub mod web_net;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{InterfaceId, NvModStatus, SurfaceId};
use nativeview_storage::DirectStorageEngine;
use nv_runtime::direct::wire_dispatch::DirectCallPolicy;
use sha2::{Digest, Sha256};

use crate::sanitize::normalize_asset_base;

pub use store::{Capability, ClearOriginReport, PermissionDecision, PermissionStore};

/// Default per-origin `storage` (`0x0018`) disk/memory quota (32 MiB).
pub const DEFAULT_ORIGIN_STORAGE_QUOTA_BYTES: usize = 32 * 1024 * 1024;

/// Maximum per-origin polled notification events buffered for `notifications::poll_events`.
const MAX_POLLED_NOTIFICATION_EVENTS: usize = 128;

// Direct-FFI module interface IDs (`0x0010..=0x0024`).
pub(crate) const SVC_CLIPBOARD: u32 = 0x0010;
pub(crate) const SVC_FILESYSTEM: u32 = 0x0011;
pub(crate) const SVC_SECURE_STORE: u32 = 0x0012;
pub(crate) const SVC_LINKING: u32 = 0x0013;
pub(crate) const SVC_SYSTEM_ENV: u32 = 0x0014;
pub(crate) const SVC_NOTIFICATIONS: u32 = 0x0015;
pub(crate) const SVC_HAPTICS: u32 = 0x0016;
pub(crate) const SVC_DESKTOP_MENU: u32 = 0x0017;
pub(crate) const SVC_STORAGE: u32 = 0x0018;
pub(crate) const SVC_CAMERA: u32 = 0x0019;
pub(crate) const SVC_APP_SCENE: u32 = 0x001A;
pub(crate) const SVC_WEBVIEW: u32 = 0x001B;
pub(crate) const SVC_VIDEO: u32 = 0x001C;
pub(crate) const SVC_WIDGETS: u32 = 0x001D;
pub(crate) const SVC_SHARE: u32 = 0x001E;
pub(crate) const SVC_WEB_AUTH: u32 = 0x001F;
pub(crate) const SVC_GPU_CANVAS: u32 = 0x0020;
pub(crate) const SVC_SPLASH: u32 = 0x0021;
pub(crate) const SVC_MEDIA_PICKER: u32 = 0x0022;
pub(crate) const SVC_HTTP: u32 = 0x0023;
pub(crate) const SVC_AI: u32 = 0x0024;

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
    /// Direct-FFI `interface_id` (`0x0010..=0x0024`).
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
    ModulePolicyEntry { interface_id: 0x0010, module_dir: "clipboard", tier: PolicyTier::GestureAndPrompt },
    ModulePolicyEntry { interface_id: 0x0011, module_dir: "filesystem", tier: PolicyTier::Unsupported },
    ModulePolicyEntry { interface_id: 0x0012, module_dir: "secure-store", tier: PolicyTier::AutoIsolated },
    ModulePolicyEntry { interface_id: 0x0013, module_dir: "linking", tier: PolicyTier::Filtered },
    ModulePolicyEntry { interface_id: 0x0014, module_dir: "system-env", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: 0x0015, module_dir: "notifications", tier: PolicyTier::PromptIsolated },
    ModulePolicyEntry { interface_id: 0x0016, module_dir: "haptics", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: 0x0017, module_dir: "desktop-menu", tier: PolicyTier::Denied },
    ModulePolicyEntry { interface_id: 0x0018, module_dir: "storage", tier: PolicyTier::AutoIsolated },
    ModulePolicyEntry { interface_id: 0x0019, module_dir: "camera", tier: PolicyTier::PromptScoped },
    ModulePolicyEntry { interface_id: 0x001A, module_dir: "app-scene", tier: PolicyTier::Restricted },
    ModulePolicyEntry { interface_id: 0x001B, module_dir: "webview", tier: PolicyTier::PromptIsolated },
    ModulePolicyEntry { interface_id: 0x001C, module_dir: "video", tier: PolicyTier::AutoUrlFiltered },
    ModulePolicyEntry { interface_id: 0x001D, module_dir: "widgets", tier: PolicyTier::Denied },
    ModulePolicyEntry { interface_id: 0x001E, module_dir: "share", tier: PolicyTier::GestureGated },
    ModulePolicyEntry { interface_id: 0x001F, module_dir: "web-auth", tier: PolicyTier::ForegroundEphemeral },
    ModulePolicyEntry { interface_id: 0x0020, module_dir: "gpu-canvas", tier: PolicyTier::Restricted },
    ModulePolicyEntry { interface_id: 0x0021, module_dir: "splash", tier: PolicyTier::AutoGranted },
    ModulePolicyEntry { interface_id: 0x0022, module_dir: "media-picker", tier: PolicyTier::GestureGated },
    ModulePolicyEntry { interface_id: 0x0023, module_dir: "http", tier: PolicyTier::HttpOriginFiltered },
    // Auto-granted like the browser Prompt API (`LanguageModel`), which any page may call.
    ModulePolicyEntry { interface_id: 0x0024, module_dir: "ai", tier: PolicyTier::AutoGranted },
];

/// Looks up the explicit [`ModulePolicyEntry`] for `interface_id` (`None` => deny-by-default).
#[must_use]
pub fn lookup_module_policy(interface_id: u32) -> Option<&'static ModulePolicyEntry> {
    ORIGIN_POLICY_TABLE
        .iter()
        .find(|e| e.interface_id == interface_id)
}

/// Cryptographic 128-bit origin identifier: `SHA-256(canonical_origin)[0..16]` (32-char lowercase hex).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OriginId {
    bytes: [u8; 16],
    hex: String,
}

impl OriginId {
    /// Derives the 128-bit [`OriginId`] from a canonical origin string (e.g. `"https://nativeview.org"`).
    #[must_use]
    pub fn from_canonical_origin(canonical_origin: &str) -> Self {
        let digest = Sha256::digest(canonical_origin.as_bytes());
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        let mut hex = String::with_capacity(32);
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for b in bytes {
            hex.push(HEX[(b >> 4) as usize] as char);
            hex.push(HEX[(b & 0x0F) as usize] as char);
        }
        Self { bytes, hex }
    }

    /// Returns the 32-character lowercase hex representation.
    #[must_use]
    #[inline]
    pub fn as_hex(&self) -> &str {
        &self.hex
    }

    /// Returns the raw 16-byte truncated SHA-256 prefix.
    #[must_use]
    #[inline]
    pub const fn as_bytes(&self) -> [u8; 16] {
        self.bytes
    }
}

impl fmt::Debug for OriginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OriginId({})", self.hex)
    }
}

impl fmt::Display for OriginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex)
    }
}

/// Post-reply action applied by [`OriginPolicyProxy::apply_post_reply`] after a forwarded call returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostReplyAction {
    /// Pass reply bytes through verbatim.
    None,
    /// Record newly created camera `session_id` returned as `u32`.
    RecordCameraSession,
    /// Record newly created webview `session_id` returned as `u32` along with its initial URL.
    RecordWebViewSession {
        /// Initial URL configured for the session.
        initial_url: String,
    },
    /// Record newly created video `session_id` returned as `u32`.
    RecordVideoSession,
    /// Record newly created embedded media-picker `picker_id` returned as `u32`.
    RecordMediaPicker,
    /// Filter/translate notification read replies (`list_pending`, `list_delivered`).
    FilterNotifications {
        /// Method ID (`7` or `8`).
        method_id: u32,
    },
}

/// Decision returned by [`OriginPolicyProxy::evaluate_call`].
pub enum ProxyAction<'a> {
    /// Reject the call immediately with `NvModStatus`.
    Deny(NvModStatus),
    /// Fulfill the call locally without invoking the global host registry.
    LocalReply {
        /// Status returned to the guest.
        status: NvModStatus,
        /// Encoded wire reply bytes.
        payload: Vec<u8>,
    },
    /// Cancel each listed opaque OS notification ID via `cancel_notification` (method 5).
    CancelNotifications {
        /// Opaque OS notification IDs owned by this origin.
        os_ids: Vec<String>,
    },
    /// Forward `req` (possibly rewritten) through `DirectWireDispatcher` and apply `post_reply`.
    Forward {
        /// Original or rewritten request payload.
        req: Cow<'a, [u8]>,
        /// Post-reply hook to track created session IDs or filter reply payloads.
        post_reply: PostReplyAction,
    },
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

/// Configuration for [`OriginPolicyProxy`].
#[derive(Debug, Clone)]
pub struct OriginPolicyConfig {
    /// Canonical origin string (`https://example.com`).
    pub canonical_origin: String,
    /// Surface identifier owned by this guest (`gpu-canvas` and `app-scene::set_surface_title`
    /// scope `surface_id` strictly to this handle; `None` denies surface-scoped calls).
    pub surface_id: Option<SurfaceId>,
    /// Optional `manifest.asset_base` URL used to rewrite `asset://<rel>` notification attachments.
    pub asset_base: Option<String>,
    /// Explicit local dev mode permitting loopback `http://`.
    pub allow_local_dev: bool,
    /// Additional cross-origin HTTP origins approved from `manifest.permissions.http`.
    pub allowed_http_origins: Vec<String>,
    /// Per-origin `storage` (`0x0018`) quota in bytes (default 32 MiB).
    pub storage_quota_bytes: usize,
}

impl OriginPolicyConfig {
    /// Creates a strict default policy config for `canonical_origin`.
    #[must_use]
    pub fn new(canonical_origin: impl Into<String>) -> Self {
        Self {
            canonical_origin: canonical_origin.into(),
            surface_id: None,
            asset_base: None,
            allow_local_dev: false,
            allowed_http_origins: Vec::new(),
            storage_quota_bytes: DEFAULT_ORIGIN_STORAGE_QUOTA_BYTES,
        }
    }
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
