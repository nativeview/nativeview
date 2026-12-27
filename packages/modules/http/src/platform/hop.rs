//! Carries one hop over a [`Transport`]: repeats lost requests, answers challenges, and translates
//! between the client's framing and that of the platform.

use std::net::IpAddr;
use std::time::Duration;

use crate::client::hop::{UploadProgress, can_repeat};
use crate::error::HttpError;
use crate::framing::{
    ExchangeParams, IoGuard, ParsedResponseHead, encode_fields, read_response_head,
};
use crate::proxy::{ProxyEndpoint, ProxyProtocol, Route, refused};
use crate::session::metrics::MetricsTracker;
use crate::spec::{AuthChallenge, HttpAuthChallengeKind, HttpClientIdentity};
use crate::ssrf::SchemePolicy;
use crate::url::ParsedUrl;

use super::challenges::{Answer, Credential, MAX_AUTH_ATTEMPTS, strongest};
use super::{Asker, Connection, Exchange, Fault, Hop, Platform, PlatformBody, Upload};

/// Repetitions the platform may ask for before the connection counts as lost.
const MAX_RESENDS: u32 = 3;

/// Credentials in use for one side, sent again with every repetition of the request.
#[derive(Default)]
struct Login {
    current: Option<(HttpAuthChallengeKind, Credential)>,
    failures: u32,
    /// `current` comes from the settings and went out with a guessed scheme.
    is_configured: bool,
}

impl Login {
    fn apply(&self, asker: Asker, exchange: &mut dyn Exchange) -> Result<(), HttpError> {
        match &self.current {
            Some((scheme, credential)) => exchange.authenticate(asker, *scheme, credential),
            None => Ok(()),
        }
    }
}

struct Logins {
    origin: Login,
    proxy: Login,
}

impl Logins {
    fn of(&mut self, asker: Asker) -> &mut Login {
        match asker {
            Asker::Origin => &mut self.origin,
            Asker::Proxy => &mut self.proxy,
        }
    }
}

/// Host and port of the proxy that carries a request, as far as they are known.
///
/// Where the system's settings decide, nothing but the connection tells: it goes to a proxy when it
/// goes to another port than the origin's, or when it was opened for other names. A connection that
/// tells neither counts as one to the origin.
fn proxy_in_use(
    route: &Route,
    target: &ParsedUrl,
    connection: &Connection,
) -> Option<(String, u16)> {
    let peer = match route {
        Route::Direct => return None,
        Route::Via(proxy) => return Some((proxy.host.clone(), proxy.port)),
        Route::Automatic => connection.peer?,
    };
    let names = || {
        let names = connection.peer_names.iter();
        names.map(|name| name.trim_matches(['[', ']']))
    };
    let is_origin = peer.port() == target.port
        && match target.host.parse::<IpAddr>() {
            Ok(ip) => ip.to_canonical() == peer.ip().to_canonical(),
            Err(_) => {
                names().next().is_none()
                    || names().any(|name| name.eq_ignore_ascii_case(&target.host))
            }
        };
    let host = || {
        names()
            .next()
            .map_or_else(|| peer.ip().to_string(), str::to_owned)
    };
    (!is_origin).then(|| (host(), peer.port()))
}

impl Platform {
    /// Sends the request to one origin and returns the response head and a reader for its body.
    pub(crate) fn exchange(
        &self,
        params: &ExchangeParams<'_>,
        mut route: Route,
        scheme_policy: SchemePolicy,
        connect_timeout: Duration,
        metrics: &mut MetricsTracker,
        mut on_progress: Option<&mut UploadProgress<'_>>,
    ) -> Result<(ParsedResponseHead, PlatformBody, bool), HttpError> {
        let guard = params.guard;
        guard.check()?;
        let target = params.parsed;
        if matches!(&route, Route::Via(proxy) if proxy.protocol != ProxyProtocol::Http) {
            // From the environment; explicit SOCKS proxies fail the session. It must not be taken for
            // an HTTP proxy, and going without it could bypass a mandatory one.
            return Err(HttpError::Unavailable(
                "the platform's HTTP stack does not support SOCKS proxies".into(),
            ));
        }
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
            // Both depend on what the servers answer; `open` fills them in.
            route: &Route::Direct,
            authenticates: false,
            pins: &self.pins.digests(&target.host),
            loopback_only: !target.is_https && scheme_policy == SchemePolicy::HttpsOrLoopbackHttp,
            keep_alive: params.keep_alive,
            connect_timeout_ms: u32::try_from(connect_timeout.as_millis()).unwrap_or(u32::MAX),
        };
        let mut logins = Logins {
            origin: Login::default(),
            proxy: Login {
                is_configured: configured.is_some(),
                current: configured.map(|(username, password)| {
                    let credential = Credential { username, password };
                    (HttpAuthChallengeKind::Basic, credential)
                }),
                failures: 0,
            },
        };
        let mut identity = None;
        let mut exchange = self.open(&hop, &route, &logins, identity.as_ref())?;
        let mut resends = 0;
        loop {
            let outcome = attempt(
                exchange.as_mut(),
                params,
                auto_decompress,
                metrics,
                &mut on_progress,
            );
            let connection = exchange.connection();
            // A pushed body is gone after the first attempt.
            let again = !params.body.is_chunked();
            let head = match outcome {
                Ok(head) => head,
                Err(Fault::Resend) if again && resends < MAX_RESENDS => {
                    resends += 1;
                    // Goes on with a handshake in progress. The proxy may ask once more for each
                    // sending, so Microsoft's example repeats its credentials, and only those.
                    logins.proxy.apply(Asker::Proxy, exchange.as_mut())?;
                    continue;
                }
                Err(Fault::CertificateNeeded) if again && identity.is_none() => {
                    let challenge = self.challenge(
                        HttpAuthChallengeKind::ClientCert,
                        (&target.host, target.port),
                        None,
                        0,
                    );
                    identity = Some(match self.challenges.ask(challenge, guard)? {
                        Answer::Identity(identity) => Some(identity),
                        Answer::Credential(_) | Answer::Decline => None,
                    });
                    exchange = self.open(&hop, &route, &logins, identity.as_ref())?;
                    continue;
                }
                // The server closed the connection while it was idle.
                Err(Fault::Http(HttpError::Io(_)))
                    if connection.reused && resends == 0 && can_repeat(params) =>
                {
                    resends += 1;
                    exchange = self.open(&hop, &route, &logins, identity.as_ref())?;
                    continue;
                }
                Err(fault) => return Err(fault.into()),
            };
            let proxy = proxy_in_use(&route, target, &connection);
            // Without TLS there was no tunnel, so this is the proxy refusing to open one. Nothing in
            // it may be taken for an answer of the origin.
            let refuses_tunnel =
                target.is_https && !connection.secured && !matches!(route, Route::Direct);
            let asker = match head.status {
                401 if !refuses_tunnel => Some((Asker::Origin, (target.host.clone(), target.port))),
                // Behind a tunnel or without a proxy it is the origin that claims to be one.
                407 if refuses_tunnel || !target.is_https => {
                    proxy.clone().map(|address| (Asker::Proxy, address))
                }
                _ => None,
            };
            if again
                && let Some((asker, address)) = asker
                && self.answer(&head, asker, &address, logins.of(asker), guard)?
            {
                if asker == Asker::Proxy && route == Route::Automatic {
                    // The answer is for this proxy, but the settings may name another one next time.
                    route = Route::Via(ProxyEndpoint {
                        protocol: ProxyProtocol::Http,
                        host: address.0,
                        port: address.1,
                        credentials: None,
                    });
                }
                exchange = self.open(&hop, &route, &logins, identity.as_ref())?;
                continue;
            }
            if refuses_tunnel {
                return Err(refused(format_args!("HTTP {}", head.status)));
            }
            metrics.add_connection(&connection, proxy.is_some());
            let authenticated = logins.origin.current.is_some()
                || logins.proxy.current.is_some()
                || matches!(identity, Some(Some(_)));
            return Ok((head, PlatformBody(exchange), authenticated));
        }
    }

    /// Opens a request with what is known to be needed. Credentials get a request of their own,
    /// because WinHTTP decides before the first sending whether it authenticates at all.
    fn open(
        &self,
        hop: &Hop<'_>,
        route: &Route,
        logins: &Logins,
        identity: Option<&Option<HttpClientIdentity>>,
    ) -> Result<Box<dyn Exchange>, HttpError> {
        let mut exchange = self.transport.open(&Hop {
            authenticates: logins.proxy.current.is_some() || logins.origin.current.is_some(),
            route,
            ..*hop
        })?;
        logins.proxy.apply(Asker::Proxy, exchange.as_mut())?;
        logins.origin.apply(Asker::Origin, exchange.as_mut())?;
        if let Some(identity) = identity {
            exchange.identify(identity.as_ref())?;
        }
        Ok(exchange)
    }

    /// Finds an answer to the `401` or `407` of the server at `address`; `false` means that its
    /// refusal stands.
    fn answer(
        &self,
        head: &ParsedResponseHead,
        asker: Asker,
        address: &(String, u16),
        login: &mut Login,
        guard: IoGuard<'_>,
    ) -> Result<bool, HttpError> {
        let Some((scheme, realm)) = strongest(&head.headers, asker) else {
            return Ok(false);
        };
        // Configured credentials went out as `Basic`; the proxy may insist on a stronger scheme.
        if let Some((used, _)) = &mut login.current
            && login.is_configured
            && *used != scheme
        {
            *used = scheme;
            login.is_configured = false;
            return Ok(true);
        }
        if login.failures >= MAX_AUTH_ATTEMPTS {
            return Ok(false);
        }
        let kind = match asker {
            Asker::Origin => scheme,
            Asker::Proxy => HttpAuthChallengeKind::Proxy,
        };
        let challenge = self.challenge(kind, (&address.0, address.1), realm, login.failures);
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
        (host, port): (&str, u16),
        realm: Option<String>,
        previous_failure_count: u32,
    ) -> AuthChallenge {
        AuthChallenge {
            challenge_id: 0,
            session_id: self.session_id,
            kind,
            host: host.to_owned(),
            port,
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
