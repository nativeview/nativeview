//! Configuration presets and UI state snapshot for the WebAuth showcase.

use nativeview_web_auth::{extract_query_param, WebAuthOutcome, WebAuthRequest};

/// Selectable authorization URL preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthUrlPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    pub suggested_scheme: &'static str,
}

/// Four presets spanning HTTPS OAuth, RFC 8252 loopback, auto-cancel demo, and invalid URL rejection.
pub const AUTH_URL_PRESETS: [AuthUrlPreset; 4] = [
    AuthUrlPreset {
        test_id: "preset-url-https",
        label: "HTTPS OAuth",
        url: "https://accounts.example.com/oauth2/authorize?client_id=nv-showcase&response_type=code&state=nv-state-1",
        suggested_scheme: "nvauth",
    },
    AuthUrlPreset {
        test_id: "preset-url-loopback",
        label: "Loopback (RFC 8252)",
        url: "http://127.0.0.1:8080/callback.html?auto=approve&state=nv-loopback-1",
        suggested_scheme: "http",
    },
    AuthUrlPreset {
        test_id: "preset-url-cancel",
        label: "Popup Cancel Demo",
        url: "http://127.0.0.1:8080/callback.html?auto=cancel&state=nv-cancel-1",
        suggested_scheme: "http",
    },
    AuthUrlPreset {
        test_id: "preset-url-invalid",
        label: "Invalid URL (Reject)",
        url: "javascript:alert(1)",
        suggested_scheme: "nvauth",
    },
];

/// Selectable callback URI scheme preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemePreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub scheme: &'static str,
}

/// Four callback scheme presets covering custom app schemes, RFC 8252 http/https, and denylist test.
pub const SCHEME_PRESETS: [SchemePreset; 4] = [
    SchemePreset {
        test_id: "preset-scheme-nvauth",
        label: "nvauth",
        scheme: "nvauth",
    },
    SchemePreset {
        test_id: "preset-scheme-http",
        label: "http",
        scheme: "http",
    },
    SchemePreset {
        test_id: "preset-scheme-https",
        label: "https",
        scheme: "https",
    },
    SchemePreset {
        test_id: "preset-scheme-invalid",
        label: "javascript (Reject)",
        scheme: "javascript",
    },
];

/// Current lifecycle phase of the interactive authentication flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPhase {
    Idle,
    Pending,
    Completed,
    Cancelled,
    Error,
}

/// Resolves the default page-origin callback URL when running in a browser (`wasm32`).
#[must_use]
pub fn default_browser_auth_url(auto_mode: &str) -> String {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        if let Some(origin) = web_sys::window()
            .and_then(|w| w.location().origin().ok())
            .filter(|o| o.starts_with("http://") || o.starts_with("https://"))
        {
            return format!("{origin}/callback.html?auto={auto_mode}&state=nv-web-demo");
        }
    }
    let _ = auto_mode;
    AUTH_URL_PRESETS[0].url.to_owned()
}

/// Live UI state snapshot for the WebAuth showcase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAuthSnapshot {
    pub dark_mode: bool,
    pub can_authenticate: Option<bool>,
    pub auth_url: String,
    pub callback_scheme: String,
    pub ephemeral_session: bool,
    pub phase: SessionPhase,
    pub last_outcome: Option<WebAuthOutcome>,
    pub callback_url: Option<String>,
    pub last_error: Option<String>,
    pub last_op: String,
    pub attempt_count: u32,
}

impl Default for WebAuthSnapshot {
    fn default() -> Self {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        let (auth_url, callback_scheme) = (default_browser_auth_url("approve"), "http".to_owned());
        #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
        let (auth_url, callback_scheme) = (
            AUTH_URL_PRESETS[0].url.to_owned(),
            AUTH_URL_PRESETS[0].suggested_scheme.to_owned(),
        );
        Self {
            dark_mode: true,
            can_authenticate: None,
            auth_url,
            callback_scheme,
            ephemeral_session: true,
            phase: SessionPhase::Idle,
            last_outcome: None,
            callback_url: None,
            last_error: None,
            last_op: "Ready".to_owned(),
            attempt_count: 0,
        }
    }
}

impl WebAuthSnapshot {
    /// Constructs a [`WebAuthRequest`] from the current showcase settings.
    #[must_use]
    pub fn to_request(&self) -> WebAuthRequest {
        WebAuthRequest::new(self.auth_url.clone(), self.callback_scheme.clone())
            .with_ephemeral_session(self.ephemeral_session)
    }

    /// Human-readable availability badge text.
    #[must_use]
    pub fn availability_label(&self) -> &'static str {
        match self.can_authenticate {
            Some(true) => "can_authenticate: true",
            Some(false) => "can_authenticate: false",
            None => "can_authenticate: unchecked",
        }
    }

    /// Human-readable phase badge text.
    #[must_use]
    pub const fn phase_label(&self) -> &'static str {
        match self.phase {
            SessionPhase::Idle => "Idle",
            SessionPhase::Pending => "In Progress",
            SessionPhase::Completed => "Completed",
            SessionPhase::Cancelled => "Cancelled",
            SessionPhase::Error => "Error",
        }
    }

    /// Formatted outcome summary line.
    #[must_use]
    pub fn outcome_summary(&self) -> String {
        let outcome = match self.last_outcome {
            Some(WebAuthOutcome::Completed) => "Completed",
            Some(WebAuthOutcome::Cancelled) => "Cancelled",
            None => "(none)",
        };
        format!(
            "Outcome: {outcome} · Attempts: {} · Ephemeral: {}",
            self.attempt_count,
            if self.ephemeral_session { "on" } else { "off" }
        )
    }

    /// Formatted callback URL line.
    #[must_use]
    pub fn callback_summary(&self) -> String {
        match self.callback_url.as_deref() {
            Some(url) => format!("Callback URL: {url}"),
            None => "Callback URL: (none)".to_owned(),
        }
    }

    /// Formatted extracted OAuth `code` and `state` parameters from `callback_url`.
    #[must_use]
    pub fn params_summary(&self) -> String {
        match self.callback_url.as_deref() {
            Some(url) => {
                let code = extract_query_param(url, "code").unwrap_or_else(|| "(none)".to_owned());
                let state =
                    extract_query_param(url, "state").unwrap_or_else(|| "(none)".to_owned());
                format!("Parsed Query: code={code} · state={state}")
            }
            None => "Parsed Query: (waiting for callback)".to_owned(),
        }
    }
}
