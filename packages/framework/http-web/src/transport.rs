//! Browser [`FetchTransport`], [`BrowserClock`], and [`LifecycleGuard`] (`visibilitychange`,
//! `focus`, `online`).

use nativeview_query::Clock;
use nativeview_rpc::{BoxFuture, RawCall, RawReply, Transport, TransportError};

use crate::config::FetchConfig;

/// Minimal-WASM browser `fetch` RPC transport (`POST`, `application/cbor`, `redirect: "manual"`
/// rejecting opaque redirects deterministically, streaming `ReadableStream` response cap,
/// `AbortController` timeout + abort-on-drop).
///
/// # Examples
///
/// ```rust
/// use nativeview_http_web::{FetchConfig, FetchTransport};
///
/// let transport = FetchTransport::with_config(FetchConfig::same_origin().with_timeout_ms(5_000));
/// assert_eq!(transport.config().timeout_ms, 5_000);
/// ```
#[derive(Debug, Clone)]
pub struct FetchTransport {
    config: FetchConfig,
}

impl FetchTransport {
    /// Creates a relative same-origin `FetchTransport` (`POST /rpc/<Procedure::NAME>`,
    /// `credentials: "same-origin"`).
    #[inline]
    pub fn same_origin() -> Self {
        Self {
            config: FetchConfig::same_origin(),
        }
    }

    /// Creates a `FetchTransport` using the supplied [`FetchConfig`].
    #[inline]
    pub fn with_config(config: FetchConfig) -> Self {
        Self { config }
    }

    /// Returns a reference to the active [`FetchConfig`].
    #[inline]
    pub fn config(&self) -> &FetchConfig {
        &self.config
    }
}

impl Default for FetchTransport {
    fn default() -> Self {
        Self::same_origin()
    }
}

impl Transport for FetchTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
        {
            Box::pin(async move {
                let use_get = self.config.should_use_get(req.effect, req.body.len());
                let (method, cache_mode, url, body_slice): (&str, &str, String, &[u8]) = if use_get {
                    (
                        "GET",
                        self.config.query_cache_mode.as_js_str(),
                        self.config.build_get_url(req.name, &req.body),
                        &[],
                    )
                } else {
                    ("POST", "no-store", self.config.build_url(req.name), &req.body)
                };
                let auth = self.config.auth_header().unwrap_or("");
                crate::js_fetch::execute_js_fetch(
                    method,
                    cache_mode,
                    &url,
                    body_slice,
                    req.content_type,
                    self.config.credentials.as_js_str(),
                    auth,
                    self.config.timeout_ms,
                    self.config.max_response_bytes,
                )
                .await
            })
        }

        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom")))]
        {
            let _ = req;
            Box::pin(async {
                Err(TransportError::config(
                    "FetchTransport is only available on wasm32 browser targets with `web-dom`",
                ))
            })
        }
    }
}

/// Monotonic browser clock backed by `performance.now()` on `wasm32` (and `SystemClock` on native).
///
/// # Examples
///
/// ```rust
/// use nativeview_http_web::BrowserClock;
/// use nativeview_query::Clock;
///
/// let clock = BrowserClock::new();
/// let t0 = clock.now_ms();
/// let t1 = clock.now_ms();
/// assert!(t1 >= t0);
/// ```
#[derive(Debug, Default)]
pub struct BrowserClock {
    #[cfg(not(target_arch = "wasm32"))]
    inner: nativeview_query::SystemClock,
}

impl BrowserClock {
    /// Creates a new monotonic browser clock.
    #[inline]
    pub fn new() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            inner: nativeview_query::SystemClock::new(),
        }
    }
}

impl Clock for BrowserClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
        {
            crate::js_fetch::perf_now_ms()
        }
        #[cfg(all(
            target_arch = "wasm32",
            not(all(not(target_os = "wasi"), feature = "web-dom"))
        ))]
        {
            0
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.now_ms()
        }
    }
}

/// Wall-clock epoch millisecond [`Clock`] backed by `Date.now()` on `wasm32` (and
/// [`nativeview_query::WallClock`] on native).
///
/// Recommended for offline query persistence (`WebStoragePersister`) and multi-tab sync
/// (`WebBroadcastTransport`) so timestamps stay comparable across page reloads and sibling tabs.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrowserWallClock;

impl BrowserWallClock {
    /// Creates a new Unix-epoch wall clock.
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

impl Clock for BrowserWallClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
        {
            let ms = js_sys::Date::now();
            if ms.is_finite() && ms > 0.0 {
                ms as u64
            } else {
                0
            }
        }
        #[cfg(all(
            target_arch = "wasm32",
            not(all(not(target_os = "wasi"), feature = "web-dom"))
        ))]
        {
            0
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            nativeview_query::WallClock::new().now_ms()
        }
    }
}

/// RAII guard detaching browser `visibilitychange`, `focus`, `online`, and `offline` listeners
/// on drop.
pub struct LifecycleGuard {
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
    pub(crate) _inner: crate::js_fetch::JsLifecycleInner,
}

impl LifecycleGuard {
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
    pub(crate) fn from_js(inner: crate::js_fetch::JsLifecycleInner) -> Self {
        Self { _inner: inner }
    }

    #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom")))]
    pub(crate) fn inert() -> Self {
        Self {}
    }
}

/// Attaches browser focus (`visibilitychange` + `focus`) and `online` listeners, invoking
/// `on_focus` and `on_online` until the returned [`LifecycleGuard`] is dropped.
///
/// On non-`wasm32` targets this returns an inert guard so callers can compile shared setup code
/// unconditionally.
///
/// # Examples
///
/// ```rust
/// use nativeview_http_web::attach_browser_lifecycle;
///
/// let _guard = attach_browser_lifecycle(|| {}, || {});
/// ```
pub fn attach_browser_lifecycle(
    on_focus: impl FnMut() + 'static,
    on_online: impl FnMut() + 'static,
) -> LifecycleGuard {
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
    {
        LifecycleGuard {
            _inner: crate::js_fetch::attach_js_lifecycle(Box::new(on_focus), Box::new(on_online)),
        }
    }
    #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom")))]
    {
        let _ = (on_focus, on_online);
        LifecycleGuard {}
    }
}
