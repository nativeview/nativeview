#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "web_auth")]
pub mod ffi {
    /// Final outcome of a browser-based web authentication session.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum WebAuthOutcome {
        /// The identity provider redirected back to the callback URL.
        Completed = 1,
        /// The user dismissed the browser session or the app cancelled it.
        Cancelled = 2,
    }

    /// Request parameters for starting a browser-based OAuth / OIDC authentication session.
    #[nv_hybrid_struct]
    pub struct WebAuthRequest {
        /// Authorization URL (`https://...` or loopback `http://127.0.0.1` / `http://[::1]` / `http://localhost`).
        pub url: String,
        /// Expected callback URI scheme (RFC 3986, e.g. `"myapp"` or `"http"` for RFC 8252 loopback).
        pub callback_scheme: String,
        /// When `true`, requests an ephemeral/private browser session that does not share persistent cookies.
        pub ephemeral_session: bool,
    }

    /// Result returned when an authentication session completes or is cancelled.
    #[nv_hybrid_struct]
    pub struct WebAuthResult {
        /// Whether authentication completed with a callback URL or was cancelled.
        pub outcome: WebAuthOutcome,
        /// Full redirect callback URL delivered by the identity provider when `outcome == Completed`.
        pub callback_url: Option<String>,
    }

    /// Cross-platform browser OAuth / SSO authentication host capability (`interface_id = 0x001F`).
    ///
    /// At most one authentication session may be active per host at a time; starting a second
    /// concurrent `authenticate` call while one is in-flight fails with `NvModStatus::InvalidArg`.
    #[nv_hybrid_module(
        name = "WebAuth",
        binding = "direct",
        impl = "host",
        interface_id = 0x001F,
        contract = "crate::WebAuthRules"
    )]
    pub trait WebAuthSpec {
        /// Reports whether the current platform/runtime can present an interactive web auth session.
        fn can_authenticate(&self) -> Result<bool, NvModStatus>;
        /// Presents an interactive system browser / popup session and waits for the redirect callback.
        async fn authenticate(&self, request: WebAuthRequest) -> Result<WebAuthResult, NvModStatus>;
        /// Cancels the currently active web authentication session, if any.
        fn cancel_session(&self) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
