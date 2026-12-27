//! Per-hop authentication. A redirect always starts with fresh state.
use super::HttpClient;
use crate::error::HttpError;
use crate::framing::{ExchangeParams, IoGuard, ParsedResponseHead};
use crate::platform::{
    Asker,
    challenges::{Challenges, Credential, MAX_AUTH_ATTEMPTS, basic_realm},
};
use crate::proxy::{ProxyEndpoint, ProxyProtocol, basic_credentials};
use crate::spec::{AuthChallenge, HttpAuthChallengeKind, HttpHeader};
use std::borrow::Cow;
use std::sync::Arc;

/// Decision for a Basic challenge on the Rust transport.
pub enum AuthResponse {
    /// Retry this hop with credentials for the named protection space.
    Basic {
        /// User ID, without a colon.
        username: String,
        /// Password.
        password: String,
    },
    /// Deliver the original refusal to the caller.
    Decline,
    /// Abort the request.
    Cancel,
}

#[derive(Clone, Default)]
pub(crate) enum Auth {
    #[default]
    None,
    Handler(Arc<dyn Fn(&AuthChallenge) -> AuthResponse + Send + Sync>),
    Session(u64, Arc<Challenges>),
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if matches!(self, Self::None) {
            "disabled"
        } else {
            "configured"
        })
    }
}

impl HttpClient {
    /// Answer Basic challenges synchronously on the request worker. A handler
    /// should check both the endpoint and the challenge kind before responding.
    #[must_use]
    pub fn with_auth_handler(
        mut self,
        handler: impl Fn(&AuthChallenge) -> AuthResponse + Send + Sync + 'static,
    ) -> Self {
        self.auth = Auth::Handler(Arc::new(handler));
        self
    }
}

impl Auth {
    pub(super) fn answer(
        &self,
        asker: Asker,
        endpoint: (&str, u16),
        headers: &[HttpHeader],
        attempts: &mut u32,
        guard: IoGuard<'_>,
    ) -> Result<Option<Credential>, HttpError> {
        if *attempts >= MAX_AUTH_ATTEMPTS || matches!(self, Self::None) {
            return Ok(None);
        }
        let Some(realm) = basic_realm(headers, asker) else {
            return Ok(None);
        };
        let challenge = AuthChallenge {
            session_id: match self {
                Self::Session(id, _) => *id,
                _ => 0,
            },
            challenge_id: 0,
            host: endpoint.0.to_owned(),
            port: endpoint.1,
            realm,
            kind: match asker {
                Asker::Proxy => HttpAuthChallengeKind::Proxy,
                Asker::Origin => HttpAuthChallengeKind::Basic,
            },
            previous_failure_count: *attempts,
        };
        guard.check()?;
        let credential = match self {
            Self::None => return Ok(None),
            Self::Handler(callback) => match callback(&challenge) {
                AuthResponse::Basic { username, password } => Credential { username, password },
                AuthResponse::Decline => return Ok(None),
                AuthResponse::Cancel => return Err(HttpError::Cancelled),
            },
            Self::Session(_, events) => match events.credential(challenge, guard)? {
                Some(c) => c,
                None => return Ok(None),
            },
        };
        guard.check()?;
        if credential.username.contains(':')
            || credential
                .username
                .chars()
                .chain(credential.password.chars())
                .any(char::is_control)
        {
            return Err(HttpError::InvalidRequest(
                "invalid Basic credentials".into(),
            ));
        }
        *attempts += 1;
        Ok(Some(credential))
    }
}

/// The request's original headers and proxy remain borrowed until an answer arrives.
pub(super) struct Attempts<'a> {
    pub headers: Cow<'a, [HttpHeader]>,
    pub proxy: Option<Cow<'a, ProxyEndpoint>>,
    origin_attempts: u32,
    proxy_attempts: u32,
}

impl<'a> Attempts<'a> {
    pub fn new(params: &ExchangeParams<'a>) -> Self {
        Self {
            headers: Cow::Borrowed(params.headers),
            proxy: params.proxy.map(Cow::Borrowed),
            origin_attempts: 0,
            proxy_attempts: 0,
        }
    }

    pub fn authenticated(&self) -> bool {
        self.origin_attempts != 0 || self.proxy_attempts != 0
    }

    pub fn retry(
        &mut self,
        auth: &Auth,
        params: &ExchangeParams<'_>,
        head: &ParsedResponseHead,
    ) -> Result<bool, HttpError> {
        if params.body.is_chunked() {
            return Ok(false);
        }
        let target = params.parsed;
        match head.status {
            401 => {
                let Some(c) = auth.answer(
                    Asker::Origin,
                    (&target.host, target.port),
                    &head.headers,
                    &mut self.origin_attempts,
                    params.guard,
                )?
                else {
                    return Ok(false);
                };
                let headers = self.headers.to_mut();
                headers.retain(|h| !h.name.eq_ignore_ascii_case("authorization"));
                headers.push(HttpHeader {
                    name: "Authorization".into(),
                    value: basic_credentials(&c.username, &c.password),
                });
            }
            407 if !target.is_https => {
                let Some(proxy) = self
                    .proxy
                    .as_mut()
                    .filter(|p| p.protocol == ProxyProtocol::Http)
                else {
                    return Ok(false);
                };
                let Some(c) = auth.answer(
                    Asker::Proxy,
                    (&proxy.host, proxy.port),
                    &head.headers,
                    &mut self.proxy_attempts,
                    params.guard,
                )?
                else {
                    return Ok(false);
                };
                proxy.to_mut().credentials = Some((c.username, c.password));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
