//! Carries one hop over a [`Transport`]: repeats lost requests, answers challenges, and translates
//! between the client's framing and that of the platform.

use std::io::BufReader;
use std::time::Duration;

use crate::client::hop::{UploadProgress, can_repeat};
use crate::error::HttpError;
use crate::framing::{
    ExchangeParams, IoGuard, ParsedResponseHead, encode_fields, read_response_head,
};
use crate::proxy::Route;
use crate::session::metrics::MetricsTracker;
use crate::spec::{AuthChallenge, HttpAuthChallengeKind};
use crate::ssrf::SchemePolicy;
use crate::url::ParsedUrl;

use super::challenges::{Answer, Credential, strongest};
use super::{Asker, Connection, Exchange, Fault, Hop, Platform, Upload};

/// Attempts to authenticate to one side before the caller gets its refusal.
const MAX_AUTH_ATTEMPTS: u32 = 5;
/// Repetitions the platform may ask for before the connection counts as lost.
const MAX_RESENDS: u32 = 3;

pub(super) type PlatformBody = BufReader<Box<dyn Exchange>>;

/// Credentials in use for one side, sent again with every repetition of the request.
#[derive(Default)]
struct Login {
    current: Option<(HttpAuthChallengeKind, Credential)>,
    failures: u32,
}

impl Platform {
    /// Sends the request to one origin and returns the response head and a reader for its body.
    pub(crate) fn exchange(
        &self,
        params: &ExchangeParams<'_>,
        route: Route,
        scheme_policy: SchemePolicy,
        connect_timeout: Duration,
        metrics: &mut MetricsTracker,
        mut on_progress: Option<&mut UploadProgress<'_>>,
    ) -> Result<(ParsedResponseHead, PlatformBody), HttpError> {
        let guard = params.guard;
        guard.check()?;
        let target = params.parsed;
        let mut headers = Vec::with_capacity(256);
        let configured = match &route {
            Route::Via(proxy) => proxy.credentials.clone(),
            Route::Direct | Route::Automatic => None,
        };
        // The system's settings may lead straight to the origin, which must not see the caller's
        // credentials for a proxy.
        let known_proxy = matches!(route, Route::Via(_)) && !target.is_https;
        let auto_decompress =
            encode_fields(params, known_proxy && configured.is_none(), &mut headers)?;
        let hop = Hop {
            method: params.method_str,
            host: &target.host,
            port: target.port,
            secure: target.is_https,
            target: &ascii_target(&target.path_and_query),
            headers: &headers,
            content_length: params.body.content_length(),
            route: &route,
            pins: &self.pins.digests(&target.host),
            loopback_only: !target.is_https && scheme_policy == SchemePolicy::HttpsOrLoopbackHttp,
            keep_alive: params.keep_alive,
            connect_timeout_ms: u32::try_from(connect_timeout.as_millis()).unwrap_or(u32::MAX),
        };
        let mut origin = Login::default();
        let mut proxy = Login {
            current: configured.map(|(username, password)| {
                let credential = Credential { username, password };
                (HttpAuthChallengeKind::Basic, credential)
            }),
            failures: 0,
        };
        let mut exchange = self.transport.open(&hop)?;
        let (mut resends, mut identified) = (0, false);
        loop {
            for (asker, login) in [(Asker::Proxy, &proxy), (Asker::Origin, &origin)] {
                if let Some((scheme, credential)) = &login.current {
                    exchange.authenticate(asker, *scheme, credential)?;
                }
            }
            let outcome = attempt(
                exchange.as_mut(),
                params,
                auto_decompress,
                metrics,
                &mut on_progress,
            );
            let connection = exchange.connection();
            let again = !params.body.is_chunked();
            let head = match outcome {
                Ok(head) => head,
                Err(Fault::Resend) if again && resends < MAX_RESENDS => {
                    resends += 1;
                    continue;
                }
                Err(Fault::CertificateNeeded) if again && !identified => {
                    identified = true;
                    let identity = match self.challenges.ask(
                        self.challenge(HttpAuthChallengeKind::ClientCert, target, None, 0),
                        guard,
                    )? {
                        Answer::Identity(identity) => Some(identity),
                        Answer::Credential(_) | Answer::Decline => None,
                    };
                    exchange.identify(identity.as_ref())?;
                    continue;
                }
                // The server closed the connection while it was idle.
                Err(Fault::Http(HttpError::Io(_)))
                    if connection.reused && resends == 0 && !identified && can_repeat(params) =>
                {
                    resends += 1;
                    exchange = self.transport.open(&hop)?;
                    continue;
                }
                Err(fault) => return Err(fault.into()),
            };
            // A pushed body is gone after the first attempt.
            if again
                && self.answer(
                    &head,
                    &route,
                    target,
                    &connection,
                    &mut origin,
                    &mut proxy,
                    guard,
                )?
            {
                continue;
            }
            metrics.add_connection(connection);
            // Without a buffer, reads go straight into the caller's memory and never exceed it.
            return Ok((head, BufReader::with_capacity(0, exchange)));
        }
    }

    /// Finds an answer to a `401` or `407`; `false` hands the response to the caller.
    #[allow(clippy::too_many_arguments)]
    fn answer(
        &self,
        head: &ParsedResponseHead,
        route: &Route,
        target: &ParsedUrl,
        connection: &Connection,
        origin: &mut Login,
        proxy: &mut Login,
        guard: IoGuard<'_>,
    ) -> Result<bool, HttpError> {
        let (asker, login) = match head.status {
            401 => (Asker::Origin, origin),
            // Without a proxy, or behind its tunnel, it is the origin that claims to be one. A reused
            // connection does not tell whether the system's settings led to a proxy.
            407 if !connection.secured
                && (connection.proxied || (connection.reused && *route == Route::Automatic)) =>
            {
                (Asker::Proxy, proxy)
            }
            _ => return Ok(false),
        };
        let Some((scheme, realm)) = strongest(&head.headers, asker) else {
            return Ok(false);
        };
        // Configured credentials went out as `Basic`; the proxy may insist on a stronger scheme.
        if let Some((used, _)) = &mut login.current
            && login.failures == 0
            && *used != scheme
        {
            *used = scheme;
            return Ok(true);
        }
        if login.failures >= MAX_AUTH_ATTEMPTS {
            return Ok(false);
        }
        let challenge = match asker {
            Asker::Origin => self.challenge(scheme, target, realm, login.failures),
            Asker::Proxy => {
                let mut challenge =
                    self.challenge(HttpAuthChallengeKind::Proxy, target, realm, login.failures);
                if let Route::Via(endpoint) = route {
                    challenge.host.clone_from(&endpoint.host);
                    challenge.port = endpoint.port;
                }
                challenge
            }
        };
        login.failures += 1;
        login.current = self
            .challenges
            .credential(challenge, guard)?
            .map(|credential| (scheme, credential));
        Ok(login.current.is_some())
    }

    fn challenge(
        &self,
        kind: HttpAuthChallengeKind,
        target: &ParsedUrl,
        realm: Option<String>,
        previous_failure_count: u32,
    ) -> AuthChallenge {
        AuthChallenge {
            challenge_id: 0,
            session_id: self.session_id,
            kind,
            host: target.host.clone(),
            port: target.port,
            realm,
            previous_failure_count,
        }
    }
}

/// Sends the request once and waits for the response head.
fn attempt(
    exchange: &mut dyn Exchange,
    params: &ExchangeParams<'_>,
    auto_decompress: bool,
    metrics: &mut MetricsTracker,
    on_progress: &mut Option<&mut UploadProgress<'_>>,
) -> Result<ParsedResponseHead, Fault> {
    let started = std::time::Instant::now();
    exchange.send(params.guard)?;
    let total = params.body.content_length();
    let mut upload = Upload {
        exchange,
        guard: params.guard,
        fault: None,
    };
    let mut report = |sent: u64| {
        if let Some(progress) = on_progress.as_mut() {
            progress(sent, total);
        }
    };
    let written = params
        .body
        .write_to(&mut upload, params.guard, Some(&mut report));
    if let Some(fault) = upload.fault.take() {
        return Err(fault);
    }
    metrics.add_request_wire_bytes(written?);
    metrics.add_request_send_ms(crate::session::metrics::elapsed_u32(started));

    let (protocol, raw) = upload.exchange.receive(params.guard)?;
    let mut head = read_response_head(&mut raw.as_slice(), params, auto_decompress, metrics)?;
    if let Some(protocol) = protocol {
        head.protocol = protocol;
        metrics.set_protocol(protocol);
    }
    if std::mem::take(&mut head.chunked) {
        // Already decoded; a length sent along with it does not count (RFC 9112 §6.3).
        head.content_length = None;
    }
    Ok(head)
}

/// Encodes characters outside of ASCII, which the platform would otherwise convert on its own terms.
fn ascii_target(path_and_query: &str) -> std::borrow::Cow<'_, str> {
    use std::fmt::Write as _;
    if path_and_query.is_ascii() {
        return path_and_query.into();
    }
    let mut out = String::with_capacity(path_and_query.len() + 16);
    for byte in path_and_query.bytes() {
        if byte.is_ascii() {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out.into()
}
