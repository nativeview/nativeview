//! Public configuration, error, mode, inspector, and Dev Sheet snapshot types for
//! [`crate::CompanionController`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use nativeview_guest_wasm::{
    Capability, GuestLoadError, GuestLogRecord, GuestTrapState, ManifestError, OriginId,
    PermissionDecision, TrustTier, WasmGuestLimits,
};
use nativeview_http::HttpClientConfig;
use nv_runtime::RuntimeError;

use crate::uri::UriError;

/// Configuration for [`crate::CompanionController`].
#[derive(Debug, Clone, Default)]
pub struct CompanionConfig {
    /// Optional disk root directory for persisted storage, permissions, and `.wasm` cache.
    /// `None` keeps everything in memory (ideal for tests and ephemeral sessions).
    pub data_root: Option<PathBuf>,
    /// Permits loopback `http://` guest URLs for local development.
    pub allow_local_dev: bool,
    /// Pinned Ed25519 release public keys keyed by canonical origin (`"https://nativeview.org"`).
    pub pinned_keys: BTreeMap<String, [u8; 32]>,
    /// Compute & linear memory sandbox caps for `WasmGuestApp`.
    pub guest_limits: WasmGuestLimits,
    /// Optional custom HTTP transport config (e.g. test-only overrides).
    pub http_config: Option<HttpClientConfig>,
}

/// Errors returned by [`crate::CompanionController`] lifecycle and navigation operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanionError {
    /// Incoming URI failed canonical routing validation.
    Uri(UriError),
    /// Manifest discovery, fetching, or verification failed.
    Manifest(String),
    /// Guest WASM compilation, ABI handshake, or instantiation failed.
    GuestLoad(String),
    /// Underlying `SurfaceRuntime` operation failed (e.g. wrong thread, poisoned, no runtime).
    Runtime(RuntimeError),
    /// No primary `SurfaceRuntime` has been attached yet.
    PrimaryNotAttached,
    /// `reload()` was called while no guest or paired session was active.
    NothingToReload,
}

impl fmt::Display for CompanionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Uri(e) => write!(f, "{e}"),
            Self::Manifest(m) => write!(f, "manifest load failed: {m}"),
            Self::GuestLoad(m) => write!(f, "guest load failed: {m}"),
            Self::Runtime(m) => write!(f, "surface runtime error: {m}"),
            Self::PrimaryNotAttached => write!(f, "primary SurfaceRuntime is not attached"),
            Self::NothingToReload => write!(f, "no active guest or pair session to reload"),
        }
    }
}

impl std::error::Error for CompanionError {}

impl From<UriError> for CompanionError {
    fn from(e: UriError) -> Self {
        Self::Uri(e)
    }
}

impl From<ManifestError> for CompanionError {
    fn from(e: ManifestError) -> Self {
        Self::Manifest(e.to_string())
    }
}

impl From<GuestLoadError> for CompanionError {
    fn from(e: GuestLoadError) -> Self {
        Self::GuestLoad(e.to_string())
    }
}

impl From<RuntimeError> for CompanionError {
    fn from(e: RuntimeError) -> Self {
        Self::Runtime(e)
    }
}

/// Active sandboxed WASM guest metadata displayed in the host Dev Sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveGuestInfo {
    /// 128-bit cryptographic origin identifier.
    pub origin_id: OriginId,
    /// Canonical origin string (`https://nativeview.org`).
    pub canonical_origin: String,
    /// Human-readable manifest app name.
    pub app_name: String,
    /// Full normalized URL that launched this guest.
    pub url: String,
    /// Active route path delivered via `set_props("route", ...)`.
    pub route: String,
    /// Verified trust classification.
    pub trust_tier: TrustTier,
    /// Size of the verified `.wasm` payload in bytes.
    pub wasm_size_bytes: u64,
    /// Whether the `.wasm` bytes came from the content-addressed cache.
    pub cache_hit: bool,
    /// Lowercase hex SHA-256 of the loaded `.wasm` bytes.
    pub wasm_sha256: String,
    /// Configured guest linear memory cap in bytes.
    pub max_memory_bytes: usize,
}

/// Active `nv://pair` live-reload workstation metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivePairInfo {
    /// Canonical `nv://pair?...` URI used to connect.
    pub uri: String,
    /// Workstation hostname or IP literal.
    pub host: String,
    /// QUIC UDP port (`0` when unset).
    pub quic_port: u16,
    /// WSS TCP port (`0` when unset).
    pub wss_port: u16,
}

/// Host-owned recovery screen payload displayed on load failure or guest trap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryErrorInfo {
    /// Concise error heading (e.g. `"App Unresponsive"` or `"Incompatible Guest ABI"`).
    pub title: String,
    /// Factual diagnostic message for the user/developer.
    pub detail: String,
    /// Target URL that failed (when available, enabling Retry/Reload).
    pub target_url: Option<String>,
    /// Origin ID associated with the failure, if known.
    pub origin_id: Option<OriginId>,
    /// Whether a reload action can retry the failed session.
    pub can_reload: bool,
    /// Structured guest trap snapshot if this recovery was triggered by a VM trap.
    pub trap: Option<GuestTrapState>,
}

/// Active primary-surface mode managed by [`crate::CompanionController`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CompanionMode {
    /// Companion Home Launcher UI.
    #[default]
    Launcher,
    /// Loading and preparing a guest at the target URL.
    Loading(String),
    /// Sandboxed `wasmi` guest application.
    WasmGuest(ActiveGuestInfo),
    /// Live `nv://pair` workstation session over `nativeview-wire`.
    PairSession(ActivePairInfo),
    /// Host-owned error or trap recovery screen.
    ErrorRecovery(RecoveryErrorInfo),
}

/// One row in the Permissions & Storage Inspector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginInspectorItem {
    /// 128-bit cryptographic origin identifier.
    pub origin_id: OriginId,
    /// Canonical origin string.
    pub canonical_origin: String,
    /// Latest manifest display name.
    pub name: String,
    /// Cached `.wasm` size in bytes.
    pub cached_wasm_bytes: u64,
    /// Disk usage of `<data_root>/origins/<origin_id>/{storage,tmp}` in bytes.
    pub storage_bytes: u64,
    /// Number of tracked `secure-store` keys owned by this origin.
    pub secure_key_count: usize,
    /// Recorded per-capability permission decisions.
    pub permissions: BTreeMap<Capability, PermissionDecision>,
}

/// Point-in-time snapshot rendered by the host-isolated [`crate::ui::DevSheetApp`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevSheetSnapshot {
    /// Active primary surface mode.
    pub mode: CompanionMode,
    /// Canonical `nv://...` deep link for the active session.
    pub deep_link: String,
    /// Retained `nv_host_log` records from the active guest (empty when not running a guest).
    pub console_logs: Vec<GuestLogRecord>,
    /// Current guest linear memory footprint in bytes.
    pub memory_bytes: usize,
    /// Configured guest linear memory cap in bytes.
    pub max_memory_bytes: usize,
    /// Remaining `wasmi` fuel after the most recent guest call.
    pub fuel_remaining: u64,
    /// Fuel consumed during the most recent guest call.
    pub fuel_used: u64,
    /// Per-call `wasmi` fuel budget.
    pub fuel_budget: u64,
    /// Whether an `nv://pair` session is currently connected.
    pub pair_connected: bool,
    /// Cumulative inbound wire bytes on the primary surface.
    pub wire_bytes_rx: u64,
    /// Cumulative outbound wire bytes on the primary surface.
    pub wire_bytes_tx: u64,
    /// Latest published frame ID on the primary surface.
    pub frame_count: u64,
    /// Captured guest trap state, if the active guest trapped.
    pub trapped: Option<GuestTrapState>,
}

/// Asynchronous UI-initiated command drained safely outside `SurfaceRuntime::dispatch_events`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanionCommand {
    /// Navigate to a canonical URI (`https://...`, `nv://open`, `nv://pair`, `nv://home`).
    OpenUri(String),
    /// Return primary surface to Companion Home Launcher.
    GoHome,
    /// Reload the active guest or reconnect the active pair session.
    Reload,
    /// Return to Launcher and highlight the Permissions & Storage Inspector section.
    OpenPermissions,
}
