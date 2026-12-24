//! A system service that transfers files while the app is not running.

use std::sync::Arc;

use crate::proxy::ProxySelector;
use crate::session::merge_session_headers;
use crate::spec::{
    DownloadRequest, HttpBodySource, HttpCookieMode, HttpHeader, HttpMethod, HttpRedirectPolicy,
    HttpSchemePolicy, HttpSessionConfig, HttpTlsVersion, HttpTracePropagation, HttpTransferMode,
    UploadRequest,
};
use crate::url::is_sensitive_redirect_header;

/// Opens the service for one background session identifier; `None` where the app cannot use it.
pub(crate) type OpenService = fn(&str) -> Option<Arc<dyn TransferService>>;

/// Where a task stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TaskState {
    Running,
    /// The service waits for a network it may use.
    Waiting,
    /// The server answered with this status, and everything was transferred.
    Finished(u16),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskProgress {
    pub state: TaskState,
    pub bytes: u64,
    pub total: Option<u64>,
}

/// What to transfer.
pub(crate) struct Order<'a> {
    pub url: &'a str,
    pub method: &'a str,
    pub headers: &'a [HttpHeader],
    /// File to write or to send, by absolute path.
    pub path: &'a str,
    pub is_upload: bool,
    pub unmetered_only: bool,
}

/// Tasks of one background session. They live on when this process ends.
pub(crate) trait TransferService: Send + Sync {
    /// Prepares a task, which does nothing until [`Task::start`].
    fn create(&self, order: &Order<'_>) -> Result<Box<dyn Task>, String>;
    /// Finds a task that was created earlier, maybe by another process.
    fn find(&self, id: &str, is_upload: bool) -> Option<Box<dyn Task>>;
    /// Cancels every task not listed in `known`.
    fn retain(&self, known: &[String]);
}

pub(crate) trait Task {
    fn id(&self) -> String;
    /// Starts a new task, or follows and if necessary continues one that was found.
    fn start(&mut self) -> Result<(), String>;
    fn progress(&self) -> TaskProgress;
    fn pause(&self);
    fn cancel(&self);
}

/// The service of a session, with the session's settings that it has to apply.
#[derive(Clone)]
pub(crate) struct SessionService {
    pub service: Arc<dyn TransferService>,
    default_headers: Vec<HttpHeader>,
}

impl SessionService {
    /// Returns `None` when `config` asks for anything that the service would not observe. The
    /// transfers of such a session run in this process and continue in the next one.
    pub(crate) fn new(config: &HttpSessionConfig, open: OpenService) -> Option<Self> {
        let tls = &config.tls;
        let observed = tls.spki_sha256_pins.is_empty()
            && tls.extra_ca_pem.is_empty()
            && tls.client_identity.is_none()
            && tls.min_version == HttpTlsVersion::Tls12
            && tls.max_version == HttpTlsVersion::Tls13
            && config.scheme_policy == HttpSchemePolicy::HttpAndHttps
            && matches!(config.redirect_policy, HttpRedirectPolicy::Follow { .. })
            && matches!(
                ProxySelector::from_config(&config.proxy),
                Ok(ProxySelector::System)
            )
            && config.cookies.mode == HttpCookieMode::Disabled
            && config.trace_propagation == HttpTracePropagation::Disabled;
        if !observed {
            return None;
        }
        let mut default_headers = config.default_headers.clone();
        if let Some(agent) = &config.user_agent {
            default_headers.push(HttpHeader {
                name: "User-Agent".into(),
                value: agent.clone(),
            });
        }
        Some(Self {
            service: open(config.background_session_id.as_deref()?)?,
            default_headers,
        })
    }

    pub(crate) fn headers(&self, own: &[HttpHeader]) -> Vec<HttpHeader> {
        merge_session_headers(own, &self.default_headers)
    }

    /// The service follows redirects on its own terms, so it gets no request that carries secrets.
    fn may_carry(&self, mode: &HttpTransferMode, headers: &[HttpHeader], timeout_ms: u32) -> bool {
        matches!(mode, HttpTransferMode::Background(_))
            && timeout_ms == 0
            && self
                .headers(headers)
                .iter()
                .all(|h| !is_sensitive_redirect_header(&h.name))
    }

    pub(crate) fn carries_download(&self, req: &DownloadRequest) -> bool {
        req.method == HttpMethod::Get && self.may_carry(&req.mode, &req.headers, req.timeout_ms)
    }

    /// Path of the file to send, when the service can send this request.
    pub(crate) fn carries_upload<'a>(&self, req: &'a UploadRequest) -> Option<&'a str> {
        match &req.body {
            HttpBodySource::File {
                path,
                offset: 0,
                length: None,
            } if self.may_carry(&req.mode, &req.headers, req.timeout_ms) => Some(path),
            _ => None,
        }
    }
}
