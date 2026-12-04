#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "webview")]
pub mod ffi {
    /// 8-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct WebViewCapabilities {
        #[offset(0)]
        pub supported: bool,
        #[offset(1)]
        pub supports_evaluate_script: bool,
        #[offset(2)]
        pub supports_post_message: bool,
        #[offset(3)]
        pub supports_history_query: bool,
        #[offset(4)]
        pub supports_load_html: bool,
        #[offset(5)]
        pub reserved0: u8,
        #[offset(6)]
        pub reserved1: u8,
        #[offset(7)]
        pub reserved2: u8,
    }

    /// 8-byte C-ABI POD navigation & mount state snapshot (zero heap allocation).
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct WebViewNavigationState {
        #[offset(0)]
        pub progress_bps: u32,
        #[offset(4)]
        pub can_go_back: bool,
        #[offset(5)]
        pub can_go_forward: bool,
        #[offset(6)]
        pub is_loading: bool,
        #[offset(7)]
        pub attached: bool,
    }

    /// Initial session configuration for [`WebViewSpec::create_session`].
    #[nv_hybrid_struct]
    pub struct WebViewConfig {
        pub initial_url: String,
        pub allows_back_forward: bool,
        pub javascript_enabled: bool,
        pub user_agent: Option<String>,
    }

    /// Cross-platform embedded WebView control-plane service (`interface_id = 0x001B`).
    #[nv_hybrid_module(
        name = "WebView",
        binding = "direct",
        impl = "host",
        interface_id = 0x001B,
        surface_scoped = true
    )]
    pub trait WebViewSpec {
        /// Returns the host's native WebView capability flags (8-byte POD, 0-alloc).
        fn capabilities(&self) -> Result<WebViewCapabilities, NvModStatus>;
        /// Synchronously creates a surface-owned WebView session and returns its non-zero `session_id`.
        fn create_session(&self, config: WebViewConfig) -> Result<u32, NvModStatus>;
        /// Closes and releases a WebView session owned by the caller.
        fn close_session(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Navigates `session_id` to a validated safe URL (`https://`, `http://`, or `about:blank`).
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
        /// Toggles back/forward gesture & history navigation policy for `session_id` (POD, 0-alloc).
        fn set_allows_back_forward(&self, session_id: u32, enabled: bool) -> Result<(), NvModStatus>;
        /// Queries the current navigation and mount-attachment state of `session_id` (8-byte POD, 0-alloc).
        fn navigation_state(&self, session_id: u32) -> Result<WebViewNavigationState, NvModStatus>;
        /// Queries the current URL of `session_id`.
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
