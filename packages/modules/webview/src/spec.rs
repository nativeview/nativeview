#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "webview")]
pub mod ffi {
    /// Which WebView features the current platform supports. Returned by `capabilities`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct WebViewCapabilities {
        /// `true` if the platform can show embedded web content at all; `false` means every
        /// other flag is meaningless.
        #[offset(0)]
        pub supported: bool,
        /// `true` if `evaluate_script` can run JavaScript in the page.
        #[offset(1)]
        pub supports_evaluate_script: bool,
        /// `true` if `post_message` can send messages into the page.
        #[offset(2)]
        pub supports_post_message: bool,
        /// `true` if `navigation_state` reports `can_go_back` and `can_go_forward`.
        #[offset(3)]
        pub supports_history_query: bool,
        /// `true` if `load_html` can show HTML strings.
        #[offset(4)]
        pub supports_load_html: bool,
        /// Reserved; always `0`.
        #[offset(5)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(6)]
        pub reserved1: u8,
        /// Reserved; always `0`.
        #[offset(7)]
        pub reserved2: u8,
    }

    /// A snapshot of a session's page loading and history state. Returned by `navigation_state`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct WebViewNavigationState {
        /// Page load progress in hundredths of a percent: `0` is nothing loaded, `10_000` is
        /// fully loaded, e.g. `4_500` (45%).
        #[offset(0)]
        pub progress_bps: u32,
        /// `true` if `go_back` has an earlier page to return to.
        #[offset(4)]
        pub can_go_back: bool,
        /// `true` if `go_forward` has a later page to move to.
        #[offset(5)]
        pub can_go_forward: bool,
        /// `true` while a page is still loading.
        #[offset(6)]
        pub is_loading: bool,
        /// `true` if the session's view is currently shown in the app's window.
        #[offset(7)]
        pub attached: bool,
    }

    /// Initial session configuration for [`WebViewSpec::create_session`].
    #[nv_hybrid_struct]
    pub struct WebViewConfig {
        /// Page to open when the session is created, e.g. `"https://example.com"`. Only
        /// `https://`, `http://`, `about:blank`, and `""` are accepted; `""` opens a blank page
        /// (reported as `about:blank` on C++ hosts, as an empty URL on Apple).
        pub initial_url: String,
        /// `true` lets the user move through history (for example with swipe gestures);
        /// `false` disables it, and `can_go_back` / `can_go_forward` then report `false`.
        /// Change later with `set_allows_back_forward`.
        pub allows_back_forward: bool,
        /// `true` runs JavaScript in loaded pages; `false` blocks page scripts.
        pub javascript_enabled: bool,
        /// Custom `User-Agent` header, e.g. `Some("MyApp/1.2".into())`. `None` or an empty
        /// string uses the platform default.
        pub user_agent: Option<String>,
        /// Optional origin/app storage and cookie partition identifier (`1..=128` ASCII
        /// `[A-Za-z0-9._-]`, no `"."` or `".."`). When `Some(id)` and `ephemeral == false`,
        /// isolates persistent cookies, cache, and web storage under `id`. When `None` and
        /// `ephemeral == false`, uses the platform default store.
        pub data_partition: Option<String>,
        /// When `true`, forces an in-memory / non-persistent cookie, cache, and web-storage
        /// store isolated from the default store and all other partitions.
        pub ephemeral: bool,
    }

    /// Shows web pages inside the app and lets the app control them and exchange messages.
    #[nv_hybrid_module(
        name = "WebView",
        binding = "direct",
        impl = "host",
        interface_id = 0x001B,
        surface_scoped = true
    )]
    pub trait WebViewSpec {
        /// Returns which WebView features this platform supports. Check it before relying on
        /// optional calls such as `evaluate_script`.
        fn capabilities(&self) -> Result<WebViewCapabilities, NvModStatus>;
        /// Creates a WebView session and returns its `session_id` (never `0`, e.g. `1`). Pass the
        /// id to every other call; release it with `close_session`.
        fn create_session(&self, config: WebViewConfig) -> Result<u32, NvModStatus>;
        /// Closes and releases a WebView session owned by the caller.
        fn close_session(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Navigates `session_id` to `url`. Only `https://`, `http://` and `about:blank` are
        /// accepted; other URLs return an error.
        fn navigate(&self, session_id: u32, url: String) -> Result<(), NvModStatus>;
        /// Loads inline HTML into `session_id` with an optional validated `base_url`.
        fn load_html(
            &self,
            session_id: u32,
            html: String,
            base_url: Option<String>,
        ) -> Result<(), NvModStatus>;
        /// Reloads the current page in `session_id`.
        fn reload(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Stops any in-flight navigation or load in `session_id`.
        fn stop_loading(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Navigates back in `session_id`'s history stack when allowed.
        fn go_back(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Navigates forward in `session_id`'s history stack when allowed.
        fn go_forward(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Turns user back/forward navigation on (`true`) or off (`false`) for `session_id`.
        fn set_allows_back_forward(&self, session_id: u32, enabled: bool) -> Result<(), NvModStatus>;
        /// Returns the load progress, history availability and window attachment of `session_id`.
        fn navigation_state(&self, session_id: u32) -> Result<WebViewNavigationState, NvModStatus>;
        /// Returns the URL currently shown in `session_id`, e.g. `"https://example.com/"`.
        fn current_url(&self, session_id: u32) -> Result<String, NvModStatus>;
        /// Posts a UTF-8 message into the hosted document in `session_id`.
        fn post_message(&self, session_id: u32, message: String) -> Result<(), NvModStatus>;
        /// Evaluates JavaScript asynchronously in `session_id` and returns its stringified result.
        async fn evaluate_script(&self, session_id: u32, script: String) -> Result<String, NvModStatus>;

        /// Fired when a provisional navigation starts for `session_id`.
        #[event]
        fn load_start(&self, session_id: u32, url: String);
        /// Fired when a navigation finishes for `session_id`.
        #[event]
        fn load_end(
            &self,
            session_id: u32,
            url: String,
            can_go_back: bool,
            can_go_forward: bool,
        );
        /// Fired when a navigation or runtime error occurs for `session_id`.
        #[event]
        fn error(&self, session_id: u32, code: i32, message: String);
        /// Fired when the hosted page posts a bounded script message back to the app.
        #[event]
        fn message(&self, session_id: u32, body: String);
    }
}
pub use ffi::*;
