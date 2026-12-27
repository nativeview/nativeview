//! Isolated HTTP session registry (`session_id = 0` default + `create_session`/`close_session`),
//! `HttpCapabilities` reporting, and W3C trace propagation.

pub mod metrics;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;

use crate::cache::{CookieJar, HttpCacheStore};
use crate::client::{HttpClient, HttpClientConfig};
use crate::platform::challenges::Challenges;
use crate::platform::config::{HostPins, TransportConfig};
use crate::platform::service::SessionService;
use crate::platform::{Platform, PlatformStack};
use crate::proxy::ProxySelector;
use crate::spec::{
    HttpCacheConfig, HttpCachePolicy, HttpCapabilities, HttpCookieConfig, HttpCookieMode,
    HttpEngine, HttpHeader, HttpNetworkConstraints, HttpProxyConfig, HttpRedirectPolicy,
    HttpSchemePolicy, HttpSessionConfig, HttpSsrfPolicy, HttpTlsConfig, HttpTlsVersion,
    HttpTracePropagation,
};
use crate::ssrf::SsrfPolicy;
use crate::transfer::{Journal, Owner, default_state_root};

pub use metrics::{MetricsTracker, generate_traceparent, inject_w3c_trace_headers};

/// Returns the [`HttpCapabilities`] reported by the embedded Rust `nativeview-http` engine.
#[must_use]
pub const fn rust_engine_capabilities() -> HttpCapabilities {
    HttpCapabilities {
        http2: false,
        http3: false,
        streaming_response: true,
        streaming_request: true,
        multipart_file_stream: true,
        background_download: cfg!(any(target_os = "linux", windows)),
        background_upload: cfg!(any(target_os = "linux", windows)),
        pause_resume: true,
        cert_pinning: cfg!(feature = "https"),
        mtls_os_keystore: false,
        system_proxy: cfg!(target_os = "linux"),
        auth_challenges: true,
        http_cache: true,
        cookie_jar: true,
        webview_cookie_sync: false,
        transaction_metrics: true,
        keepalive_beacon: true,
        hardened_ssrf: true,
    }
}

/// Capabilities of an engine that also offers the operating system's stack.
pub(crate) const fn platform_capabilities(stack: &PlatformStack) -> HttpCapabilities {
    HttpCapabilities {
        http2: stack.http2,
        http3: stack.http3,
        cert_pinning: true,
        mtls_os_keystore: true,
        system_proxy: true,
        auth_challenges: true,
        ..rust_engine_capabilities()
    }
}

/// Converts a spec [`HttpSsrfPolicy`] into [`SsrfPolicy`].
#[must_use]
pub const fn map_ssrf_policy(policy: HttpSsrfPolicy) -> SsrfPolicy {
    match policy {
        HttpSsrfPolicy::AllowAll => SsrfPolicy::AllowAll,
        HttpSsrfPolicy::BlockNonGlobal | HttpSsrfPolicy::BlockPrivate => SsrfPolicy::BlockNonGlobal,
        HttpSsrfPolicy::AllowLoopback => SsrfPolicy::AllowLoopback,
    }
}

/// Constructs a sensible default [`HttpSessionConfig`] matching `HttpClientConfig::default()`.
#[must_use]
pub fn default_session_config() -> HttpSessionConfig {
    HttpSessionConfig {
        engine: HttpEngine::HardenedRust,
        ssrf_policy: HttpSsrfPolicy::BlockNonGlobal,
        scheme_policy: HttpSchemePolicy::HttpAndHttps,
        tls: HttpTlsConfig {
            min_version: HttpTlsVersion::Tls12,
            max_version: HttpTlsVersion::Tls13,
            spki_sha256_pins: Vec::new(),
            extra_ca_pem: Vec::new(),
            client_identity: None,
        },
        proxy: HttpProxyConfig::Direct,
        cache: HttpCacheConfig {
            policy: HttpCachePolicy::NoStore,
            memory_capacity_bytes: 0,
            disk_capacity_bytes: 0,
            disk_path: None,
        },
        cookies: HttpCookieConfig {
            mode: HttpCookieMode::Disabled,
            storage_path: None,
        },
        constraints: HttpNetworkConstraints {
            allows_cellular: true,
            allows_expensive: true,
            allows_constrained: true,
            waits_for_connectivity: false,
        },
        redirect_policy: HttpRedirectPolicy::Follow {
            max_hops: crate::policy::MAX_REDIRECTS,
        },
        default_headers: Vec::new(),
        user_agent: None,
        trace_propagation: HttpTracePropagation::Disabled,
        background_session_id: None,
    }
}

/// One live HTTP session owning an isolated [`HttpClient`] (with its own connection pool,
/// HTTP cache, and cookie jar).
pub(crate) struct HttpSession {
    pub client: Arc<HttpClient>,
    /// Present when the session was given a background identifier.
    pub journal: Option<Arc<Journal>>,
    pub service: Option<SessionService>,
}

impl HttpSession {
    pub(crate) fn owner(&self, session_id: u64) -> Owner {
        Owner {
            session_id,
            client: Arc::clone(&self.client),
            journal: self.journal.clone(),
            service: self.service.clone(),
        }
    }
}

/// Registry of live sessions (`session_id = 0` default + created sessions).
pub(crate) struct SessionRegistry {
    default_session: Arc<HttpSession>,
    /// Where background sessions keep their journals; without it they are unsupported.
    pub state_root: Option<PathBuf>,
    /// Carries sessions that ask for [`HttpEngine::Platform`]; without it the Rust client does.
    pub platform: Option<PlatformStack>,
    pub challenges: Arc<Challenges>,
    pub webview_jar: Option<Arc<CookieJar>>,
    next_session_id: AtomicU64,
    sessions: Mutex<HashMap<u64, Arc<HttpSession>>>,
}

impl SessionRegistry {
    #[must_use]
    pub(crate) fn new(default_client: HttpClient) -> Self {
        Self {
            default_session: Arc::new(HttpSession {
                client: Arc::new(default_client),
                journal: None,
                service: None,
            }),
            state_root: default_state_root(),
            platform: PlatformStack::detect(),
            challenges: Arc::default(),
            webview_jar: None,
            next_session_id: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn capabilities(&self) -> HttpCapabilities {
        let mut caps = self
            .platform
            .as_ref()
            .map_or_else(rust_engine_capabilities, platform_capabilities);
        caps.webview_cookie_sync = self.webview_jar.is_some();
        caps
    }

    pub(crate) fn default_client(&self) -> &Arc<HttpClient> {
        &self.default_session.client
    }

    pub(crate) fn get(&self, session_id: u64) -> Result<Arc<HttpSession>, NvModStatus> {
        if session_id == 0 {
            return Ok(Arc::clone(&self.default_session));
        }
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .cloned()
            .ok_or(NvModStatus::NotFound)
    }

    /// Finds the open session with this background identifier.
    pub(crate) fn find_background(&self, background_session_id: &str) -> Option<u64> {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.iter().find_map(|(id, session)| {
            let journal = session.journal.as_ref()?;
            (journal.background_session_id() == background_session_id).then_some(*id)
        })
    }

    pub(crate) fn create_session(&self, mut config: HttpSessionConfig) -> Result<u64, NvModStatus> {
        if config.background_session_id.is_some() && self.state_root.is_none() {
            return Err(NvModStatus::Unsupported);
        }
        let id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let background = config.background_session_id.clone();
        let shared = if config.cookies.mode == HttpCookieMode::SharedWithWebView {
            if config.cookies.storage_path.is_some() || background.is_some() {
                return Err(NvModStatus::InvalidArg);
            }
            // The common HTTP layer owns cookies. Never also attach the OS cookie store.
            config.cookies.mode = HttpCookieMode::Disabled;
            Some(self.webview_jar.clone().ok_or(NvModStatus::Unsupported)?)
        } else {
            None
        };
        let (mut client, service) = match self.platform {
            Some(stack) if config.engine == HttpEngine::Platform => {
                let service = SessionService::new(&config, stack.service);
                (self.platform_client(stack, id, config)?, service)
            }
            _ => (self.rust_client(id, config)?, None),
        };
        if shared.is_some() {
            client.cookies = shared;
        }
        // Last, because opening the journal locks it.
        let journal = match (&background, &self.state_root) {
            (Some(id), Some(root)) => Some(Arc::new(Journal::open(root, id)?)),
            _ => None,
        };
        let session = HttpSession {
            client: Arc::new(client),
            journal,
            service,
        };
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, Arc::new(session));
        Ok(id)
    }

    fn platform_client(
        &self,
        stack: PlatformStack,
        session_id: u64,
        config: HttpSessionConfig,
    ) -> Result<HttpClient, NvModStatus> {
        let platform = Platform {
            pins: HostPins::new(&config.tls.spki_sha256_pins)?,
            transport: (stack.open)(&TransportConfig::new(&config)?)?,
            challenges: Arc::clone(&self.challenges),
            session_id,
        };
        Ok(HttpClient::on_platform(
            self.client_config(config),
            platform,
        ))
    }

    fn rust_client(&self, id: u64, config: HttpSessionConfig) -> Result<HttpClient, NvModStatus> {
        // Fail closed when callers ask for protection this engine cannot provide: silently ignoring
        // a pin, a proxy, or a network restriction would send traffic the caller meant to prevent.
        if config.tls.min_version != HttpTlsVersion::Tls12
            || config.tls.max_version != HttpTlsVersion::Tls13
            || (config.proxy == HttpProxyConfig::System && !cfg!(target_os = "linux"))
            || (config.proxy != HttpProxyConfig::Direct
                && config.ssrf_policy != HttpSsrfPolicy::AllowAll)
            || config.constraints.restricts()
        {
            return Err(NvModStatus::Unsupported);
        }
        ProxySelector::from_config(&config.proxy).map_err(|_| NvModStatus::InvalidArg)?;
        #[cfg(not(feature = "https"))]
        if !config.tls.extra_ca_pem.is_empty()
            || !config.tls.spki_sha256_pins.is_empty()
            || config.tls.client_identity.is_some()
        {
            return Err(NvModStatus::Unsupported);
        }
        #[cfg(feature = "https")]
        let tls_options = config.tls.clone();
        #[allow(unused_mut)]
        let mut client_cfg = self.client_config(config);
        // Propagate any extra PEM CA certs into rustls config when `https` is enabled.
        #[cfg(feature = "https")]
        if !tls_options.extra_ca_pem.is_empty() {
            let tls = crate::client::tls_config_with_extra_pem(&tls_options.extra_ca_pem)
                .map_err(|_| NvModStatus::InvalidArg)?;
            client_cfg.tls_config = Some(tls);
        }
        #[cfg(feature = "https")]
        if let Some(identity) = &tls_options.client_identity {
            crate::client::tls::with_identity(&mut client_cfg, identity)?;
        }
        let mut client = HttpClient::with_config(client_cfg);
        client.auth = crate::client::Auth::Session(id, Arc::clone(&self.challenges));
        #[cfg(feature = "https")]
        {
            client.pins = Arc::new(HostPins::new(&tls_options.spki_sha256_pins)?);
        }
        Ok(client)
    }

    /// Applies the settings that mean the same whatever carries the requests.
    fn client_config(&self, config: HttpSessionConfig) -> HttpClientConfig {
        let base_cfg = self.default_session.client.config().clone();
        let max_redirects = match config.redirect_policy {
            HttpRedirectPolicy::Follow { max_hops } => max_hops,
            HttpRedirectPolicy::Manual => 0,
        };
        HttpClientConfig {
            ssrf_policy: map_ssrf_policy(config.ssrf_policy),
            scheme_policy: config.scheme_policy.into(),
            default_redirect_policy: config.redirect_policy,
            max_redirects,
            user_agent: config.user_agent.unwrap_or(base_cfg.user_agent),
            default_headers: config.default_headers,
            trace_propagation: config.trace_propagation,
            cache_config: Some(config.cache),
            cookie_config: Some(config.cookies),
            proxy: config.proxy,
            ..base_cfg
        }
    }

    pub(crate) fn close_session(&self, session_id: u64) -> Result<Arc<HttpSession>, NvModStatus> {
        if session_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        let removed = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&session_id);
        let Some(sess) = removed else {
            return Err(NvModStatus::NotFound);
        };
        sess.client.clear_pool();
        self.challenges.close_session(session_id);
        Ok(sess)
    }
}

pub(crate) fn merge_session_headers(
    req_headers: &[HttpHeader],
    default_headers: &[HttpHeader],
) -> Vec<HttpHeader> {
    let mut merged = req_headers.to_vec();
    for dh in default_headers {
        if !merged.iter().any(|h| h.name.eq_ignore_ascii_case(&dh.name)) {
            merged.push(dh.clone());
        }
    }
    merged
}

pub(crate) fn build_session_cache(cfg: Option<&HttpCacheConfig>) -> Option<Arc<HttpCacheStore>> {
    let cfg = cfg?;
    if cfg.memory_capacity_bytes == 0 && cfg.disk_capacity_bytes == 0 {
        return None;
    }
    Some(Arc::new(HttpCacheStore::new(cfg.clone())))
}

pub(crate) fn build_session_cookies(cfg: Option<&HttpCookieConfig>) -> Option<Arc<CookieJar>> {
    let cfg = cfg?;
    if cfg.mode == HttpCookieMode::Disabled {
        return None;
    }
    Some(Arc::new(CookieJar::new(cfg)))
}
