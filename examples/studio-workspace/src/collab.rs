//! Shared `nativeview-sync` collaborative room schema, typed CBOR presence metadata, runtime transport
//! configuration (`?sync=<ws-or-wt-url>` on browser WASM with local `InProcessRoom` fallback),
//! and [`StudioSyncController`] for Aether Studio across all 3 tiers.

use core::cell::RefCell;

use nativeview_abi::xxh64;
use nativeview_reactive::{ScopeId, StoredValue, try_use_context};
use nativeview_sync::{
    DEFAULT_PRESENCE_TTL_MS, PeerId, PresenceTable, RoomId, RoomStatus, SyncCounterKey, SyncDoc,
    SyncKey, SyncListKey,
};
use nativeview_sync_view::RoomHandle;
use nativeview_ui::{Theme, Tone};

/// Default multiplayer room name shared across browser WASM, native QUIC, and 0-JS HTTP/2 DSD.
pub const DEFAULT_STUDIO_ROOM_NAME: &str = "aether-studio-workspace";

/// Compile-time `xxh64` [`RoomId`] for the default Studio collaborative room.
pub const STUDIO_ROOM_ID: RoomId = RoomId::of(DEFAULT_STUDIO_ROOM_NAME);

/// Default collaborative headline displayed before any peer writes [`WORKSPACE_TITLE_KEY`].
pub const DEFAULT_WORKSPACE_TITLE: &str = "Aether Studio Live Workspace";

/// Synced LWW workspace headline shared by Studio WASM, Native CRDT/NV02, and 0-JS HTML DSD.
pub const WORKSPACE_TITLE_KEY: SyncKey<String> = SyncKey::of("studio.workspace.title");

/// Synced RGA list of collaborative workspace notes.
pub const SHARED_NOTES_KEY: SyncListKey<String> = SyncListKey::of("studio.workspace.notes");

/// Synced PN-Counter tracking collaborative edits across all 3 tiers.
pub const SYNC_EDITS_COUNTER_KEY: SyncCounterKey = SyncCounterKey::of("studio.workspace.edits");

/// Default HTTP `FormRoute` action path for 0-JS workspace title updates.
pub const LIVE_UPDATE_TITLE_PATH: &str = "/rooms/update-title";

/// Default HTTP `FormRoute` action path for 0-JS collaborative note appends.
pub const LIVE_ADD_NOTE_PATH: &str = "/rooms/add-note";

/// Compact RFC 8949 CBOR presence metadata advertised by every online Studio peer.
#[derive(Debug, Clone, PartialEq, Eq, Default, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
pub struct StudioPeerMeta {
    #[n(0)]
    pub name: String,
    #[n(1)]
    pub color_idx: u8,
    #[n(2)]
    pub active_view: String,
}

nativeview_sync::impl_sync_value_cbor!(StudioPeerMeta);

impl StudioPeerMeta {
    pub fn new(name: impl Into<String>, active_view: impl Into<String>) -> Self {
        let name = name.into();
        let color_idx = color_index_for_label(&name);
        Self {
            name,
            color_idx,
            active_view: active_view.into(),
        }
    }
}

/// Deterministic `Theme` tone index (`0..5`) derived from a peer label via `xxh64`.
#[inline]
pub fn color_index_for_label(label: &str) -> u8 {
    (xxh64(label.as_bytes(), 0x57AD_10C0) % 5) as u8
}

/// Maps a peer `color_idx` strictly onto unified OKLCH `nativeview_ui::Theme` status tones (zero raw RGB).
#[inline]
pub const fn peer_tone(theme: &Theme, color_idx: u8) -> Tone {
    match color_idx % 5 {
        0 => theme.status.accent,
        1 => theme.status.success,
        2 => theme.status.warning,
        3 => theme.status.info,
        _ => theme.status.danger,
    }
}

/// Runtime collaborative sync configuration for Studio.
///
/// Never hardcodes private or personal endpoints: when `ws_url` and `wt_url` are both `None`,
/// Studio mounts cleanly against a local `InProcessRoom` (suitable for static demos and SSR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioSyncConfig {
    pub ws_url: Option<String>,
    pub wt_url: Option<String>,
    pub cert_hash: Option<[u8; 32]>,
    pub bearer_token: String,
    pub room_name: String,
    pub peer_name: String,
    pub peer_id: Option<u64>,
}

impl Default for StudioSyncConfig {
    fn default() -> Self {
        Self::local_in_process()
    }
}

impl StudioSyncConfig {
    /// Standalone offline/static fallback backed by an in-process `SyncDoc` + `PresenceTable`.
    pub fn local_in_process() -> Self {
        Self {
            ws_url: None,
            wt_url: None,
            cert_hash: None,
            bearer_token: String::new(),
            room_name: DEFAULT_STUDIO_ROOM_NAME.to_owned(),
            peer_name: "Local Peer".to_owned(),
            peer_id: Some(1),
        }
    }

    /// Parses runtime browser query parameters (e.g. `?sync=wss://...&token=...&peer=Alice`).
    pub fn from_query_string(query: &str) -> Self {
        let mut cfg = Self::local_in_process();
        let trimmed = query.strip_prefix('?').unwrap_or(query);
        if trimmed.is_empty() {
            return cfg;
        }
        let mut explicit_peer_id = None;
        for pair in trimmed.split('&') {
            let Some((raw_k, raw_v)) = pair.split_once('=') else {
                continue;
            };
            let key = nativeview_router::percent_decode(raw_k)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| raw_k.to_owned());
            let val = nativeview_router::percent_decode(raw_v)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| raw_v.to_owned());
            let v = val.trim();
            if v.is_empty() {
                continue;
            }
            match key.as_str() {
                "sync" => {
                    if v.starts_with("https://") {
                        cfg.wt_url = Some(v.to_owned());
                    } else if v.starts_with("ws://") || v.starts_with("wss://") {
                        cfg.ws_url = Some(v.to_owned());
                    }
                }
                "wt" => {
                    if v.starts_with("https://") {
                        cfg.wt_url = Some(v.to_owned());
                    }
                }
                "cert" => {
                    cfg.cert_hash = parse_sha256_hex(v);
                }
                "sync_token" | "token" => {
                    cfg.bearer_token = v.to_owned();
                }
                "room" => {
                    cfg.room_name = v.to_owned();
                }
                "peer" | "name" => {
                    cfg.peer_name = v.to_owned();
                }
                "peer_id" => {
                    if let Ok(id) = v.parse::<u64>()
                        && id > 0
                    {
                        explicit_peer_id = Some(id);
                    }
                }
                _ => {}
            }
        }
        if cfg.has_remote_endpoint() {
            cfg.peer_id = explicit_peer_id;
            if cfg.peer_name == "Local Peer" {
                cfg.peer_name = match explicit_peer_id {
                    Some(id) => format!("Peer-{id}"),
                    None => "Browser Peer".to_owned(),
                };
            }
        } else if let Some(id) = explicit_peer_id {
            cfg.peer_id = Some(id);
        }
        cfg
    }

    /// Reads query parameters from `window.location.search` on `wasm32-unknown-unknown`, or returns
    /// [`Self::local_in_process`] on native / headless / SSR targets.
    pub fn from_browser_location() -> Self {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            if let Some(search) = web_sys::window().and_then(|w| w.location().search().ok()) {
                return Self::from_query_string(&search);
            }
        }
        Self::local_in_process()
    }

    #[inline]
    pub fn has_remote_endpoint(&self) -> bool {
        self.ws_url.is_some() || self.wt_url.is_some()
    }

    #[inline]
    pub fn room_id(&self) -> RoomId {
        if self.room_name == DEFAULT_STUDIO_ROOM_NAME {
            STUDIO_ROOM_ID
        } else {
            RoomId::of(&self.room_name)
        }
    }
}

/// Parses a 64-character hex-encoded SHA-256 digest (optional `0x` prefix) without allocating.
pub fn parse_sha256_hex(raw: &str) -> Option<[u8; 32]> {
    let s = raw.trim().strip_prefix("0x").unwrap_or(raw.trim());
    if s.len() != 64 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = nativeview_abi::hex_nibble(bytes[i * 2])?;
        let lo = nativeview_abi::hex_nibble(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

thread_local! {
    /// Optional externally supplied [`RoomHandle`] handed into `StudioWorkspaceApp` on mount
    /// (used by native `WireSyncTransport` hosts, server `UiHostPool` sessions, and tests).
    static PENDING_ROOM: RefCell<Option<(RoomHandle, StudioPeerMeta, &'static str)>> =
        const { RefCell::new(None) };
    /// Optional explicit [`StudioSyncConfig`] handed into `StudioWorkspaceApp` on mount.
    static PENDING_SYNC_CONFIG: RefCell<Option<StudioSyncConfig>> = const { RefCell::new(None) };
}

pub fn set_pending_room(room: RoomHandle, local_meta: StudioPeerMeta, mode_label: &'static str) {
    PENDING_ROOM.with(|slot| *slot.borrow_mut() = Some((room, local_meta, mode_label)));
}

pub fn clear_pending_room() {
    PENDING_ROOM.with(|slot| {
        slot.borrow_mut().take();
    });
}

pub fn set_pending_sync_config(cfg: StudioSyncConfig) {
    PENDING_SYNC_CONFIG.with(|slot| *slot.borrow_mut() = Some(cfg));
}

pub fn clear_pending_sync_config() {
    PENDING_SYNC_CONFIG.with(|slot| {
        slot.borrow_mut().take();
    });
}

/// Unified connection action derived from one single state decision so `SyncCard`'s label,
/// disabled state, and click handler can never disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncConnectionAction {
    /// Connected or actively syncing: clicking pauses networking (`go_offline`).
    GoOffline,
    /// Offline or waiting in reconnect backoff: clicking initiates an immediate reconnect.
    Reconnect,
    /// Handshake/connect attempt currently in flight: button disabled.
    Connecting,
    /// Unrecoverable connect/configuration failure: button disabled.
    Unavailable,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn generate_browser_peer_id() -> u64 {
    let mut bytes = [0u8; 8];
    if let Some(crypto) = web_sys::window().and_then(|w| w.crypto().ok())
        && crypto.get_random_values_with_u8_array(&mut bytes).is_ok()
    {
        return (u64::from_le_bytes(bytes) & 0x7FFF_FFFF_FFFF_FFFF).max(2);
    }
    let clock = nativeview_sync_web::BrowserSyncClock::new();
    let seed =
        nativeview_sync_view::SyncClock::now_ms(&clock) ^ clock.monotonic_now_ms().rotate_left(17);
    (xxh64(&seed.to_le_bytes(), 0x57AD_1001) & 0x7FFF_FFFF_FFFF_FFFF).max(2)
}

struct SyncControllerInner {
    room: RoomHandle,
    room_name: String,
    mode_label: &'static str,
    connect_error: Option<String>,
    local_meta: StudioPeerMeta,
    /// Volatile in-memory bearer token supplied via Keychain or query string; NEVER persisted to
    /// `WorkspaceState`, `WorkspaceSnapshot`, `StateFile`, `Frame0File`, `NodeStore`, or logs.
    auth_token: Option<String>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    web_client: Option<nativeview_sync_web::BrowserSyncClient>,
}

impl Drop for SyncControllerInner {
    fn drop(&mut self) {
        scrub_opt_string(&mut self.auth_token);
    }
}

/// Overwrites `bytes` with zeros using volatile writes and a `SeqCst` compiler fence so LLVM
/// dead-store elimination cannot strip secret zeroing prior to deallocation.
fn scrub_bytes(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        // SAFETY: `b` is a valid, aligned, uniquely borrowed mutable reference to a `u8`.
        unsafe { core::ptr::write_volatile(b, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

/// Consumes `secret` and volatile-zeros its backing UTF-8 buffer before deallocation.
fn scrub_string(secret: String) {
    let mut bytes = secret.into_bytes();
    scrub_bytes(&mut bytes);
}

fn scrub_opt_string(slot: &mut Option<String>) {
    if let Some(secret) = slot.take() {
        scrub_string(secret);
    }
}

/// `Copy` context controller bridging Studio UI actions (`Go Offline` / `Reconnect` / `Sync Digest`)
/// to either a live `nativeview-sync-web` [`nativeview_sync_web::BrowserSyncClient`] or the local fallback room.
#[derive(Clone, Copy)]
pub struct StudioSyncController {
    inner: StoredValue<SyncControllerInner>,
}

impl PartialEq for StudioSyncController {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl StudioSyncController {
    /// Mounts the room runtime from either an injected [`RoomHandle`], an explicit
    /// [`StudioSyncConfig`], browser `?sync=` query parameters, or the local `InProcessRoom` fallback.
    pub fn mount_from_pending() -> Self {
        if let Some((room, local_meta, mode_label)) =
            PENDING_ROOM.with(|slot| slot.borrow_mut().take())
        {
            return Self {
                inner: StoredValue::new_in_scope(
                    ScopeId::ROOT,
                    SyncControllerInner {
                        room,
                        room_name: DEFAULT_STUDIO_ROOM_NAME.to_owned(),
                        mode_label,
                        connect_error: None,
                        local_meta,
                        auth_token: None,
                        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                        web_client: None,
                    },
                ),
            };
        }

        let cfg = PENDING_SYNC_CONFIG
            .with(|slot| slot.borrow_mut().take())
            .unwrap_or_else(StudioSyncConfig::from_browser_location);
        Self::mount_with_config(cfg)
    }

    pub fn mount_with_config(cfg: StudioSyncConfig) -> Self {
        let local_meta = StudioPeerMeta::new(cfg.peer_name.clone(), "board");
        let room_id = cfg.room_id();
        let initial_token = (!cfg.bearer_token.is_empty()).then(|| cfg.bearer_token.clone());

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if cfg.has_remote_endpoint() {
            let peer_raw = cfg.peer_id.unwrap_or_else(generate_browser_peer_id);
            let room = RoomHandle::local_client(room_id, PeerId::new(peer_raw));
            let ws_url = cfg.ws_url.clone().unwrap_or_default();
            let mut web_cfg = nativeview_sync_web::WebSyncConfig::new(ws_url)
                .with_bearer_token(cfg.bearer_token.clone())
                .with_client_name(format!("studio:{}", cfg.peer_name))
                .with_reconnect_backoff(150, 2_000);
            if let Some(wt_url) = cfg.wt_url.clone() {
                web_cfg = web_cfg.with_webtransport_url(wt_url);
            }
            if let Some(hash) = cfg.cert_hash {
                web_cfg = web_cfg.with_cert_hash(hash);
            }
            let mode_label = if cfg.wt_url.is_some() {
                "Live WT/WSS"
            } else {
                "Live WSS"
            };
            return match nativeview_sync_web::BrowserSyncClient::connect(web_cfg, room.clone()) {
                Ok(web_client) => Self {
                    inner: StoredValue::new_in_scope(
                        ScopeId::ROOT,
                        SyncControllerInner {
                            room,
                            room_name: cfg.room_name,
                            mode_label,
                            connect_error: None,
                            local_meta,
                            auth_token: initial_token,
                            web_client: Some(web_client),
                        },
                    ),
                },
                Err(err) => Self {
                    inner: StoredValue::new_in_scope(
                        ScopeId::ROOT,
                        SyncControllerInner {
                            room,
                            room_name: cfg.room_name,
                            mode_label: "Sync Error",
                            connect_error: Some(err.to_string()),
                            local_meta,
                            auth_token: initial_token,
                            web_client: None,
                        },
                    ),
                },
            };
        }

        let peer = PeerId::new(cfg.peer_id.unwrap_or(1));
        let room = RoomHandle::from_doc(
            room_id,
            SyncDoc::new(peer),
            PresenceTable::new(64, DEFAULT_PRESENCE_TTL_MS),
        );
        Self {
            inner: StoredValue::new_in_scope(
                ScopeId::ROOT,
                SyncControllerInner {
                    room,
                    room_name: cfg.room_name,
                    mode_label: "Local Room",
                    connect_error: None,
                    local_meta,
                    auth_token: initial_token,
                    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                    web_client: None,
                },
            ),
        }
    }

    pub fn room(&self) -> RoomHandle {
        self.inner.with(|g| g.room.clone())
    }

    pub fn room_name(&self) -> String {
        self.inner.with(|g| g.room_name.clone())
    }

    pub fn local_meta(&self) -> StudioPeerMeta {
        self.inner.with(|g| g.local_meta.clone())
    }

    pub fn connect_error(&self) -> Option<String> {
        self.inner.with(|g| g.connect_error.clone())
    }

    pub fn mode_label(&self) -> &'static str {
        self.inner.with(|guard| {
            if guard.connect_error.is_some() {
                return "Sync Error";
            }
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            if let Some(client) = guard.web_client.as_ref() {
                return match client.active_transport() {
                    Some(nativeview_sync_web::ActiveTransportKind::WebTransport) => "Live WT",
                    Some(nativeview_sync_web::ActiveTransportKind::WebSocket) => "Live WSS",
                    None if client.is_offline() => "Offline",
                    None => guard.mode_label,
                };
            }
            guard.mode_label
        })
    }

    pub fn is_live_network(&self) -> bool {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            self.inner.with(|g| g.web_client.is_some())
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            self.inner.with(|g| g.room.with_client(|_| ()).is_some())
        }
    }

    /// Resolves the single authoritative connection action for both UI rendering and click handling.
    pub fn connection_action(&self, room_status: RoomStatus) -> SyncConnectionAction {
        self.inner.with(|guard| {
            if guard.connect_error.is_some() {
                return SyncConnectionAction::Unavailable;
            }
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            if let Some(client) = guard.web_client.as_ref() {
                match client.phase() {
                    nativeview_sync_web::DriverPhase::Ready { .. } => {}
                    nativeview_sync_web::DriverPhase::Connecting { .. }
                    | nativeview_sync_web::DriverPhase::Handshaking { .. } => {
                        return SyncConnectionAction::Connecting;
                    }
                    nativeview_sync_web::DriverPhase::Disconnected
                    | nativeview_sync_web::DriverPhase::Reconnecting { .. } => {
                        return SyncConnectionAction::Reconnect;
                    }
                    nativeview_sync_web::DriverPhase::Closed => {
                        return SyncConnectionAction::Unavailable;
                    }
                }
            }
            match room_status {
                RoomStatus::Connected | RoomStatus::Syncing => SyncConnectionAction::GoOffline,
                RoomStatus::Offline | RoomStatus::Refused => SyncConnectionAction::Reconnect,
                RoomStatus::Connecting => SyncConnectionAction::Connecting,
            }
        })
    }

    /// Executes the resolved [`SyncConnectionAction`] without ever conflicting with UI state.
    pub fn perform_connection_action(&self, room_status: RoomStatus) {
        let action = self.connection_action(room_status);
        self.inner.with(|guard| {
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            if let Some(client) = guard.web_client.as_ref() {
                match action {
                    SyncConnectionAction::GoOffline => {
                        let _ = client.go_offline();
                    }
                    SyncConnectionAction::Reconnect => {
                        let _ = client.reconnect();
                    }
                    SyncConnectionAction::Connecting | SyncConnectionAction::Unavailable => {}
                }
                return;
            }
            match action {
                SyncConnectionAction::GoOffline => {
                    guard.room.set_in_process_status(RoomStatus::Offline);
                }
                SyncConnectionAction::Reconnect => {
                    guard.room.set_in_process_status(RoomStatus::Connected);
                }
                SyncConnectionAction::Connecting | SyncConnectionAction::Unavailable => {}
            }
        });
    }

    /// Triggers an immediate `SyncDigest` anti-entropy catch-up exchange on the active room.
    pub fn sync_digest_now(&self) {
        self.inner.with(|guard| {
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            if let Some(client) = guard.web_client.as_ref() {
                client.request_digest();
                return;
            }
            let _ = guard.room.with_client_mut(|c| c.enqueue_digest());
        });
    }

    /// Updates or clears the volatile in-memory sync bearer token (supplied from OS Keychain),
    /// scrubbing any previous token bytes before drop. Never persisted to workspace snapshots.
    pub fn set_auth_token(&self, token: Option<String>) {
        let _ = self.inner.try_write(|guard| {
            scrub_opt_string(&mut guard.auth_token);
            guard.auth_token = token.filter(|t| !t.is_empty());
        });
    }

    /// Returns `true` when an in-memory sync bearer token is currently loaded.
    pub fn has_auth_token(&self) -> bool {
        self.inner
            .try_with(|g| g.auth_token.is_some())
            .unwrap_or(false)
    }

    /// Returns the volatile in-memory sync bearer token byte length without exposing the secret.
    pub fn auth_token_len(&self) -> Option<usize> {
        self.inner
            .try_with(|g| g.auth_token.as_ref().map(String::len))
            .ok()
            .flatten()
    }

    /// Explicitly closes any active browser sync transport and scrubs in-memory auth tokens.
    pub fn close(&self) {
        let _ = self.inner.try_write(|guard| {
            scrub_opt_string(&mut guard.auth_token);
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            if let Some(client) = guard.web_client.as_ref() {
                client.close();
            }
        });
    }
}

/// Returns the mounted [`StudioSyncController`] from reactive context if present.
pub fn try_use_studio_sync() -> Option<StudioSyncController> {
    try_use_context::<StudioSyncController>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_parser_handles_wss_wt_token_peer_and_local_fallback() {
        let local = StudioSyncConfig::from_query_string("?app=studio&ws=off");
        assert!(!local.has_remote_endpoint());
        assert_eq!(local.room_id(), STUDIO_ROOM_ID);
        assert_eq!(local.peer_name, "Local Peer");

        let live = StudioSyncConfig::from_query_string(
            "?app=studio&sync=wss%3A%2F%2F127.0.0.1%3A9443%2Fwire&sync_token=tok-1&peer=Alice%20Dev&peer_id=42",
        );
        assert!(live.has_remote_endpoint());
        assert_eq!(live.ws_url.as_deref(), Some("wss://127.0.0.1:9443/wire"));
        assert_eq!(live.bearer_token, "tok-1");
        assert_eq!(live.peer_name, "Alice Dev");
        assert_eq!(live.peer_id, Some(42));
    }
}
