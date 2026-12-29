//! Browser `wasm32` leaf for `nativeview-http` implementing [`nativeview_http::HttpAsyncBackend`]
//! over `globalThis.fetch` via a zero-`web-sys` `wasm_bindgen` bridge.

pub mod driver;
#[cfg(target_arch = "wasm32")]
mod js;

pub use driver::{BrowserHttpBackend, FetchDriver, MockFetchDriver, validate_browser_request};
#[cfg(target_arch = "wasm32")]
pub use js::BrowserFetchDriver;

use nativeview_http::{HttpAsyncBackend, HttpDoneFn, HttpRequest, SchemePolicy};

/// Browser HTTP backend: uses `globalThis.fetch` on `wasm32` and an in-memory
/// [`MockFetchDriver`] on native targets so host tests exercise the exact validation path.
#[cfg(target_arch = "wasm32")]
pub struct BrowserHttpClient {
    inner: BrowserHttpBackend<BrowserFetchDriver>,
}

/// Browser HTTP backend: uses `globalThis.fetch` on `wasm32` and an in-memory
/// [`MockFetchDriver`] on native targets so host tests exercise the exact validation path.
#[cfg(not(target_arch = "wasm32"))]
pub struct BrowserHttpClient {
    inner: BrowserHttpBackend<MockFetchDriver>,
}

impl Default for BrowserHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserHttpClient {
    /// Creates a new [`BrowserHttpClient`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_scheme_policy(SchemePolicy::HttpAndHttps)
    }

    /// Enforce this scheme policy before dispatch and on all redirect targets.
    #[must_use]
    pub fn with_scheme_policy(scheme_policy: SchemePolicy) -> Self {
        #[cfg(target_arch = "wasm32")]
        let inner = BrowserHttpBackend::with_driver(BrowserFetchDriver);
        #[cfg(not(target_arch = "wasm32"))]
        let inner = BrowserHttpBackend::with_driver(MockFetchDriver::new());
        Self {
            inner: inner.with_scheme_policy(scheme_policy),
        }
    }

    /// Returns a reference to the native test mock driver (non-`wasm32` only).
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn mock_driver(&self) -> &MockFetchDriver {
        self.inner.driver()
    }
}

impl HttpAsyncBackend for BrowserHttpClient {
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        self.inner.send(req, on_done)
    }

    fn cancel(&self, request_id: u64) {
        self.inner.cancel(request_id);
    }
}
