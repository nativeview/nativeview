//! Use this module to talk to an application server over `ws` or `wss`. The client sends ordinary WebSocket messages, with no NativeView handshake.
//!
//! Start `Client::connect(Options::new(url))` on a Tokio runtime. Wait for `Event::Opened` before sending. Use `text` with a String or `binary` with owned Bytes. Each incoming event contains a complete message, including messages sent across multiple frames. The native client transfers the binary buffer to the caller, which can return it to the writer.
//!
//! Set `authorization` or `origin` on the options to supply handshake headers on native platforms. Use TLS for credentials. On the Rust client, all resolved addresses must be public unless you explicitly enable `allow_loopback` for a local development server. Browsers own both headers and reject these overrides. The `nativeview-websocket-web` service uses the page's WebSocket API and receives binary data as ArrayBuffers.
//!
//! Set `retry` to opt into a finite number of retries after abnormal disconnects. The delay doubles up to `limit_ms` and is randomized between half and all of the current limit. A peer close ends the connection. Closing during a delay cancels further attempts. Messages are never replayed on another connection.
//!
//! Use close code 1000 or a code from 3000 through 4999. Close reasons can contain up to 123 UTF-8 bytes.
//!
//! The generated `WebSocketHybrid` service provides handles and events. Apple and Android also expose a standalone `Connection` for URLSession and OkHttp. Companion guests cannot open raw sockets.
pub mod spec;
pub use spec::{
    NV_MOD_WEB_SOCKET_SERVICE_ID, SocketOptions as Options, SocketRetry as Retry, WebSocketHybrid,
};

#[cfg(all(feature = "transport", not(target_arch = "wasm32")))]
mod native;
#[cfg(all(feature = "transport", not(target_arch = "wasm32")))]
pub use native::{Client, Event, Service};

impl Options {
    /// A single connection without extra headers.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            authorization: None,
            origin: None,
            allow_loopback: false,
            retry: None,
        }
    }

    /// Check the endpoint, cleartext credentials, and retry budget before dialing.
    pub fn validate(&self) -> Result<(), nativeview_abi::NvModStatus> {
        use nativeview_abi::NvModStatus::InvalidArg;
        let url = url::Url::parse(&self.url).map_err(|_| InvalidArg)?;
        if !matches!(url.scheme(), "ws" | "wss")
            || url.host().is_none()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || self
                .url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            || self.retry.as_ref().is_some_and(|r| {
                r.initial_ms == 0 || r.limit_ms < r.initial_ms || r.limit_ms > i32::MAX as u32
            })
        {
            return Err(InvalidArg);
        }
        let host = url.host_str().ok_or(InvalidArg)?.trim_matches(['[', ']']);
        let loopback = nativeview_http::is_loopback_host(host);
        if (loopback && !self.allow_loopback)
            || (self.authorization.is_some() && url.scheme() == "ws" && !loopback)
        {
            return Err(nativeview_abi::NvModStatus::PermissionDenied);
        }
        if let Ok(ip) = host.parse() {
            nativeview_http::validate_ip(host, ip, self.address_policy())
                .map_err(|_| nativeview_abi::NvModStatus::PermissionDenied)?;
        }
        Ok(())
    }

    fn address_policy(&self) -> nativeview_http::SsrfPolicy {
        if self.allow_loopback {
            nativeview_http::SsrfPolicy::AllowLoopback
        } else {
            nativeview_http::SsrfPolicy::BlockNonGlobal
        }
    }
}

impl Retry {
    /// Equal jitter in the upper half of the capped delay window. Attempt zero
    /// is the first retry. No multiplication can overflow even for huge budgets.
    pub fn delay(&self, attempt: u32, entropy: u32) -> Option<u32> {
        if attempt >= self.attempts || self.initial_ms == 0 || self.limit_ms < self.initial_ms {
            return None;
        }
        let ceiling = self
            .initial_ms
            .saturating_mul(1u32 << attempt.min(31))
            .min(self.limit_ms);
        let low = ceiling.div_ceil(2);
        Some(low + ((u64::from(ceiling - low) * u64::from(entropy)) / u64::from(u32::MAX)) as u32)
    }
}

/// Outgoing application close codes and UTF-8 byte limit common to all transports.
pub fn valid_close(code: u16, reason: &str) -> bool {
    (code == 1000 || (3000..=4999).contains(&code)) && reason.len() <= 123
}

/// Connect the generated clients to this worker through the host's runtime router.
#[must_use]
pub fn runtime_handle<T: WebSocketHybrid + Send + 'static>(
    service: T,
) -> nativeview_abi::RustServiceHandle {
    use crate::spec::{NV_MOD_WEB_SOCKET_SCHEMA_HASH, wire};
    use core::ffi::c_void;
    use nativeview_abi::{
        InterfaceId, NvAsyncBytesDone, RustServiceHandle, SurfaceToken, dispatch_rust_sync_wire,
    };
    use std::sync::{Arc, Mutex};
    const ID: InterfaceId = InterfaceId(NV_MOD_WEB_SOCKET_SERVICE_ID.0);
    unsafe extern "C" fn dispatch<T: WebSocketHybrid + Send + 'static>(
        ops: *const c_void,
        surface: SurfaceToken,
        request_id: u64,
        method: u32,
        req: *const u8,
        len: usize,
        done: NvAsyncBytesDone,
        context: *mut c_void,
    ) -> i32 {
        // SAFETY: RustServiceHandle owns the Mutex<T> addressed by ops.
        // The runtime supplies the request slice and callback for this synchronous invocation.
        unsafe {
            dispatch_rust_sync_wire::<Mutex<T>, _>(
                ops,
                surface,
                request_id,
                method,
                req,
                len,
                done,
                context,
                ID,
                NV_MOD_WEB_SOCKET_SCHEMA_HASH,
                |service, method, bytes, reply| {
                    let mut service = service.lock().unwrap_or_else(|e| e.into_inner());
                    wire::dispatch_web_socket_wire(&mut *service, method, bytes, reply)
                },
            )
        }
    }
    RustServiceHandle::new(
        ID,
        NV_MOD_WEB_SOCKET_SCHEMA_HASH,
        Arc::new(Mutex::new(service)),
        dispatch::<T>,
    )
}
