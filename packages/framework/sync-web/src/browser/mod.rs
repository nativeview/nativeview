//! [`BrowserSyncClock`] and [`BrowserSyncClient`] bridging browser `WebSocket` / `WebTransport`,
//! `pagehide` / `visibilitychange`, and rAF/`setInterval` presence ticks directly into
//! `nativeview-sync-dioxus`'s [`RoomHandle`].

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod wasm_impl;

use nativeview_sync_dioxus::{RoomHandle, SyncClock};

use crate::config::{BrowserCapabilities, WebSyncConfig, WebSyncError};

/// Wall-clock millisecond source for `nativeview-sync` / `nativeview-sync-dioxus`: backed by `Date.now()` on
/// `wasm32` (for HLC drift compatibility across peers) and `SystemSyncClock` on native.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserSyncClock;

impl BrowserSyncClock {
    #[inline]
    pub const fn new() -> Self {
        Self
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

impl SyncClock for BrowserSyncClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            crate::js_transport::wall_now_ms()
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            nativeview_sync_dioxus::SystemSyncClock.now_ms()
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

/// Live browser sync transport binding a [`WebSyncConfig`] and [`RoomHandle`] to `WebTransport`
/// (preferred with RFC 9221 datagrams) or binary `ArrayBuffer` `WebSocket` fallback, with clean
/// RAII `Drop` teardown of sockets, `pagehide`/`visibilitychange` listeners, outbound wake hooks,
/// and presence timers.
pub struct BrowserSyncClient {
    room: RoomHandle,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    inner: std::rc::Rc<core::cell::RefCell<wasm_impl::BrowserSyncInner>>,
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
            wasm_impl::connect_browser(config, room)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let _ = (config, room);
            Err(WebSyncError::Transport(
                "BrowserSyncClient::connect requires a wasm32-unknown-unknown browser target; use WebSyncDriver or RoomDriverAdapter on native".to_owned(),
            ))
        }
    }

    #[inline]
    pub fn room(&self) -> &RoomHandle {
        &self.room
    }

    /// Gracefully closes the browser session, flushing `LeaveRoom` + `PresenceOp::PeerLeft` + `Bye`.
    pub fn close(&self) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_impl::shutdown_inner(&self.inner);
        }
    }

    /// Manually pauses the live transport (simulating offline / network partition) while keeping
    /// the local CRDT room writable for later `SyncDigest` anti-entropy catch-up on [`Self::reconnect`].
    pub fn go_offline(&self) -> bool {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_impl::go_offline_inner(&self.inner)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            false
        }
    }

    /// Resumes networking after [`Self::go_offline`] or an unexpected disconnect, immediately
    /// opening a fresh WebTransport / WebSocket connection and running `SyncDigest` catch-up.
    pub fn reconnect(&self) -> Result<(), WebSyncError> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            wasm_impl::reconnect_inner(&self.inner)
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
            wasm_impl::is_offline_inner(&self.inner)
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
            wasm_impl::phase_inner(&self.inner)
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
            wasm_impl::active_transport_inner(&self.inner)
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
            wasm_impl::request_digest_inner(&self.inner);
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Drop for BrowserSyncClient {
    fn drop(&mut self) {
        self.room.clear_outbound_callback(self.outbound_token);
        wasm_impl::shutdown_inner(&self.inner);
    }
}
