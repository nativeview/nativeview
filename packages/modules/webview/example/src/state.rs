//! Pure state model, URL safety presets, and formatting helpers for `WebViewShowcaseApp`.

use nativeview_webview::{
    is_safe_webview_url, WebViewCapabilities, WebViewNavigationState,
};

/// Selectable WebView navigation URL scenario exercising single-source URL validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebViewUrlPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    pub summary: &'static str,
}

/// Built-in URL scenarios spanning safe HTTPS, `about:blank`, and blocked schemes.
pub const WEBVIEW_URL_PRESETS: [WebViewUrlPreset; 4] = [
    WebViewUrlPreset {
        test_id: "preset-https",
        label: "Docs (https)",
        url: "https://nativeview.org/docs",
        summary: "Safe HTTPS URL allowed by single-source WebView URL policy.",
    },
    WebViewUrlPreset {
        test_id: "preset-about",
        label: "Blank (about:blank)",
        url: "about:blank",
        summary: "Safe built-in about:blank document accepted by every host.",
    },
    WebViewUrlPreset {
        test_id: "preset-js",
        label: "Blocked (javascript:)",
        url: "javascript:alert(1)",
        summary: "Rejected with InvalidArg and stripped from SSR/DOM <iframe> src.",
    },
    WebViewUrlPreset {
        test_id: "preset-file",
        label: "Blocked (file://)",
        url: "file:///etc/passwd",
        summary: "Local filesystem URL rejected with InvalidArg by URL allowlist.",
    },
];

/// Inline HTML document loaded via `DirectWebViewClient::load_html`.
pub const DEMO_INLINE_HTML: &str =
    "<!doctype html><html><body style=\"font-family:sans-serif;color:#e2e8f0;background:#111827;padding:12px;\">\
     <h3>NativeView Inline WebView</h3><p>Loaded via Direct-FFI load_html (srcdoc).</p></body></html>";

/// Validated base URL paired with [`DEMO_INLINE_HTML`].
pub const DEMO_HTML_BASE_URL: &str = "https://nativeview.org/sandbox";

/// JavaScript expression dispatched through async `DirectWebViewClient::evaluate_script`.
pub const DEMO_EVAL_SCRIPT: &str = "document.title";

/// Outbound message payload sent through `DirectWebViewClient::post_message`.
pub const DEMO_POST_MESSAGE: &str = "ping:webview-showcase";

/// Reactive snapshot rendered by `WebViewShowcaseApp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewShowcaseState {
    pub capabilities: Option<WebViewCapabilities>,
    pub session_id: u32,
    pub selected_preset: usize,
    pub scrollable: bool,
    pub allows_back_forward: bool,
    pub nav_state: Option<WebViewNavigationState>,
    pub current_url: String,
    pub last_eval_result: Option<String>,
    pub pending_eval_req: Option<u64>,
    pub posted_messages: u32,
    pub event_count: u32,
    pub last_event: String,
    pub last_op: String,
    pub last_error: Option<String>,
}

impl Default for WebViewShowcaseState {
    fn default() -> Self {
        Self {
            capabilities: None,
            session_id: 0,
            selected_preset: 0,
            scrollable: true,
            allows_back_forward: true,
            nav_state: None,
            current_url: String::new(),
            last_eval_result: None,
            pending_eval_req: None,
            posted_messages: 0,
            event_count: 0,
            last_event: "(none)".to_owned(),
            last_op: "Idle".to_owned(),
            last_error: None,
        }
    }
}

impl WebViewShowcaseState {
    /// Updates `last_op` and records an error string (unbound host or exact `NvModStatus`).
    pub fn record_error(&mut self, op: &str, err: impl Into<String>) {
        self.last_op = op.to_owned();
        self.last_error = Some(err.into());
    }

    /// Resets session-bound WebView UI state when the Direct-FFI host binds, rebinds, or unbinds.
    pub fn reset_webview_host_state(&mut self, clear_capabilities: bool) {
        if clear_capabilities {
            self.capabilities = None;
            self.last_op = "Unbound".to_owned();
        }
        self.session_id = 0;
        self.nav_state = None;
        self.current_url.clear();
        self.last_eval_result = None;
        self.pending_eval_req = None;
        self.posted_messages = 0;
        self.event_count = 0;
        self.last_event = "(none)".to_owned();
        self.last_error = None;
    }
}

/// Classifies `url` via the single-source `nativeview_webview::is_safe_webview_url` policy.
#[must_use]
pub fn webview_policy_badge_label(url: &str) -> &'static str {
    if is_safe_webview_url(url) {
        "Allowed URL"
    } else {
        "Blocked URL"
    }
}

/// Formats [`WebViewCapabilities`] for the inspector card.
#[must_use]
pub fn format_webview_capabilities(caps: Option<WebViewCapabilities>) -> String {
    match caps {
        Some(c) => format!(
            "Capabilities: supported={} | eval={} | postMsg={} | history={} | loadHtml={}",
            c.supported,
            c.supports_evaluate_script,
            c.supports_post_message,
            c.supports_history_query,
            c.supports_load_html
        ),
        None => "Capabilities: (not queried)".to_owned(),
    }
}

/// Formats [`WebViewNavigationState`] for the inspector card.
#[must_use]
pub fn format_webview_nav_state(nav: Option<WebViewNavigationState>) -> String {
    match nav {
        Some(n) => format!(
            "Nav: progress={}bps | back={} | fwd={} | loading={} | attached={}",
            n.progress_bps, n.can_go_back, n.can_go_forward, n.is_loading, n.attached
        ),
        None => "Nav: (no active session)".to_owned(),
    }
}
