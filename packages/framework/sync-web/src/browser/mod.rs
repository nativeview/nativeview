//! [`BrowserSyncClock`] and [`BrowserSyncClient`] bridging browser `WebSocket` / `WebTransport`,
//! `pagehide` / `visibilitychange`, and rAF/`setInterval` presence ticks directly into a
//! `RoomHandle`.

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod wasm_controls;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod wasm_impl;

use nativeview_sync::{RoomHandle, SyncError};

use crate::config::{BrowserCapabilities, WebSyncConfig, WebSyncError};

/// Wall-clock millisecond source for `nativeview-sync` / `nativeview-sync-view`: backed by `Date.now()` on `wasm32` and `SystemTime::UNIX_EPOCH` on native.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserSyncClock;

impl BrowserSyncClock {
    /// Creates a new [`BrowserSyncClock`] instance.
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    /// Wall-clock Unix epoch milliseconds (`Date.now()` on `wasm32-unknown-unknown`,
    /// `SystemTime::UNIX_EPOCH` on native/WASI).
    #[inline]
    pub fn wall_now_ms(&self) -> u64 {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            crate::js_transport::wall_now_ms()
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64)
        }
    }

    /// Monotonic timestamp in milliseconds (`performance.now()` on `wasm32-unknown-unknown`,
    /// monotonic `std::time::Instant` since process-first-use on native/WASI).
    #[inline]
    pub fn monotonic_now_ms(&self) -> u64 {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            crate::js_transport::mono_now_ms()
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            use std::sync::OnceLock;
            use std::time::Instant;
            static EPOCH: OnceLock<Instant> = OnceLock::new();
            let origin = *EPOCH.get_or_init(Instant::now);
            Instant::now().saturating_duration_since(origin).as_millis() as u64
        }
    }
}

impl nativeview_sync::SyncClock for BrowserSyncClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        self.wall_now_ms()
    }
}

/// Random numbers of the browser (`crypto.getRandomValues`), and of the operating system on native
/// targets, for [`nativeview_sync::SyncClient::new`] and [`RoomHandle::local_client`].
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserSyncRandom;

impl nativeview_sync::SyncRandom for BrowserSyncRandom {
    fn next_u64(&self) -> Result<u64, SyncError> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            let mut bytes = [0u8; 8];
            getrandom::fill(&mut bytes).map_err(|_| SyncError::NoRandom)?;
            Ok(u64::from_le_bytes(bytes))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            nativeview_sync::SystemSyncRandom.next_u64()
        }
        #[cfg(all(target_arch = "wasm32", not(target_os = "unknown")))]
        {
            Err(SyncError::NoRandom)
        }
    }
}

/// Detects available browser transport capabilities (`WebSocket` + `WebTransport` datagrams on
/// `wasm32-unknown-unknown`; `BrowserCapabilities::default()` on non-browser targets).
#[inline]
pub fn detect_browser_capabilities() -> BrowserCapabilities {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        crate::js_transport::detect_wasm_capabilities()
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        BrowserCapabilities::default()
    }
}

/// Live browser sync transport binding a [`WebSyncConfig`] and [`RoomHandle`] to `WebTransport` or
/// binary `ArrayBuffer` `WebSocket` fallback.
pub struct BrowserSyncClient {
    room: RoomHandle,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    inner: std::rc::Rc<wasm_impl::BrowserSyncState>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    outbound_token: u64,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    _lifecycle: crate::js_transport::PageLifecycleGuard,
}

impl BrowserSyncClient {
    /// Connects `room` (whose clock is automatically bound to [`BrowserSyncClock`]) to the
    /// configured WebTransport / WebSocket endpoint.
    pub fn connect(config: WebSyncConfig, room: RoomHandle) -> Result<Self, WebSyncError> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            let (inner, outbound_token, _lifecycle) =
                wasm_impl::connect_browser(config, room.clone())?;
            Ok(Self {
                room,
                inner,
                outbound_token,
                _lifecycle,
            })
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let _ = (config, room);
            Err(WebSyncError::Transport(
                "BrowserSyncClient::connect requires a wasm32-unknown-unknown browser target; use WebSyncDriver or RoomDriverAdapter on native".to_owned(),
            ))
        }
    }

    /// Returns a reference to the [`RoomHandle`] driven by this browser client.
    #[inline]
    pub fn room(&self) -> &RoomHandle {
        &self.room
    }

    /// Gracefully closes the browser session, flushing `LeaveRoom` + `PresenceOp::PeerLeft` + `Bye`.
    pub fn close(&self) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::shutdown_inner(&self.inner);
        }
    }

    /// Manually pauses the live transport while keeping the local CRDT room writable.
    pub fn go_offline(&self) -> bool {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::go_offline_inner(&self.inner)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            false
        }
    }

    /// Rotates the single-use `Sec-WebSocket-Protocol` upgrade ticket used on the next WebSocket
    /// reconnect without recreating this [`BrowserSyncClient`].
    pub fn set_upgrade_ticket(&self, ticket: impl Into<String>) -> Result<(), WebSyncError> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::set_upgrade_ticket_inner(&self.inner, ticket)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let _ = ticket;
            Err(WebSyncError::Transport(
                "BrowserSyncClient::set_upgrade_ticket requires wasm32-unknown-unknown".to_owned(),
            ))
        }
    }

    /// Resumes networking after [`Self::go_offline`] or an unexpected disconnect.
    pub fn reconnect(&self) -> Result<(), WebSyncError> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::reconnect_inner(&self.inner)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            Err(WebSyncError::Transport(
                "BrowserSyncClient::reconnect requires wasm32-unknown-unknown".to_owned(),
            ))
        }
    }

    /// Returns `true` while the browser transport is manually offline or closed.
    pub fn is_offline(&self) -> bool {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::is_offline_inner(&self.inner)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            true
        }
    }

    /// Returns the current sans-I/O [`crate::DriverPhase`] of the underlying driver.
    pub fn phase(&self) -> crate::DriverPhase {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::phase_inner(&self.inner)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            crate::DriverPhase::Closed
        }
    }

    /// Returns the currently active browser transport kind when connected or connecting.
    pub fn active_transport(&self) -> Option<crate::config::ActiveTransportKind> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::active_transport_inner(&self.inner)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            None
        }
    }

    /// Triggers an immediate `SyncDigest` anti-entropy catch-up round if connected.
    pub fn request_digest(&self) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_controls::request_digest_inner(&self.inner);
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Drop for BrowserSyncClient {
    fn drop(&mut self) {
        self.room.clear_outbound_callback(self.outbound_token);
        wasm_controls::shutdown_inner(&self.inner);
    }
}
