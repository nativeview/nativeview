//! [`BrowserSyncClock`], [`BrowserSyncClient`] (`feature = "dioxus"`), and
//! [`ViewBrowserSyncClient`] (`feature = "view"`) bridging browser `WebSocket` / `WebTransport`,
//! `pagehide` / `visibilitychange`, and rAF/`setInterval` presence ticks directly into a
//! `RoomHandle`.

#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    any(feature = "dioxus", feature = "view")
))]
mod room_handle;
#[cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    any(feature = "dioxus", feature = "view")
))]
mod wasm_impl;

use crate::config::{BrowserCapabilities, WebSyncConfig, WebSyncError};

/// Wall-clock millisecond source for `nativeview-sync` / `nativeview-sync-dioxus` /
/// `nativeview-sync-view`: backed by `Date.now()` on `wasm32` and `SystemTime::UNIX_EPOCH` on native.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserSyncClock;

impl BrowserSyncClock {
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

#[cfg(feature = "dioxus")]
impl nativeview_sync_dioxus::SyncClock for BrowserSyncClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        self.wall_now_ms()
    }
}

#[cfg(feature = "view")]
impl nativeview_sync_view::SyncClock for BrowserSyncClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        self.wall_now_ms()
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

#[cfg(any(feature = "dioxus", feature = "view"))]
macro_rules! define_browser_sync_client {
    ($(#[$meta:meta])* $name:ident, $room_ty:path) => {
        $(#[$meta])*
        pub struct $name {
            room: $room_ty,
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            inner: std::rc::Rc<wasm_impl::BrowserSyncState<$room_ty>>,
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            outbound_token: u64,
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            _lifecycle: crate::js_transport::PageLifecycleGuard,
        }

        impl $name {
            /// Connects `room` (whose clock is automatically bound to [`BrowserSyncClock`]) to the
            /// configured WebTransport / WebSocket endpoint.
            pub fn connect(config: WebSyncConfig, room: $room_ty) -> Result<Self, WebSyncError> {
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

            #[inline]
            pub fn room(&self) -> &$room_ty {
                &self.room
            }

            /// Gracefully closes the browser session, flushing `LeaveRoom` + `PresenceOp::PeerLeft` + `Bye`.
            pub fn close(&self) {
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                {
                    wasm_impl::shutdown_inner(&self.inner);
                }
            }

            /// Manually pauses the live transport while keeping the local CRDT room writable.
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

            /// Resumes networking after [`Self::go_offline`] or an unexpected disconnect.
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
        impl Drop for $name {
            fn drop(&mut self) {
                self.room.clear_outbound_callback(self.outbound_token);
                wasm_impl::shutdown_inner(&self.inner);
            }
        }
    };
}

#[cfg(feature = "dioxus")]
define_browser_sync_client!(
    /// Live browser sync transport binding a [`WebSyncConfig`] and `nativeview-sync-dioxus` `RoomHandle`
    /// to `WebTransport` or binary `ArrayBuffer` `WebSocket` fallback.
    BrowserSyncClient,
    nativeview_sync_dioxus::RoomHandle
);

#[cfg(feature = "view")]
define_browser_sync_client!(
    /// Live browser sync transport binding a [`WebSyncConfig`] and `nativeview-sync-view` `RoomHandle`
    /// to `WebTransport` or binary `ArrayBuffer` `WebSocket` fallback.
    ViewBrowserSyncClient,
    nativeview_sync_view::RoomHandle
);
