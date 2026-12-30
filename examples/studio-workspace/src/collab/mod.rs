//! Shared `nativeview-sync` collaborative room schema, typed CBOR presence metadata, runtime transport
//! configuration (`?sync=<ws-or-wt-url>` on browser WASM with local `InProcessRoom` fallback),
//! and [`StudioSyncController`] for Aether Studio across all 3 tiers.

mod config;

pub use config::{StudioSyncConfig, demo_login_person, demo_login_token, parse_sha256_hex};

use core::cell::RefCell;

use nativeview_abi::xxh64;
use nativeview_reactive::{ScopeId, StoredValue, try_use_context};
use nativeview_sync::{
    DEFAULT_PRESENCE_TTL_MS, PeerId, PeerRole, People, Person, PresenceTable, RoomId, RoomStatus,
    SyncCounterKey, SyncDoc, SyncKey, SyncListKey,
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

/// What a Studio peer says about itself while it is online. Who it is, the server says
/// ([`nativeview_sync::Person`]).
#[derive(Debug, Clone, PartialEq, Eq, Default, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
pub struct StudioPeerMeta {
    #[n(0)]
    pub active_view: String,
}

nativeview_sync::impl_sync_value_cbor!(StudioPeerMeta);

impl StudioPeerMeta {
    pub fn new(active_view: impl Into<String>) -> Self {
        Self {
            active_view: active_view.into(),
        }
    }
}

/// Name and `Theme` tone index of a peer. All tabs of one person look the same.
pub fn peer_look(person: Option<&Person>, peer: PeerId) -> (String, u8) {
    match person {
        Some(person) => {
            let tone = color_index_for_label(person.id().as_str());
            (person.name().to_owned(), tone)
        }
        None => (format!("Peer {}", peer.0), (peer.0 % 5) as u8),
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

impl SyncControllerInner {
    fn new(room: RoomHandle, room_name: String, mode_label: &'static str, local_meta: StudioPeerMeta) -> Self {
        Self {
            room,
            room_name,
            mode_label,
            connect_error: None,
            local_meta,
            auth_token: None,
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            web_client: None,
        }
    }

    /// The room in this process, for people who work without a server.
    fn local(cfg: &StudioSyncConfig) -> Self {
        let room = RoomHandle::from_doc(
            cfg.room_id(),
            SyncDoc::new(PeerId::new(1)),
            PresenceTable::new(64, DEFAULT_PRESENCE_TTL_MS),
        );
        if let Ok(me) = Person::new("local", &cfg.peer_name) {
            room.set_in_process_people(me, PeerRole::CrdtPeer, People::default());
        }
        let mut local = Self::new(room, cfg.room_name.clone(), "Local Room", StudioPeerMeta::new("board"));
        local.auth_token = (!cfg.bearer_token.is_empty()).then(|| cfg.bearer_token.clone());
        local
    }

    /// Enters the room as a client of a server. Without random numbers nobody can be one: the local room stays,
    /// shown as offline, and [`Self::connect_error`] says why.
    #[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
    fn become_client(&mut self, room_id: RoomId, random: &dyn nativeview_sync::SyncRandom) -> bool {
        match RoomHandle::local_client(room_id, random) {
            Ok(room) => {
                self.room = room;
                true
            }
            Err(err) => {
                self.room.set_in_process_status(RoomStatus::Offline);
                self.connect_error = Some(err.to_string());
                false
            }
        }
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn connected(mut self, cfg: &StudioSyncConfig) -> Self {
        if !self.become_client(cfg.room_id(), &nativeview_sync_web::BrowserSyncRandom) {
            return self;
        }
        let mut web_cfg = nativeview_sync_web::WebSyncConfig::new(cfg.ws_url.clone().unwrap_or_default())
            .with_bearer_token(demo_login_token(&cfg.bearer_token, &cfg.peer_name))
            .with_client_name(format!("studio:{}", cfg.peer_name))
            .with_reconnect_backoff(150, 2_000);
        if let Some(wt_url) = cfg.wt_url.clone() {
            web_cfg = web_cfg.with_webtransport_url(wt_url);
        }
        if let Some(hash) = cfg.cert_hash {
            web_cfg = web_cfg.with_cert_hash(hash);
        }
        self.mode_label = if cfg.wt_url.is_some() { "Live WT/WSS" } else { "Live WSS" };
        match nativeview_sync_web::BrowserSyncClient::connect(web_cfg, self.room.clone()) {
            Ok(client) => self.web_client = Some(client),
            Err(err) => self.connect_error = Some(err.to_string()),
        }
        self
    }

    fn mount(self) -> StudioSyncController {
        StudioSyncController { inner: StoredValue::new_in_scope(ScopeId::ROOT, self) }
    }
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
            return SyncControllerInner::new(room, DEFAULT_STUDIO_ROOM_NAME.to_owned(), mode_label, local_meta)
                .mount();
        }

        let cfg = PENDING_SYNC_CONFIG
            .with(|slot| slot.borrow_mut().take())
            .unwrap_or_else(StudioSyncConfig::from_browser_location);
        Self::mount_with_config(&cfg)
    }

    pub fn mount_with_config(cfg: &StudioSyncConfig) -> Self {
        let room = SyncControllerInner::local(cfg);
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let room = if cfg.has_remote_endpoint() { room.connected(cfg) } else { room };
        room.mount()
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
    use nativeview_sync::SyncError;

    use super::*;

    struct Nothing;

    impl nativeview_sync::SyncRandom for Nothing {
        fn next_u64(&self) -> Result<u64, SyncError> {
            Err(SyncError::NoRandom)
        }
    }

    fn live() -> StudioSyncConfig {
        StudioSyncConfig::from_query_string("?sync=wss%3A%2F%2F127.0.0.1%3A9443%2Fwire&sync_token=tok-1&peer=Ann")
    }

    #[test]
    fn without_random_numbers_the_local_room_stays_offline_and_says_why() {
        let cfg = live();
        let mut room = SyncControllerInner::local(&cfg);
        assert_eq!(room.room.status(), RoomStatus::Connected);

        assert!(!room.become_client(cfg.room_id(), &Nothing));
        assert_eq!(room.room.status(), RoomStatus::Offline);
        assert!(room.room.with_client(|_| ()).is_none(), "still the local room");
        assert_eq!(room.connect_error, Some(SyncError::NoRandom.to_string()));
        assert_eq!(room.auth_token.as_deref(), Some("tok-1"));
    }

    #[test]
    fn a_client_replaces_the_local_room() {
        let cfg = live();
        let mut room = SyncControllerInner::local(&cfg);
        assert!(room.become_client(cfg.room_id(), &nativeview_sync::SystemSyncRandom));
        assert!(room.room.with_client(|_| ()).is_some());
        assert_eq!((room.connect_error.as_deref(), room.room_name.as_str()), (None, DEFAULT_STUDIO_ROOM_NAME));
    }
}
